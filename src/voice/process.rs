//! Microphone processing runs once per 20 ms frame, away from the native
//! device callbacks. Local tests and real calls use the same input chain.
use super::audio::{Block, Controls, FRAME};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Input {
    pub gain: u32,
    pub high_pass: bool,
    pub auto_level: bool,
    pub automatic: bool,
    pub threshold: i32,
    pub push: bool,
    pub hold_ms: u32,
}
impl Default for Input {
    fn default() -> Self {
        Self {
            gain: 100,
            high_pass: true,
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
    previous: f32,
    filtered: f32,
    floor: f32,
    remaining: u32,
    level_gain: f32,
}
impl Default for Processor {
    fn default() -> Self {
        Self {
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
            block.fill(0.);
            controls.gate_open.store(false, Relaxed);
            controls.db.store(-90, Relaxed);
            self.remaining = 0;
            self.previous = 0.;
            self.filtered = 0.;
            return;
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
            *sample = (if prefs.high_pass { self.filtered } else { x })
                * (prefs.gain.min(250) as f32 / 100.);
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
            block.fill(0.);
            return;
        }
        if prefs.auto_level && active && rms > 0.004 {
            let target = (0.1 / rms).clamp(0.25, 3.);
            self.level_gain +=
                (target - self.level_gain) * if target < self.level_gain { 0.25 } else { 0.03 };
        } else if !prefs.auto_level {
            self.level_gain = 1.;
        }
        for x in block {
            *x = (*x * self.level_gain).clamp(-1., 1.)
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
    #[test]
    fn filter_removes_dc_and_rejects_nonfinite_samples() {
        let mut p = Processor::default();
        let c = Controls::default();
        let mut frame = [0.25; FRAME];
        frame[0] = f32::NAN;
        p.render(&mut frame, &c, false);
        assert!(frame.iter().all(|x| x.is_finite()));
        assert!(frame[FRAME - 1].abs() < 0.0001);
    }
}
