//! Device discovery and opening can block. Keep them off the UI, WebRTC
//! and encoder threads. A replacement endpoint always starts with a closed mic.
use super::{
    audio::{self, Block, Controls},
    Devices,
};
use cpal::traits::DeviceTrait;
use std::{
    sync::{
        atomic::{
            AtomicBool, AtomicU8,
            Ordering::{AcqRel, Acquire, Relaxed, Release},
        },
        Arc, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Sender;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Mic = 1,
    Output = 2,
}

#[derive(Default)]
pub(super) struct Recovery {
    thread: OnceLock<thread::Thread>,
    pub deafen: AtomicBool,
    incident: AtomicU8,
    interrupted: AtomicBool,
    reset: AtomicBool,
}
impl Recovery {
    pub fn wake(&self) {
        if let Some(owner) = self.thread.get() {
            owner.unpark();
        }
    }
    pub fn interrupted(&self) -> bool {
        self.interrupted.swap(false, AcqRel)
    }
    pub fn reset_capture(&self) -> bool {
        self.reset.swap(false, AcqRel)
    }
}
impl Controls {
    #[cfg(test)]
    pub(crate) fn simulate_output_loss(&self) {
        Pulse::default().fail(self, Side::Output);
    }
    fn fault(&self, side: Side) -> &AtomicBool {
        match side {
            Side::Mic => &self.mic_fault,
            Side::Output => &self.output_fault,
        }
    }
    pub fn unavailable(&self) -> bool {
        self.mic_fault.load(Acquire) || self.output_fault.load(Acquire)
    }
    pub fn device_notice(&self) -> Option<&'static str> {
        match (
            self.mic_fault.load(Acquire),
            self.output_fault.load(Acquire),
        ) {
            (true, true) => Some("Audio devices unavailable"),
            (true, false) => Some("Microphone unavailable"),
            (false, true) => Some("Audio output unavailable"),
            (false, false) if self.recovery.incident.load(Acquire) != 0 => {
                Some("Audio device available")
            }
            _ => None,
        }
    }
    pub fn dismiss_device_notice(&self) {
        if !self.unavailable() {
            self.recovery.incident.store(0, Release);
        }
    }
    // Called directly from a native error callback. Do not acquire a lock or
    // send network messages on that thread. The call owner performs cleanup.
    pub(super) fn lost(&self, side: Side) {
        if self.stop.load(Relaxed) || self.fault(side).swap(true, AcqRel) {
            return;
        }
        self.mute.store(true, Release);
        self.words.reset();
        if self.recovery.deafen.load(Relaxed) {
            self.deaf.store(true, Release);
        }
        self.speaking.store(false, Relaxed);
        self.recovery.incident.fetch_or(side as u8, AcqRel);
        self.recovery.interrupted.store(true, Release);
        self.recovery.wake();
    }
    pub(super) fn can_unmute(&self) -> bool {
        !self.private()
            && !self.deaf.load(Acquire)
            && !self.unavailable()
            && !self.recovery.interrupted.load(Acquire)
            && !self.stop.load(Relaxed)
    }
}

/// A retired callback must not invalidate the stream that replaced it.
#[derive(Default)]
pub(super) struct Pulse {
    retired: AtomicBool,
    active: AtomicBool,
}
impl Pulse {
    pub(super) fn beat(&self) -> bool {
        if self.retired.load(Acquire) {
            return false;
        }
        self.active.store(true, Relaxed);
        true
    }
    pub(super) fn fail(&self, ctrl: &Controls, side: Side) {
        if !self.retired.swap(true, AcqRel) {
            ctrl.lost(side);
        }
    }
}

