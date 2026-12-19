//! A local device test never constructs a wire, connects a peer or writes
//! recorded data to disk. Dropping it stops capture and playback.
use super::{
    audio::{self, Controls, FRAME, RATE},
    process::Processor,
    Devices,
};
use std::{
    sync::{atomic::Ordering::Relaxed, mpsc, Arc},
    time::{Duration, Instant},
};

pub struct Test {
    pub controls: Arc<Controls>,
    pub started: Instant,
    pub microphone: bool,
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
        let controls = Arc::new(Controls::default());
        let (tx, done) = mpsc::channel();
        let test = Self {
            controls: controls.clone(),
            started: Instant::now(),
            microphone,
            done,
        };
        controls.volume.store(volume, Relaxed);
        controls.db.store(-90, Relaxed);
        *controls.input.lock().unwrap() = devices.input;
        let privacy = call.filter(|_| microphone).map(super::Voice::private_input);
        std::thread::spawn(move || {
            let result = run(&controls, devices, microphone);
            drop(privacy);
            let _ = tx.send(result);
        });
        test
    }
}
fn run(controls: &Arc<Controls>, devices: Devices, mic: bool) -> Result<(), String> {
    let mut pcm = vec![];
    if mic {
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let _stream = audio::input(controls.clone(), tx, &devices.mic)?;
        let start = Instant::now();
        let mut chain = Processor::default();
        while start.elapsed() < Duration::from_secs(4) && pcm.len() < RATE as usize * 4 {
            if controls.stop.load(Relaxed) {
                return Ok(());
            }
            if controls.mic_fault.load(Relaxed) {
                return Err("Microphone disconnected.".into());
            }
            if let Ok(mut block) = rx.try_recv() {
                chain.render(&mut block, controls, true);
                pcm.extend_from_slice(&block);
            } else {
                std::thread::sleep(Duration::from_millis(5))
            }
        }
        if pcm.len() < FRAME || !pcm.iter().any(|v| v.abs() > 0.001) {
            return Err("No voice detected. Check your microphone or lower the threshold.".into());
        }
    } else {
        pcm = chime()
    }
    if controls.stop.load(Relaxed) {
        return Ok(());
    }
    let max = Duration::from_secs_f32(pcm.len() as f32 / RATE as f32 + 1.);
    controls.db.store(-90, Relaxed);
    controls.mixer.lock().unwrap().preview = pcm.into();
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
fn tone_is_local_and_bounded() {
    let samples = chime();
    assert!(samples.iter().all(|x| x.abs() < 0.24));
    assert!(samples.iter().any(|x| x.abs() > 0.05));
    assert!(samples.last().unwrap().abs() < 0.0001);
}
