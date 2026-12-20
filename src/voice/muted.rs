//! Optional, local-only speech reminder. This input has its own bounded
//! channel. It cannot reach the encoder, trigger matcher or a recording.
use super::audio::{Block, Controls, FRAME};
use nnnoiseless::DenoiseState;
use std::{
    sync::{
        atomic::{
            AtomicBool,
            Ordering::{AcqRel, Acquire},
        },
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{self, Receiver, Sender};

const DISPLAY: Duration = Duration::from_secs(4);
const COOLDOWN: Duration = Duration::from_secs(15);
const STEP: usize = DenoiseState::FRAME_SIZE;
const CONFIRM: u8 = 26;
const _: () = assert!(STEP * 2 == FRAME);

#[derive(Default)]
pub(super) struct Reminder {
    enabled: AtomicBool,
    suspended: AtomicBool,
    input: OnceLock<Sender<Block>>,
    visible: Mutex<Option<Instant>>,
}

impl Reminder {
    pub(super) fn sender(&self) -> Option<Sender<Block>> {
        self.input.get().cloned()
    }

    pub(super) fn detector(&self) -> Detector {
        let (tx, rx) = mpsc::channel(3);
        assert!(self.input.set(tx).is_ok());
        Detector {
            rx,
            voice: None,
            cooldown: None,
        }
    }
}

impl Controls {
    pub(super) fn configure_reminder(&self, enabled: bool) {
        if self.reminder.enabled.swap(enabled, AcqRel) != enabled {
            self.dismiss_muted_speech();
            self.recovery.wake();
        }
    }
    // Streamer Mode and an outgoing screen share suppress the prompt.
    // Release the muted microphone too, without changing the saved opt-in.
    pub(crate) fn suspend_reminder(&self, suspended: bool) {
        if self.reminder.suspended.load(Acquire) != suspended
            && self.reminder.suspended.swap(suspended, AcqRel) != suspended
        {
            self.dismiss_muted_speech();
            self.recovery.wake();
        }
    }
    pub(super) fn checking_mute(&self) -> bool {
        self.reminder.enabled.load(Acquire)
            && !self.reminder.suspended.load(Acquire)
            && self.mute.load(Acquire)
            && !self.deaf.load(Acquire)
            && !self.push_mode.load(Acquire)
            && !self.private()
            && self.device_notice().is_none()
            && !self.stop.load(Acquire)
    }
    pub fn muted_speech(&self) -> bool {
        self.checking_mute()
            && self
                .reminder
                .visible
                .lock()
                .unwrap()
                .is_some_and(|at| at.elapsed() < DISPLAY)
    }
    pub fn dismiss_muted_speech(&self) {
        *self.reminder.visible.lock().unwrap() = None;
    }
}

pub(super) struct Detector {
    rx: Receiver<Block>,
    voice: Option<Speech>,
    cooldown: Option<Instant>,
}

impl Detector {
    pub(super) fn tick(&mut self, controls: &Controls) {
        if !controls.checking_mute() {
            if self.voice.take().is_some() {
                controls.dismiss_muted_speech();
            }
            while self.rx.try_recv().is_ok() {}
            return;
        }
        let now = Instant::now();
        // At most 60 ms of work, even if a malfunctioning device runs fast.
        for _ in 0..3 {
            let Ok(frame) = self.rx.try_recv() else { break };
            if self
                .voice
                .get_or_insert_with(Speech::new)
                .observe(&frame, now)
                && self.cooldown.is_none_or(|t| now >= t)
                && controls.checking_mute()
            {
                *controls.reminder.visible.lock().unwrap() = Some(now);
                self.cooldown = Some(now + COOLDOWN);
            }
        }
    }
}

struct Speech {
    model: Box<DenoiseState<'static>>,
    confidence: u8,
    quiet: u8,
    latched: bool,
    last: Option<Instant>,
    movement: u8,
    previous: f32,
}

impl Speech {
    fn new() -> Self {
        Self {
            model: DenoiseState::new(),
            confidence: 0,
            quiet: 0,
            latched: false,
            last: None,
            movement: 0,
            previous: 0.,
        }
    }

    fn observe(&mut self, frame: &Block, now: Instant) -> bool {
        if self
            .last
            .is_some_and(|t| now.saturating_duration_since(t) > Duration::from_millis(180))
        {
            *self = Self::new();
        }
        self.last = Some(now);
        let mut detected = false;
        for chunk in frame.as_chunks::<STEP>().0 {
            let pcm = chunk.map(|v| {
                if v.is_finite() {
                    v.clamp(-1., 1.) * 32767.
                } else {
                    0.
                }
            });
            let mut clean = [0.; STEP];
            let probability = self.model.process_frame(&mut clean, &pcm);
            // A key strike can keep the network's probability high for
            // multiple frames. Check the current input too. Speech has
            // sustained low/mid-frequency energy and syllable dynamics.
            let mut energy = 0.;
            let mut difference = 0.;
            let mut peak = 0f32;
            for [x, y] in pcm.as_chunks::<2>().0 {
                energy += x * x + y * y;
                difference += (y - x) * (y - x);
                peak = peak.max(x.abs()).max(y.abs());
            }
            let rms = (energy / STEP as f32).sqrt();
            // A near-sine hum can get a high speech probability. Reject
            // its unusually low peak-to-RMS ratio as well as sharp clicks.
            let voice_band = difference < energy * 0.32 && peak > 1.62 * rms && peak < 10. * rms;
            let level = super::mix::rms(&clean);
            // Require some recent speech-like variation in the raw signal.
            // The denoiser's changing gain can make a steady tone seem dynamic.
            self.movement =
                if rms > 70. && peak > rms * 2.5 && (self.previous - rms).abs() > 0.08 * rms {
                    24
                } else {
                    self.movement.saturating_sub(1)
                };
            self.previous = rms;
            detected |=
                self.step(voice_band && level > 70. && probability >= 0.62 && self.movement > 0);
        }
        detected
    }

    // Require at least 260 ms of speech. Allow short consonant gaps, then
    // decay faster. Require a real pause before warning again.
    fn step(&mut self, voiced: bool) -> bool {
        if voiced {
            self.quiet = 0;
            self.confidence = self.confidence.saturating_add(1).min(CONFIRM);
        } else {
            self.quiet = self.quiet.saturating_add(1);
            self.confidence = self
                .confidence
                .saturating_sub(if self.quiet <= 4 { 1 } else { 3 });
            if self.quiet >= 60 {
                self.latched = false;
            }
        }
        if !self.latched && self.confidence == CONFIRM {
            self.latched = true;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::Ordering::Release, Arc};

    #[test]
    fn private_input_deafen_push_to_talk_and_device_loss_suspend_detection() {
        let c = Arc::new(Controls::default());
        c.mute.store(true, Release);
        assert!(!c.checking_mute());
        c.configure_reminder(true);
        assert!(c.checking_mute());
        *c.reminder.visible.lock().unwrap() = Some(Instant::now());
        assert!(c.muted_speech() && c.silent());
        c.suspend_reminder(true);
        assert!(!c.checking_mute() && c.silent());
        c.suspend_reminder(false);
        assert!(c.checking_mute());
        assert!(!c.muted_speech() && c.silent());
        for flag in [
            &c.deaf,
            &c.push_mode,
            &c.output_fault,
            &c.mic_fault,
            &c.stop,
        ] {
            flag.store(true, Release);
            assert!(!c.checking_mute());
            flag.store(false, Release);
        }
        let guard = c.private_input();
        assert!(!c.checking_mute());
        drop(guard);
        assert!(c.checking_mute() && c.silent());
        c.configure_reminder(false);
        assert!(!c.checking_mute());
    }

    #[test]
    fn ignores_clicks_and_does_not_repeat_during_a_sentence() {
        let mut check = Speech::new();
        for _ in 0..6 {
            for _ in 0..10 {
                assert!(!check.step(true))
            }
            for _ in 0..6 {
                assert!(!check.step(false))
            }
        }
        assert_eq!((0..400).filter(|_| check.step(true)).count(), 1);
        for _ in 0..60 {
            assert!(!check.step(false))
        }
        assert_eq!((0..40).filter(|_| check.step(true)).count(), 1);
        let mut silent = Speech::new();
        let mut seed = 13u32;
        for n in 0..100 {
            let mut block = [0.; FRAME];
            for x in &mut block {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *x = (seed as i32 as f32) * 1.0e-11_f32;
            }
            if n % 10 == 0 {
                block[0] = 0.85;
            }
            assert!(!silent.observe(&block, Instant::now()));
        }
    }

    #[test]
    fn notification_sounds_should_not_trigger_the_reminder() {
        for &cue in crate::notifications::Cue::ALL {
            let mut detector = Speech::new();
            let start = Instant::now();
            let pcm = cue.samples().collect::<Vec<_>>();
            for (i, frame) in pcm.as_chunks::<FRAME>().0.iter().enumerate() {
                assert!(
                    !detector.observe(frame, start + Duration::from_millis(i as u64 * 20)),
                    "{cue:?} at frame {i}"
                );
            }
        }
    }

    #[test]
    fn steady_tones_and_regular_clicks_are_not_speech() {
        for hz in [0., 60., 190., 440., 1000.] {
            let mut detector = Speech::new();
            let start = Instant::now();
            for n in 0..120 {
                let mut input = std::array::from_fn(|i| {
                    0.12 * (std::f32::consts::TAU * hz * (n * FRAME + i) as f32 / 48000.).sin()
                });
                if hz == 0. && n % 7 == 0 {
                    input[4] = 0.45;
                }
                assert!(
                    !detector.observe(&input, start + Duration::from_millis(n as u64 * 20)),
                    "{hz} Hz, frame {n}"
                );
            }
        }
    }

    #[test]
    fn spoken_sentence_produces_one_private_warning_at_normal_and_quiet_levels() {
        let pcm = crate::voice::words::tests::reference_sentence();
        for gain in [1., 0.18] {
            let mut detector = Speech::new();
            let mut events = Vec::new();
            let start = Instant::now();
            for (i, input) in pcm.as_chunks::<FRAME>().0.iter().enumerate() {
                if detector.observe(
                    &input.map(|x| x * gain),
                    start + Duration::from_millis(i as u64 * 20),
                ) {
                    events.push((i + 1) * 20);
                }
            }
            eprintln!("speech at {gain}: {events:?} ms");
            assert_eq!(events.len(), 1);
            assert!(events[0] < 2000);
        }
    }

    #[test]
    #[ignore = "HAVEN_MUTED_FIXTURE is 48 kHz signed little-endian mono synthetic speech"]
    fn synthetic_speech_warns_locally() {
        let c = Controls::default();
        c.configure_reminder(true);
        c.mute.store(true, Release);
        let mut probe = c.reminder.detector();
        let tx = c.reminder.sender().unwrap();
        let samples = std::fs::read(std::env::var_os("HAVEN_MUTED_FIXTURE").unwrap()).unwrap();
        let mut warnings = Vec::new();
        for (n, frame) in samples.as_chunks::<{ FRAME * 2 }>().0.iter().enumerate() {
            let block = std::array::from_fn(|i| {
                i16::from_le_bytes([frame[i * 2], frame[i * 2 + 1]]) as f32 / 32768.
            });
            tx.try_send(block).unwrap();
            probe.tick(&c);
            if c.muted_speech() {
                warnings.push((n + 1) * 20);
                c.dismiss_muted_speech();
            }
            assert!(c.silent() && !c.speaking.load(Acquire) && c.level.load(Acquire) == 0);
        }
        eprintln!("Muted speech warnings at {warnings:?} ms");
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0] < 1300);
    }
}