trait Backend {
    type Device;
    type Stream;
    fn resolve(&mut self, side: Side, chosen: &str) -> Option<(String, Self::Device)>;
    fn open(&mut self, side: Side, dev: Self::Device, pulse: Arc<Pulse>) -> Option<Self::Stream>;
}
struct Native {
    ctrl: Arc<Controls>,
    tx: Sender<Block>,
    #[cfg(target_os = "macos")]
    reduction: u8,
}
#[cfg(target_os = "macos")]
enum OutputStream {
    Standard {
        _stream: cpal::Stream,
    },
    Ducking {
        _unit: coreaudio::audio_unit::AudioUnit,
    },
}
impl Backend for Native {
    type Device = cpal::Device;
    #[cfg(not(target_os = "macos"))]
    type Stream = cpal::Stream;
    #[cfg(target_os = "macos")]
    type Stream = OutputStream;
    fn resolve(&mut self, side: Side, chosen: &str) -> Option<(String, Self::Device)> {
        let dev = audio::device(side == Side::Mic, chosen)?;
        let name = dev.name().ok().filter(|name| !name.is_empty())?;
        Some((name, dev))
    }
    fn open(&mut self, side: Side, dev: Self::Device, pulse: Arc<Pulse>) -> Option<Self::Stream> {
        // CoreAudio's default output can silently reroute and skips CPAL's
        // disconnect listener. Open the concrete device, even for Default.
        #[cfg(target_os = "macos")]
        let dev = audio::device(side == Side::Mic, &dev.name().ok()?)?;
        #[cfg(target_os = "macos")]
        if side == Side::Output && self.reduction > 0 {
            let unit = super::attenuation::macos::output(
                self.ctrl.clone(),
                pulse.clone(),
                &dev.name().ok()?,
                self.reduction,
            );
            self.ctrl
                .attenuation_unavailable
                .store(unit.is_none(), Relaxed);
            if let Some(_unit) = unit {
                return Some(OutputStream::Ducking { _unit });
            }
        }
        let stream = match side {
            Side::Mic => audio::open_input(self.ctrl.clone(), self.tx.clone(), dev, Some(pulse)),
            Side::Output => audio::open_output(self.ctrl.clone(), dev, Some(pulse)),
        }
        .ok()?;
        #[cfg(target_os = "macos")]
        let stream = OutputStream::Standard { _stream: stream };
        Some(stream)
    }
}

struct Endpoint<S> {
    side: Side,
    selected: String,
    bound: Option<String>,
    stream: Option<(S, Arc<Pulse>)>,
    check: Instant,
    quiet: u8,
    require_retry: bool,
}
const CHECK: Duration = Duration::from_secs(1);
impl<S> Drop for Endpoint<S> {
    fn drop(&mut self) {
        self.retire();
    }
}
impl<S> Endpoint<S> {
    fn new(side: Side, selected: String) -> Self {
        Self {
            side,
            selected,
            bound: None,
            stream: None,
            check: Instant::now(),
            quiet: 0,
            require_retry: false,
        }
    }
    fn retire(&mut self) {
        if let Some((_stream, pulse)) = self.stream.take() {
            pulse.retired.store(true, Release);
        }
        self.quiet = 0;
    }
    fn choose(&mut self, ctrl: &Controls, selected: String, now: Instant) {
        if self.selected != selected || ctrl.fault(self.side).load(Acquire) {
            self.retire();
            self.selected = selected;
            self.bound = None;
            self.require_retry = false;
            self.check = now;
            if self.side == Side::Mic {
                ctrl.recovery.reset.store(true, Release);
            }
        }
    }
    fn step<B: Backend<Stream = S>>(&mut self, ctrl: &Controls, backend: &mut B, now: Instant) {
        let mic = self.side == Side::Mic;
        let fault = ctrl.fault(self.side);
        let closed = mic && ctrl.silent() && !ctrl.checking_mute();
        if self.stream.is_some() && (fault.load(Acquire) || closed) {
            self.retire();
            if mic {
                ctrl.recovery.reset.store(true, Release);
            }
            if fault.load(Acquire) {
                self.check = now + CHECK;
            }
        }
        if let Some((_, pulse)) = &self.stream {
            if now < self.check {
                return;
            }
            self.check = now + CHECK;
            if pulse.active.swap(false, AcqRel) {
                self.quiet = 0;
            } else {
                self.quiet += 1;
            }
            // A stream can stop producing callbacks without an error. Also
            // catch an OS default route change while the old device is alive.
            let changed = self.selected.is_empty()
                && backend
                    .resolve(self.side, "")
                    .is_none_or(|(name, _)| Some(&name) != self.bound.as_ref());
            if self.quiet >= 2 || changed {
                ctrl.lost(self.side);
                self.retire();
                if mic {
                    ctrl.recovery.reset.store(true, Release);
                }
            }
            return;
        }
        let failed = fault.load(Acquire);
        if failed && (now < self.check || self.require_retry) {
            return;
        }
        if !failed && closed {
            // Track the route without opening a microphone. When someone
            // joins muted, unplugging their headset must not silently select
            // the laptop microphone the next time they press Unmute.
            if now >= self.check {
                self.check = now + CHECK;
                let current = backend
                    .resolve(self.side, &self.selected)
                    .map(|(name, _)| name);
                if self.bound.is_none() {
                    self.bound = current;
                } else if self.bound != current {
                    ctrl.lost(self.side);
                }
            }
            return;
        }
        self.check = now + CHECK;
        // Only a deliberate change or retry may accept a different default.
        // Merely plugging in some other device never reopens the mic.
        let Some((name, dev)) = backend
            .resolve(self.side, &self.selected)
            .filter(|(name, _)| self.bound.as_ref().is_none_or(|prev| prev == name))
        else {
            ctrl.lost(self.side);
            return;
        };
        self.bound = Some(name);
        if mic && failed {
            // Checking presence is enough. Opening the input requires Unmute.
            fault.store(false, Release);
            return;
        }
        let pulse = Arc::new(Pulse::default());
        // A failure in the new stream can fire synchronously during play().
        if let Some(stream) = backend.open(self.side, dev, pulse.clone()) {
            if failed {
                fault.store(false, Release);
                // If play() called the error callback while the old fault was
                // still latched it could not set another one.
                if pulse.retired.load(Acquire) {
                    ctrl.lost(self.side);
                }
            }
            self.stream = Some((stream, pulse));
        } else {
            ctrl.lost(self.side);
            self.require_retry = mic;
        }
    }
}

