//! Live, local effects on the microphone path only. No files, model downloads
//! or separate processing threads. The unmodified voice path skips this stage.
use super::audio::{Block, RATE};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Off,
    Deep,
    Bright,
    Robot,
    Radio,
}
impl Preset {
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::Deep,
        Self::Bright,
        Self::Robot,
        Self::Radio,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Deep => "Deep",
            Self::Bright => "Bright",
            Self::Robot => "Robot",
            Self::Radio => "Radio",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Off => "Your normal voice.",
            Self::Deep => "Lower your pitch without slowing down speech.",
            Self::Bright => "Raise your pitch without speeding up speech.",
            Self::Robot => "Add a metallic buzz to your voice.",
            Self::Radio => "Sound like a handheld radio.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub preset: Preset,
    pub semitones: u8,
    pub mix: u8,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            preset: Preset::Off,
            semitones: 5,
            mix: 76,
        }
    }
}

// Two read positions in the same rolling buffer. The speed of each head
// changes pitch. When one approaches the edge, search for a matching
// waveform and crossfade to the new position without stretching the call.
// The incoming and outgoing streams are always exactly the same length.
const BUFFER: usize = 4096;
const MASK: usize = BUFFER - 1;
const CROSS: usize = 256;
const NEAR: f32 = 480.;
const FAR: f32 = 1536.;
const _: () = assert!(BUFFER.is_power_of_two() && NEAR > CROSS as f32 * 1.59);
struct Pitch {
    history: Box<[f32; BUFFER]>,
    index: usize,
    delay: f32,
    next: f32,
    blend: usize,
}
impl Pitch {
    fn new(higher: bool) -> Self {
        Self {
            history: Box::new([0.; BUFFER]),
            index: 0,
            delay: if higher { FAR } else { NEAR },
            next: 0.,
            blend: 0,
        }
    }
    #[inline]
    fn read(&self, delay: f32) -> f32 {
        let whole = delay as usize;
        let fraction = delay - whole as f32;
        let i = self.index.wrapping_sub(whole);
        let a = self.history[i & MASK];
        let b = self.history[i.wrapping_sub(1) & MASK];
        a + (b - a) * fraction
    }
    fn alignment(&self, higher: bool) -> f32 {
        let distance = self.delay.round() as usize;
        let origin = self.index.wrapping_sub(distance);
        // Compare the upcoming overlap. Both heads have enough history to
        // read the full overlap even at +8 semitones. A short coarse search
        // followed by single-sample refinement follows voiced consonants too.
        let step = if higher { 7 } else { 4 };
        let mut reference = [0_f32; 48];
        let mut energy = 0.;
        for (n, r) in reference.iter_mut().enumerate() {
            *r = self.history[origin.wrapping_add(n * step) & MASK];
            energy += *r * *r;
        }
        let begin = if higher { 1056 } else { NEAR as usize };
        let end = begin + 608;
        if energy < 1e-7 {
            return (begin + 320) as f32;
        }
        let affinity = |at: usize| {
            let offset = self.index.wrapping_sub(at);
            let mut power = 0.;
            let mut dot = 0.;
            for (n, r) in reference.iter().enumerate() {
                let x = self.history[offset.wrapping_add(n * step) & MASK];
                power += x * x;
                dot += x * *r;
            }
            2. * dot / (energy + power + 1e-10)
        };
        let mut best = begin;
        let mut score = -2.;
        for at in (begin..=end).step_by(6) {
            let match_score = affinity(at);
            if match_score > score {
                score = match_score;
                best = at;
            }
        }
        let candidate = best;
        for at in (candidate - 5).max(begin)..=(candidate + 5).min(end) {
            let match_score = affinity(at);
            if match_score > score {
                score = match_score;
                best = at;
            }
        }
        best as f32 + (self.delay - distance as f32)
    }
    fn process(&mut self, block: &mut Block, semitones: f32) {
        let drift = 1. - (semitones / 12.).exp2();
        for x in block {
            self.history[self.index] = *x;
            if self.blend == 0
                && ((drift < 0. && self.delay <= NEAR) || (drift > 0. && self.delay >= FAR))
            {
                self.next = self.alignment(drift < 0.);
                self.blend = CROSS;
            }
            let mut output = self.read(self.delay);
            self.delay += drift;
            if self.blend > 0 {
                let t = (CROSS - self.blend) as f32 / CROSS as f32;
                let alpha = t * t * (3. - 2. * t);
                output += (self.read(self.next) - output) * alpha;
                self.next += drift;
                self.blend -= 1;
                if self.blend == 0 {
                    self.delay = self.next;
                }
            }
            self.index = (self.index + 1) & MASK;
            *x = output;
        }
    }
}

