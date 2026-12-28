//! A picker grants one capture worker. The published Source owns the tracks
//! and outlives a change of window. A private worker may be handed to it only
//! by Switch and resume, while both workers still have their original owners.
use super::*;
use std::sync::Weak;

#[derive(Default)]
pub(super) struct Gate {
    pub(super) worker: Weak<Window>,
    paused: bool,
    since: Option<Instant>,
    reviewed_switch: bool,
}

pub(super) struct Window(Mutex<Option<Arc<Source>>>);

impl Window {
    pub(super) fn attach(source: &Arc<Source>) -> Arc<Self> {
        let worker = Arc::new(Self(Mutex::new(Some(source.clone()))));
        source.gate.lock().unwrap().worker = Arc::downgrade(&worker);
        worker
    }

    /// Take the timestamp before reading the destination. An in-flight
    /// conversion from a retired worker cannot cross the cutover.
    pub(super) fn current(&self) -> Option<(Instant, Arc<Source>)> {
        let start = Instant::now();
        let dst = self.0.lock().unwrap().clone()?;
        (!dst.closed()).then_some((start, dst))
    }

    pub(super) fn finish(&self, result: Result<()>) {
        let dest = self.0.lock().unwrap().take();
        if let Some(source) = dest {
            source.finish(result);
        }
    }

    pub(super) fn system(&self, target: Target, ctx: &eg::Context, fps: u32) -> Result<()> {
        let Some(capture) = open_capture(target, fps)? else {
            return Ok(());
        };
        let frames = capture.video();
        let mut pump = Pump::default();
        let open = Instant::now();
        while let Some((start, dst)) = self.current() {
            // The capture channel holds one frame. If the controls changed
            // between reads, that slot may still hold pixels from before
            // resume. Empty it before beginning a new wait.
            if dst
                .state_at(start)
                .is_some_and(|(_, cut)| pump.crossed(cut))
            {
                let _ = frames.try_recv();
            }
            let input = match frames.recv_timeout(WAIT) {
                Ok(frame) => Some(frame),
                Err(e) if e.is_timeout() => {
                    if !dst.live()
                        && pump.previewed.is_none()
                        && open.elapsed() > Duration::from_secs(12)
                    {
                        return Err("No preview arrived. Choose a different source.");
                    }
                    None
                }
                Err(_) => break,
            };
            pump.deliver(&dst, input, ctx, start)?;
        }
        Ok(())
    }
}

impl Source {
    pub(in crate::voice) fn accepts(&self, timestamp: Instant) -> bool {
        self.state_at(timestamp).is_some()
    }

    pub(super) fn state_at(&self, acquired: Instant) -> Option<(bool, Option<Instant>)> {
        let gate = self.gate.lock().unwrap();
        // Switch and resume approves the replacement worker's preview, even
        // for a static desktop. It never approves the old worker's packets.
        let cache_cut = gate.since.filter(|_| !gate.reviewed_switch);
        // The timer can return the same value on either side of a control
        // change. Only a strictly later capture is safe to publish.
        (!self.closed() && gate.since.is_none_or(|t| acquired > t))
            .then_some((gate.paused, cache_cut))
    }
    pub(in crate::voice::screen) fn paused(&self) -> bool {
        self.gate.lock().unwrap().paused
    }
    pub(in crate::voice::screen) fn pause(&self, paused: bool) {
        let mut gate = self.gate.lock().unwrap();
        if self.live() && gate.paused != paused {
            self.set_gate(&mut gate, paused);
            gate.reviewed_switch = false;
        }
    }
    fn set_gate(&self, gate: &mut Gate, paused: bool) {
        self.sound.pause(paused);
        gate.paused = paused;
        gate.since = Some(Instant::now());
        self.keyframe();
    }
    pub(in crate::voice::screen) fn switch(self: &Arc<Self>, preview: &Arc<Self>) -> bool {
        if Arc::ptr_eq(self, preview)
            || preview.live()
            || preview.preview().is_none()
            || self.capture_fps != preview.capture_fps
        {
            return false;
        }
        let mut gate = self.gate.lock().unwrap();
        let Some(old) = gate.worker.upgrade() else {
            return false;
        };
        let Some(new) = preview.gate.lock().unwrap().worker.upgrade() else {
            return false;
        };
        if Arc::ptr_eq(&old, &new) {
            return false;
        }
        // No worker holds a destination lock while encoding, waiting on the
        // system or finalising. A picker that closed during review loses here.
        let mut previous = old.0.lock().unwrap();
        let mut next = new.0.lock().unwrap();
        if !gate.paused
            || !self.live()
            || preview.closed()
            || previous.as_ref().is_none_or(|s| !Arc::ptr_eq(s, self))
            || next.as_ref().is_none_or(|s| !Arc::ptr_eq(s, preview))
        {
            return false;
        }
        *previous = None;
        *next = Some(self.clone());
        gate.worker = Arc::downgrade(&new);
        preview.close();
        self.set_gate(&mut gate, false);
        gate.reviewed_switch = true;
        true
    }
}

