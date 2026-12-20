//! Live, local effects on the microphone path only. No files, model downloads
//! or separate processing threads. The unmodified voice path skips this stage.
use super::audio::{Block, RATE};

mod character;
mod envelope;
mod neural;
mod space;
use space::Delay;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Off,
    Deep,
    Bright,
    Helium,
    Girl,
    Shrek,
    Scouser,
    Monster,
    Robot,
    Radio,
    Alien,
    EightBit,
    Chorus,
    Echo,
    Ghost,
    Underwater,
    Ember,
    Iris,
    Titan,
    Pixie,
    NeuralScouser,
}

impl Preset {
    pub const ALL: [Self; 21] = [
        Self::Off,
        Self::Deep,
        Self::Bright,
        Self::Helium,
        Self::Girl,
        Self::Shrek,
        Self::Scouser,
        Self::Monster,
        Self::Robot,
        Self::Radio,
        Self::Alien,
        Self::EightBit,
        Self::Chorus,
        Self::Echo,
        Self::Ghost,
        Self::Underwater,
        Self::Ember,
        Self::Iris,
        Self::Titan,
        Self::Pixie,
        Self::NeuralScouser,
    ];
    // The variant is selected beside Classic under the Scouser tile.
    pub const GRID: &'static [Self] = Self::ALL.split_at(Self::ALL.len() - 1).0;

    pub fn scouser(self) -> bool {
        matches!(self, Self::Scouser | Self::NeuralScouser)
    }

    pub fn neural(self) -> bool {
        matches!(
            self,
            Self::Ember | Self::Iris | Self::Titan | Self::Pixie | Self::NeuralScouser
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Deep => "Deep",
            Self::Bright => "Bright",
            Self::Helium => "Helium",
            Self::Girl => "Girl",
            Self::Shrek => "Shrek",
            Self::Scouser => "Scouser",
            Self::NeuralScouser => "Neural Scouser",
            Self::Monster => "Monster",
            Self::Robot => "Robot",
            Self::Radio => "Radio",
            Self::Alien => "Alien",
            Self::EightBit => "8-bit",
            Self::Chorus => "Chorus",
            Self::Echo => "Echo",
            Self::Ghost => "Ghost",
            Self::Underwater => "Underwater",
            Self::Ember => "Ember",
            Self::Iris => "Iris",
            Self::Titan => "Titan",
            Self::Pixie => "Pixie",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Off => "Your normal voice.",
            Self::Ember => "A warm, relaxed lower register with rounded vowels.",
            Self::Iris => "A clear, higher voice that follows your intonation.",
            Self::Titan => "A very low, steady voice with a broad resonance.",
            Self::Pixie => "A small, bright voice with lively changes in pitch.",
            Self::Deep => "Lower your pitch without slowing down speech.",
            Self::Bright => "Raise your pitch without speeding up speech.",
            Self::Helium => "Go up to a full octave higher for a squeaky voice.",
            Self::Girl => "A lighter, higher voice with a soft, airy tone.",
            Self::Shrek => "A low, gravelly ogre voice with warm, rounded vowels.",
            Self::Scouser => "A bright, bouncy twang. Your accent stays your own.",
            Self::NeuralScouser => "A bright voice with a rising lilt, generated on this device.",
            Self::Monster => "Layer a growling low voice under your own.",
            Self::Robot => "Add a metallic buzz to your voice.",
            Self::Radio => "Sound like a handheld radio.",
            Self::Alien => "Warp your pitch in a fast, rippling sweep.",
            Self::EightBit => "Crunchy, lo-fi speech like a retro arcade game.",
            Self::Chorus => "Two slightly detuned voices sing along with you.",
            Self::Echo => "Hear two quick repeats that fade away.",
            Self::Ghost => "An airy high voice drifting through a hall.",
            Self::Underwater => "A muffled voice with a gentle pitch wobble.",
        }
    }

    // Pitch presets have a signed semitone control. All the others
    // (except Off) use a strength percentage.
    pub fn pitch_range(self) -> Option<std::ops::RangeInclusive<u8>> {
        match self {
            Self::Deep | Self::Bright | Self::Girl | Self::Shrek => Some(1..=8),
            Self::Helium => Some(9..=12),
            _ => None,
        }
    }
    pub fn lower(self) -> bool {
        matches!(self, Self::Deep | Self::Shrek)
    }
    fn initial(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Ember | Self::Iris | Self::Titan | Self::Pixie | Self::NeuralScouser => 90,
            Self::Deep | Self::Bright | Self::Shrek => 5,
            Self::Girl => 6,
            Self::Helium => 12,
            Self::Monster | Self::Ghost => 84,
            Self::Underwater | Self::EightBit => 90,
            _ => 76,
        }
    }
}

