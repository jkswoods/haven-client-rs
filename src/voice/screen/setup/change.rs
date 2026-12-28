//! The existing window remains paused until the user accepts a replacement
//! or resumes it explicitly. A cancelled picker must never unpause a share.
use super::*;
use crate::voice::screen::Source;
use std::sync::atomic::Ordering::Acquire;

impl Screens {
    fn can_switch(&self) -> bool {
        self.live()
            && self.has_streams
            && !self.audio.stop.load(Acquire)
            && !self.requesting()
            && !self.options.editing()
            && !self.choosing_camera()
    }
    pub(super) fn pick_replacement(&mut self, ctx: &eg::Context) {
        if !self.can_switch() {
            return;
        }
        self.cancel_switch();
        let Some(source) = self.local.as_ref() else {
            return;
        };
        let Some(cap) = source.cap() else { return };
        source.pause(true);
        self.message = None;
        match Source::pick(self.options.parent, ctx.clone(), cap) {
            Ok(source) => self.replacement = Some(source),
            Err(message) => self.message = Some(message),
        }
        ctx.request_repaint();
    }

    pub(in crate::voice::screen) fn cancel_switch(&mut self) {
        if let Some(preview) = self.replacement.take() {
            preview.close();
            self.preview_texture = None;
            self.options.preview_since = None;
        }
    }
    pub(in crate::voice::screen) fn apply_switch(&mut self) {
        if !self.can_switch() {
            self.cancel_switch();
            return;
        }
        let Some(preview) = self.replacement.take() else {
            return;
        };
        if !self
            .local
            .as_ref()
            .is_some_and(|source| source.switch(&preview))
        {
            preview.close();
            self.message = Some(
                "Couldn’t switch windows. Choose another source or resume your original share.",
            );
        }
        self.preview_texture = None;
        self.options.preview_since = None;
    }
    pub(in crate::voice::screen) fn poll_switch(&mut self) {
        let Some(preview) = self.replacement.as_ref() else {
            return;
        };
        if preview.closed() || !self.can_switch() {
            self.message = preview.error().or(self.message);
            self.cancel_switch();
        } else if preview.preview().is_some()
            && self
                .options
                .preview_since
                .get_or_insert_with(Instant::now)
                .elapsed()
                >= Duration::from_secs(90)
        {
            self.cancel_switch();
            self.message = Some("Private preview closed. Your original share is still paused.");
        }
    }
}
