//! Keep the three signals separate until the last possible point. Neither
//! the outgoing board nor its local monitor may trigger their own ducking.
use super::audio::{FRAME, RATE};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playback {
    pub auto_balance: bool,
    pub duck_soundboard: bool,
    pub lower_apps: bool,
    pub reduction_percent: u8,
    pub deafen_on_disconnect: bool,
}
impl Default for Playback {
    fn default() -> Self {
        Self {
            auto_balance: false,
            duck_soundboard: true,
            lower_apps: false,
            reduction_percent: 50,
            deafen_on_disconnect: false,
        }
    }
}

pub(super) fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.;
    }
    // Independent accumulators let LLVM vectorise the reduction without
    // fast-math. Include short final blocks and non-Opus lengths too.
    let (blocks, tail) = samples.as_chunks::<4>();
    let mut energy = [0.; 4];
    for b in blocks {
        energy[0] += b[0] * b[0];
        energy[1] += b[1] * b[1];
        energy[2] += b[2] * b[2];
        energy[3] += b[3] * b[3];
    }
    let mut total = energy.into_iter().sum::<f32>();
    for x in tail {
        total += x * x;
    }
    (total / samples.len() as f32).sqrt()
}

/// Adapt the gain of each incoming stream independently, before the listener's
/// personal volume trim. Avoid chasing breaths and amplifying the noise floor.
#[derive(Clone, Copy)]
pub(super) struct Balance {
    pub gain: f32,
    quiet: usize,
}
impl Default for Balance {
    fn default() -> Self {
        Self { gain: 1., quiet: 0 }
    }
}
impl Balance {
    pub fn observe(&mut self, level: f32, samples: usize) {
        let target = if level.is_finite() && level >= 0.009 {
            self.quiet = 0;
            (0.085 / level).clamp(0.35, 2.)
        } else {
            self.quiet = self.quiet.saturating_add(samples);
            if self.quiet < RATE as usize {
                return;
            }
            1.
        };
        // Quicker on loud voices, slower on quiet ones. Scale the time
        // constant to the Opus packet duration, even for 10 or 60 ms senders.
        let time = if target < self.gain { 0.12 } else { 0.65 };
        let alpha = 1. - (-(samples as f32) / (RATE as f32 * time)).exp();
        self.gain += alpha * (target - self.gain);
    }
}

const LOW: f32 = 0.25; // about -12 dB
const HOLD: u32 = 11; // 220 ms between words
#[derive(Default)]
pub(super) struct Speech {
    remote: AtomicU32,
    ducked: Arc<AtomicBool>,
    disabled: AtomicBool,
}
impl Speech {
    pub fn configure(&self, enabled: bool) {
        self.disabled.store(!enabled, Relaxed);
        if !enabled {
            self.clear()
        }
    }
    pub fn clear(&self) {
        self.remote.store(0, Relaxed);
        self.ducked.store(false, Relaxed);
    }
    pub fn heard(&self, level: f32, len: usize) {
        if level >= 0.01 {
            self.remote.fetch_max(len.div_ceil(FRAME) as u32, Relaxed);
        }
    }
    /// Called on the 20 ms encoder clock, including during local mute.
    pub fn tick(&self, mic_level: f32, hold: &mut u32) {
        let other = self.remote.swap(0, Relaxed).min(6);
        if self.disabled.load(Relaxed) {
            *hold = 0;
        } else if mic_level >= 0.01 || other > 0 {
            *hold = HOLD + other.saturating_sub(1);
        } else {
            *hold = hold.saturating_sub(1);
        }
        self.ducked.store(*hold != 0, Relaxed);
    }
    pub fn sound(&self, samples: Vec<f32>) -> Sound {
        Sound {
            pcm: Arc::new(samples),
            position: 0,
            ducked: self.ducked.clone(),
            gain: if self.ducked.load(Relaxed) { LOW } else { 1. },
        }
    }
}

/// Cloning a cursor shares the PCM between send and monitor. The audio callback
/// advances only its own cursor and never waits for the encoder.
#[derive(Clone)]
pub(super) struct Sound {
    pcm: Arc<Vec<f32>>,
    position: usize,
    ducked: Arc<AtomicBool>,
    gain: f32,
}
impl Sound {
    pub fn mix(slot: &mut Option<Self>, out: &mut [f32]) -> bool {
        let Some(sound) = slot else { return false };
        let low = sound.ducked.load(Relaxed);
        let target = if low { LOW } else { 1. };
        let step = if low {
            (1. - LOW) / (RATE as f32 * 0.010)
        } else {
            (1. - LOW) / (RATE as f32 * 0.32)
        };
        let remaining = &sound.pcm[sound.position..];
        for (x, clip) in out.iter_mut().zip(remaining) {
            if sound.gain != target {
                sound.gain += (target - sound.gain).clamp(-step, step);
            }
            *x = (*x + clip * sound.gain).clamp(-1., 1.);
        }
        sound.position += out.len().min(remaining.len());
        if sound.position == sound.pcm.len() {
            *slot = None;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speech_lowers_only_the_clip_and_both_cursors_recover_smoothly() {
        let speech = Speech::default();
        let mut hold = 0;
        let mut send = Some(speech.sound(vec![0.4; FRAME * 44]));
        let mut local = send.clone();
        assert!(Arc::ptr_eq(
            &send.as_ref().unwrap().pcm,
            &local.as_ref().unwrap().pcm
        ));
        for index in 0..44 {
            let mut net = [if index == 4 { 0.1 } else { 0. }; FRAME];
            let mut heard = [0.; FRAME];
            if index == 9 {
                speech.heard(0.14, FRAME)
            }
            speech.tick(rms(&net), &mut hold);
            Sound::mix(&mut send, &mut net);
            // The monitor can have a different device callback size.
            for piece in heard.chunks_mut(239) {
                Sound::mix(&mut local, piece);
            }
            for (output, input) in net.iter().zip(heard) {
                let mic = if index == 4 { 0.1 } else { 0. };
                assert!((output - input - mic).abs() < 0.0001);
            }
            if !(4..=37).contains(&index) {
                assert!((heard[FRAME - 1] - 0.4).abs() < 0.0001);
            }
            if (4..=19).contains(&index) {
                assert!((heard[FRAME - 1] - 0.1).abs() < 0.0001);
            }
            assert!(heard.windows(2).all(|w| (w[1] - w[0]).abs() < 0.001));
        }
        assert!(send.is_none() && local.is_none());
    }
    #[test]
    fn a_quiet_room_and_the_off_switch_leave_clips_at_full_level() {
        let speech = Speech::default();
        let mut hold = 0;
        for (enabled, level, expected) in [(true, 0.002, 0.4), (true, 0.04, 0.1), (false, 0.5, 0.4)]
        {
            speech.configure(enabled);
            speech.heard(level, FRAME);
            speech.tick(0., &mut hold);
            let mut slot = Some(speech.sound(vec![0.4; FRAME]));
            let mut out = [0.; FRAME];
            assert!(Sound::mix(&mut slot, &mut out));
            assert!(out.iter().all(|&x| (x - expected).abs() < 1e-6));
        }
    }
}
