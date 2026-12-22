//! Thumbnail-to-viewer transition. Geometry only, so closing a viewer for
//! privacy, expiry, or a room change also drops its entire transition.
use super::{reduced, Reveal, PANEL, TRAVEL};
use crate::{eg, widgets};

#[derive(Default)]
pub struct Photo(Option<Box<Origin>>);

struct Origin {
    tile: eg::Rect,
    clip: eg::Rect,
    trigger: Option<eg::Id>,
    screen: eg::Rect,
    reveal: Reveal,
}

#[derive(Clone, Copy)]
pub struct PhotoFrame {
    pub amount: f32,
    pub closing: bool,
    source: Option<(eg::Rect, eg::Rect)>,
}

impl Photo {
    /// The media grid is replaced by the viewer. Other triggers remain in
    /// the underlying window, where the feed can move as new messages arrive.
    pub fn from_tile(ui: &eg::Ui, tile: eg::Rect, trigger: Option<eg::Id>) -> Self {
        let clip = ui.clip_rect();
        if reduced(ui.ctx()) || !tile.intersect(clip).is_positive() {
            return Self::default();
        }
        Self(Some(Box::new(Origin {
            tile,
            clip,
            trigger,
            screen: ui.ctx().content_rect(),
            reveal: Reveal::open(),
        })))
    }

    pub fn in_grid(&self) -> bool {
        self.0.as_ref().is_some_and(|o| o.trigger.is_none())
    }

    /// A resize can move the original tile to a different column or offscreen.
    pub fn frame(&mut self, ctx: &eg::Context) -> PhotoFrame {
        if let Some(origin) = self.0.as_ref() {
            let closing = origin.reveal.closing();
            if origin.screen != ctx.content_rect() || reduced(ctx) {
                self.0 = None;
                return PhotoFrame {
                    amount: if closing { 0. } else { 1. },
                    closing,
                    source: None,
                };
            }
            return PhotoFrame {
                amount: origin.reveal.amount(ctx, TRAVEL, PANEL),
                closing,
                source: Some((origin.tile, origin.tile.intersect(origin.clip))),
            };
        }
        PhotoFrame {
            amount: 1.,
            closing: false,
            source: None,
        }
    }

    /// A second close or a missing source dismisses immediately. Reverse from
    /// the displayed position, even on Escape during the first few frames.
    pub fn reverse(&mut self, ctx: &eg::Context, frame: PhotoFrame) -> bool {
        let Some(origin) = self.0.as_mut() else {
            return false;
        };
        if let Some(id) = origin.trigger {
            let Some(r) = ctx.read_response(id) else {
                return false;
            };
            let moved = origin
                .tile
                .translate(r.rect.center() - origin.tile.center());
            if !moved.intersect(origin.clip).is_positive() || !r.interact_rect.is_positive() {
                return false;
            }
            origin.tile = moved;
        }
        origin.reveal.reverse(ctx, frame.amount)
    }
}

fn interpolate(a: eg::Rect, b: eg::Rect, t: f32) -> eg::Rect {
    eg::Rect::from_min_max(a.min.lerp(b.min, t), a.max.lerp(b.max, t))
}

impl PhotoFrame {
    pub fn done(self) -> bool {
        self.closing && self.amount <= 0.
    }

    pub fn paint(&self, ui: &eg::Ui, canvas: eg::Rect, full: eg::Rect, tex: &eg::TextureHandle) {
        if let Some((tile, visible)) = self.source.filter(|_| self.amount < 1.) {
            if ui.is_sizing_pass() {
                return;
            }
            let area = interpolate(tile, full, self.amount);
            let clip = interpolate(visible, canvas, self.amount);
            // Use the modal's own layer outside the canvas clip. The source
            // may be a cropped thumbnail, so interpolate the crop, not pixels.
            let draw = ui.ctx().layer_painter(ui.layer_id()).with_clip_rect(clip);
            widgets::picture(&draw, area, tex, (8. * (1. - self.amount)) as u8);
        } else {
            widgets::picture(&ui.painter_at(canvas), full, tex, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn close_reverses_from_the_visible_crop_and_finishes() {
        let ctx = eg::Context::default();
        let _ = ctx.run_ui(Default::default(), |ui| {
            let source = eg::Rect::from_min_size(eg::pos2(30., 40.), eg::vec2(90., 65.));
            let mut photo = Photo::from_tile(ui, source, None);
            photo.0.as_mut().unwrap().reveal.since -= Duration::from_millis(45);
            let frame = photo.frame(&ctx);
            assert!(!frame.closing && frame.amount > 0. && frame.amount < 1.);
            assert!(photo.reverse(&ctx, frame));
            let back = photo.frame(&ctx);
            assert!(back.closing && back.amount <= frame.amount);
            assert!(!photo.reverse(&ctx, back));
            photo.0.as_mut().unwrap().reveal.since -= Duration::from_secs(1);
            assert!(photo.frame(&ctx).done());
        });
    }

    #[test]
    fn dismiss_follows_an_onscreen_tile_but_never_targets_a_missing_one() {
        let ctx = eg::Context::default();
        let id = eg::Id::new("tile");
        let area = eg::Rect::from_min_size(eg::pos2(20., 80.), eg::vec2(100., 50.));
        let mut photo = Photo::default();
        let _ = ctx.run_ui(Default::default(), |ui| {
            ui.interact(area, id, eg::Sense::click());
            photo = Photo::from_tile(ui, area, Some(id));
        });
        let shifted = area.translate(eg::vec2(0., -25.));
        let _ = ctx.run_ui(Default::default(), |ui| {
            ui.interact(shifted, id, eg::Sense::click());
            photo.0.as_mut().unwrap().reveal.since -= Duration::from_secs(1);
            let open = photo.frame(&ctx);
            assert!(photo.reverse(&ctx, open));
            assert_eq!(photo.frame(&ctx).source.unwrap().0, shifted);
            photo = Photo::from_tile(ui, area, Some(eg::Id::new("gone")));
            photo.0.as_mut().unwrap().reveal.since -= Duration::from_secs(1);
            let open = photo.frame(&ctx);
            assert!(!photo.reverse(&ctx, open));
        });
    }

    #[test]
    fn resizing_or_reducing_motion_drops_the_old_photo_target() {
        let ctx = eg::Context::default();
        let mut photo = Photo::default();
        let _ = ctx.run_ui(Default::default(), |ui| {
            photo = Photo::from_tile(
                ui,
                eg::Rect::from_min_size(eg::pos2(20., 20.), eg::Vec2::splat(50.)),
                None,
            );
        });
        assert!(photo.0.is_some());
        let _ = ctx.run_ui(
            eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(400., 500.),
                )),
                ..Default::default()
            },
            |ui| {
                let pose = photo.frame(&ctx);
                assert_eq!(pose.amount, 1.);
                assert!(!photo.reverse(&ctx, pose));
                crate::motion::set_reduced(&ctx);
                let mut quiet = Photo::from_tile(ui, ui.clip_rect(), None);
                assert_eq!(quiet.frame(&ctx).amount, 1.);
                assert!(quiet.0.is_none());
            },
        );
    }
}
