//! A local device test never constructs a wire, connects a peer or writes
//! recorded data to disk. Dropping it stops capture and playback.
use super::{
    audio::{self, Block, Controls, FRAME, RATE},
    process::Processor,
    Devices,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

/// An explicit Effects test keeps one four-second take only while that
/// tab is open. Replay starts a new processor and never opens the input.
#[derive(Clone)]
pub struct Take(Arc<Recording>);
#[derive(Default)]
struct Recording {
    frames: Vec<Block>,
}
impl Drop for Recording {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        for block in &mut self.frames {
            block.zeroize();
        }
    }
}

impl Take {
    fn render(&self, controls: &Controls) -> Vec<f32> {
        let mut chain = Processor::default();
        let mut pcm = Vec::with_capacity(self.0.frames.len() * FRAME);
        for mut frame in self.0.frames.iter().copied() {
            if controls.stop.load(Relaxed) {
                break;
            }
            chain.render(&mut frame, controls, true);
            pcm.extend_from_slice(&frame);
        }
        pcm
    }
}

enum Source {
    Speaker,
    Microphone,
    Compare,
    Monitor,
    Replay(Take),
    Soundcheck(super::soundcheck::Preview),
}

pub struct Test {
    pub controls: Arc<Controls>,
    pub started: Instant,
    pub microphone: bool,
    pub monitoring: bool,
    pub take: mpsc::Receiver<Take>,
    recording: Arc<AtomicBool>,
    pub done: mpsc::Receiver<Result<(), String>>,
}
impl Drop for Test {
    fn drop(&mut self) {
        self.controls.stop.store(true, Relaxed)
    }
}
pub fn chime() -> Vec<f32> {
    let length = RATE as usize * 3 / 5;
    (0..length)
        .map(|n| {
            let t = n as f32 / RATE as f32;
            let amplitude = (t * 90.).min(1.) * (1. - n as f32 / length as f32).powi(2);
            amplitude
                * (0.13 * (std::f32::consts::TAU * 523.25 * t).sin()
                    + 0.1 * (std::f32::consts::TAU * 783.99 * t).sin())
        })
        .collect()
}
impl Test {
    pub fn start(
        microphone: bool,
        devices: Devices,
        volume: u32,
        call: Option<&super::Voice>,
    ) -> Self {
        let source = if microphone {
            Source::Microphone
        } else {
            Source::Speaker
        };
        Self::begin(source, devices, volume, call)
    }
    pub fn audition(
        take: Option<Take>,
        devices: Devices,
        volume: u32,
        call: Option<&super::Voice>,
    ) -> Self {
        Self::begin(
            take.map_or(Source::Compare, Source::Replay),
            devices,
            volume,
            call,
        )
    }
    pub fn recording(&self) -> bool {
        self.recording.load(Relaxed)
    }
    pub fn monitor(devices: Devices, volume: u32, call: Option<&super::Voice>) -> Self {
        Self::begin(Source::Monitor, devices, volume, call)
    }
    pub fn soundcheck(
        preview: super::soundcheck::Preview,
        devices: Devices,
        volume: u32,
        call: Option<&super::Voice>,
    ) -> Self {
        Self::begin(Source::Soundcheck(preview), devices, volume, call)
    }
    fn begin(source: Source, devices: Devices, volume: u32, call: Option<&super::Voice>) -> Self {
        let controls = Arc::new(Controls::default());
        let (tx, done) = mpsc::channel();
        let (captured, take) = mpsc::channel();
        let monitoring = matches!(source, Source::Monitor);
        let capture = matches!(source, Source::Microphone | Source::Compare);
        let recording = Arc::new(AtomicBool::new(capture));
        let test = Self {
            controls: controls.clone(),
            started: Instant::now(),
            microphone: capture || monitoring,
            monitoring,
            done,
            take,
            recording: recording.clone(),
        };
        controls.volume.store(volume, Relaxed);
        controls.db.store(-90, Relaxed);
        *controls.input.lock().unwrap() = devices.input;
        let privacy = call
            .filter(|_| !matches!(source, Source::Speaker))
            .map(super::Voice::private_input);
        let session = call.map(|c| c.audio.clone());
        std::thread::spawn(move || {
            let result = if monitoring {
                monitor(&controls, &devices, session.as_deref())
            } else {
                run(&controls, devices, source, captured, &recording)
            };
            recording.store(false, Relaxed);
            drop(privacy);
            let _ = tx.send(result);
        });
        test
    }
}

