//! The native chooser, capture object and encoder live on a dedicated thread.
//! A local preview has no WebRTC sender. The first public frame is a fresh
//! keyframe, encoded only after the server accepted the explicit share.
use super::frame::{self, Frame, Quality, Result, FPS};
use crate::eg;
use ring::rand::{SecureRandom, SystemRandom};
use rtc::media::Sample;
use scrcap::{CaptureConfig, CaptureDescriptor, Target, VideoConfig, VideoFrame};
use std::{
    sync::{
        atomic::{
            AtomicBool, AtomicUsize,
            Ordering::{AcqRel, Acquire, Release},
        },
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
#[cfg(test)]
mod bench;
mod camera;
mod rate;
mod window;

const WAIT: Duration = Duration::from_millis(60);
#[cfg(test)]
const PERIOD: Duration = Duration::from_millis(1000 / FPS as u64);

pub(in crate::voice) struct Source {
    pub id: String,
    gate: Mutex<window::Gate>,
    closed: AtomicBool,
    live: AtomicBool,
    capture_fps: Option<u32>,
    quality: OnceLock<Quality>,
    override_quality: Mutex<Option<Quality>>,
    measurement: Mutex<Option<rate::Stats>>,
    pub(in crate::voice) sound: super::game_audio::Track,
    refresh: AtomicBool,
    peers: AtomicUsize,
    preview: Mutex<Option<Arc<eg::ColorImage>>>,
    error: Mutex<Option<&'static str>>,
    tx: mpsc::Sender<Sample>,
    rx: Mutex<Option<mpsc::Receiver<Sample>>>,
}

impl Source {
    #[cfg(any(test, feature = "preview-examples"))]
    pub(super) fn new() -> Result<Arc<Self>> {
        Self::named("screen", None)
    }
    fn named(label: &str, capture_fps: Option<u32>) -> Result<Arc<Self>> {
        let mut bytes = [0; 16];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| "Couldn’t start a new share.")?;
        let id = format!("{label}-{:032x}", u128::from_le_bytes(bytes));
        let (tx, rx) = mpsc::channel(2);
        Ok(Arc::new(Self {
            id,
            gate: Mutex::default(),
            closed: false.into(),
            live: false.into(),
            capture_fps,
            quality: OnceLock::new(),
            override_quality: Mutex::default(),
            measurement: Mutex::default(),
            sound: Default::default(),
            refresh: true.into(),
            peers: 0.into(),
            preview: Mutex::default(),
            error: Mutex::default(),
            tx,
            rx: Mutex::new(Some(rx)),
        }))
    }

    pub(super) fn pick(parent: isize, ctx: eg::Context, fps: u32) -> Result<Arc<Self>> {
        let target = choose_target(parent)?;
        let source = Self::named("screen", Some(fps))?;
        let worker = window::Window::attach(&source);
        std::thread::Builder::new()
            .name("share-capture".into())
            .stack_size(6 * 1024 * 1024)
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    worker.system(target, &ctx, fps)
                }))
                .unwrap_or(Err(
                    "Capture ended unexpectedly. Choose a source to try again.",
                ));
                worker.finish(result);
                ctx.request_repaint();
            })
            .map_err(|_| "Couldn’t start the screen chooser.")?;
        Ok(source)
    }
    fn finish(&self, result: Result<()>) {
        if let Err(e) = result {
            *self.error.lock().unwrap() = Some(e);
        }
        self.close();
    }
    pub fn close(&self) {
        self.closed.store(true, Release);
        self.live.store(false, Release);
        self.sound.stop();
        self.preview.lock().unwrap().take();
    }
    #[cfg(test)]
    pub(in crate::voice) fn start(&self, detail: bool) {
        self.publish(Quality {
            size: if detail {
                super::frame::Resolution::Full
            } else {
                super::frame::Resolution::Standard
            },
            ..Default::default()
        });
    }
    pub(super) fn publish(&self, quality: Quality) {
        if self.closed() || self.quality.set(quality).is_err() {
            return;
        }
        self.live.store(true, Release);
        self.preview.lock().unwrap().take();
    }
    pub fn live(&self) -> bool {
        self.live.load(Acquire) && !self.closed()
    }
    pub fn closed(&self) -> bool {
        self.closed.load(Acquire)
    }
    pub fn error(&self) -> Option<&'static str> {
        *self.error.lock().unwrap()
    }
    pub fn preview(&self) -> Option<Arc<eg::ColorImage>> {
        self.preview.lock().unwrap().clone()
    }
    pub fn subscribe(&self) -> Option<mpsc::Receiver<Sample>> {
        self.rx.lock().unwrap().take()
    }
    pub fn keyframe(&self) {
        self.refresh.store(true, Release)
    }
    pub fn peers(&self, count: usize) {
        if self.peers.swap(count, AcqRel) != count {
            self.keyframe()
        }
    }
    #[cfg(test)]
    pub fn synthetic() -> Arc<Self> {
        Self::fixture("screen")
    }
    #[cfg(test)]
    pub(in crate::voice) fn fixture(label: &str) -> Arc<Self> {
        Self::demo(label, 320, 180)
    }
    #[cfg(test)]
    pub(super) fn synthetic_replacement() -> Arc<Self> {
        Self::demo("screen", 480, 270)
    }
    #[cfg(test)]
    fn demo(label: &str, width: u32, height: u32) -> Arc<Self> {
        let source = Self::named(label, None).unwrap();
        let worker = window::Window::attach(&source);
        let ctx = eg::Context::default();
        std::thread::spawn(move || {
            let mut pump = Pump::default();
            let mut input = frame::fixture(width, height);
            let mut tick = 0;
            while let Some((start, dst)) = worker.current() {
                let offset = (tick % 145 + 10) * width as usize * 4;
                input.vframe[offset..offset + 180].fill(235);
                pump.deliver(&dst, Some(input.clone()), &ctx, start)
                    .unwrap();
                tick += 1;
                std::thread::sleep(PERIOD);
            }
        });
        source
    }
}

