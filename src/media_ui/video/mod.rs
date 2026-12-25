//! Explicit playback of one uploaded movie. No link expansion, autoplay,
//! shared cache or browser. A bounded decoder lives only as long as the view.
use super::*;
use crate::voice::audio::{Controls, LocalFile, RATE};
use container::Format;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
mod container;
mod ffmpeg;
#[cfg(any(target_os = "macos", windows))]
mod native;
#[cfg(test)]
mod tests;
pub(super) mod ui;

const UNSUPPORTED: &str =
    "Can’t open this movie. Try a self-contained MP4 up to five minutes long, or save a copy.";
const BAD_FRAME: &str = "This video stopped decoding. You can still save the file.";
static DECODING: AtomicBool = AtomicBool::new(false);
struct Session;
impl Session {
    fn start() -> Result<Self, &'static str> {
        DECODING
            .compare_exchange(false, true, Relaxed, Relaxed)
            .map_err(|_| "A previous video is still closing. Try again shortly.")?;
        Ok(Self)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        DECODING.store(false, Relaxed);
    }
}

#[derive(Clone, Copy)]
struct Info {
    size: [usize; 2],
    duration: f64,
}
impl Info {
    fn validate(&self) -> Result<(), &'static str> {
        if self.size[0] == 0
            || self.size[1] == 0
            || self.size[0] > 1280
            || self.size[1] > 720
            || !self.duration.is_finite()
            || self.duration <= 0.
            || self.duration > 300.
        {
            return Err(UNSUPPORTED);
        }
        Ok(())
    }
    fn pixels(&self) -> Vec<C> {
        vec![C::BLACK; self.size[0] * self.size[1]]
    }
}
struct Frame {
    at: f64,
    pixels: Vec<C>,
}
enum Decoder {
    #[cfg(any(target_os = "macos", windows))]
    System(native::Native),
    Tool(ffmpeg::Decoder),
}
impl Decoder {
    fn open(data: Arc<Vec<u8>>) -> Result<Self, &'static str> {
        let format = container::identify(&data)?;
        #[cfg(any(target_os = "macos", windows))]
        if format == Format::Mp4 {
            return native::Native::open(&data).map(Self::System);
        }
        ffmpeg::Decoder::open(data, format).map(Self::Tool)
    }
    fn info(&self) -> Info {
        match self {
            #[cfg(any(target_os = "macos", windows))]
            Self::System(s) => s.info,
            Self::Tool(s) => s.info,
        }
    }
    fn seek(&mut self, at: f64) -> Result<(), &'static str> {
        match self {
            #[cfg(any(target_os = "macos", windows))]
            Self::System(s) => s.seek(at),
            Self::Tool(s) => s.seek(at),
        }
    }
    fn next(&mut self) -> Result<Option<Frame>, &'static str> {
        match self {
            #[cfg(any(target_os = "macos", windows))]
            Self::System(s) => s.next(),
            Self::Tool(s) => s.next(),
        }
    }
}
enum Update {
    Ready(Info, bool),
    Image(u64, Frame),
    End(u64),
    Failed(&'static str),
}
#[derive(Clone, Copy)]
struct Seek {
    id: u64,
    at: f64,
}
struct Job {
    events: SyncSender<Update>,
    seeks: Receiver<Seek>,
    wake: eg::Context,
    audio: Arc<Controls>,
    output: String,
    speaker: Arc<Mutex<Option<std::thread::Thread>>>,
}
impl Job {
    fn send(&self, update: Update) -> bool {
        if self.audio.stop.load(Relaxed) || self.events.send(update).is_err() {
            return false;
        }
        self.wake.request_repaint();
        true
    }
    fn start_audio(&self, samples: Vec<f32>) {
        self.audio.mixer.lock().unwrap().local = Some(LocalFile {
            samples,
            position: 0,
            playing: false,
        });
        #[cfg(not(test))]
        {
            let audio = self.audio.clone();
            let output = self.output.clone();
            let thread = std::thread::spawn(move || {
                if crate::notes::pump(&audio, &output).is_err() {
                    audio.output_fault.store(true, Relaxed);
                }
            });
            *self.speaker.lock().unwrap() = Some(thread.thread().clone());
        }
        #[cfg(test)]
        let _ = (&self.output, &self.speaker);
    }
    fn run(
        &self,
        read: impl FnOnce() -> Result<Vec<u8>, String>,
        name: &str,
    ) -> Result<(), &'static str> {
        let _session = Session::start()?;
        let data =
            Arc::new(read().map_err(|_| {
                "Couldn’t open this upload. Check access and the 32 MiB file limit."
            })?);
        if self.audio.stop.load(Relaxed) {
            return Ok(());
        }
        let mut decoder = Decoder::open(data.clone())?;
        let info = decoder.info();
        if self.audio.stop.load(Relaxed) {
            return Ok(());
        }
        // The audio decoder has no network access. Its independent, seekable
        // output never enters capture, call playback or soundboard clips.
        let data = Arc::try_unwrap(data).unwrap_or_else(|a| (*a).clone());
        let sound = crate::sounds::decode_attachment(data, name)
            .ok()
            .filter(|pcm| !pcm.is_empty());
        let has_audio = sound.is_some();
        if self.audio.stop.load(Relaxed) {
            return Ok(());
        }
        if let Some(samples) = sound {
            self.start_audio(samples);
        }
        if !self.send(Update::Ready(info, has_audio)) {
            return Ok(());
        }
        let mut id = 0;
        let mut ended = false;
        let mut seen = false;
        while !self.audio.stop.load(Relaxed) {
            let seek = if ended {
                let Ok(request) = self.seeks.recv() else {
                    break;
                };
                Some(request)
            } else {
                self.seeks.try_recv().ok()
            };
            if let Some(change) = seek {
                id = change.id;
                decoder.seek(change.at)?;
                ended = false;
                seen = false;
            }
            if let Some(frame) = decoder.next()? {
                if !self.send(Update::Image(id, frame)) {
                    break;
                }
                seen = true;
            } else if seen {
                ended = true;
                if !self.send(Update::End(id)) {
                    break;
                }
            } else {
                return Err(BAD_FRAME);
            }
        }
        Ok(())
    }
}

