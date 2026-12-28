//! One selected process per worker. Source changes keep the negotiated
//! Opus track, so a viewer never needs to rejoin or restore its volume.
use super::*;

const PERIOD: Duration = Duration::from_millis(20);
const TEST: Duration = Duration::from_secs(8);
const QUIET: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::voice::screen) enum Signal {
    Starting,
    Waiting,
    Quiet,
    Active(u8),
    Muted,
    Failed,
    Checked(bool),
}

#[derive(Default)]
struct Meter {
    opened: Option<Instant>,
    heard: Option<Instant>,
    peak: f32,
    failed: bool,
    complete: bool,
}

impl Meter {
    fn observe(&mut self, now: Instant, block: &[f32]) {
        let peak = block.iter().fold(0_f32, |p, v| p.max(v.abs()));
        self.peak = peak.max(self.peak * 0.89);
        if peak >= 0.001 {
            self.heard = Some(now);
        }
    }
    fn signal(&self, now: Instant) -> Signal {
        if self.failed {
            return Signal::Failed;
        }
        if self.complete {
            return Signal::Checked(self.heard.is_some());
        }
        let Some(opened) = self.opened else {
            return Signal::Starting;
        };
        if let Some(last) = self.heard {
            if now.saturating_duration_since(last) < Duration::from_millis(450) {
                return Signal::Active((100. * self.peak.sqrt()).clamp(1., 100.) as u8);
            }
        }
        if now.saturating_duration_since(self.heard.unwrap_or(opened)) >= QUIET {
            Signal::Quiet
        } else {
            Signal::Waiting
        }
    }
}

#[derive(Default)]
struct State {
    pending: Option<Application>,
    meter: Meter,
    muted: bool,
    paused: bool,
    changed: Option<Instant>,
}

impl State {
    // Reject queued samples as soon as a control takes effect. Give a newly
    // audible app a fresh measurement window instead of showing an old peak.
    fn cut(&mut self) {
        // The worker uses this boundary to discard partial blocks and Opus
        // lookahead. Keep successive changes distinct even on one timer tick.
        let now = Instant::now();
        self.changed = Some(
            self.changed
                .map_or(now, |last| now.max(last + Duration::from_nanos(1))),
        );
        if self.meter.opened.is_some() {
            self.meter.opened = self.changed;
        }
        self.meter.heard = None;
        self.meter.peak = 0.;
    }
}

#[derive(Default)]
struct Control {
    stopped: AtomicBool,
    state: Mutex<State>,
}
impl Control {
    #[cfg(feature = "preview-examples")]
    fn example_level(&self) {
        let mut state = self.state.lock().unwrap();
        state.meter.opened = Some(Instant::now());
        state
            .meter
            .observe(Instant::now() + Duration::from_secs(60), &[0.36]);
    }
    fn select(&self, app: Application) -> bool {
        let mut state = self.state.lock().unwrap();
        if self.stopped.load(Acquire) {
            return false;
        }
        state.cut();
        state.pending = Some(app);
        state.meter = Meter::default();
        true
    }
    fn signal(&self) -> Signal {
        let state = self.state.lock().unwrap();
        if state.meter.failed {
            Signal::Failed
        } else if state.muted || state.paused {
            Signal::Muted
        } else {
            state.meter.signal(Instant::now())
        }
    }
    fn stop(&self) {
        self.stopped.store(true, Release);
    }
    fn spawn(self: &Arc<Self>, app: Application, samples: Option<Samples>) -> bool {
        if !self.select(app) {
            return false;
        }
        let control = self.clone();
        std::thread::Builder::new()
            .name("share-app-audio".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    control.run(samples.as_ref());
                }));
                if result.is_err() {
                    control.state.lock().unwrap().meter.failed = true;
                }
            })
            .is_ok()
    }

    fn run(&self, samples: Option<&Samples>) {
        let mut encoder = Publisher::default();
        let mut input = None;
        let mut block = [0.; FRAME];
        let mut used = 0;
        let mut previous_change = None;
        let mut due = Instant::now();
        let test_end = samples.is_none().then(|| due + TEST);
        while !self.stopped.load(Acquire) {
            if test_end.is_some_and(|end| Instant::now() >= end) {
                self.state.lock().unwrap().meter.complete = true;
                return;
            }
            let next = self.state.lock().unwrap().pending.take();
            if let Some(app) = next {
                // Release the old device before opening another. Opening a
                // device can block. Recheck cancellation and selection below.
                drop(input.take());
                used = 0;
                encoder = Publisher::default();
                input = Input::open(&app);
                let mut state = self.state.lock().unwrap();
                if state.pending.is_none() {
                    state.meter.opened = Some(Instant::now());
                    state.meter.failed = input.is_none();
                }
                due = Instant::now() + PERIOD;
                continue;
            }

            if let Some(src) = &mut input {
                if used < FRAME {
                    match src.read(&mut block[used..]) {
                        None => {
                            input = None;
                            used = 0;
                            let mut state = self.state.lock().unwrap();
                            if state.pending.is_none() {
                                state.meter.failed = true;
                            }
                        }
                        Some(0) => (),
                        Some(n) => {
                            used += n;
                            if used < FRAME && Instant::now() < due {
                                continue;
                            }
                        }
                    }
                }
            }
            let now = Instant::now();
            if now < due {
                // A process may make no packets until a game actually plays.
                // Keep the Opus clock moving even in a silent title screen.
                let delay = due - now;
                std::thread::sleep(if used == FRAME || input.is_none() {
                    delay
                } else {
                    delay.min(Duration::from_millis(4))
                });
                continue;
            }
            due = (due + PERIOD).max(now + PERIOD / 2);
            block[used..].fill(0.);
            used = 0;
            let muted = {
                let mut state = self.state.lock().unwrap();
                if state.pending.is_some() || self.stopped.load(Acquire) {
                    continue;
                }
                let silenced = state.muted || state.paused;
                if previous_change != state.changed {
                    previous_change = state.changed;
                    // A partial block and Opus lookahead may straddle a
                    // privacy transition. Start a clean frame on both edges.
                    block.fill(0.);
                    encoder = Publisher::default();
                }
                if silenced {
                    block.fill(0.);
                }
                state.meter.observe(now, &block);
                silenced
            };
            if let Some(tx) = samples {
                if !self.stopped.load(Acquire) && encoder.send(tx, &block, now).is_err() {
                    self.state.lock().unwrap().meter.failed = true;
                    input = None;
                    encoder = Publisher::default();
                }
            } else if muted || input.is_none() {
                return;
            }
        }
    }
}

