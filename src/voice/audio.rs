//! Physical devices run at their native rate. Network audio is 48 kHz mono.
//! The callbacks never wait on the network. Overflow drops old playback data.
#[cfg(test)]
mod bench;
mod discovery;
mod shared;
use super::{
    devices::{Pulse, Recovery, Side},
    levels::{Level, Levels},
    mix::{Balance, Playback, Sound, Speech},
};
use cpal::{
    traits::{DeviceTrait, StreamTrait},
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
};
pub use discovery::names;
pub(super) use discovery::{device, resolve};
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
    #[cfg(test)]
    pub(crate) simulated_mic: Mutex<Option<VecDeque<Block>>>,
    pub(super) words: super::words::Tap,
    pub(super) recovery: Recovery,
    pub(super) reminder: super::muted::Reminder,
    pub(super) speech: Speech,
    pub(super) attenuation: super::attenuation::Signal,
    pub attenuation_unavailable: AtomicBool,
    pub mute: AtomicBool,
    pub(crate) push_mute: super::push_mute::Gate,
    private_inputs: AtomicUsize,
    pub deaf: AtomicBool,
    pub stop: AtomicBool,
    pub mic_fault: AtomicBool,
    pub output_fault: AtomicBool,
    pub level: AtomicU32,
    /// The same post-processing signal sent to Haven for the local talk ring.
    pub speaking: AtomicBool,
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
    pub(super) fn set_input(&self, settings: super::process::Input) {
        *self.input.lock().unwrap() = settings;
        let mut mixer = self.mixer.lock().unwrap();
        if settings.echo_cancel {
            mixer.echo.get_or_insert_with(super::echo::History::new);
        } else {
            mixer.echo = None;
        }
    }
    pub(super) fn configure(&self, prefs: Playback) {
        self.recovery
            .deafen
            .store(prefs.deafen_on_disconnect, Relaxed);
        self.speech.configure(prefs.duck_soundboard);
        if self.attenuation.configure(prefs) {
            self.attenuation_unavailable.store(false, Relaxed);
            self.recovery.wake();
        }
        let mut mixer = self.mixer.lock().unwrap();
        if mixer.auto_balance != prefs.auto_balance {
            mixer.auto_balance = prefs.auto_balance;
            for p in mixer.peers.values_mut() {
                p.balance = Balance::default();
            }
        }
    }
    pub fn monitor_sound(&self, samples: impl Into<super::ClipAudio>) {
        let sound = self.speech.sound(samples);
        self.mixer.lock().unwrap().board = Some(sound);
    }
    pub fn private_input(self: &Arc<Self>) -> PrivateInput {
        self.private_inputs
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.mute.store(true, Relaxed);
        self.recovery.wake();
        self.hold(false);
        PrivateInput(self.clone())
    }
    pub fn private(&self) -> bool {
        self.private_inputs
            .load(std::sync::atomic::Ordering::SeqCst)
            > 0
    }
    pub fn hold(&self, down: bool) {
        let mut held = self.push_at.lock().unwrap();
        if !down && held.is_some() {
            self.words.reset();
        }
        *held = down.then(std::time::Instant::now)
    }
    pub fn held(&self) -> bool {
        self.push_at
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed().as_millis() < 280)
    }
    pub fn silent(&self) -> bool {
        self.mute.load(Relaxed)
            || self.push_mute.held()
            || self.private()
            || self.deaf.load(Relaxed)
            || self.unavailable()
            || self.stop.load(Relaxed)
    }
    pub fn enqueue(&self, id: i64, data: &[f32]) {
        self.receive(id, data, super::mix::rms(data))
    }
    pub(super) fn receive(&self, id: i64, data: &[f32], level: f32) {
        if self.deaf.load(Relaxed) || self.stop.load(Relaxed) || self.output_fault.load(Relaxed) {
            return;
        }
        if let Ok(mut mixer) = self.mixer.lock() {
            // Deafen may have cleared playback while we waited for the callback.
            if !self.deaf.load(Relaxed)
                && !self.stop.load(Relaxed)
                && !self.output_fault.load(Relaxed)
                && mixer.push_level(id, data, level)
            {
                self.speech.heard(level, data.len());
                #[cfg(any(target_os = "windows", target_os = "linux", test))]
                if self.volume.load(Relaxed) > 0 && !data.is_empty() {
                    self.attenuation.heard(level);
                }
            }
        }
    }
}
#[derive(Default)]
struct Playout {
    buf: VecDeque<f32>,
    ready: bool,
    level: Level,
    balance: Balance,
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
    auto_balance: bool,
    pub(super) echo: Option<super::echo::History>,
    // A browser can send a second Opus track for a shared game. Keep the
    // selection over a device restart, never the buffered sound.
    pub(super) shared: shared::Streams,
    pub(super) board: Option<Sound>,
    pub(super) history: Option<super::replay::History>,
    pub local: Option<LocalFile>,
    /// A file explicitly picked by the listener. Never added to capture, the
    /// soundboard or the rolling clip buffer.
    pub listening: Option<(LocalFile, f32)>,
    pub(crate) output_epoch: u64,
    pub preview: VecDeque<f32>,
    peers: HashMap<i64, Playout>,
    pub(super) levels: Levels,
    phase: u64,
    output_rate: u32,
    prev: f32,
    next: f32,
}
impl Mixer {
    // A same-device restart discards stale packets and sample history,
    // keeping the user's active clip buffer and local listening session.
    pub(super) fn flush_playout(&mut self) {
        self.peers.clear();
        self.shared.flush();
        if let Some(history) = &mut self.echo {
            history.clear();
        }
        self.preview.clear();
        self.prev = 0.;
        self.next = 0.;
        self.phase = 0;
    }
    pub fn clear(&mut self) {
        self.flush_playout();
        self.history = None;
        self.board = None;
        self.local = None;
        self.listening = None;
        self.output_epoch = self.output_epoch.wrapping_add(1);
    }
    pub fn level(&self, id: i64) -> Level {
        self.peers
            .get(&id)
            .map(|p| p.level)
            .unwrap_or_else(|| self.levels.get(id))
    }
    pub(super) fn set_level(&mut self, id: i64, mut level: Level) {
        level.volume = level.volume.min(200);
        self.levels.set(id, level);
        self.shared.set_level(id, level);
        if let Some(peer) = self.peers.get_mut(&id) {
            // Never play old buffered speech on unmute.
            if peer.level.silent() != level.silent() {
                peer.buf.clear();
                peer.ready = false;
                peer.balance = Balance::default();
            }
            peer.level = level;
        }
    }
    pub fn remove(&mut self, id: i64) {
        self.peers.remove(&id);
        self.shared.remove(id);
    }
    pub(super) fn can_wait(&self, id: i64) -> bool {
        // Keep 4 ms of callback margin above the 12 ms reorder window.
        self.peers
            .get(&id)
            .is_none_or(|p| !p.ready || p.buf.len() >= 16 * RATE as usize / 1000)
    }
    #[cfg(test)]
    fn push(&mut self, id: i64, data: &[f32]) {
        self.push_level(id, data, super::mix::rms(data));
    }
    fn push_level(&mut self, id: i64, data: &[f32], level: f32) -> bool {
        let p = self.peers.entry(id).or_insert_with(|| Playout {
            level: self.levels.get(id),
            ..Default::default()
        });
        if p.level.silent() {
            return false;
        }
        if self.auto_balance {
            p.balance.observe(level, data.len());
        }
        p.buf.extend(data.iter().copied());
        // Cap the jitter buffer at 200 ms, returning to an 80 ms cushion on overflow.
        if p.buf.len() > FRAME * 10 {
            p.buf.drain(..p.buf.len() - FRAME * 4);
        }
        if p.buf.len() >= FRAME * 2 {
            p.ready = true
        }
        true
    }
    #[cfg(test)]
    pub(crate) fn loopback_samples(&self) -> Vec<f32> {
        self.peers
            .values()
            .flat_map(|p| p.buf.iter().copied())
            .collect()
    }
    #[cfg(test)]
    pub(crate) fn drain_loopback(&mut self, out: &mut Vec<f32>) {
        for peer in self.peers.values_mut() {
            out.extend(peer.buf.drain(..));
        }
    }
    /// Mix contiguous spans so the speaker callback only visits the peer
    /// map once per block. Handles a wrapped VecDeque without making a copy.
    #[cfg(test)]
    fn mix_into(&mut self, pcm: &mut [f32]) {
        self.mix_playout(pcm, true)
    }
    fn mix_playout(&mut self, pcm: &mut [f32], audible: bool) {
        if let Some(track) = &mut self.local {
            for x in pcm {
                *x = track.sample()
            }
            return;
        }
        pcm.fill(0.);
        let mut first_peer = true;
        for peer in self.peers.values_mut().filter(|p| p.ready) {
            let n = pcm.len().min(peer.buf.len());
            let gain = peer.level.gain() * peer.balance.gain;
            if gain > 0. && n > 0 {
                let (front, back) = peer.buf.as_slices();
                let first = front.len().min(n);
                let mix = |out: &mut [f32], input: &[f32]| {
                    if first_peer && gain == 1. {
                        out.copy_from_slice(input);
                        return;
                    }
                    let (dest, tail) = out.as_chunks_mut::<4>();
                    let (src, rest) = input.as_chunks::<4>();
                    for (d, s) in dest.iter_mut().zip(src) {
                        d[0] += gain * s[0];
                        d[1] += gain * s[1];
                        d[2] += gain * s[2];
                        d[3] += gain * s[3];
                    }
                    for (dest, sample) in tail.iter_mut().zip(rest) {
                        *dest += gain * sample;
                    }
                };
                mix(&mut pcm[..first], &front[..first]);
                if first < n {
                    mix(&mut pcm[first..n], &back[..n - first]);
                }
                first_peer = false;
            }
            peer.buf.drain(..n);
            peer.ready = n == pcm.len();
        }
        if let Some(buffer) = &mut self.history {
            buffer.push(pcm, audible);
        }
        self.shared.mix(pcm);
        if let Some((file, gain)) = &mut self.listening {
            for out in pcm.iter_mut() {
                *out += file.sample() * *gain;
            }
        }
        Sound::mix(&mut self.board, pcm);
        let count = self.preview.len().min(pcm.len());
        for (dest, sample) in pcm.iter_mut().zip(self.preview.drain(..count)) {
            *dest += sample;
        }
    }
    fn render<T: SizedSample + FromSample<f32>>(
        &mut self,
        data: &mut [T],
        channels: usize,
        rate: u32,
        gain: f32,
    ) {
        if self.output_rate != rate {
            self.phase = 0;
            self.output_rate = rate;
            self.prev = 0.;
            self.next = 0.;
        }
        let mut block = [0_f32; FRAME];
        let frames = (FRAME as u64 * rate as u64 / RATE as u64) as usize;
        if frames == 0 || channels == 0 {
            return;
        }
        let convert = |x: f32| T::from_sample((x * gain).clamp(-1., 1.));
        for chunk in data.chunks_mut(frames * channels) {
            let count = chunk.len() / channels;
            if rate == RATE {
                self.mix_playout(&mut block[..count], gain > 0.);
                if let Some(reference) = &mut self.echo {
                    reference.push(&block[..count], gain);
                }
                if channels == 2 {
                    for (frame, &x) in chunk.as_chunks_mut::<2>().0.iter_mut().zip(&block) {
                        *frame = [convert(self.next); 2];
                        self.next = x;
                    }
                } else {
                    for (frame, &x) in chunk.chunks_exact_mut(channels).zip(&block) {
                        frame.fill(convert(self.next));
                        self.next = x;
                    }
                }
                continue;
            }
            // Use the exact ratio to avoid fractional drift across callbacks.
            // Pull only the input samples needed for this output buffer.
            let n = (self.phase + count as u64 * RATE as u64) / rate as u64;
            self.mix_playout(&mut block[..n as usize], gain > 0.);
            if let Some(reference) = &mut self.echo {
                reference.push(&block[..n as usize], gain);
            }
            let mut i = 0;
            let scale = (rate as f32).recip();
            for frame in chunk.chunks_exact_mut(channels) {
                self.phase += RATE as u64;
                while self.phase >= rate as u64 {
                    self.prev = self.next;
                    self.next = block[i];
                    i += 1;
                    self.phase -= rate as u64;
                }
                let fraction = self.phase as f32 * scale;
                frame.fill(convert(self.prev + (self.next - self.prev) * fraction));
            }
        }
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
    fn reset(&mut self) {
        if self.pos != 0 || self.last != 0. || self.phase != 0. {
            self.buf.fill(0.);
            self.pos = 0;
            self.phase = 0.;
            self.last = 0.;
        }
    }

    fn write<T: SizedSample>(&mut self, data: &[T], channels: usize, rate: u32)
    where
        f32: FromSample<T>,
    {
        if rate == RATE && self.phase == 0. {
            match channels {
                1 => return self.native(data.as_chunks::<1>().0),
                2 => return self.native(data.as_chunks::<2>().0),
                _ => {}
            }
        }
        for frame in data.chunks_exact(channels) {
            let mono = frame.iter().map(|x| f32::from_sample(*x)).sum::<f32>() / channels as f32;
            self.sample(mono.clamp(-1., 1.), rate);
        }
    }

    // At 48 kHz the interpolator always emits the previous sample. Preserve
    // that one-sample delay across both hardware and network block boundaries
    // while converting contiguous spans with a fixed channel count.
    fn native<T: SizedSample, const N: usize>(&mut self, mut frames: &[[T; N]])
    where
        f32: FromSample<T>,
    {
        let mono = |frame: &[T; N]| {
            let sum = frame.iter().map(|x| f32::from_sample(*x)).sum::<f32>();
            (sum / N as f32).clamp(-1., 1.)
        };
        while !frames.is_empty() {
            let n = frames.len().min(FRAME - self.pos);
            let (part, rest) = frames.split_at(n);
            let out = &mut self.buf[self.pos..self.pos + n];
            out[0] = self.last;
            for (sample, frame) in out[1..].iter_mut().zip(part) {
                *sample = mono(frame);
            }
            self.last = mono(&part[n - 1]);
            self.pos += n;
            if self.pos == FRAME {
                let _ = self.tx.try_send(self.buf);
                self.pos = 0;
            }
            frames = rest;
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
// Decide once per callback. A partial frame must never cross a mute,
// device-test or PTT boundary. In particular the local detector never
// writes to the queue consumed by Opus, even during a rapid unmute.
fn capture_route<'a>(
    controls: &Controls,
    input: &'a mut Capture,
    local: Option<&'a mut Capture>,
) -> Option<&'a mut Capture> {
    if controls.silent() {
        input.reset();
        if controls.checking_mute() {
            return local;
        }
        if let Some(check) = local {
            check.reset();
        }
        return None;
    }
    if let Some(check) = local {
        check.reset();
    }
    if controls.push_mode.load(Relaxed)
        && !controls
            .push_at
            .try_lock()
            .is_ok_and(|time| time.is_some_and(|t| t.elapsed().as_millis() < 280))
    {
        input.reset();
        return None;
    }
    Some(input)
}

fn listen<T>(
    dev: &Device,
    cfg: &StreamConfig,
    controls: Arc<Controls>,
    tx: Sender<Block>,
    pulse: Option<Arc<Pulse>>,
) -> Result<Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let n = cfg.channels as usize;
    let rate = cfg.sample_rate.0;
    let errors = controls.clone();
    let watch = pulse.clone();
    let mut input = Capture::new(tx);
    let mut local = controls.reminder.sender().map(Capture::new);
    dev.build_input_stream(
        cfg,
        move |data: &[T], _| {
            if pulse.as_ref().is_some_and(|p| !p.capture(&controls)) {
                return;
            }
            let Some(route) = capture_route(&controls, &mut input, local.as_mut()) else {
                return;
            };
            route.write(data, n, rate);
        },
        move |_| match &watch {
            Some(pulse) => pulse.fail(&errors, Side::Mic),
            None => errors.mic_fault.store(true, Relaxed),
        },
        None,
    )
    .map_err(|_| "Microphone unavailable. Check device permissions.".into())
}
pub(super) fn render_output<T: SizedSample + FromSample<f32>>(
    controls: &Controls,
    pulse: Option<&Pulse>,
    data: &mut [T],
    channels: usize,
    rate: u32,
) {
    data.fill(T::EQUILIBRIUM);
    if pulse.is_some_and(|p| !p.beat())
        || controls.output_fault.load(Relaxed)
        || controls.deaf.load(Relaxed)
        || controls.stop.load(Relaxed)
    {
        return;
    }
    let Ok(mut mixer) = controls.mixer.try_lock() else {
        return;
    };
    let gain = controls.volume.load(Relaxed) as f32 * 0.01;
    mixer.render(data, channels, rate, gain);
}
fn play<T: SizedSample + FromSample<f32>>(
    dev: &Device,
    cfg: &StreamConfig,
    controls: Arc<Controls>,
    pulse: Option<Arc<Pulse>>,
) -> Result<Stream, String> {
    let n = cfg.channels as usize;
    let rate = cfg.sample_rate.0;
    let errors = controls.clone();
    let watch = pulse.clone();
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], _| render_output(&controls, pulse.as_deref(), data, n, rate),
        move |_| match &watch {
            Some(pulse) => pulse.fail(&errors, Side::Output),
            None => errors.output_fault.store(true, Relaxed),
        },
        None,
    )
    .map_err(|_| "Cannot open speaker output.".into())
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
    open_input(controls, tx, dev, None)
}
pub(super) fn open_input(
    controls: Arc<Controls>,
    tx: Sender<Block>,
    dev: Device,
    pulse: Option<Arc<Pulse>>,
) -> Result<Stream, String> {
    let cfg = dev
        .default_input_config()
        .map_err(|_| "Check microphone permission.")?;
    let mic = stream!(listen, dev, cfg, controls, tx, pulse)?;
    mic.play().map_err(|_| "Unable to start the microphone.")?;
    Ok(mic)
}
pub fn output(controls: Arc<Controls>, name: &str) -> Result<Stream, String> {
    let dev = device(false, name).ok_or("No output device found.")?;
    open_output(controls, dev, None)
}
pub(super) fn open_output(
    controls: Arc<Controls>,
    dev: Device,
    pulse: Option<Arc<Pulse>>,
) -> Result<Stream, String> {
    let cfg = dev
        .default_output_config()
        .map_err(|_| "No speaker configuration.")?;
    let speaker = stream!(play, dev, cfg, controls, pulse)?;
    speaker
        .play()
        .map_err(|_| "Unable to start audio output.")?;
    Ok(speaker)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_listening_does_not_replace_callers_or_appear_in_call_clips() {
        let ctrl = Controls::default();
        ctrl.enable_clips(true);
        {
            let mut mixer = ctrl.mixer.lock().unwrap();
            mixer.push(1, &[0.125; FRAME * 4]);
            mixer.listening = Some((
                LocalFile {
                    samples: vec![0.5; FRAME * 4],
                    position: 0,
                    playing: true,
                },
                0.25,
            ));
            let mut out = [0.; FRAME * 3];
            mixer.render(&mut out, 1, RATE, 1.);
            assert!((out[1] - 0.25_f32).abs() < 0.001);
            assert!(mixer.board.is_none() && mixer.preview.is_empty());
        }
        let cut = ctrl.recent_audio().unwrap();
        assert!((cut[10] - 0.125_f32).abs() < 0.001);
        ctrl.mixer.lock().unwrap().clear();
        assert!(ctrl.mixer.lock().unwrap().listening.is_none());
    }
    #[test]
    fn call_clip_is_only_audible_peers_after_personal_settings() {
        let ctrl = Controls::default();
        ctrl.enable_clips(true);
        {
            let mut m = ctrl.mixer.lock().unwrap();
            m.set_level(
                1,
                Level {
                    volume: 50,
                    muted: false,
                },
            );
            m.set_level(
                2,
                Level {
                    volume: 100,
                    muted: true,
                },
            );
            m.push(1, &[0.4; FRAME * 4]);
            m.push(2, &[0.8; FRAME * 4]);
            m.preview.extend([0.5; FRAME * 4]);
            let mut out = [0.; FRAME * 3];
            m.render(&mut out, 1, RATE, 1.);
            assert!((out[1] - 0.7_f32).abs() < 0.001);
            m.render(&mut out[..FRAME], 1, RATE, 0.);
        }
        let cut = ctrl.recent_audio().unwrap();
        assert_eq!(cut.len(), FRAME * 4);
        assert!(cut[..FRAME * 3].iter().all(|x| (*x - 0.2).abs() < 0.001));
        assert!(cut[FRAME * 3..].iter().all(|x| *x == 0.));
    }
    #[test]
    fn muted_samples_and_partial_frames_cannot_reach_the_call() {
        let c = Controls::default();
        let (call, mut sent) = tokio::sync::mpsc::channel(3);
        let (probe, mut observed) = tokio::sync::mpsc::channel(3);
        let mut input = Capture::new(call);
        let mut local = Capture::new(probe);
        c.configure_reminder(true);
        let mut feed = |x, n| {
            let Some(capture) = capture_route(&c, &mut input, Some(&mut local)) else {
                return;
            };
            capture.write(&vec![x; n], 1, RATE);
        };
        feed(0.5, FRAME - 1);
        c.mute.store(true, Relaxed);
        feed(0.94, FRAME + 7);
        assert!(observed.try_recv().unwrap()[1] > 0.9);
        assert!(sent.try_recv().is_err());
        c.mute.store(false, Relaxed);
        feed(0., FRAME);
        assert_eq!(sent.try_recv().unwrap(), [0.; FRAME]);
        c.mute.store(true, Relaxed);
        c.deaf.store(true, Relaxed);
        feed(0.8, FRAME);
        c.deaf.store(false, Relaxed);
        c.configure_reminder(false);
        feed(0.8, FRAME);
        assert!(observed.try_recv().is_err() && sent.try_recv().is_err());
    }

    #[test]
    fn native_capture_matches_interpolation_across_odd_callback_lengths() {
        for channels in [1, 2, 4] {
            for rate in [44_100, RATE] {
                let (tx, mut actual) = tokio::sync::mpsc::channel(16);
                let (reference, mut expected) = tokio::sync::mpsc::channel(16);
                let mut fast = Capture::new(tx);
                let mut slow = Capture::new(reference);
                for count in [0, 1, 14, 128, 511, 1311, 1, 1920, 137] {
                    let pcm = (0..count * channels)
                        .map(|i| 1.4 * (i as f32 * 0.07).sin())
                        .collect::<Vec<_>>();
                    fast.write(&pcm, channels, rate);
                    for frame in pcm.chunks_exact(channels) {
                        let mono = frame.iter().sum::<f32>() / channels as f32;
                        slow.sample(mono.clamp(-1., 1.), rate);
                    }
                    assert_eq!(
                        (fast.pos, fast.phase, fast.last),
                        (slow.pos, slow.phase, slow.last)
                    );
                    assert_eq!(fast.buf, slow.buf);
                    while let Ok(block) = expected.try_recv() {
                        assert_eq!(actual.try_recv().unwrap(), block);
                    }
                    assert!(actual.try_recv().is_err());
                }
            }
        }
    }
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
            let mut data = [0_f32; 26];
            mix.render(&mut data, 2, rate, 1.);
            assert!((data[24] - 0.2).abs() < 0.001);
            assert_eq!(data[24], data[25]);
            mix.clear();
            mix.render(&mut data, 2, rate, 1.);
            assert_eq!(data, [0.; 26]);
        }
    }
    #[test]
    fn exact_playback_duration_and_interpolation_across_irregular_callbacks() {
        let source: Vec<f32> = (0..6 * FRAME)
            .map(|i| (i as f32 * 0.08).sin() * 0.95)
            .collect();
        for rate in [8000, 16_000, 22050, 44_100, 48_000, 88_200, 96_000, 192_000] {
            let mut mix = Mixer::default();
            mix.push(1, &source);
            mix.set_level(
                1,
                Level {
                    volume: 150,
                    muted: false,
                },
            );
            let frames = source.len() * rate as usize / RATE as usize;
            let mut buf = vec![0_f32; 2 * frames];
            let mut offset = 0;
            for n in [1, 7, 103, 513, 2049, 511, 1, 200, frames] {
                let end = (offset + n * 2).min(buf.len());
                mix.render(&mut buf[offset..end], 2, rate, 0.9);
                offset = end;
            }
            for (i, pair) in buf.as_chunks::<2>().0.iter().enumerate() {
                assert_eq!(pair[0], pair[1]);
                let clock = (i + 1) * RATE as usize;
                let index = clock / rate as usize;
                let fraction = (clock % rate as usize) as f32 / rate as f32;
                let value = |n| index.checked_sub(n).map_or(0., |j| source[j]);
                let expected =
                    ((value(2) * (1. - fraction) + value(1) * fraction) * 1.35).clamp(-1., 1.);
                assert!((pair[0] - expected).abs() < 1e-6, "rate {rate}, frame {i}");
            }
            assert!(mix.peers[&1].buf.is_empty());
            assert_eq!(mix.phase, 0);
        }
    }

    #[test]
    fn queue_wrap_volume_zero_and_output_changes_do_not_replay_old_sound() {
        let mut mix = Mixer::default();
        let input: Vec<f32> = (0..FRAME * 4).map(|i| i as f32 / 10000.).collect();
        mix.push(1, &input[..2 * FRAME]);
        mix.mix_into(&mut [0.; 1500]);
        assert!(!mix.can_wait(1));
        mix.push(1, &input[2 * FRAME..3 * FRAME]);
        assert!(mix.can_wait(1));
        mix.push(2, &[0.8; FRAME * 2]);
        mix.set_level(
            2,
            Level {
                volume: 0,
                muted: false,
            },
        );
        let mut out = [0.; 1000];
        mix.mix_into(&mut out);
        assert_eq!(&out[..], &input[1500..2500]);
        assert!(mix.peers[&2].buf.is_empty());
        mix.push(2, &[0.8; FRAME * 2]);
        assert!(mix.peers[&2].buf.is_empty());
        mix.set_level(2, Level::default());
        let mut unmuted = [0_f32; 8];
        mix.mix_into(&mut unmuted);
        assert_eq!(unmuted, &input[2500..2508]);
        mix.set_level(
            2,
            Level {
                muted: true,
                ..Level::default()
            },
        );
        mix.preview.extend([0.5; 3]);
        mix.set_level(
            1,
            Level {
                volume: 55,
                muted: false,
            },
        );
        mix.render(&mut out[..2], 1, 44_100, 1.);
        mix.clear();
        assert_eq!(mix.level(1).volume, 55);
        assert!(mix.level(2).silent());
        mix.render(&mut out, 1, 48_000, 1.);
        assert!(out.iter().all(|&x| x == 0.));
        mix.push(1, &[1.; FRAME * 2]);
        mix.render(&mut out, 1, 48_000, 1.);
        assert_eq!(out[0], 0.);
        assert!((out[5] - 0.55).abs() < 1e-6);
        mix.render(&mut out, 1, 96_000, 1.);
        assert_eq!(out[0], 0.);
        assert!((out[5] - 0.55).abs() < 1e-6);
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
    fn tick(mix: &mut Mixer) -> f32 {
        let mut sample = [0_f32; 1];
        mix.mix_into(&mut sample);
        sample[0]
    }
    let mut mix = Mixer {
        local: Some(LocalFile {
            samples: vec![0.1, 0.2, 0.3, 0.4],
            position: 0,
            playing: true,
        }),
        ..Default::default()
    };
    assert_eq!(tick(&mut mix), 0.1);
    mix.local.as_mut().unwrap().play_pause();
    assert_eq!(tick(&mut mix), 0.);
    assert_eq!(mix.local.as_ref().unwrap().position, 1);
    mix.local.as_mut().unwrap().seek(0.5);
    mix.local.as_mut().unwrap().play_pause();
    assert_eq!(tick(&mut mix), 0.3);
    assert_eq!(tick(&mut mix), 0.4);
    assert!(!mix.local.as_ref().unwrap().playing);
    mix.local.as_mut().unwrap().play_pause();
    assert_eq!(tick(&mut mix), 0.1);
    mix.clear();
    assert!(mix.local.is_none() && mix.peers.is_empty());
    assert_eq!(tick(&mut mix), 0.);
}