pub(crate) struct Video {
    room: String,
    message: i64,
    original: String,
    file: Attachment,
    output: Arc<Controls>,
    speaker: Arc<Mutex<Option<std::thread::Thread>>>,
    events: Receiver<Update>,
    requests: SyncSender<Seek>,
    sequence: u64,
    info: Option<Info>,
    has_audio: bool,
    ahead: Option<Frame>,
    frame: Option<eg::TextureHandle>,
    done: bool,
    error: Option<&'static str>,
    playing: bool,
    position: f64,
    running: Option<Instant>,
    dragging: Option<f64>,
    volume: u32,
    muted: bool,
}
impl Drop for Video {
    fn drop(&mut self) {
        self.output.stop.store(true, Relaxed);
        self.poke();
    }
}
impl Video {
    fn prepare(
        ctx: &eg::Context,
        room: String,
        message: i64,
        file: Attachment,
        output: String,
    ) -> (Self, Job) {
        let (tx, events) = mpsc::sync_channel(2);
        let (requests, seeks) = mpsc::sync_channel(1);
        let audio = Arc::new(Controls::default());
        audio.volume.store(60, Relaxed);
        let speaker = Arc::new(Mutex::new(None));
        let job = Job {
            events: tx,
            seeks,
            wake: ctx.clone(),
            audio: audio.clone(),
            speaker: speaker.clone(),
            output,
        };
        (
            Self {
                room,
                message,
                original: String::new(),
                file,
                output: audio,
                speaker,
                events,
                requests,
                sequence: 0,
                info: None,
                has_audio: false,
                ahead: None,
                frame: None,
                done: false,
                error: None,
                playing: true,
                position: 0.,
                running: None,
                dragging: None,
                volume: 60,
                muted: false,
            },
            job,
        )
    }
    fn poke(&self) {
        if let Some(t) = self.speaker.lock().unwrap().as_ref() {
            t.unpark();
        }
    }
    fn time(&self) -> f64 {
        let time = self.position + self.running.map_or(0., |t| t.elapsed().as_secs_f64());
        self.info.map_or(time, |i| time.min(i.duration))
    }
    fn sync(&self) {
        if !self.has_audio || self.output.output_fault.load(Relaxed) {
            return;
        }
        let audible = self.running.is_some() && !self.muted && self.volume > 0;
        let sample = (self.time() * f64::from(RATE)) as usize;
        self.output.volume.store(self.volume, Relaxed);
        let mut changed = false;
        if let Some(file) = &mut self.output.mixer.lock().unwrap().local {
            let now = sample.min(file.samples.len());
            let play = audible && now < file.samples.len();
            if play != file.playing || file.position.abs_diff(now) > RATE as usize / 8 {
                file.position = now;
                file.playing = play;
                changed = true;
            }
        }
        if changed {
            self.poke();
        }
    }
    fn set_playing(&mut self, yes: bool) {
        self.position = self.time();
        self.playing = yes;
        self.running = (yes && self.frame.is_some() && self.error.is_none()).then(Instant::now);
        self.sync();
    }
    fn seek(&mut self, seconds: f64) {
        let Some(info) = self.info else { return };
        if !seconds.is_finite() || self.error.is_some() {
            return;
        }
        let at = seconds.clamp(0., (info.duration - 0.08).max(0.));
        let id = self.sequence.wrapping_add(1);
        if self.requests.try_send(Seek { id, at }).is_err() {
            return;
        }
        self.running = None;
        self.frame = None;
        self.ahead = None;
        self.sequence = id;
        self.done = false;
        self.position = at;
        self.sync();
    }
    fn toggle(&mut self) {
        if self.info.is_some_and(|i| self.time() >= i.duration) {
            self.seek(0.);
            self.set_playing(true);
        } else {
            self.set_playing(!self.playing);
        }
    }
    fn fail(&mut self, msg: &'static str) {
        self.error = Some(msg);
        self.set_playing(false);
        self.output.stop.store(true, Relaxed);
        self.poke();
    }
    fn tick(&mut self, ctx: &eg::Context) {
        if self.error.is_some() {
            return;
        }
        let mut chosen = None;
        for _ in 0..5 {
            if let Some(ahead) = &self.ahead {
                if (self.frame.is_some() || chosen.is_some()) && ahead.at > self.time() + 0.002 {
                    break;
                }
                chosen = self.ahead.take();
            }
            match self.events.try_recv() {
                Ok(Update::Ready(info, audio)) => {
                    self.info = Some(info);
                    self.has_audio = audio;
                }
                Ok(Update::Image(id, frame)) if id == self.sequence => self.ahead = Some(frame),
                Ok(Update::End(id)) if id == self.sequence => self.done = true,
                Ok(Update::Failed(msg)) => {
                    self.fail(msg);
                    return;
                }
                Ok(_) => {}
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.fail(BAD_FRAME);
                    return;
                }
            }
        }
        if let Some(f) = chosen {
            let size = self.info.unwrap().size;
            let image = eg::ColorImage {
                size,
                source_size: eg::vec2(size[0] as f32, size[1] as f32),
                pixels: f.pixels,
            };
            if let Some(handle) = &mut self.frame {
                handle.set(image, eg::TextureOptions::LINEAR);
            } else {
                self.frame =
                    Some(ctx.load_texture("chat-video", image, eg::TextureOptions::LINEAR));
                if self.playing {
                    self.running = Some(Instant::now());
                }
            }
        }
        if self.running.is_some() {
            let t = self.time();
            if self.info.is_some_and(|i| t >= i.duration) {
                self.set_playing(false);
            } else {
                let delay = self
                    .ahead
                    .as_ref()
                    .map_or(if self.done { 0.1 } else { 0.05 }, |f| {
                        (f.at - t).clamp(0., 0.1)
                    });
                ctx.request_repaint_after(Duration::from_secs_f64(delay));
            }
        }
        self.sync();
    }
}
impl App {
    fn video_current(&self, room: &str, id: i64, file: &Attachment, original: &str) -> bool {
        self.connected
            && !self.prefs.streamer
            && self.retry.is_none()
            && id > 0
            && !room.is_empty()
            && self.active["code"] == room
            && file.video()
            && files::valid(&file.path)
            && (!flag(&self.active, "is_nsfw") || self.nav.nsfw)
            && self
                .channels
                .iter()
                .any(|c| c["code"] == room && c["id"] == self.active["id"])
            && self
                .messages
                .iter()
                .rev()
                .chain(self.discussion_message(id))
                .any(|m| {
                    m["id"] == id
                        && !dm::protected(m)
                        && !self.covered(m)
                        && !flag(m, "_unverified")
                        && dm::readable(m) == original
                })
    }
    pub(crate) fn play_video(&mut self, ctx: &eg::Context, msg: &Value, file: Attachment) {
        let Some(id) = msg["id"].as_i64() else {
            return;
        };
        let room = crate::s(&self.active, "code").to_owned();
        if !self.video_current(&room, id, &file, dm::readable(msg))
            || !split_body(msg, &self.host).files.iter().any(|(_, _, f)| {
                f.path == file.path && f.encrypted == file.encrypted && f.epoch == file.epoch
            })
        {
            self.status = "This video is no longer available here.".into();
            return;
        }
        let cipher = if file.encrypted {
            let Some(key) = self.dm.file_key(&self.active, file.epoch).cloned() else {
                self.status = "Unlock this attachment first.".into();
                return;
            };
            Some(key)
        } else {
            None
        };
        self.player.stop();
        let (host, token, path) = (
            self.host.clone(),
            zeroize::Zeroizing::new(self.token.clone()),
            file.path.clone(),
        );
        let (mut video, job) =
            Video::prepare(ctx, room, id, file, self.devices.devices.output.clone());
        video.original = dm::readable(msg).to_string();
        let name = video.file.name.clone();
        self.media.video = Some(video);
        std::thread::spawn(move || {
            let read = move || {
                let bytes = files::download(&host, &token, &path)?;
                if let Some(key) = cipher {
                    key.open(&bytes).map_err(str::to_owned)
                } else {
                    Ok(bytes)
                }
            };
            if let Err(reason) = job.run(read, &name) {
                job.send(Update::Failed(reason));
            }
        });
    }
}