/// The user requested a local check. There is no sender or playout device.
/// Dropping the check cancels it, including while the device is opening.
pub(in crate::voice::screen) struct Check(Arc<Control>, Instant);
impl Check {
    pub(in crate::voice::screen) fn start(app: Application) -> Self {
        let control = Arc::new(Control::default());
        if !control.spawn(app, None) {
            control.state.lock().unwrap().meter.failed = true;
        }
        Self(control, Instant::now())
    }
    pub(in crate::voice::screen) fn progress(&self) -> f32 {
        (self.1.elapsed().as_secs_f32() / TEST.as_secs_f32()).min(1.)
    }
    #[cfg(feature = "preview-examples")]
    pub(in crate::voice::screen) fn example() -> Self {
        let control = Arc::new(Control::default());
        control.example_level();
        Self(control, Instant::now() - TEST / 2)
    }
    #[cfg(any(test, feature = "preview-examples"))]
    pub(in crate::voice::screen) fn silent_example() -> Self {
        let control = Arc::new(Control::default());
        control.state.lock().unwrap().meter.complete = true;
        Self(control, Instant::now())
    }
    pub(in crate::voice::screen) fn signal(&self) -> Signal {
        self.0.signal()
    }
}
impl Drop for Check {
    fn drop(&mut self) {
        self.0.stop();
    }
}

#[derive(Default)]
pub(in crate::voice) struct Track {
    tx: OnceLock<Samples>,
    control: Arc<Control>,
}

impl Track {
    pub(in crate::voice) fn samples(&self) -> Option<&Samples> {
        self.tx.get()
    }
    pub(in crate::voice::screen) fn stop(&self) {
        self.control.stop()
    }
    pub(in crate::voice::screen) fn signal(&self) -> Signal {
        self.control.signal()
    }
    #[cfg(feature = "preview-examples")]
    pub(in crate::voice::screen) fn example_level(&self) {
        self.control.example_level();
    }
    pub(in crate::voice::screen) fn failed(&self) -> bool {
        self.signal() == Signal::Failed
    }
    pub(in crate::voice::screen) fn start(&self, app: Application) -> bool {
        let samples = peer::track();
        self.tx.set(samples.clone()).is_ok() && self.control.spawn(app, Some(samples))
    }
    pub(in crate::voice::screen) fn replace(&self, app: Application) -> bool {
        self.samples().is_some() && self.control.select(app)
    }
    pub(in crate::voice::screen) fn pause(&self, paused: bool) {
        let mut state = self.control.state.lock().unwrap();
        if state.paused != paused {
            state.paused = paused;
            state.cut();
        }
    }
    pub(in crate::voice::screen) fn muted(&self) -> bool {
        self.control.state.lock().unwrap().muted
    }
    pub(in crate::voice::screen) fn mute(&self, mute: bool) {
        let mut state = self.control.state.lock().unwrap();
        if state.muted != mute {
            state.muted = mute;
            state.cut();
        }
    }
    pub(in crate::voice) fn accepts(&self, captured: Instant) -> bool {
        !self.control.stopped.load(Acquire)
            && self
                .control
                .state
                .lock()
                .unwrap()
                .changed
                .is_none_or(|cut| captured > cut)
    }
    #[cfg(test)]
    pub(in crate::voice) fn fixture(&self) -> Samples {
        self.tx.get_or_init(peer::track).clone()
    }
}
impl Drop for Track {
    fn drop(&mut self) {
        self.stop()
    }
}