#[test]
#[ignore = "manual playout benchmark with synthetic samples"]
fn bench_mixer() {
    for count in [2, 12] {
        let controls = Controls::default();
        let pcm: Block = std::array::from_fn(|n| (n as f32 * 0.09).sin() * 0.035);
        let mut output = [0.; FRAME * 2];
        let mut times = vec![];
        for i in 0..310 {
            let start = std::time::Instant::now();
            for id in 1..=count {
                controls.enqueue(id, &pcm);
            }
            controls
                .mixer
                .lock()
                .unwrap()
                .render(&mut output, 2, RATE, 1.);
            std::hint::black_box(&output);
            if i >= 10 {
                times.push(start.elapsed().as_secs_f64() * 1000.);
            }
        }
        times.sort_by(f64::total_cmp);
        eprintln!(
            "playout peers={count} median_ms={:.4} p95_ms={:.4}",
            times[150], times[284]
        );
    }
}

#[test]
fn balancing_is_optional_and_never_revives_a_muted_participant() {
    use super::Devices;
    let mut saved: Devices = serde_json::from_str(r#"{"listen_only":true}"#).unwrap();
    assert!(
        !saved.playback.auto_balance
            && saved.playback.duck_soundboard
            && !saved.playback.deafen_on_disconnect
    );
    assert!(saved.join_muted);
    let c = Controls::default();
    c.configure(saved.playback);
    c.enqueue(1, &[0.02; FRAME]);
    assert_eq!(c.mixer.lock().unwrap().peers[&1].balance.gain, 1.);
    saved.playback.auto_balance = true;
    let read: Devices = serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
    c.configure(read.playback);
    c.mixer.lock().unwrap().set_level(
        2,
        Level {
            muted: false,
            volume: 52,
        },
    );
    c.mixer.lock().unwrap().set_level(
        3,
        Level {
            muted: true,
            volume: 100,
        },
    );
    for _ in 0..120 {
        for (id, level) in [(1, 0.02), (2, 0.45), (3, 0.8), (4, 0.001)] {
            c.enqueue(id, &[level; FRAME]);
        }
    }
    let m = c.mixer.lock().unwrap();
    assert!((1.9..=2.).contains(&m.peers[&1].balance.gain));
    assert!((0.349..0.4).contains(&m.peers[&2].balance.gain));
    assert_eq!(m.peers[&2].level.volume, 52);
    assert!(m.peers[&3].buf.is_empty());
    assert_eq!(m.peers[&4].balance.gain, 1.);
    drop(m);
    c.configure(Playback::default());
    assert!(c
        .mixer
        .lock()
        .unwrap()
        .peers
        .values()
        .all(|p| p.balance.gain == 1.));
    let mut hold = 0;
    c.speech.clear();
    c.enqueue(3, &[0.5; FRAME]);
    c.speech.tick(0., &mut hold);
    assert_eq!(hold, 0);
    c.enqueue(2, &[0.45; FRAME]);
    c.speech.tick(0., &mut hold);
    assert!(hold > 0);
}
