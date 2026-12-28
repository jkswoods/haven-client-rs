//! Measurements are taken before RTP packetisation. No viewer identifiers,
//! frames or media are retained. One sample is published per second.
use super::{Quality, Source};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(in crate::voice::screen) struct Stats {
    at: Instant,
    pub size: (u32, u32),
    pub fps: f32,
    pub mbps: f32,
    pub work_ms: f32,
    pub blocked: u32,
    pub limited: u32,
    quality: Quality,
}
impl Source {
    pub(in crate::voice::screen) fn output(&self) -> Option<(Stats, usize)> {
        let connections = self.peers.load(std::sync::atomic::Ordering::Acquire);
        if !self.live() || connections == 0 {
            return None;
        }
        let sample = (*self.measurement.lock().ok()?)?;
        (sample.at.elapsed() < Duration::from_secs(3) && self.settings() == Some(sample.quality))
            .then_some((sample, connections))
    }
    pub(in crate::voice::screen) fn cap(&self) -> Option<u32> {
        self.quality
            .get()
            .map(|q| self.capture_fps.unwrap_or(q.fps))
    }
    pub(super) fn settings(&self) -> Option<Quality> {
        let initial = *self.quality.get()?;
        Some(self.override_quality.lock().ok()?.unwrap_or(initial))
    }
    pub(in crate::voice::screen) fn adjust(&self, q: Quality) -> bool {
        if !self.live()
            || !matches!(q.fps, 15 | 30 | 60)
            || self.cap().is_none_or(|cap| q.fps > cap)
            || q.kbps.is_some_and(|k| !(500..=10000).contains(&k))
        {
            return false;
        }
        let Ok(mut current) = self.override_quality.lock() else {
            return false;
        };
        *current = Some(q);
        self.keyframe();
        true
    }
}

#[derive(Default)]
pub(super) struct Window {
    start: Option<Instant>,
    frames: u32,
    bytes: u64,
    work: Duration,
    pub blocked: u32,
    pub limited: u32,
}

impl Window {
    pub(super) fn sent(&mut self, bytes: usize, work: Duration) {
        self.frames += 1;
        self.bytes += bytes as u64;
        self.work += work;
    }
    pub(super) fn tick(
        &mut self,
        source: &Source,
        now: Instant,
        size: (u32, u32),
        quality: Quality,
    ) {
        let elapsed = now.saturating_duration_since(*self.start.get_or_insert(now));
        if elapsed < Duration::from_secs(1) {
            return;
        }
        let seconds = elapsed.as_secs_f32();
        let stats = Stats {
            at: now,
            size,
            quality,
            fps: self.frames as f32 / seconds,
            mbps: self.bytes as f32 * 0.000008 / seconds,
            work_ms: self.work.as_secs_f32() * 1000. / self.frames.max(1) as f32,
            blocked: self.blocked,
            limited: self.limited,
        };
        if let Ok(mut slot) = source.measurement.try_lock() {
            *slot = Some(stats);
        }
        *self = Self {
            start: Some(now),
            ..Default::default()
        };
    }
}

#[test]
fn encoder_report_counts_only_queued_video_and_expires_with_the_source() {
    let src = Source::new().unwrap();
    let q = Quality::default();
    src.publish(q);
    src.peers(1);
    let now = Instant::now();
    let mut data = Window::default();
    data.tick(&src, now, (960, 540), q);
    for _ in 0..20 {
        data.sent(25_000, Duration::from_millis(7));
    }
    data.blocked = 3;
    data.limited = 1;
    data.tick(&src, now + Duration::from_secs(2), (960, 540), q);
    let (snap, n) = src.output().unwrap();
    assert_eq!(n, 1);
    assert_eq!((snap.size, snap.blocked, snap.limited), ((960, 540), 3, 1));
    assert_eq!(snap.fps, 10.);
    assert!((snap.work_ms - 7.).abs() < 0.001 && (snap.mbps - 2.).abs() < 0.001);
    src.peers(3);
    let (same, n) = src.output().unwrap();
    assert_eq!(n, 3);
    assert_eq!(same.mbps, snap.mbps);
    src.peers(0);
    assert!(src.output().is_none());
    src.close();
    assert!(!src.adjust(q) && src.output().is_none());
}