// Delay the dry microphone, then apply the current settings at playout. Switching
// effects never needs another two-second warm-up. Recording zeroes the ring
// on drop. Nothing in this path is sent to the call mixer or to the disk.
const DELAY: usize = RATE as usize * 2 / FRAME;
struct Monitor {
    ring: Recording,
    next: usize,
    chain: Processor,
}
impl Monitor {
    fn new() -> Self {
        Self {
            ring: Recording {
                frames: Vec::with_capacity(DELAY),
            },
            next: 0,
            chain: Processor::default(),
        }
    }
    fn push(&mut self, mut frame: Block, controls: &Controls) {
        if self.ring.frames.len() < DELAY {
            self.ring.frames.push(frame);
            return;
        }
        std::mem::swap(&mut frame, &mut self.ring.frames[self.next]);
        self.next = (self.next + 1) % DELAY;
        self.chain.render(&mut frame, controls, true);
        let mut mixer = controls.mixer.lock().unwrap();
        // A stalled endpoint must never turn a short delay into a recording.
        let excess = mixer.preview.len().saturating_sub(FRAME * 3);
        mixer.preview.drain(..excess);
        mixer.preview.extend(frame);
    }
}

fn monitor(
    controls: &Arc<Controls>,
    devices: &Devices,
    session: Option<&Controls>,
) -> Result<(), String> {
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut monitor = Monitor::new();
    #[cfg(test)]
    let mut sample = 0;
    controls.mixer.lock().unwrap().preview.reserve(FRAME * 4);
    let _output = (!devices.simulated())
        .then(|| audio::output(controls.clone(), &devices.output))
        .transpose()?;
    let _input = (!devices.simulated())
        .then(|| audio::input(controls.clone(), tx, &devices.mic))
        .transpose()?;
    let mut last = Instant::now();
    while !controls.stop.load(Relaxed) {
        if session.is_some_and(|c| c.stop.load(Relaxed) || c.deaf.load(Relaxed) || c.unavailable())
        {
            break;
        }
        if controls.mic_fault.load(Relaxed) || controls.output_fault.load(Relaxed) {
            return Err("An audio device disconnected. Check your devices and try again.".into());
        }
        let frame = rx.try_recv().ok();
        #[cfg(test)]
        let frame = if devices.simulated() {
            std::thread::sleep(Duration::from_millis(1));
            let block = super::recording::tone(sample);
            sample += FRAME;
            Some(block)
        } else {
            frame
        };
        if let Some(block) = frame {
            last = Instant::now();
            monitor.push(block, controls);
        } else if last.elapsed() > Duration::from_secs(3) {
            return Err("The microphone stopped responding. Check your input device.".into());
        } else {
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    Ok(())
}

fn run(
    controls: &Arc<Controls>,
    devices: Devices,
    source: Source,
    captured: mpsc::Sender<Take>,
    recording: &AtomicBool,
) -> Result<(), String> {
    let mut pcm = vec![];
    if matches!(source, Source::Microphone | Source::Compare) {
        let mut dry = matches!(source, Source::Compare).then(|| Recording {
            frames: Vec::with_capacity(200),
        });
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let stream = (!devices.simulated())
            .then(|| audio::input(controls.clone(), tx, &devices.mic))
            .transpose()?;
        let start = Instant::now();
        let mut chain = Processor::default();
        while start.elapsed() < Duration::from_secs(4) && pcm.len() < RATE as usize * 4 {
            if controls.stop.load(Relaxed) {
                return Ok(());
            }
            if controls.mic_fault.load(Relaxed) {
                return Err("Microphone disconnected.".into());
            }
            let block = rx.try_recv().ok();
            #[cfg(test)]
            let block = if devices.simulated() {
                Some(super::recording::tone(pcm.len()))
            } else {
                block
            };
            if let Some(mut block) = block {
                if let Some(recording) = dry.as_mut() {
                    recording.frames.push(block);
                }
                chain.render(&mut block, controls, true);
                pcm.extend_from_slice(&block);
            } else {
                std::thread::sleep(Duration::from_millis(5))
            }
        }
        if pcm.len() < FRAME || !pcm.iter().any(|v| v.abs() > 0.001) {
            return Err("No voice detected. Check your microphone or lower the threshold.".into());
        }
        drop(stream);
        if let Some(dry) = dry {
            let _ = captured.send(Take(Arc::new(dry)));
        }
        recording.store(false, Relaxed);
    } else if let Source::Replay(take) = source {
        pcm = take.render(controls);
    } else if let Source::Soundcheck(samples) = source {
        pcm.extend_from_slice(&samples);
    } else {
        pcm = chime()
    }
    if controls.stop.load(Relaxed) {
        return Ok(());
    }
    let max = Duration::from_secs_f32(pcm.len() as f32 / RATE as f32 + 1.);
    controls.db.store(-90, Relaxed);
    controls.mixer.lock().unwrap().preview = pcm.into();
    #[cfg(test)]
    if devices.simulated() {
        return Ok(()); // Tests inspect the actual output buffer.
    }
    let _stream = audio::output(controls.clone(), &devices.output)?;
    let start = Instant::now();
    while start.elapsed() < max && !controls.stop.load(Relaxed) {
        if controls.output_fault.load(Relaxed) {
            return Err("Output device disconnected.".into());
        }
        if controls.mixer.lock().unwrap().preview.is_empty() {
            std::thread::sleep(Duration::from_millis(120));
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}
#[test]
fn monitor_waits_exactly_two_seconds_and_remains_bounded() {
    use super::process::Suppression;
    let controls = Controls::default();
    {
        let mut input = controls.input.lock().unwrap();
        input.suppression = Suppression::Off;
        input.push = true;
    }
    let mut monitor = Monitor::new();
    // The fixture deliberately starts with a quarter-second of silence.
    let first = super::recording::tone(RATE as usize / 4);
    assert!(first.iter().any(|v| v.abs() > 0.1));
    monitor.push(first, &controls);
    for _ in 1..DELAY {
        monitor.push([0.; FRAME], &controls);
    }
    assert_eq!(monitor.ring.frames.len() * FRAME, RATE as usize * 2);
    assert!(controls.mixer.lock().unwrap().preview.is_empty());
    controls.input.lock().unwrap().effect.preset = super::effects::Preset::Robot;
    monitor.push([0.; FRAME], &controls);
    let mut expected = first;
    Processor::default().render(&mut expected, &controls, true);
    assert!(expected.iter().any(|v| v.abs() > 0.001));
    assert_ne!(expected, first);
    assert!(controls
        .mixer
        .lock()
        .unwrap()
        .preview
        .iter()
        .copied()
        .eq(expected));
    for _ in 0..DELAY * 2 {
        monitor.push(first, &controls);
    }
    assert_eq!(monitor.ring.frames.len(), DELAY);
    assert_eq!(controls.mixer.lock().unwrap().preview.len(), 4 * FRAME);
}

#[test]
fn monitoring_never_produces_a_saved_take_and_stops_on_close() {
    let devices = Devices {
        test_tone: true,
        input: super::process::Input {
            suppression: super::process::Suppression::Off,
            push: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let test = Test::monitor(devices, 75, None);
    assert!(test.monitoring && test.microphone && !test.recording());
    let limit = Instant::now() + Duration::from_secs(4);
    while !test
        .controls
        .mixer
        .lock()
        .unwrap()
        .preview
        .iter()
        .any(|v| v.abs() > 0.001)
    {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(test.take.try_recv().is_err());
    let controls = test.controls.clone();
    drop(test);
    assert!(controls.stop.load(Relaxed));
}

#[test]
fn tone_is_local_and_bounded() {
    let samples = chime();
    assert!(samples.iter().all(|x| x.abs() < 0.24));
    assert!(samples.iter().any(|x| x.abs() > 0.05));
    assert!(samples.last().unwrap().abs() < 0.0001);
}

#[test]
fn one_private_take_can_be_compared_without_opening_the_mic_again() {
    use super::{effects::Preset, process::Suppression};
    let mut devices = Devices {
        test_tone: true,
        ..Default::default()
    };
    devices.input.suppression = Suppression::Off;
    devices.input.push = true;
    let finish = |test: &Test| {
        test.done
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert!(!test.recording());
        let mut mixer = test.controls.mixer.lock().unwrap();
        std::mem::take(&mut mixer.preview)
    };
    let first = Test::audition(None, devices.clone(), 65, None);
    let original = finish(&first);
    let sample = first.take.try_recv().unwrap();
    let weak = Arc::downgrade(&sample.0);
    drop(first);
    assert_eq!(original.len(), RATE as usize * 4);
    for preset in Preset::ALL {
        devices.input.effect.preset = preset;
        let replay = Test::audition(Some(sample.clone()), devices.clone(), 65, None);
        assert!(!replay.microphone);
        let mixed = finish(&replay);
        assert!(replay.take.try_recv().is_err());
        assert_eq!(original.len(), mixed.len());
        assert_eq!(original == mixed, preset == Preset::Off);
        assert!(mixed.iter().all(|x| x.is_finite() && x.abs() <= 1.));
    }
    drop(sample);
    assert!(weak.upgrade().is_none());
    let check = Test::start(true, devices, 65, None);
    finish(&check);
    assert!(
        check.take.try_recv().is_err(),
        "ordinary device checks must discard recordings"
    );
}