pub(super) fn start(
    ctrl: Arc<Controls>,
    devices: &Devices,
    tx: Sender<Block>,
) -> Result<(), String> {
    let (input_name, output_name) = (devices.mic.clone(), devices.output.clone());
    thread::Builder::new()
        .name("Haven audio devices".into())
        .spawn(move || {
            let mut mic = Endpoint::new(Side::Mic, input_name);
            let mut output = Endpoint::new(Side::Output, output_name);
            let _ = ctrl.recovery.thread.set(thread::current());
            let mut backend = Native {
                ctrl: ctrl.clone(),
                tx,
                #[cfg(target_os = "macos")]
                reduction: 0,
            };
            while !ctrl.stop.load(Acquire) {
                let now = Instant::now();
                let requested = ctrl.switch.lock().unwrap().take();
                if let Some(next) = requested {
                    output.choose(&ctrl, next.output, now);
                    mic.choose(&ctrl, next.mic, now);
                }
                #[cfg(target_os = "macos")]
                {
                    let amount = ctrl.attenuation.amount.load(Relaxed);
                    if backend.reduction != amount {
                        backend.reduction = amount;
                        output.retire();
                    }
                }
                output.step(&ctrl, &mut backend, now);
                mic.step(&ctrl, &mut backend, now);
                thread::park_timeout(CHECK);
            }
        })
        .map(|_| ())
        .map_err(|_| "Couldn’t start audio devices.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        route: Option<&'static str>,
        broken: bool,
        opens: usize,
    }
    impl Backend for Fake {
        type Device = ();
        type Stream = ();
        fn resolve(&mut self, _: Side, chosen: &str) -> Option<(String, ())> {
            self.route
                .filter(|name| chosen.is_empty() || *name == chosen)
                .map(|name| (name.to_owned(), ()))
        }
        fn open(&mut self, _: Side, _: (), _: Arc<Pulse>) -> Option<()> {
            self.opens += 1;
            (!self.broken).then_some(())
        }
    }
    fn setup(side: Side) -> (Controls, Fake, Endpoint<()>, Instant) {
        let c = Controls::default();
        let mut backend = Fake {
            route: Some("Headset"),
            ..Fake::default()
        };
        let mut e = Endpoint::new(side, String::new());
        let now = Instant::now();
        e.step(&c, &mut backend, now);
        assert_eq!(backend.opens, 1);
        (c, backend, e, now)
    }

    #[test]
    fn lost_output_never_falls_back_to_speakers_and_mic_stays_muted_on_return() {
        for deafen in [true, false] {
            let (c, mut b, mut speaker, now) = setup(Side::Output);
            c.recovery.deafen.store(deafen, Release);
            c.speaking.store(true, Release);
            let stale = speaker.stream.as_ref().unwrap().1.clone();
            stale.fail(&c, Side::Output);
            assert!(c.silent() && c.mute.load(Acquire));
            assert!(!c.speaking.load(Acquire) && !c.can_unmute());
            assert_eq!(c.deaf.load(Acquire), deafen);
            assert!(c.recovery.interrupted());
            assert!(!c.recovery.interrupted());
            b.route = Some("Speakers");
            for i in 1..5 {
                speaker.step(&c, &mut b, now + CHECK * i);
            }
            assert_eq!(b.opens, 1);
            c.dismiss_device_notice();
            assert_eq!(c.device_notice(), Some("Audio output unavailable"));
            b.route = Some("Headset");
            b.broken = true;
            speaker.step(&c, &mut b, now + CHECK * 5);
            assert!(c.unavailable() && !c.recovery.interrupted());
            b.broken = false;
            speaker.step(&c, &mut b, now + CHECK * 6);
            assert!(speaker.stream.is_some() && !c.unavailable());
            assert!(c.silent() && c.device_notice().is_some());
            assert_eq!(c.can_unmute(), !deafen);
            stale.fail(&c, Side::Output);
            assert!(!c.unavailable());
            c.dismiss_device_notice();
            assert!(c.device_notice().is_none());
        }
    }

    #[test]
    fn default_mic_changes_require_consent_and_a_private_take_prevents_reopening() {
        let (c, mut b, mut mic, now) = setup(Side::Mic);
        let c = Arc::new(c);
        let old = mic.stream.as_ref().unwrap().1.clone();
        assert!(old.beat());
        b.route = Some("Built-in");
        mic.step(&c, &mut b, now + CHECK);
        assert!(c.unavailable() && c.recovery.interrupted() && c.recovery.reset_capture());
        assert!(!old.beat());
        mic.step(&c, &mut b, now + CHECK * 2);
        assert!(!c.can_unmute());
        mic.choose(&c, String::new(), now + CHECK * 3);
        mic.step(&c, &mut b, now + CHECK * 3);
        assert!(c.can_unmute() && c.silent());
        let private = c.private_input();
        mic.step(&c, &mut b, now + CHECK * 4);
        assert!(!c.can_unmute());
        drop(private);
        assert_eq!(b.opens, 1);
        assert!(c.can_unmute());
        c.mute.store(false, Release);
        mic.step(&c, &mut b, now + CHECK * 5);
        assert_eq!(b.opens, 2);
        old.fail(&c, Side::Mic);
        assert!(!c.silent());
    }

    #[test]
    fn optional_monitor_only_opens_the_approved_mic_until_deafen_or_loss() {
        let (c, mut b, mut mic, now) = setup(Side::Mic);
        c.mute.store(true, Release);
        mic.step(&c, &mut b, now);
        assert!(mic.stream.is_none());
        c.configure_reminder(true);
        mic.step(&c, &mut b, now + CHECK);
        assert!(mic.stream.is_some() && c.silent());
        c.deaf.store(true, Release);
        mic.step(&c, &mut b, now + CHECK);
        assert!(mic.stream.is_none());
        c.deaf.store(false, Release);
        mic.step(&c, &mut b, now + CHECK * 2);
        assert!(mic.stream.is_some() && c.silent());
        b.route = Some("Laptop");
        mic.step(&c, &mut b, now + CHECK * 3);
        assert!(c.unavailable() && mic.stream.is_none());
        b.route = Some("Headset");
        mic.step(&c, &mut b, now + CHECK * 4);
        mic.step(&c, &mut b, now + CHECK * 5);
        assert!(mic.stream.is_none() && c.silent() && !c.checking_mute());
        assert_eq!(b.opens, 3);
    }

    #[test]
    fn joining_muted_tracks_the_mic_without_opening_it() {
        let c = Controls::default();
        c.mute.store(true, Release);
        c.recovery.deafen.store(true, Release);
        let mut b = Fake {
            route: Some("Headset"),
            opens: 0,
            broken: false,
        };
        let mut mic = Endpoint::new(Side::Mic, String::new());
        let now = Instant::now();
        mic.step(&c, &mut b, now);
        assert_eq!(b.opens, 0);
        b.route = Some("Built-in");
        mic.step(&c, &mut b, now + CHECK);
        assert!(c.deaf.load(Acquire) && c.unavailable() && c.recovery.interrupted());
        assert!(!c.can_unmute());
        b.route = Some("Headset");
        mic.step(&c, &mut b, now + CHECK * 2);
        assert!(c.silent() && !c.unavailable());
        assert_eq!(b.opens, 0);
        c.deaf.store(false, Release);
        assert!(c.can_unmute() && c.silent());
    }
    #[test]
    fn hung_driver_is_detected_without_callbacks_and_permission_failures_wait_for_retry() {
        let (c, mut b, mut mic, now) = setup(Side::Mic);
        mic.step(&c, &mut b, now + CHECK);
        assert!(!c.silent());
        mic.step(&c, &mut b, now + CHECK * 2);
        assert!(c.recovery.interrupted() && c.silent());
        mic.step(&c, &mut b, now + CHECK * 3);
        assert!(c.can_unmute() && c.silent());
        c.mute.store(false, Release);
        b.broken = true;
        for i in 4..10 {
            mic.step(&c, &mut b, now + CHECK * i);
        }
        assert_eq!(b.opens, 2);
        assert!(c.unavailable() && c.recovery.interrupted());
        b.broken = false;
        mic.choose(&c, "Headset".into(), now + CHECK * 10);
        mic.step(&c, &mut b, now + CHECK * 10);
        assert!(c.silent() && c.can_unmute());
        assert_eq!(b.opens, 2);
    }

    #[test]
    fn choosing_a_new_output_ignores_late_errors_from_old_callbacks() {
        let (c, mut b, mut speaker, now) = setup(Side::Output);
        let old = speaker.stream.as_ref().unwrap().1.clone();
        speaker.choose(&c, "USB".into(), now);
        b.route = Some("USB");
        speaker.step(&c, &mut b, now);
        old.fail(&c, Side::Output);
        assert!(!c.silent());
        assert_eq!(b.opens, 2);
    }
}