// Each preset remembers its own knob for the session. Copying microphone
// preferences into a preview or the capture thread needs no allocations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub preset: Preset,
    pub pronunciation: bool,
    values: [u8; Preset::ALL.len()],
}
impl Default for Settings {
    fn default() -> Self {
        let mut values = [0; Preset::ALL.len()];
        for preset in Preset::ALL {
            values[preset as usize] = preset.initial();
        }
        Self {
            preset: Preset::Off,
            pronunciation: true,
            values,
        }
    }
}
impl Settings {
    pub fn amount(&self) -> u8 {
        self.values[self.preset as usize]
    }
    pub fn amount_mut(&mut self) -> &mut u8 {
        &mut self.values[self.preset as usize]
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
const _: () = assert!(BUFFER.is_power_of_two() && NEAR > 47. * 7.);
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
        // read this window even at +12 semitones. A short coarse search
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
        let speed = (semitones / 12.).exp2();
        let drift = 1. - speed;
        // Leave enough samples for the entire crossfade at up to 2x speed.
        let near = NEAR.max(CROSS as f32 * speed + 8.);
        for x in block {
            self.history[self.index] = *x;
            if self.blend == 0
                && ((drift < 0. && self.delay <= near) || (drift > 0. && self.delay >= FAR))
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

#[inline]
fn wave(phase: &mut f32, hz: f32) -> f32 {
    let value = phase.sin();
    *phase += std::f32::consts::TAU * hz / RATE as f32;
    if *phase >= std::f32::consts::TAU {
        *phase -= std::f32::consts::TAU;
    }
    value
}

#[derive(Default)]
pub(super) struct Effects {
    preset: Preset,
    pitch: Option<Pitch>,
    phase: f32,
    filters: [f32; 4],
    timbre: character::Timbre,
    envelope: Option<Box<envelope::Envelope>>,
    delay: Option<Delay>,
    speech: Option<Box<neural::Speech>>,
}
impl Effects {
    pub fn clear(&mut self) {
        if self.preset != Preset::Off {
            *self = Self::default()
        }
    }
    pub fn apply(&mut self, block: &mut Block, settings: Settings) {
        use Preset::*;
        let pronunciation = settings.preset == NeuralScouser && settings.pronunciation;
        if self.preset != settings.preset
            || self
                .speech
                .as_ref()
                .is_some_and(|s| s.pronunciation() != pronunciation)
        {
            *self = Self {
                preset: settings.preset,
                ..Self::default()
            };
        }
        let preset = settings.preset;
        let amount = settings.amount();
        let wet = f32::from(amount.min(100)) * 0.01;
        match preset {
            Off => {}
            Ember | Iris | Titan | Pixie | NeuralScouser => self
                .speech
                .get_or_insert_with(|| Box::new(neural::Speech::new(pronunciation)))
                .apply(block, preset, wet),
            Deep | Bright | Helium | Girl | Shrek => {
                let range = preset.pitch_range().expect("pitch preset");
                let distance = f32::from(amount.clamp(*range.start(), *range.end()));
                let lower = preset.lower();
                let pitch = self.pitch.get_or_insert_with(|| Pitch::new(!lower));
                let steps = if lower { -distance } else { distance };
                pitch.process(block, steps);
                if matches!(preset, Girl | Shrek) {
                    self.envelope
                        .get_or_insert_with(Default::default)
                        .process(block, pitch, steps);
                }
                match preset {
                    Girl => self.timbre.girl(block),
                    Shrek => self.timbre.shrek(block),
                    Helium => self.timbre.helium(block),
                    _ => {}
                }
            }
            Monster | Ghost => {
                let mut shifted = *block;
                let ghost = preset == Ghost;
                self.pitch
                    .get_or_insert_with(|| Pitch::new(ghost))
                    .process(&mut shifted, if ghost { 7. } else { -8. });
                if ghost {
                    self.delay
                        .get_or_insert_with(Delay::long)
                        .ghost(block, &shifted, wet);
                } else {
                    for (dry, low) in block.iter_mut().zip(shifted) {
                        let growl = low * 1.45 / (1. + 1.8 * low.abs());
                        let rasp = 0.98 + 0.25 * wave(&mut self.phase, 29.);
                        *dry += wet * (growl * rasp - 0.86 * *dry);
                    }
                }
            }
            Scouser => {
                let delay = self.delay.get_or_insert_with(Delay::short);
                self.timbre.scouser(block, delay, wet);
            }
            Alien => self
                .delay
                .get_or_insert_with(Delay::short)
                .alien(block, wet),
            Underwater => self
                .delay
                .get_or_insert_with(Delay::short)
                .underwater(block, wet),
            Chorus => self
                .delay
                .get_or_insert_with(Delay::short)
                .chorus(block, wet),
            Echo => self.delay.get_or_insert_with(Delay::long).echo(block, wet),
            EightBit => {
                // A 6 kHz sample-and-hold and 8-bit quantizer. One 20 ms
                // frame contains exactly 120 ticks at this rate.
                for group in block.as_chunks_mut::<8>().0 {
                    let driven = 1.4 * group[0] / (1. + group[0].abs());
                    let held = (driven.clamp(-1., 1.) * 127.).round() / 127.;
                    for x in group {
                        *x += wet * (held - *x);
                    }
                }
            }
            Robot => {
                // Bipolar ring modulation. A little natural speech keeps
                // consonants intelligible at the highest effect setting.
                for x in block {
                    let carrier = wave(&mut self.phase, 71.);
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
mod tests;
