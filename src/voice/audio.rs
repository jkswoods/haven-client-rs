//! Physical devices run at their native rate. Network audio is 48 kHz mono.
//! The callbacks never wait on the network. Overflow drops old playback data.
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering::Relaxed},
        Arc, Mutex,
    },
};
use tokio::sync::mpsc::Sender;

pub const RATE: u32 = 48_000;
pub const FRAME: usize = 960;
pub type Block = [f32; FRAME];

#[derive(Default)]
pub struct Controls {
    pub mute: AtomicBool,
    private_inputs: AtomicUsize,
    pub deaf: AtomicBool,
    pub stop: AtomicBool,
    pub mic_fault: AtomicBool,
    pub output_fault: AtomicBool,
    pub level: AtomicU32,
    pub volume: AtomicU32,
    pub mixer: Mutex<Mixer>,
    pub input: Mutex<super::process::Input>,
    pub switch: Mutex<Option<super::Devices>>,
    pub db: AtomicI32,
    pub reduction: AtomicI32,
    pub threshold: AtomicI32,
    pub gate_open: AtomicBool,
    pub push_at: Mutex<Option<std::time::Instant>>,
    pub push_mode: AtomicBool,
}
/// Keep the call silent for the entire lifetime of a local microphone worker,
/// including asynchronous device setup and shutdown. Dropping the final guard
/// only allows a future explicit unmute.
pub struct PrivateInput(Arc<Controls>);
impl Drop for PrivateInput {
    fn drop(&mut self) {
        self.0
            .private_inputs
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}
impl Controls {
    pub fn private_input(self: &Arc<Self>) -> PrivateInput {
        self.private_inputs
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.mute.store(true, Relaxed);
        self.hold(false);
        PrivateInput(self.clone())
    }
    pub fn private(&self) -> bool {
        self.private_inputs
            .load(std::sync::atomic::Ordering::SeqCst)
            > 0
    }
    pub fn hold(&self, down: bool) {
        *self.push_at.lock().unwrap() = down.then(std::time::Instant::now)
    }
    pub fn held(&self) -> bool {
        self.push_at
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed().as_millis() < 280)
    }
    pub fn silent(&self) -> bool {
        self.mute.load(Relaxed)
            || self.private()
            || self.deaf.load(Relaxed)
            || self.mic_fault.load(Relaxed)
            || self.output_fault.load(Relaxed)
            || self.stop.load(Relaxed)
    }
    pub fn enqueue(&self, id: i64, data: &[f32]) {
        if self.deaf.load(Relaxed) || self.stop.load(Relaxed) {
            return;
        }
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.push(id, data)
        }
    }
}
#[derive(Default)]
struct Playout {
    buf: VecDeque<f32>,
    ready: bool,
    gain: Option<f32>,
}
/// A seekable local file. Only its dedicated output stream owns this
/// cursor. No part of the call encoder or microphone path reads it.
pub struct LocalFile {
    pub samples: Vec<f32>,
    pub position: usize,
    pub playing: bool,
}
impl LocalFile {
    pub fn play_pause(&mut self) {
        if self.position >= self.samples.len() {
            self.position = 0;
        }
        self.playing = !self.playing;
    }
    pub fn seek(&mut self, fraction: f32) {
        self.position = ((self.samples.len() as f32 * fraction.clamp(0., 1.)) as usize)
            .min(self.samples.len().saturating_sub(1));
    }
    fn sample(&mut self) -> f32 {
        if !self.playing {
            return 0.;
        }
        let sample = self.samples.get(self.position).copied().unwrap_or_default();
        self.position += 1;
        if self.position >= self.samples.len() {
            self.playing = false;
        }
        sample
    }
}
#[derive(Default)]
pub struct Mixer {
    pub local: Option<LocalFile>,
    pub preview: VecDeque<f32>,
    peers: HashMap<i64, Playout>,
    phase: f64,
    prev: f32,
    next: f32,
}
impl Mixer {
    pub fn clear(&mut self) {
        self.peers.clear();
        self.local = None;
        self.preview.clear();
        self.prev = 0.;
        self.next = 0.;
        self.phase = 0.;
    }
    pub fn set_volume(&mut self, id: i64, percent: u32) {
        self.peers.entry(id).or_default().gain = Some(percent.min(200) as f32 * 0.01);
    }
    pub fn volume(&self, id: i64) -> u32 {
        (self.peers.get(&id).and_then(|p| p.gain).unwrap_or(1.) * 100.).round() as u32
    }
    pub fn remove(&mut self, id: i64) {
        self.peers.remove(&id);
    }
    pub(super) fn can_wait(&self, id: i64) -> bool {
        // Keep 4 ms of callback margin above the 12 ms reorder window.
        self.peers
            .get(&id)
            .is_none_or(|p| !p.ready || p.buf.len() >= 16 * RATE as usize / 1000)
    }
    fn push(&mut self, id: i64, data: &[f32]) {
        let p = self.peers.entry(id).or_default();
        p.buf.extend(data.iter().copied());
        // Cap the jitter buffer at 200 ms, returning to an 80 ms cushion on overflow.
        if p.buf.len() > FRAME * 10 {
            p.buf.drain(..p.buf.len() - FRAME * 4);
        }
        if p.buf.len() >= FRAME * 2 {
            p.ready = true
        }
    }
    #[cfg(test)]
    pub(crate) fn loopback_samples(&self) -> Vec<f32> {
        self.peers
            .values()
            .flat_map(|p| p.buf.iter().copied())
            .collect()
    }
    fn tick(&mut self) -> f32 {
        if let Some(track) = &mut self.local {
            return track.sample();
        }
        let mut total = self.preview.pop_front().unwrap_or(0.);
        for p in self.peers.values_mut() {
            if !p.ready {
                continue;
            }
            if let Some(x) = p.buf.pop_front() {
                total += x * p.gain.unwrap_or(1.)
            } else {
                p.ready = false
            }
        }
        total
    }
    fn sample(&mut self, rate: u32) -> f32 {
        self.phase += RATE as f64 / rate as f64;
        while self.phase >= 1. {
            self.prev = self.next;
            self.next = self.tick();
            self.phase -= 1.;
        }
        self.prev + (self.next - self.prev) * self.phase as f32
    }
}