#[derive(Default)]
pub(super) struct Effects {
    preset: Preset,
    pitch: Option<Pitch>,
    phase: f32,
    filters: [f32; 4],
}
impl Effects {
    pub fn clear(&mut self) {
        if self.preset != Preset::Off {
            *self = Self::default()
        }
    }
    pub fn apply(&mut self, block: &mut Block, settings: Settings) {
        use Preset::*;
        if self.preset != settings.preset {
            *self = Self {
                preset: settings.preset,
                ..Self::default()
            };
        }
        let wet = f32::from(settings.mix.min(100)) * 0.01;
        match settings.preset {
            Off => {}
            Deep | Bright => {
                let higher = settings.preset == Bright;
                let pitch = self.pitch.get_or_insert_with(|| Pitch::new(higher));
                let distance = f32::from(settings.semitones.clamp(1, 8));
                pitch.process(block, if higher { distance } else { -distance });
            }
            Robot => {
                // Bipolar ring modulation. A little natural speech keeps
                // consonants intelligible at the highest effect setting.
                let step = std::f32::consts::TAU * 71. / RATE as f32;
                for x in block {
                    let carrier = self.phase.sin();
                    self.phase += step;
                    if self.phase >= std::f32::consts::TAU {
                        self.phase -= std::f32::consts::TAU
                    }
                    let metallic = *x * (0.17 + carrier * 1.32);
                    *x += wet * (metallic - *x);
                }
            }
            Radio => {
                // Two 360 Hz high passes, soft drive, then two 3.2 kHz
                // low passes. The effect never adds hiss during silence.
                let [a, b, c, d] = &mut self.filters;
                for x in block {
                    *a += 0.046 * (*x - *a);
                    let high = *x - *a;
                    *b += 0.046 * (high - *b);
                    let driven = (high - *b) * 3.2;
                    let compressed = driven / (1. + driven.abs() * 1.65);
                    *c += 0.342 * (compressed - *c);
                    *d += 0.342 * (*c - *d);
                    *x += wet * (*d - *x);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::{
        audio::{Controls, FRAME},
        process::{Input, Processor, Suppression},
    };
    use std::sync::atomic::Ordering::Relaxed;
    fn tone(frame: usize, hz: f32) -> Block {
        std::array::from_fn(|n| {
            0.23 * (std::f32::consts::TAU * hz * (frame * FRAME + n) as f32 / RATE as f32).sin()
        })
    }

    #[test]
    fn pitch_changes_frequency_not_duration_or_level() {
        for preset in [Preset::Deep, Preset::Bright] {
            for semitones in [1, 5, 8] {
                let mut effects = Effects::default();
                let settings = Settings {
                    preset,
                    semitones,
                    ..Default::default()
                };
                for hz in [98., 193., 375.] {
                    effects.clear();
                    let mut previous = 0.;
                    let mut crosses = 0_usize;
                    let mut power = 0.;
                    let mut peak_delta = 0_f32;
                    for frame in 0..55 {
                        let mut x = tone(frame, hz);
                        effects.apply(&mut x, settings);
                        for value in x {
                            if frame >= 5 {
                                if previous <= 0. && value > 0. {
                                    crosses += 1;
                                }
                                power += value * value;
                                peak_delta = peak_delta.max((previous - value).abs());
                            }
                            previous = value;
                        }
                    }
                    let step = if preset == Preset::Deep {
                        -(semitones as f32)
                    } else {
                        semitones as f32
                    };
                    let expected = hz * (step / 12.).exp2();
                    let rms = (power / RATE as f32).sqrt();
                    assert!(
                        (crosses as f32 - expected).abs() < 2.0,
                        "{preset:?} {semitones} {hz}, got {crosses} for {expected}"
                    );
                    assert!((0.145..0.178).contains(&rms), "RMS {rms}");
                    assert!(peak_delta < 0.05, "Discontinuity {peak_delta}");
                }
            }
        }
    }

    #[test]
    fn changing_or_disabling_an_effect_drops_its_buffer() {
        let mut fx = Effects::default();
        for preset in Preset::ALL {
            let opt = Settings {
                preset,
                ..Default::default()
            };
            let mut silence = [0.; FRAME];
            fx.apply(&mut silence, opt);
            assert!(silence.iter().all(|x| *x == 0.));
            let mut changed = false;
            for n in 0..8 {
                let before = tone(n, 214.);
                let mut after = before;
                fx.apply(&mut after, opt);
                assert!(after.iter().all(|s| s.is_finite()));
                changed |= before != after;
            }
            assert_eq!(changed, preset != Preset::Off);
        }
    }

    #[test]
    fn effects_never_leak_audio_after_mute_or_ptt_release() {
        for preset in Preset::ALL {
            let controls = Controls::default();
            *controls.input.lock().unwrap() = Input {
                effect: Settings {
                    preset,
                    ..Default::default()
                },
                push: true,
                suppression: Suppression::Off,
                ..Default::default()
            };
            let mut processor = Processor::default();
            for mute in [true, false] {
                controls.hold(true);
                for i in 0..5 {
                    processor.render(&mut tone(i, 313.), &controls, false);
                }
                controls.mute.store(mute, Relaxed);
                controls.hold(mute);
                let mut x = tone(5, 313.);
                processor.render(&mut x, &controls, false);
                assert!(x.iter().all(|sample| *sample == 0.));
                controls.mute.store(false, Relaxed);
                controls.hold(true);
                for _ in 0..3 {
                    processor.render(&mut x, &controls, false);
                    assert!(x.iter().all(|s| *s == 0.));
                }
            }
        }
    }

    #[test]
    fn live_effects_are_not_reenabled_by_saved_settings() {
        let mut options = Input::default();
        options.effect.preset = Preset::Robot;
        let encoded = serde_json::to_string(&options).unwrap();
        assert_eq!(
            serde_json::from_str::<Input>(&encoded)
                .unwrap()
                .effect
                .preset,
            Preset::Off
        );
    }
}