enum Input {
    App(platform::Input),
    #[cfg(test)]
    Test,
}
impl Input {
    fn open(app: &Application) -> Option<Self> {
        #[cfg(test)]
        if app.pid == 0 {
            return (*app == example()).then_some(Self::Test);
        }
        platform::Input::open(app).map(Self::App)
    }
    fn read(&mut self, dest: &mut [f32]) -> Option<usize> {
        match self {
            Self::App(input) => input.read(dest),
            #[cfg(test)]
            Self::Test => {
                // 1 kHz is distinct from the 500 Hz synthetic microphone.
                for (i, x) in dest.iter_mut().enumerate() {
                    *x = (std::f32::consts::TAU * (i % 48) as f32 / 48.).sin() * 0.18;
                }
                Some(dest.len())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_and_audio_sessions_alone_are_not_proof_of_signal() {
        let now = Instant::now();
        let mut meter = Meter::default();
        assert_eq!(meter.signal(now), Signal::Starting);
        meter.opened = Some(now);
        meter.observe(now, &[0., 0.00001]);
        assert_eq!(meter.signal(now), Signal::Waiting);
        let quiet = now + QUIET;
        assert_eq!(meter.signal(quiet), Signal::Quiet);
        meter.observe(quiet, &[-0.49, 0.02]);
        assert!(matches!(meter.signal(quiet), Signal::Active(69..=71)));
        assert_eq!(
            meter.signal(quiet + Duration::from_secs(1)),
            Signal::Waiting
        );
        assert_eq!(meter.signal(quiet + QUIET), Signal::Quiet);
        meter.complete = true;
        assert_eq!(meter.signal(quiet + TEST), Signal::Checked(true));
        meter.failed = true;
        assert_eq!(meter.signal(quiet + TEST), Signal::Failed);
    }

    #[test]
    fn audio_on_a_control_change_tick_is_ambiguous_and_must_be_dropped() {
        let audio = Track::default();
        audio.fixture();
        audio.mute(true);
        audio.mute(false);
        let unmuted = audio.control.state.lock().unwrap().changed.unwrap();
        assert!(!audio.accepts(unmuted));
        audio.pause(true);
        audio.pause(false);
        let resumed = audio.control.state.lock().unwrap().changed.unwrap();
        assert!(!audio.accepts(resumed));
        assert!(audio.replace(example()));
        let switched = audio.control.state.lock().unwrap().changed.unwrap();
        assert!(!audio.accepts(switched));
        assert!(audio.accepts(switched + Duration::from_nanos(1)));
    }

    #[test]
    fn queued_audio_cannot_cross_a_mute_pause_or_change_of_app() {
        let audio = Track::default();
        audio.fixture();
        let before = Instant::now();
        assert!(audio.accepts(before));
        audio.mute(true);
        audio.mute(false);
        assert!(!audio.accepts(before));
        let next_sample =
            || audio.control.state.lock().unwrap().changed.unwrap() + Duration::from_nanos(1);
        let clear = next_sample();
        audio.mute(false);
        assert!(audio.accepts(clear));
        audio.pause(true);
        audio.pause(false);
        assert!(!audio.accepts(clear));
        let resumed = next_sample();
        assert!(audio.accepts(resumed));
        assert!(audio.replace(example()));
        assert!(!audio.accepts(resumed));
        audio.stop();
        assert!(!audio.accepts(Instant::now()));
    }

    #[test]
    fn a_stopped_check_cannot_reopen_an_app_or_create_a_sender() {
        let check = Check::start(example());
        let token = check.0.clone();
        drop(check);
        assert!(token.stopped.load(Acquire));
        assert!(!token.select(example()));
        let untouched = Track::default();
        assert!(!untouched.replace(example()));
        assert!(untouched.samples().is_none());
    }
}