struct Capture {
    buf: Block,
    pos: usize,
    phase: f64,
    last: f32,
    tx: Sender<Block>,
}
impl Capture {
    fn new(tx: Sender<Block>) -> Self {
        Self {
            buf: [0.; FRAME],
            pos: 0,
            phase: 0.,
            last: 0.,
            tx,
        }
    }
    fn sample(&mut self, x: f32, rate: u32) {
        let interval = rate as f64 / RATE as f64;
        while self.phase < 1. {
            self.buf[self.pos] = self.last + (x - self.last) * self.phase as f32;
            self.pos += 1;
            if self.pos == FRAME {
                let _ = self.tx.try_send(self.buf);
                self.pos = 0
            }
            self.phase += interval;
        }
        self.phase -= 1.;
        self.last = x;
    }
}
fn listen<T>(
    dev: &Device,
    cfg: &StreamConfig,
    controls: Arc<Controls>,
    tx: Sender<Block>,
) -> Result<Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let n = cfg.channels as usize;
    let rate = cfg.sample_rate.0;
    let errors = controls.clone();
    let mut input = Capture::new(tx);
    dev.build_input_stream(
        cfg,
        move |data: &[T], _| {
            let muted = controls.silent()
                || (controls.push_mode.load(Relaxed)
                    && !controls
                        .push_at
                        .try_lock()
                        .is_ok_and(|time| time.is_some_and(|t| t.elapsed().as_millis() < 280)));
            for frame in data.chunks_exact(n) {
                let mono = if muted {
                    0.
                } else {
                    frame.iter().map(|x| f32::from_sample(*x)).sum::<f32>() / n as f32
                };
                input.sample(mono.clamp(-1., 1.), rate);
            }
        },
        move |_| errors.mic_fault.store(true, Relaxed),
        None,
    )
    .map_err(|_| "Microphone unavailable. Check device permissions.".into())
}
fn play<T: SizedSample + FromSample<f32>>(
    dev: &Device,
    cfg: &StreamConfig,
    controls: Arc<Controls>,
) -> Result<Stream, String> {
    let n = cfg.channels as usize;
    let rate = cfg.sample_rate.0;
    let errors = controls.clone();
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], _| {
            data.fill(T::EQUILIBRIUM);
            if controls.deaf.load(Relaxed) || controls.stop.load(Relaxed) {
                return;
            }
            let Ok(mut mixer) = controls.mixer.try_lock() else {
                return;
            };
            let gain = controls.volume.load(Relaxed) as f32 * 0.01;
            for frame in data.chunks_exact_mut(n) {
                let x = (mixer.sample(rate) * gain).clamp(-1., 1.);
                frame.fill(T::from_sample(x));
            }
        },
        move |_| errors.output_fault.store(true, Relaxed),
        None,
    )
    .map_err(|_| "Cannot open speaker output.".into())
}
fn device(input: bool, name: &str) -> Option<Device> {
    let host = cpal::default_host();
    if !name.is_empty() {
        let devices = if input {
            host.input_devices()
        } else {
            host.output_devices()
        }
        .ok()?;
        return devices
            .into_iter()
            .find(|d| d.name().as_deref() == Ok(name));
    }
    if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
}
pub fn names(input: bool) -> Vec<String> {
    let host = cpal::default_host();
    let devices = if input {
        host.input_devices()
    } else {
        host.output_devices()
    };
    devices
        .into_iter()
        .flatten()
        .filter_map(|d| d.name().ok())
        .filter(|s| !s.is_empty())
        .collect()
}
macro_rules! stream {
    ($method:ident,$dev:ident,$cfg:ident,$($arg:expr),*)=>{
        match $cfg.sample_format() {
            SampleFormat::F32=>$method::<f32>(&$dev,&$cfg.config(),$($arg),*),
            SampleFormat::I16=>$method::<i16>(&$dev,&$cfg.config(),$($arg),*),
            SampleFormat::U16=>$method::<u16>(&$dev,&$cfg.config(),$($arg),*),
            SampleFormat::I32=>$method::<i32>(&$dev,&$cfg.config(),$($arg),*),
            SampleFormat::F64=>$method::<f64>(&$dev,&$cfg.config(),$($arg),*),
            _=>Err("The selected audio format is unsupported.".into())
        }
    }
}
pub fn input(controls: Arc<Controls>, tx: Sender<Block>, name: &str) -> Result<Stream, String> {
    let dev = device(true, name).ok_or("No input device selected.")?;
    let cfg = dev
        .default_input_config()
        .map_err(|_| "Check microphone permission.")?;
    let mic = stream!(listen, dev, cfg, controls, tx)?;
    mic.play().map_err(|_| "Unable to start the microphone.")?;
    Ok(mic)
}
pub fn output(controls: Arc<Controls>, name: &str) -> Result<Stream, String> {
    let dev = device(false, name).ok_or("No output device found.")?;
    let cfg = dev
        .default_output_config()
        .map_err(|_| "No speaker configuration.")?;
    let speaker = stream!(play, dev, cfg, controls)?;
    speaker
        .play()
        .map_err(|_| "Unable to start audio output.")?;
    Ok(speaker)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resamples_and_mixes() {
        for rate in [16_000, 44_100, 48_000, 96_000] {
            let (tx, mut rx) = tokio::sync::mpsc::channel(55);
            let mut capture = Capture::new(tx);
            for _ in 0..rate {
                capture.sample(0.1, rate)
            }
            assert!((49..=50).contains(&rx.len()));
            let mut mix = Mixer::default();
            while let Ok(frame) = rx.try_recv() {
                mix.push(1, &frame);
                mix.push(2, &frame);
            }
            assert!(mix.peers[&1].buf.len() <= 10 * FRAME);
            for _ in 0..12 {
                mix.sample(rate);
            }
            assert!((mix.sample(rate) - 0.2).abs() < 0.001);
            mix.clear();
            assert_eq!(mix.sample(rate), 0.);
        }
    }
    #[test]
    fn deafen_stops_mic_and_playback() {
        let c = Controls::default();
        c.deaf.store(true, Relaxed);
        assert!(c.silent());
        c.enqueue(1, &[0.2; FRAME]);
        assert!(c.mixer.lock().unwrap().peers.is_empty());
    }
}

