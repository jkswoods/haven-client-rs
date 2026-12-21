//! Guided local microphone calibration. Only raw, private blocks enter the
//! analyser. Nothing here has a signalling channel, a file or an outgoing track.
mod analysis;
pub use analysis::{Report, Tuning};

use super::{
    audio::{self, Block, Controls, PrivateInput, FRAME, RATE},
    Devices, Voice,
};
use cpal::traits::DeviceTrait;
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const HZ: usize = RATE as usize / FRAME;
pub const SECONDS: usize = 27;
const FRAMES: usize = SECONDS * HZ;
pub const EXCERPT_SECS: usize = 2;
pub const PREVIEW_SECS: usize = (STEPS.len() - 2) * EXCERPT_SECS;
pub type Preview = Arc<Zeroizing<Vec<f32>>>;

#[derive(Clone, Copy)]
pub struct Step {
    pub title: &'static str,
    pub prompt: &'static str,
    pub end: usize,
}

// Time is counted in captured frames, never UI frames or time spent waiting
// for a permission dialogue. The analysis and the UI share these boundaries.
pub const STEPS: [Step; 7] = [
    Step {
        title: "Get ready",
        prompt: "Sit where you normally play. Start with a quiet pause.",
        end: 2,
    },
    Step {
        title: "Stay quiet",
        prompt: "Keep your hands off the keyboard and let us hear the room.",
        end: 6,
    },
    Step {
        title: "Speak normally",
        prompt: "“We’ll meet by the bridge and cross the river together.”",
        end: 11,
    },
    Step {
        title: "Type a few words",
        prompt:
            "Type as you normally would, without speaking. Skip this if you don’t use a keyboard.",
        end: 14,
    },
    Step {
        title: "Speak while typing",
        prompt: "“I’ve marked a safe route to the next checkpoint.”",
        end: 19,
    },
    Step {
        title: "Speak softly",
        prompt: "“Wait here. I can hear footsteps upstairs.”",
        end: 23,
    },
    Step {
        title: "Speak a little louder",
        prompt: "“Over here! The whole team is ready.” No need to shout.",
        end: SECONDS,
    },
];

pub fn input_name(selected: &str) -> Option<String> {
    if selected.is_empty() {
        audio::device(true, "")?
            .name()
            .ok()
            .filter(|n| !n.is_empty())
    } else {
        Some(selected.to_owned())
    }
}

#[derive(Default)]
struct Progress {
    controls: Arc<Controls>,
    frames: AtomicUsize,
}
pub struct Run {
    progress: Arc<Progress>,
    result: mpsc::Receiver<Result<Report, String>>,
    // Also held by the worker until the physical input has closed.
    _privacy: Option<Arc<PrivateInput>>,
}

impl Run {
    pub fn start(devices: Devices, call: Option<&Voice>) -> Self {
        let progress = Arc::new(Progress::default());
        progress.controls.db.store(-90, Relaxed);
        let privacy = call.map(|c| Arc::new(c.private_input()));
        let guard = privacy.clone();
        let state = progress.clone();
        let (tx, result) = mpsc::channel();
        std::thread::spawn(move || {
            let _keep_private = guard;
            let _ = tx.send(capture(&devices, &state));
        });
        Self {
            progress,
            result,
            _privacy: privacy,
        }
    }

    pub fn progress(&self) -> (f32, i32) {
        (
            self.progress.frames.load(Relaxed) as f32 / HZ as f32,
            self.progress.controls.db.load(Relaxed),
        )
    }
    pub fn poll(&self) -> Option<Result<Report, String>> {
        match self.result.try_recv() {
            Ok(report) => Some(report),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("Soundcheck was interrupted.".into()))
            }
        }
    }
}
impl Drop for Run {
    fn drop(&mut self) {
        self.progress.controls.stop.store(true, Relaxed);
    }
}

fn capture(devices: &Devices, state: &Progress) -> Result<Report, String> {
    let controls = &state.controls;
    let (tx, rx) = tokio::sync::mpsc::channel(12);
    let dev =
        audio::device(true, &devices.mic).ok_or("Choose an available microphone and try again.")?;
    let name = dev
        .name()
        .ok()
        .filter(|s| !s.is_empty())
        .ok_or("Couldn’t identify this microphone.")?;
    // Pin the physical endpoint so changing the system default mid-test
    // cannot mix readings from two devices in a single profile.
    if controls.stop.load(Relaxed) {
        return Err("Soundcheck cancelled.".into());
    }
    let stream = audio::input(controls.clone(), tx, &name)?;
    let samples = collect(state, rx)?;
    drop(stream);
    analysis::analyse(&samples, devices.input, name, &controls.stop)
}

fn collect(
    state: &Progress,
    mut rx: tokio::sync::mpsc::Receiver<Block>,
) -> Result<Zeroizing<Vec<Block>>, String> {
    let controls = &state.controls;
    let mut samples = Zeroizing::new(Vec::<Block>::with_capacity(FRAMES));
    let mut last = Instant::now();
    let start = last;
    while samples.len() < FRAMES {
        if controls.stop.load(Relaxed) {
            return Err("Soundcheck cancelled.".into());
        }
        if controls.mic_fault.load(Relaxed) {
            return Err("The mic disconnected. Reconnect it and run Soundcheck again.".into());
        }
        if last.elapsed() > Duration::from_secs(3)
            || start.elapsed() > Duration::from_secs(SECONDS as u64 + 5)
        {
            return Err(
                "The mic stopped responding. Check your input and microphone permission.".into(),
            );
        }
        match rx.try_recv() {
            Ok(mut block) => {
                last = Instant::now();
                for v in &mut block {
                    *v = if v.is_finite() { v.clamp(-1., 1.) } else { 0. };
                }
                controls
                    .db
                    .store(analysis::level(&block).round() as i32, Relaxed);
                samples.push(block);
                state.frames.store(samples.len(), Relaxed);
            }
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(4))
            }
            Err(_) => return Err("The microphone stopped. Please try again.".into()),
        }
    }
    Ok(samples)
}