// A neutral, source-independent pause symbol. Reuse it for keyframes and
// late viewers. No pixels from a paused desktop enter the encoder.
pub(super) fn slate() -> VideoFrame {
    let mut pixels = Vec::with_capacity(640 * 360 * 4);
    for y in -180_i32..180 {
        for x in -320_i32..320 {
            let r = x * x + y * y;
            let light = (28 - r / 2300).max(0) as u8;
            let color = if (6..=15).contains(&x.abs()) && y.abs() <= 19 {
                [145, 239, 212, 255]
            } else if (44 * 44..=46 * 46).contains(&r) {
                [68, 144, 139, 255]
            } else if r < 44 * 44 {
                [35, 62, 71, 255]
            } else {
                [13 + light / 4, 18 + light, 28 + light, 255]
            };
            pixels.extend_from_slice(&color);
        }
    }
    VideoFrame {
        vframe: pixels,
        size: (640, 360),
        pix_fmt: scrcap::PixFmt::Rgba,
        ts: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_rejects_an_in_flight_frame_and_queued_packet_on_the_same_clock_tick() {
        let src = Source::new().unwrap();
        let mut rx = src.subscribe().unwrap();
        let mut pump = Pump::default();
        let ctx = eg::Context::default();
        src.start(false);
        src.peers(1);
        src.pause(true);
        src.pause(false);

        // Two Instant::now() calls may return the same value. Model that
        // exact tick, irrespective of the host's timer resolution.
        let cut = src.gate.lock().unwrap().since.unwrap();
        pump.deliver(&src, Some(frame::fixture(640, 360)), &ctx, cut)
            .unwrap();
        assert!(pump.latest.is_none());
        assert!(rx.try_recv().is_err());
        assert!(!src.accepts(cut));
        let fresh = cut + Duration::from_nanos(1);
        assert!(src.accepts(fresh));
        pump.deliver(&src, Some(frame::fixture(320, 180)), &ctx, fresh)
            .unwrap();
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
    }

    #[test]
    fn a_cached_picture_from_the_cutover_tick_is_never_replayed() {
        let src = Source::new().unwrap();
        let ctx = eg::Context::default();
        let mut pump = Pump::default();
        src.start(false);
        // Capture a desktop with no viewers. A viewer joins immediately
        // after a pause and resume, before any new pixels have arrived.
        pump.step(&src, Some(frame::fixture(320, 180)), &ctx)
            .unwrap();
        src.pause(true);
        src.pause(false);
        let cut = src.gate.lock().unwrap().since.unwrap();
        pump.last_input = Some(cut);
        src.peers(1);
        pump.deliver(&src, None, &ctx, cut + Duration::from_nanos(1))
            .unwrap();
        assert!(pump.latest.is_none());
        assert!(src.subscribe().unwrap().try_recv().is_err());
    }

    #[test]
    fn a_pause_before_the_first_live_tick_invalidates_the_initial_preview() {
        let src = Source::new().unwrap();
        let mut rx = src.subscribe().unwrap();
        let mut pump = Pump::default();
        let ctx = eg::Context::default();
        pump.step(&src, Some(frame::fixture(320, 180)), &ctx)
            .unwrap();
        assert!(src.preview().is_some());
        src.start(false);
        src.peers(1);
        src.pause(true);
        src.pause(false);
        let cut = src.gate.lock().unwrap().since.unwrap();
        pump.deliver(&src, None, &ctx, cut + Duration::from_nanos(1))
            .unwrap();
        assert!(pump.latest.is_none());
        assert!(rx.try_recv().is_err());
        pump.step(&src, Some(frame::fixture(640, 360)), &ctx)
            .unwrap();
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        assert_eq!(pump.frame.size, (640, 360));
    }

    #[test]
    fn a_pause_and_resume_between_capture_ticks_cannot_reuse_old_pixels() {
        let src = Source::new().unwrap();
        let mut rx = src.subscribe().unwrap();
        let mut pump = Pump::default();
        let ctx = eg::Context::default();
        src.start(false);
        src.peers(1);
        pump.step(&src, Some(frame::fixture(320, 180)), &ctx)
            .unwrap();
        rx.try_recv().unwrap();
        src.pause(true);
        let pending = Instant::now();
        src.pause(false);
        pump.deliver(&src, Some(frame::fixture(640, 360)), &ctx, pending)
            .unwrap();
        pump.step(&src, None, &ctx).unwrap();
        assert!(pump.latest.is_none() && rx.try_recv().is_err());
        pump.step(&src, Some(frame::fixture(320, 180)), &ctx)
            .unwrap();
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        src.close();
    }

    #[test]
    fn pause_excludes_captured_pixels_and_revokes_samples_already_in_the_queue() {
        let src = Source::new().unwrap();
        let mut rx = src.subscribe().unwrap();
        let mut p = Pump::default();
        let ctx = eg::Context::default();
        src.start(false);
        src.peers(1);
        p.step(&src, Some(frame::fixture(320, 180)), &ctx).unwrap();
        let old = rx.try_recv().unwrap();
        assert!(src.accepts(old.timestamp));
        src.pause(true);
        assert!(!src.accepts(old.timestamp));
        let mut private = frame::fixture(800, 600);
        private.vframe.fill(112);
        p.step(&src, Some(private.clone()), &ctx).unwrap();
        let card = rx.try_recv().unwrap();
        assert!(frame::keyframe(&card.data).unwrap());
        assert_eq!(p.frame.size, (640, 360));
        assert!(p.latest.as_ref().unwrap().vframe == slate().vframe);
        let captured = Instant::now();
        src.pause(false);
        p.deliver(&src, Some(private), &ctx, captured).unwrap();
        p.step(&src, None, &ctx).unwrap();
        assert!(rx.try_recv().is_err());
        assert!(!src.accepts(card.timestamp));
        p.step(&src, Some(frame::fixture(320, 180)), &ctx).unwrap();
        let resumed = rx.try_recv().unwrap();
        assert!(frame::keyframe(&resumed.data).unwrap());
        assert_eq!(p.frame.size, (320, 180));
        assert!(src.accepts(resumed.timestamp));
    }

    #[test]
    fn worker_handover_is_atomic_and_an_old_system_callback_cannot_close_the_new_window() {
        let source = Source::new().unwrap();
        let mut old = Window::attach(&source);
        let mut rx = source.subscribe().unwrap();
        let ctx = eg::Context::default();
        source.start(false);
        source.peers(1);
        for width in [300, 400, 500] {
            source.pause(true);
            let next = Source::new().unwrap();
            let new = Window::attach(&next);
            let mut review = Pump::default();
            assert!(!source.switch(&next));
            review
                .step(&next, Some(frame::fixture(width, 180)), &ctx)
                .unwrap();
            let stale = old.current().unwrap().0;
            assert!(source.switch(&next));
            assert!(old.current().is_none() && next.closed() && !source.paused());
            old.finish(Err("Expired window"));
            assert!(source.live() && source.error().is_none());
            assert!(!source.accepts(stale));
            let (start, active) = new.current().unwrap();
            assert!(Arc::ptr_eq(&active, &source));
            let after = active.gate.lock().unwrap().since.unwrap() + Duration::from_nanos(1);
            review
                .deliver(&active, None, &ctx, start.max(after))
                .unwrap();
            assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
            assert_eq!(review.frame.size, (width, 180));
            old = new;
        }
        old.finish(Ok(()));
        assert!(source.closed());
    }

    #[test]
    fn a_closed_private_window_cannot_resume_or_end_the_active_share() {
        let source = Source::new().unwrap();
        let original = Window::attach(&source);
        source.start(false);
        source.pause(true);
        let preview = Source::new().unwrap();
        let pending = Window::attach(&preview);
        Pump::default()
            .step(
                &preview,
                Some(frame::fixture(240, 120)),
                &eg::Context::default(),
            )
            .unwrap();
        pending.finish(Ok(()));
        assert!(!source.switch(&preview));
        assert!(source.live() && source.paused() && original.current().is_some());
        source.close();
        assert!(original.current().is_none());
    }
}