#[test]
fn private_capture_mutes_the_call_and_never_implicitly_unmutes_it() {
    let controls = Arc::new(Controls::default());
    controls.hold(true);
    let first = controls.private_input();
    let second = controls.private_input();
    assert!(controls.silent() && controls.private() && !controls.held());
    drop(first);
    assert!(controls.private());
    drop(second);
    assert!(!controls.private() && controls.silent() && controls.mute.load(Relaxed));
}

#[test]
fn local_audio_pauses_seeks_replays_and_clears_without_a_call() {
    let mut mix = Mixer {
        local: Some(LocalFile {
            samples: vec![0.1, 0.2, 0.3, 0.4],
            position: 0,
            playing: true,
        }),
        ..Default::default()
    };
    assert_eq!(mix.tick(), 0.1);
    mix.local.as_mut().unwrap().play_pause();
    assert_eq!(mix.tick(), 0.);
    assert_eq!(mix.local.as_ref().unwrap().position, 1);
    mix.local.as_mut().unwrap().seek(0.5);
    mix.local.as_mut().unwrap().play_pause();
    assert_eq!(mix.tick(), 0.3);
    assert_eq!(mix.tick(), 0.4);
    assert!(!mix.local.as_ref().unwrap().playing);
    mix.local.as_mut().unwrap().play_pause();
    assert_eq!(mix.tick(), 0.1);
    mix.clear();
    assert!(mix.local.is_none() && mix.peers.is_empty());
    assert_eq!(mix.tick(), 0.);
}
