//! Microphone processing runs once per 20 ms frame, away from the native
//! device callbacks. Local tests and real calls use the same input chain.
use super::audio::{Block, Controls, FRAME};
use super::effects::{Effects, Settings};
use nnnoiseless::DenoiseState;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Suppression {
    Off,
    #[default]
    Balanced,
    Strong,
}

const STEP: usize = DenoiseState::FRAME_SIZE;
const _: () = assert!(STEP * 2 == FRAME);
/// The model takes 10 ms of PCM in signed 16-bit units and emits the previous
/// 10 ms. Mix only time-aligned dry samples so speech doesn't double or comb.
struct Denoiser {
    model: Box<DenoiseState<'static>>,
    delayed: [f32; STEP],
    primed: bool,
    input_energy: f32,
    output_energy: f32,
}
impl Denoiser {
    fn new() -> Box<Self> {
        Box::new(Self {
            model: DenoiseState::new(),
            delayed: [0.; STEP],
            primed: false,
            input_energy: 0.,
            output_energy: 0.,
        })
    }
    fn process(&mut self, block: &mut Block, mode: Suppression) -> i32 {
        let dry = if mode == Suppression::Balanced {
            0.12
        } else {
            0.
        };
        let mut sum_in = 0.;
        let mut sum_out = 0.;
        let mut input = [0.; STEP];
        for chunk in block.as_chunks_mut::<STEP>().0 {
            for (pcm, source) in input.iter_mut().zip(chunk.iter()) {
                *pcm = (source.clamp(-1., 1.) * 32768.).min(32767.);
            }
            self.model.process_frame(chunk, &input);
            for ((out, previous), pcm) in chunk.iter_mut().zip(&mut self.delayed).zip(&input) {
                let wet = if self.primed && out.is_finite() {
                    (*out / 32768.).clamp(-1., 1.)
                } else {
                    0.
                };
                *out = wet * (1. - dry) + *previous * dry;
                sum_in += *previous * *previous;
                sum_out += *out * *out;
                *previous = *pcm / 32768.;
            }
            self.primed = true;
        }
        self.input_energy += 0.15 * (sum_in - self.input_energy);
        self.output_energy += 0.15 * (sum_out - self.output_energy);
        if self.input_energy < 1e-5 {
            return 0;
        }
        (10. * (self.input_energy / self.output_energy.max(1e-10)).log10())
            .round()
            .clamp(0., 60.) as i32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Input {
    // Effects are session-only, so relaunching always starts with a natural voice.
    #[serde(skip)]
    pub effect: Settings,
    pub gain: u32,
    pub high_pass: bool,
    pub echo_cancel: bool,
    pub suppression: Suppression,
    pub auto_level: bool,
    pub automatic: bool,
    pub threshold: i32,
    pub push: bool,
    pub hold_ms: u32,
}
impl Default for Input {
    fn default() -> Self {
        Self {
            effect: Settings::default(),
            gain: 100,
            high_pass: true,
            echo_cancel: false,
            suppression: Suppression::default(),
            auto_level: false,
            automatic: true,
            threshold: -48,
            push: false,
            hold_ms: 220,
        }
    }
}
impl Input {
    pub fn clamp(&mut self) {
        self.gain = self.gain.min(250);
        self.threshold = self.threshold.clamp(-80, -12);
        self.hold_ms = self.hold_ms.min(800);
    }
}
pub struct Processor {
    effects: Effects,
    denoiser: Option<Box<Denoiser>>,
    echo: Option<super::echo::Filter>,
    previous: f32,
    filtered: f32,
    floor: f32,
    remaining: u32,
    level_gain: f32,
}
impl Default for Processor {
    fn default() -> Self {
        Self {
            effects: Effects::default(),
            denoiser: None,
            echo: None,
            previous: 0.,
            filtered: 0.,
            floor: -67.,
            remaining: 0,
            level_gain: 1.,
        }
    }
}
fn power(block: &Block) -> f32 {
    (block.iter().map(|x| x * x).sum::<f32>() / FRAME as f32).sqrt()
}
impl Processor {
    pub fn render(&mut self, block: &mut Block, controls: &Controls, local_test: bool) {
        let prefs = *controls.input.lock().unwrap();
        if controls.silent() || prefs.push && !local_test && !controls.held() {
            controls.words.reset();
            block.fill(0.);
            controls.gate_open.store(false, Relaxed);
            controls.db.store(-90, Relaxed);
            controls.reduction.store(0, Relaxed);
            // Drop the model and its delayed samples on every closed input
            // boundary. Unmuting must never replay a fragment of the last word.
            *self = Self::default();
            return;
        }
        if prefs.echo_cancel && !local_test {
            self.echo
                .get_or_insert_with(super::echo::Filter::new)
                .apply(block, controls);
        } else {
            self.echo = None;
        }
        for sample in block.iter_mut() {
            let x = if sample.is_finite() {
                sample.clamp(-1., 1.)
            } else {
                0.
            };
            // A one-pole 85 Hz DC / rumble filter at the 48 kHz network rate.
            self.filtered = x - self.previous + 0.98894 * self.filtered;
            self.previous = x;
            *sample = if prefs.high_pass { self.filtered } else { x };
        }
        let reduction = if prefs.suppression == Suppression::Off {
            self.denoiser = None;
            0
        } else {
            self.denoiser
                .get_or_insert_with(Denoiser::new)
                .process(block, prefs.suppression)
        };
        controls.reduction.store(reduction, Relaxed);
        let gain = prefs.gain.min(250) as f32 / 100.;
        for sample in block.iter_mut() {
            *sample *= gain;
        }
        let rms = power(block);
        let db = (20. * rms.max(0.00001).log10()).clamp(-90., 0.);
        controls.db.store(db.round() as i32, Relaxed);
        if db > -86. && db < -32. {
            self.floor += (db - self.floor)
                * if db < self.floor {
                    0.08
                } else if self.remaining == 0 {
                    0.02
                } else {
                    0.002
                };
        }
        let threshold = if prefs.automatic {
            (self.floor + 11.).clamp(-57., -33.)
        } else {
            prefs.threshold.clamp(-80, -12) as f32
        };
        controls.threshold.store(threshold.round() as i32, Relaxed);
        let active = prefs.push || db >= threshold - if self.remaining > 0 { 3. } else { 0. };
        if active {
            self.remaining = prefs.hold_ms.min(800).div_ceil(20);
        }
        let open = active || self.remaining > 0;
        if !active {
            self.remaining = self.remaining.saturating_sub(1)
        }
        controls.gate_open.store(open, Relaxed);
        if !open {
            self.effects.clear();
            block.fill(0.);
        }
        // Only gated mic audio, before effects, outgoing clips and the
        // playout mixer. Private tests and training never feed live rules.
        if !local_test {
            controls.words.push(block);
        }
        if !open {
            return;
        }
        if prefs.auto_level && active && rms > 0.004 {
            let target = (0.1 / rms).clamp(0.25, 3.);
            self.level_gain +=
                (target - self.level_gain) * if target < self.level_gain { 0.25 } else { 0.03 };
        } else if !prefs.auto_level {
            self.level_gain = 1.;
        }
        self.effects.apply(block, prefs.effect);
        let modified = prefs.effect.preset != super::effects::Preset::Off;
        for x in block {
            let sample = *x * self.level_gain;
            // Limit rare modulation peaks smoothly while leaving ordinary
            // speech and the disabled path untouched.
            *x = if modified && sample.abs() > 0.72 {
                let extra = sample.abs() - 0.72;
                sample.signum() * (0.72 + extra / (1. + 4. * extra))
            } else {
                sample.clamp(-1., 1.)
            };
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    fn tone(level: f32) -> Block {
        std::array::from_fn(|k| (k as f32 * std::f32::consts::TAU / 96.).sin() * level)
    }
    #[test]
    fn sensitivity_hangover_and_gain() {
        let controls = Controls::default();
        let mut cpu = Processor::default();
        *controls.input.lock().unwrap() = Input {
            high_pass: false,
            suppression: Suppression::Off,
            automatic: false,
            gain: 150,
            threshold: -40,
            hold_ms: 40,
            ..Default::default()
        };
        let mut noise = tone(0.001);
        cpu.render(&mut noise, &controls, false);
        assert_eq!(power(&noise), 0.);
        let mut voice = tone(0.25);
        cpu.render(&mut voice, &controls, false);
        assert!((power(&voice) - 0.265).abs() < 0.002);
        for j in 0..3 {
            let mut tail = tone(0.001);
            cpu.render(&mut tail, &controls, false);
            assert_eq!(power(&tail) > 0., j < 2)
        }
    }
    #[test]
    fn push_to_talk_fails_closed_on_timeout_mute_or_focus_loss() {
        let c = Controls::default();
        c.input.lock().unwrap().push = true;
        let mut p = Processor::default();
        let mut run = || {
            let mut frame = tone(0.12);
            p.render(&mut frame, &c, false);
            power(&frame) > 0.
        };
        assert!(!run());
        c.hold(true);
        assert!(run());
        c.hold(false);
        assert!(!run());
        c.hold(true);
        c.mute.store(true, Relaxed);
        assert!(!run());
        c.mute.store(false, Relaxed);
        *c.push_at.lock().unwrap() = Some(Instant::now() - Duration::from_millis(800));
        assert!(!run());
    }
    fn noisy(seed: &mut u32) -> Block {
        std::array::from_fn(|n| {
            *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let uniform = (*seed as f32 / u32::MAX as f32) - 0.5;
            0.046 * uniform + 0.015 * (n as f32 * std::f32::consts::TAU / 320.).sin()
        })
    }
    #[test]
    fn noise_is_attenuated_even_with_the_gate_open() {
        let mut reductions = vec![];
        for mode in [Suppression::Balanced, Suppression::Strong] {
            let mut denoiser = Denoiser::new();
            let mut seed = 2145;
            let mut total = 0.;
            let mut before = 0.;
            for i in 0..45 {
                let mut data = noisy(&mut seed);
                let level = power(&data);
                denoiser.process(&mut data, mode);
                assert!(data.iter().all(|x| x.is_finite() && x.abs() <= 1.));
                if i >= 20 {
                    before += level;
                    total += power(&data)
                }
            }
            let reduction = 20. * (before / total).log10();
            println!("{mode:?} {reduction:.1} dB");
            assert!(reduction > 6.);
            reductions.push(reduction);
        }
        assert!(reductions[1] > reductions[0]);
    }
    #[test]
    fn mute_and_push_release_flush_delayed_audio() {
        let controls = Controls::default();
        let mut proc = Processor::default();
        let mut prefs = Input {
            push: true,
            ..Input::default()
        };
        *controls.input.lock().unwrap() = prefs;
        for push in [false, true] {
            controls.hold(true);
            let mut samples = tone(0.4);
            proc.render(&mut samples, &controls, false);
            assert!(proc.denoiser.is_some());
            if push {
                controls.hold(false)
            } else {
                controls.mute.store(true, Relaxed)
            }
            proc.render(&mut samples, &controls, false);
            assert!(proc.denoiser.is_none());
            assert!(samples.iter().all(|x| *x == 0.));
            controls.mute.store(false, Relaxed);
            controls.hold(true);
            proc.render(&mut samples, &controls, false);
            assert!(samples.iter().all(|x| *x == 0.));
        }
        prefs.suppression = Suppression::Off;
        *controls.input.lock().unwrap() = prefs;
        proc.render(&mut tone(0.1), &controls, false);
        assert!(proc.denoiser.is_none());
    }
    #[ignore = "set HAVEN_SPEECH_FIXTURE to mono 48 kHz f32le synthetic speech"]
    #[test]
    fn local_speech_benchmark() {
        let Some(file) = std::env::var_os("HAVEN_SPEECH_FIXTURE") else {
            return;
        };
        let raw = std::fs::read(file).unwrap();
        let speech = raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect::<Vec<_>>();
        assert!(speech.len() >= 48_000);
        let len = speech.len() / FRAME * FRAME;
        for mode in [Suppression::Off, Suppression::Balanced, Suppression::Strong] {
            let mut seed = 2145;
            let mut denoiser = Denoiser::new();
            let mut samples = Vec::with_capacity(len);
            let mut elapsed = Duration::ZERO;
            for segment in speech[..len].as_chunks::<FRAME>().0 {
                let mut block = noisy(&mut seed);
                for (x, y) in block.iter_mut().zip(segment) {
                    *x += *y;
                }
                if mode != Suppression::Off {
                    let start = Instant::now();
                    denoiser.process(&mut block, mode);
                    elapsed += start.elapsed();
                }
                samples.extend_from_slice(&block);
            }
            let delay = if mode == Suppression::Off { 0 } else { STEP };
            let (mut signal, mut error, mut observed, mut corr) = (0., 0., 0., 0.);
            for (&clean, &out) in speech.iter().zip(&samples[delay..]) {
                signal += clean * clean;
                error += (clean - out).powi(2);
                observed += out * out;
                corr += clean * out;
            }
            let rel = corr / (observed * signal).sqrt();
            let snr = 10. * (signal / error).log10();
            println!(
                "{mode:?} speech similarity {rel:.3}, SNR {snr:.2} dB, {:.2} ms per 20 ms packet",
                elapsed.as_secs_f32() * 1000. * FRAME as f32 / len as f32
            );
            assert!(rel > 0.5);
        }
    }
    #[test]
    fn filter_removes_dc_and_rejects_nonfinite_samples() {
        let mut p = Processor::default();
        let c = Controls::default();
        c.input.lock().unwrap().suppression = Suppression::Off;
        let mut frame = [0.25; FRAME];
        frame[0] = f32::NAN;
        p.render(&mut frame, &c, false);
        assert!(frame.iter().all(|x| x.is_finite()));
        assert!(frame[FRAME - 1].abs() < 0.0001);
    }
}
