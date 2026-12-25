//! Only the person who added a track can opt into auto-advance. Wait for
//! playback on that device, and send at most one normal finish per entry.
use super::*;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Advance {
    #[default]
    Off,
    Ready,
    Playing,
    Reported,
}

impl Advance {
    pub(super) fn selected(self) -> bool {
        !matches!(self, Self::Off)
    }
    pub(super) fn next_track(&mut self) {
        if self.selected() {
            *self = Self::Ready;
        }
    }
    pub(super) fn resync(&mut self) {
        if *self == Self::Playing {
            *self = Self::Ready;
        }
    }
    pub(super) fn manual_skip(&mut self) {
        if self.selected() {
            *self = Self::Reported;
        }
    }
}

impl Queue {
    fn finish_at(&self) -> Option<f64> {
        let local = self.local_duration?;
        let duration = self.clock.as_ref()?.duration.unwrap_or(local);
        // A different cut or version is not a reliable end marker.
        ((local - duration).abs() <= 1.0f64.min(duration * 0.02)).then_some(duration)
    }
    pub(super) fn advance_option(&mut self, ui: &mut eg::Ui, p: Palette, user: i64) {
        let owner = user > 0 && self.current.as_ref().is_some_and(|e| e.owner == user);
        let mut on = self.advance.selected();
        if !(on || owner && self.following) {
            return;
        }
        if w::hand(ui.checkbox(&mut on, "Advance my tracks in this call")).changed() {
            self.advance = if on { Advance::Ready } else { Advance::Off };
        }
        if on {
            crate::widgets::dialog::hint(
                ui,
                p,
                if self.following && owner && self.finish_at().is_none() {
                    "This file’s length differs from the room’s track. Use Skip for all to move on."
                } else {
                    "When your matching file ends, move the room to the next track. Applies only to tracks you added."
                },
            );
        }
    }
    pub(super) fn natural_end(
        &mut self,
        code: &str,
        user: i64,
        ctx: &eg::Context,
    ) -> Option<Value> {
        if matches!(self.advance, Advance::Off | Advance::Reported) {
            return None;
        }
        let current = self.current.as_ref()?;
        if !self.following || user <= 0 || current.owner != user || code.len() != 8 {
            self.advance.resync();
            return None;
        }
        let clock = self.clock.as_ref()?;
        let end = self.finish_at()?;
        if !clock.playing {
            self.advance.resync();
            return None;
        }
        let left = end - clock.time();
        if left > 0. {
            self.advance = Advance::Playing;
            ctx.request_repaint_after(Duration::from_secs_f64(left));
            return None;
        }
        if self.advance != Advance::Playing || self.busy.is_some() || self.confirm.is_some() {
            return None;
        }
        self.busy = Some(Instant::now());
        self.advance = Advance::Reported;
        // The queue owner can report a natural finish by ID. The file's
        // name, duration and contents do not need to be disclosed.
        Some(json!({"code":code,"trackId":current.id,"isSkip":false}))
    }
}