#[derive(Default)]
struct Pump {
    paused: bool,
    last_live_input: Option<Instant>,
    frame: Frame,
    using: Option<Quality>,
    report: rate::Window,
    encoder: Option<vp8_encoder::Encoder>,
    last: Option<Instant>,
    previewed: Option<Instant>,
    preview_dirty: bool,
    pending: Option<frame::Damage>,
    patch: frame::Patch,
    retry: bool,
    // Static desktops can stop issuing frames. Keep the most recent input
    // in memory so a late joiner can still receive an immediate keyframe.
    latest: Option<VideoFrame>,
}
impl Pump {
    fn step(
        &mut self,
        source: &Source,
        input: Option<VideoFrame>,
        ctx: &eg::Context,
    ) -> Result<()> {
        self.deliver(source, input, ctx, Instant::now())
    }
    fn deliver(
        &mut self,
        source: &Source,
        mut input: Option<VideoFrame>,
        ctx: &eg::Context,
        acquired: Instant,
    ) -> Result<()> {
        let Some((paused, since)) = source.state_at(acquired) else {
            return Ok(());
        };
        let start = Instant::now();
        // The user can pause and resume within the same capture interval.
        // Check the boundary as well as the current state so a late heartbeat
        // never replays pixels that crossed that boundary.
        let crossed = self
            .last_live_input
            .zip(since)
            .is_some_and(|(prev, cut)| prev < cut);
        if paused != self.paused || crossed {
            // Discard the old prediction chain and any cached pixels. Resume
            // needs a fresh frame from the approved window.
            *self = Self {
                paused,
                ..Default::default()
            };
            if paused {
                input = Some(window::slate());
            }
        } else if paused {
            input = None;
        }
        self.last_live_input = source.live().then_some(acquired);
        let publishing = source.live() && source.peers.load(Acquire) != 0;
        if let Some(next) = input {
            self.preview_dirty = !source.live();
            self.pending = match &self.latest {
                Some(old) if publishing => self.frame.changes(old, &next, self.pending.take()),
                _ => Some(frame::Damage::full(next.size)),
            };
            self.latest = Some(next);
        }
        let Some(input) = self.latest.as_ref() else {
            return Ok(());
        };
        if self.preview_dirty
            && !source.live()
            && self
                .previewed
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(125))
        {
            let image = Arc::new(self.frame.thumbnail(input)?);
            let mut slot = source.preview.lock().unwrap();
            if !source.closed() && !source.live() {
                *slot = Some(image);
                self.previewed = Some(start);
                self.preview_dirty = false;
                ctx.request_repaint();
            }
        }
        if !publishing {
            self.report = Default::default();
            return Ok(());
        }
        let now = Instant::now();
        let quality = source.settings().ok_or("Missing sharing options.")?;
        if self.using != Some(quality) {
            // Never reuse the low-resolution private thumbnail for a share.
            if self.using.is_none_or(|v| v.size != quality.size) {
                self.pending = Some(frame::Damage::full(input.size));
            }
            if self.using.is_some() {
                self.encoder = None;
            }
            self.report = Default::default();
            self.using = Some(quality);
        }
        self.report.tick(source, now, self.frame.size, quality);
        let period = quality.period();
        let elapsed = self.last.map_or(period, |t| now.duration_since(t));
        let force = source.refresh.load(Acquire);
        let due =
            self.pending.is_some() || self.retry || force || elapsed >= Duration::from_secs(1);
        // A reduced cap still receives frames at the original capture rate.
        // Allow slight timer jitter without sending twice the selected FPS.
        let earliest = if source.cap().is_some_and(|fps| fps > quality.fps) {
            period.mul_f32(0.83)
        } else {
            period / 2
        };
        if self.last.is_some() && (elapsed < earliest || !due) {
            return Ok(());
        }
        // Reserve before encoding. If transport is busy, do not advance the
        // prediction chain with a frame that can never reach the receivers.
        let Ok(permit) = source.tx.try_reserve() else {
            self.report.blocked += 1;
            source.keyframe();
            return Ok(());
        };
        let old = self.frame.size;
        // A forced keyframe or one-second heartbeat can reuse I420. Keep
        // pending changes across early ticks and network backpressure.
        if let Some(area) = self.pending.take() {
            self.frame
                .update_area(input, quality.size, area, &mut self.patch)?;
        }
        if old != self.frame.size || self.encoder.is_none() {
            self.encoder = Some(self.frame.encoder(quality)?);
        }
        let encoder = self.encoder.as_mut().unwrap();
        let force = source.refresh.swap(false, AcqRel);
        let picture = self.frame.picture()?;
        if let Some(output) = encoder
            .encode(&picture, force)
            .map_err(|_| "Couldn’t encode this screen.")?
        {
            self.retry = false;
            if output.data.len() > frame::MAX_BYTES {
                return Err("The frame is too large to share.");
            }
            if source.live() && source.accepts(acquired) {
                self.report.sent(output.data.len(), start.elapsed());
                permit.send(Sample {
                    data: output.data.into(),
                    duration: elapsed.min(Duration::from_secs(1)),
                    ..Sample::new(now)
                });
                self.last = Some(now);
            }
        } else {
            // Rate control may skip the last change before the desktop
            // goes still. Retry the converted picture on the next tick.
            self.report.limited += 1;
            self.retry = true;
            if force {
                source.keyframe();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unchanged_desktops_keep_heartbeats_and_keyframes_without_skipping_small_edits() {
        let source = Source::new().unwrap();
        let mut rx = source.subscribe().unwrap();
        let mut pump = Pump::default();
        let ctx = eg::Context::default();
        let mut frame = frame::fixture(160, 90);
        pump.step(&source, Some(frame.clone()), &ctx).unwrap();
        source.start(false);
        source.peers(1);
        pump.step(&source, None, &ctx).unwrap();
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        frame.ts += 1;
        pump.last = Some(Instant::now() - PERIOD);
        pump.step(&source, Some(frame.clone()), &ctx).unwrap();
        assert!(rx.try_recv().is_err());
        pump.last = Some(Instant::now() - Duration::from_secs(1));
        pump.step(&source, None, &ctx).unwrap();
        assert_eq!(rx.try_recv().unwrap().duration, Duration::from_secs(1));

        source.peers(2);
        pump.last = Some(Instant::now() - PERIOD);
        pump.step(&source, Some(frame.clone()), &ctx).unwrap();
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        // The only change is one colour channel in the last pixel. If the
        // capture was early, a timeout must still deliver that last change.
        let i = frame.vframe.len() - 2;
        frame.vframe[i] ^= 255;
        pump.last = Some(Instant::now() + PERIOD);
        pump.step(&source, Some(frame.clone()), &ctx).unwrap();
        assert!(rx.try_recv().is_err());
        pump.last = Some(Instant::now() - PERIOD);
        pump.step(&source, None, &ctx).unwrap();
        assert!(rx.try_recv().is_ok());

        frame.pix_fmt = scrcap::PixFmt::Rgba;
        pump.last = Some(Instant::now() - PERIOD);
        pump.step(&source, Some(frame.clone()), &ctx).unwrap();
        assert!(rx.try_recv().is_ok());
        frame.size = (90, 160);
        pump.last = Some(Instant::now() - PERIOD);
        pump.step(&source, Some(frame), &ctx).unwrap();
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        assert_eq!(pump.frame.size, (90, 160));
    }

    #[test]
    fn live_quality_changes_refresh_still_images_and_respect_the_initial_capture_limit() {
        let ctx = eg::Context::default();
        let mut pump = Pump::default();
        let src = Source::new().unwrap();
        let mut rx = src.subscribe().unwrap();
        let full = Quality {
            size: frame::Resolution::Full,
            fps: 30,
            kbps: None,
        };
        let small = Quality {
            fps: 15,
            kbps: Some(500),
            ..Default::default()
        };
        let large = frame::fixture(1440, 810);
        pump.step(&src, Some(large.clone()), &ctx).unwrap();
        assert_eq!(src.preview().unwrap().size, [768, 432]);
        assert_eq!(pump.frame.size, (0, 0));
        assert!(!src.adjust(full));
        src.publish(full);
        src.peers(1);
        // The very first public frame after a static preview must be large.
        pump.step(&src, Some(large), &ctx).unwrap();
        let first = rx.try_recv().unwrap();
        assert!(frame::keyframe(&first.data).unwrap());
        assert_eq!(pump.frame.size, (1440, 810));
        assert!(!src.adjust(Quality { fps: 60, ..full }));
        assert!(src.adjust(small));
        pump.last = Some(Instant::now() - Duration::from_millis(38));
        pump.step(&src, None, &ctx).unwrap();
        assert!(rx.try_recv().is_err());
        pump.last = Some(Instant::now() - PERIOD);
        pump.step(&src, None, &ctx).unwrap();
        assert_eq!(pump.frame.size, (1280, 720));
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        assert!(src.adjust(full));
        pump.last = Some(Instant::now() - PERIOD);
        pump.step(&src, None, &ctx).unwrap();
        assert_eq!(pump.frame.size, (1440, 810));
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        assert!(src.live());
    }

    #[test]
    fn bitrate_skip_retries_the_last_edit_without_waiting_for_a_heartbeat() {
        let source = Source::new().unwrap();
        let mut rx = source.subscribe().unwrap();
        let ctx = eg::Context::default();
        let mut pump = Pump::default();
        let mut input = frame::fixture(160, 90);
        pump.step(&source, Some(input.clone()), &ctx).unwrap();
        source.start(false);
        source.peers(1);
        // The private thumbnail never initializes the encoder surface. Size
        // that surface first so our tiny test encoder survives the first tick.
        pump.frame.update(&input, false).unwrap();
        // The first keyframe puts us well over this tiny bitrate budget.
        let tiny = vp8_encoder::EncoderConfig::new(160, 90, FPS, 100);
        pump.encoder = Some(vp8_encoder::Encoder::new(tiny).unwrap());
        pump.step(&source, None, &ctx).unwrap();
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        input.vframe.fill(90);
        pump.last = Some(Instant::now() - PERIOD);
        pump.step(&source, Some(input), &ctx).unwrap();
        assert!(rx.try_recv().is_err());

        pump.encoder.as_mut().unwrap().set_rates(270_000, FPS);
        pump.last = Some(Instant::now() - PERIOD);
        pump.step(&source, None, &ctx).unwrap();
        assert!(!frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        pump.last = Some(Instant::now() - PERIOD);
        pump.step(&source, None, &ctx).unwrap();
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn stalled_transports_send_the_latest_change_as_a_fresh_keyframe() {
        let source = Source::new().unwrap();
        let mut rx = source.subscribe().unwrap();
        let mut pump = Pump::default();
        let ctx = eg::Context::default();
        let frame = frame::fixture(160, 90);
        pump.step(&source, Some(frame), &ctx).unwrap();
        source.start(true);
        source.peers(1);
        pump.step(&source, None, &ctx).unwrap();
        for w in [200, 240, 320] {
            pump.last = Some(Instant::now() - PERIOD);
            pump.step(&source, Some(frame::fixture(w, 90)), &ctx)
                .unwrap();
        }
        assert_eq!(pump.frame.size, (200, 90));
        assert!(pump.pending.is_some());
        rx.try_recv().unwrap();
        rx.try_recv().unwrap();
        pump.step(&source, None, &ctx).unwrap();
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        assert_eq!(pump.frame.size, (320, 90));
    }

    #[test]
    fn moving_review_is_bounded_and_preserves_the_final_change_when_the_desktop_goes_idle() {
        let source = Source::named("screen", Some(30)).unwrap();
        let ctx = eg::Context::default();
        let mut rx = source.subscribe().unwrap();
        let mut pump = Pump::default();
        let mut pic = frame::fixture(1920, 1080);
        pump.step(&source, Some(pic.clone()), &ctx).unwrap();
        let first = source.preview().unwrap();
        assert_eq!(first.size, [768, 432]);
        pic.vframe.fill(72);
        // Throttle rapid changes, but flush the last one on the next timeout.
        pump.previewed = Some(Instant::now() + Duration::from_secs(1));
        pump.step(&source, Some(pic), &ctx).unwrap();
        assert!(Arc::ptr_eq(&first, &source.preview().unwrap()));
        pump.previewed = Some(Instant::now() - Duration::from_millis(126));
        pump.step(&source, None, &ctx).unwrap();
        let last = source.preview().unwrap();
        assert_ne!(first.pixels[0], last.pixels[0]);
        assert_eq!(last.pixels[0], eg::Color32::from_gray(72));
        assert!(pump.encoder.is_none() && rx.try_recv().is_err());
        source.start(false);
        assert!(source.preview().is_none());
        assert_eq!(source.cap(), Some(30));
        assert!(source.adjust(Quality {
            fps: 30,
            ..Quality::default()
        }));
        source.peers(1);
        pump.step(&source, None, &ctx).unwrap();
        assert_eq!(pump.frame.size, (1280, 720));
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        assert!(source.preview().is_none());
    }

    #[test]
    fn local_review_is_private_and_stop_revokes_the_source() {
        let source = Source::new().unwrap();
        let ctx = eg::Context::default();
        let mut rx = source.subscribe().unwrap();
        let mut pump = Pump::default();
        source.peers(1);
        pump.step(&source, Some(frame::fixture(160, 90)), &ctx)
            .unwrap();
        assert!(source.preview().is_some());
        assert!(rx.try_recv().is_err());
        source.start(false);
        pump.step(&source, None, &ctx).unwrap();
        assert_eq!(frame::keyframe(&rx.try_recv().unwrap().data), Ok(true));
        source.close();
        assert!(!source.live());
        assert!(source.preview().is_none());
        pump.step(&source, Some(frame::fixture(320, 180)), &ctx)
            .unwrap();
        assert!(rx.try_recv().is_err());
    }
}

fn choose_target(parent: isize) -> Result<Target> {
    #[cfg(target_os = "windows")]
    let target = if parent != 0 {
        Target::Pick(parent)
    } else {
        return Err("Reopen Haven to choose a screen.");
    };
    #[cfg(not(target_os = "windows"))]
    let target = {
        let _ = parent;
        Target::Pick
    };
    Ok(target)
}
fn open_capture(target: Target, fps: u32) -> Result<Option<scrcap::CaptureDesc>> {
    use scrcap::error::CaptureError;
    let config = CaptureConfig {
        video: VideoConfig {
            target,
            fps: Some(fps),
            hide: vec![],
            channel_capacity: 1,
        },
        audio: None,
    };
    let capture =
        match config.create() {
            Ok(c) => c,
            Err(CaptureError::Cancelled) => return Ok(None),
            Err(CaptureError::PermissionDenied) => {
                return Err(
                    "Screen recording permission was denied. Check your system privacy settings.",
                )
            }
            Err(CaptureError::Unsupported(_)) if cfg!(target_os = "macos") => {
                return Err("The system sharing picker needs macOS 14 or newer.")
            }
            Err(_) if cfg!(target_os = "linux") => {
                return Err("Couldn’t open screen capture. Check your desktop portal and PipeWire.")
            }
            Err(_) => return Err(
                "Couldn’t open screen capture. Check permissions and choose a different source.",
            ),
        };
    Ok(Some(capture))
}

/// The still path owns a short-lived picker and one raw video frame. It
/// never creates a share Source, encoder, audio stream or network sender.
pub(crate) fn screenshot(parent: isize, cancel: &AtomicBool) -> Result<Option<image::RgbaImage>> {
    if cancel.load(Acquire) {
        return Ok(None);
    }
    let Some(capture) = open_capture(choose_target(parent)?, FPS)? else {
        return Ok(None);
    };
    let open = Instant::now();
    let frame = loop {
        if cancel.load(Acquire) {
            return Ok(None);
        }
        match capture.video().recv_timeout(WAIT) {
            Ok(frame) => break frame,
            Err(e) if e.is_timeout() && open.elapsed() < Duration::from_secs(12) => continue,
            Err(_) => return Err("No screenshot arrived. Choose a different window or screen."),
        }
    };
    drop(capture);
    if cancel.load(Acquire) {
        return Ok(None);
    }
    still(frame).map(Some)
}
fn still(mut frame: VideoFrame) -> Result<image::RgbaImage> {
    let (w, h) = frame.size;
    if w < 2
        || h < 2
        || w > 12288
        || h > 12288
        || u64::from(w) * u64::from(h) > 23_000_000
        || frame.vframe.len() != w as usize * h as usize * 4
    {
        return Err("Choose a smaller window or screen, up to 23 megapixels.");
    }
    let swap = match frame.pix_fmt {
        scrcap::PixFmt::Bgra | scrcap::PixFmt::Bgr0 => true,
        scrcap::PixFmt::Rgba | scrcap::PixFmt::Rgb0 => false,
        _ => return Err("This display uses an unsupported pixel format."),
    };
    for pixel in frame.vframe.as_chunks_mut::<4>().0 {
        if swap {
            pixel.swap(0, 2);
        }
        pixel[3] = 255;
    }
    image::RgbaImage::from_raw(w, h, frame.vframe).ok_or("The screenshot was incomplete.")
}

#[test]
fn screenshots_preserve_native_dimensions_colour_and_odd_edges() {
    for (format, bytes) in [
        (scrcap::PixFmt::Bgr0, [10, 66, 220, 0]),
        (scrcap::PixFmt::Rgba, [220, 66, 10, 186]),
    ] {
        let frame = VideoFrame {
            vframe: bytes.repeat(33 * 21),
            size: (33, 21),
            pix_fmt: format,
            ts: 0,
        };
        let image = still(frame).unwrap();
        assert_eq!(image.dimensions(), (33, 21));
        assert_eq!(image.get_pixel(32, 20).0, [220, 66, 10, 255]);
    }
    assert!(still(VideoFrame {
        vframe: vec![0; 6],
        size: (1920, 1080),
        pix_fmt: scrcap::PixFmt::Bgra,
        ts: 0
    })
    .is_err());
    assert!(screenshot(0, &AtomicBool::new(true)).unwrap().is_none());
}
