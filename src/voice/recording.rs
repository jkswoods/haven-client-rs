//! A bounded local recorder for the clip editor. Only the selected microphone
//! enters this path. The call mixer, peers and wire never see its samples.
use super::{
    audio::{self, Block, Controls, FRAME, RATE},
    process::Processor,
    Devices, Voice,
};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

pub const SECONDS: u32 = 30;
const MAX: usize = (RATE * SECONDS) as usize;
pub struct Recording {
    shared: Arc<State>,
    result: mpsc::Receiver<Result<Vec<f32>, String>>,
}
#[derive(Default)]
struct State {
    controls: Arc<Controls>,
    finish: AtomicBool,
    samples: AtomicU32,
    peaks: Mutex<Vec<u8>>,
}

impl Recording {
    pub fn start(devices: Devices, call: Option<&Voice>) -> Self {
        Self::open(devices, call, false)
    }
    pub fn word(mut devices: Devices, call: Option<&Voice>) -> Self {
        // Teach and test the same unmodified voice heard by the call's tap.
        devices.input.effect = Default::default();
        Self::open(devices, call, true)
    }
    fn open(devices: Devices, call: Option<&Voice>, word: bool) -> Self {
        let shared = Arc::new(State::default());
        *shared.controls.input.lock().unwrap() = devices.input;
        shared.controls.db.store(-90, Relaxed);
        let privacy = call.map(Voice::private_input);
        let (send, result) = mpsc::sync_channel(1);
        let state = shared.clone();
        std::thread::spawn(move || {
            let result = capture(&state, &devices, word);
            drop(privacy);
            let _ = send.send(result);
        });
        Self { shared, result }
    }
    pub fn stop(&self) {
        self.shared.finish.store(true, Relaxed);
    }
    pub fn seconds(&self) -> f32 {
        self.shared.samples.load(Relaxed) as f32 / RATE as f32
    }
    pub fn peaks(&self) -> Vec<u8> {
        self.shared.peaks.lock().unwrap().clone()
    }
    pub fn poll(&self) -> Option<Result<Vec<f32>, String>> {
        match self.result.try_recv() {
            Ok(value) => Some(value),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("Recording interrupted.".into())),
        }
    }
}
impl Drop for Recording {
    fn drop(&mut self) {
        self.shared.controls.stop.store(true, Relaxed);
    }
}

fn capture(state: &State, devices: &Devices, word: bool) -> Result<Vec<f32>, String> {
    if state.controls.stop.load(Relaxed) {
        return Err("Recording cancelled.".into());
    }
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    // The simulated device exists only in the native integration test build.
    let _input = if devices.simulated() {
        None
    } else {
        Some(audio::input(state.controls.clone(), tx, &devices.mic)?)
    };
    let start = Instant::now();
    let mut last = start;
    let mut pcm = Vec::with_capacity(RATE as usize * 3);
    let mut chain = Processor::default();
    let limit = if word { 5 } else { SECONDS };
    let mut speech = 0;
    let mut quiet = 0u8;
    while pcm.len() + FRAME <= (limit * RATE) as usize
        && start.elapsed() < Duration::from_secs(u64::from(limit) + 1)
    {
        if state.controls.stop.load(Relaxed) {
            return Err("Recording cancelled.".into());
        }
        if state.finish.load(Relaxed) {
            break;
        }
        if state.controls.mic_fault.load(Relaxed) || last.elapsed() > Duration::from_secs(3) {
            return Err("Microphone disconnected. Check your input in Voice settings.".into());
        }
        let block = if devices.simulated() {
            #[cfg(test)]
            {
                std::thread::sleep(Duration::from_millis(20));
                Some(tone(pcm.len()))
            }
            #[cfg(not(test))]
            {
                None
            }
        } else {
            rx.try_recv().ok()
        };
        if let Some(mut block) = block {
            last = Instant::now();
            append(&mut pcm, &mut block, &mut chain, state);
            if word {
                if super::mix::rms(&block) > 0.0025 {
                    speech += 1;
                    quiet = 0;
                } else {
                    quiet = quiet.saturating_add(1);
                }
                if speech >= 10 && quiet >= super::words::PAUSE_FRAMES {
                    break;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    finish(pcm)
}
fn append(pcm: &mut Vec<f32>, block: &mut Block, chain: &mut Processor, state: &State) {
    if pcm.len() + FRAME > MAX {
        return;
    }
    chain.render(block, &state.controls, true);
    let peak = block.iter().map(|x| x.abs()).fold(0., f32::max);
    state.peaks.lock().unwrap().push((peak.sqrt() * 255.) as u8);
    pcm.extend_from_slice(block);
    state.samples.store(pcm.len() as u32, Relaxed);
}
fn finish(pcm: Vec<f32>) -> Result<Vec<f32>, String> {
    if pcm.len() < RATE as usize / 10 {
        return Err("The take was too short. Record for at least a tenth of a second.".into());
    }
    if !pcm.iter().any(|v| v.abs() > 0.001) {
        return Err(
            "No sound detected. Check your mic and input threshold in Voice settings.".into(),
        );
    }
    Ok(pcm)
}

#[cfg(test)]
pub(super) fn tone(at: usize) -> Block {
    std::array::from_fn(|i| {
        let t = (at + i) as f32 / RATE as f32;
        if t < 0.25 {
            0.
        } else {
            0.18 * (std::f32::consts::TAU * 440. * t).sin()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_or_short_recordings_are_never_offered_as_clips() {
        assert!(finish(Vec::new()).is_err());
        assert!(finish(vec![0.1; FRAME]).is_err());
        assert!(finish(vec![0.; RATE as usize]).is_err());
    }
    #[test]
    fn record_limit_and_cancel_hold_even_if_audio_arrives_late() {
        let state = State::default();
        let mut almost = vec![0.; MAX - FRAME];
        let mut chain = Processor::default();
        let mut block = tone(RATE as usize);
        append(&mut almost, &mut block, &mut chain, &state);
        append(&mut almost, &mut block, &mut chain, &state);
        assert_eq!(almost.len(), MAX);
        let recording = Recording::start(
            Devices {
                test_tone: true,
                ..Default::default()
            },
            None,
        );
        let shared = recording.shared.clone();
        drop(recording);
        assert!(shared.controls.stop.load(Relaxed));
    }
    #[test]
    fn stopping_returns_the_mic_after_its_voice_effect() {
        let mut devices = Devices {
            test_tone: true,
            ..Default::default()
        };
        devices.input.suppression = crate::voice::process::Suppression::Off;
        devices.input.effect.preset = crate::voice::effects::Preset::Deep;
        *devices.input.effect.amount_mut() = 5;
        let recording = Recording::start(devices, None);
        let start = Instant::now();
        while recording.seconds() < 0.8 {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(20));
        }
        recording.stop();
        let pcm = recording
            .result
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap();
        let range = &pcm[24000..36000];
        let hz = range.windows(2).filter(|w| w[0] <= 0. && w[1] > 0.).count() as f32 * 4.;
        assert!((hz - 330.).abs() < 22., "{hz}");
    }
}
