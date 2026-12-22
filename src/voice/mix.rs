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
    pub fn sound(&self, clip: impl Into<ClipAudio>) -> Sound {
        Sound {
            clip: clip.into(),
            position: 0,
            ducked: self.ducked.clone(),
            gain: if self.ducked.load(Relaxed) { LOW } else { 1. },
        }
    }
}

/// Immutable decoded samples and a snapshot of the local edits at Play.
/// A cursor can outlive the cache entry without keeping the board alive.
#[derive(Clone)]
pub struct ClipAudio {
    samples: Arc<Vec<f32>>,
    range: std::ops::Range<usize>,
    gain: f32,
    fade: usize,
}

impl From<Vec<f32>> for ClipAudio {
    fn from(samples: Vec<f32>) -> Self {
        Self::new(Arc::new(samples), 1.)
    }
}

impl ClipAudio {
    pub fn new(samples: Arc<Vec<f32>>, gain: f32) -> Self {
        Self {
            range: 0..samples.len(),
            samples,
            gain,
            fade: 0,
        }
    }
    pub fn select(mut self, trim: std::ops::Range<usize>, fade: bool) -> Option<Self> {
        self.range = trim.start..trim.end.min(self.samples.len());
        if self.range.is_empty() {
            return None;
        }
        // Personal trims fade the first and last 3 ms.
        self.fade = if fade {
            (self.range.len() / 2).min(144)
        } else {
            0
        };
        Some(self)
    }
    pub fn len(&self) -> usize {
        self.range.len()
    }
    pub fn is_empty(&self) -> bool {
        self.range.is_empty()
    }
}

/// Cloning a cursor shares the PCM between send and monitor. The audio callback
/// advances only its own cursor and never waits for the encoder.
#[derive(Clone)]
pub(super) struct Sound {
    clip: ClipAudio,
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
        let clip = &sound.clip;
        let samples = &clip.samples[clip.range.clone()];
        let end = (sound.position + out.len()).min(samples.len());
        let input = &samples[sound.position..end];
        if sound.gain == target && sound.position >= clip.fade && end <= samples.len() - clip.fade {
            for (x, sample) in out.iter_mut().zip(input) {
                *x = (*x + sample * clip.gain * target).clamp(-1., 1.);
            }
        } else {
            for (i, (x, sample)) in out.iter_mut().zip(input).enumerate() {
                if sound.gain != target {
                    sound.gain += (target - sound.gain).clamp(-step, step);
                }
                let at = sound.position + i;
                let edge = at.min(samples.len() - 1 - at);
                let mut value = sample * clip.gain;
                if edge < clip.fade {
                    value *= edge as f32 / clip.fade as f32;
                }
                *x = (*x + value * sound.gain).clamp(-1., 1.);
            }
        }
        sound.position = end;
        if end == samples.len() {
            *slot = None;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_edits_match_prepared_audio_across_ducking_and_partial_callbacks() {
        let samples = Arc::new(
            (0..FRAME * 36)
                .map(|i| (i as f32 * 0.031).sin())
                .collect::<Vec<_>>(),
        );
        let gain = 0.76 * 0.91 * 0.52;
        let speech = Speech::default();
        for (start, end) in [(301, 302), (480, 665), (144, FRAME * 35), (21, FRAME * 37)] {
            let input = &samples[start..end.min(samples.len())];
            let fade = (input.len() / 2).min(144);
            let prepared: Vec<_> = input
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let d = i.min(input.len() - 1 - i);
                    let factor = if d < fade { d as f32 / fade as f32 } else { 1. };
                    v * gain * factor
                })
                .collect();
            let clip = ClipAudio::new(samples.clone(), gain)
                .select(start..end, true)
                .unwrap();
            assert!(Arc::ptr_eq(&clip.samples, &samples));
            let mut shared = Some(speech.sound(clip));
            let mut eager = Some(speech.sound(prepared));
            let mut hold = 0;
            for n in 0..120 {
                speech.tick(if n == 3 { 0.1 } else { 0. }, &mut hold);
                let count = [1, 131, 17, 511, 960][n % 5];
                let mut actual = vec![0.74; count];
                let mut expected = actual.clone();
                assert_eq!(
                    Sound::mix(&mut shared, &mut actual),
                    Sound::mix(&mut eager, &mut expected)
                );
                assert_eq!(actual, expected);
            }
            assert!(shared.is_none() && eager.is_none());
        }
        assert!(ClipAudio::new(samples.clone(), gain)
            .select(0..0, true)
            .is_none());
        assert!(ClipAudio::new(samples.clone(), gain)
            .select(samples.len()..usize::MAX, true)
            .is_none());
    }

    #[test]
    fn speech_lowers_only_the_clip_and_both_cursors_recover_smoothly() {
        let speech = Speech::default();
        let mut hold = 0;
        let mut send = Some(speech.sound(vec![0.4; FRAME * 44]));
        let mut local = send.clone();
        assert!(Arc::ptr_eq(
            &send.as_ref().unwrap().clip.samples,
            &local.as_ref().unwrap().clip.samples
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
