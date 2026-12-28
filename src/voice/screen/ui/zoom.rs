//! A local crop of the selected texture. Moving around a shared document
//! never changes the transmitted picture, the audio focus or the decoder.
use super::*;
use std::time::{Duration, Instant};

pub(in crate::voice::screen) struct Zoom {
    scale: f32,
    // Centre in source coordinates, independent of window size and resolution.
    centre: eg::Vec2,
    until: Option<Instant>,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            scale: 1.,
            centre: eg::Vec2::splat(0.5),
            until: None,
        }
    }
}

impl Zoom {
    pub(super) fn active(&self) -> bool {
        self.scale > 1.
    }

    pub(super) fn control(&mut self, ui: &mut eg::Ui, p: Palette) {
        let (icon, tip) = if self.active() {
            (i::ZOOM_OUT, "Fit video · Drag the picture to pan")
        } else {
            (i::ZOOM_IN, "Zoom to 2× · Scroll over the picture to adjust")
        };
        if w::tool(ui, p, icon, tip, self.active()).clicked() {
            if self.active() {
                *self = Self::default();
            } else {
                self.scale = 2.;
                self.changed();
            }
        }
    }

    fn changed(&mut self) {
        self.until = Some(Instant::now() + Duration::from_millis(1200));
    }

    // Zoom about the pixel under the pointer. Constrain the crop separately
    // along each axis so letterboxed and portrait video never drifts away.
    fn crop(
        &mut self,
        area: eg::Rect,
        fit: eg::Vec2,
        pointer: eg::Pos2,
        factor: f32,
        drag: eg::Vec2,
    ) -> (eg::Rect, eg::Rect) {
        let before = self.scale;
        self.scale = (before * factor).clamp(1., 4.);
        if self.scale != before || drag != eg::Vec2::ZERO {
            let offset = (pointer - area.center()).clamp(-0.5 * fit * before, 0.5 * fit * before);
            self.centre +=
                offset / fit * (before.recip() - self.scale.recip()) - drag / (fit * self.scale);
            self.changed();
        }
        let full = fit * self.scale;
        let size = area.size().min(full);
        let fraction = size / full;
        self.centre = self
            .centre
            .clamp(fraction * 0.5, eg::Vec2::splat(1.) - fraction * 0.5);
        (
            eg::Rect::from_center_size(area.center(), size),
            eg::Rect::from_center_size(self.centre.to_pos2(), fraction),
        )
    }

    pub(super) fn draw(
        &mut self,
        ui: &eg::Ui,
        p: Palette,
        hit: &eg::Response,
        area: eg::Rect,
        texture: &eg::TextureHandle,
    ) -> bool {
        if !area.is_positive() || ui.is_sizing_pass() {
            return false;
        }
        let pointer = hit.hover_pos().unwrap_or(area.center());
        let mut drag = eg::Vec2::ZERO;
        let mut factor = 1.;
        if hit.hovered() && area.contains(pointer) && !eg::Popup::is_any_open(ui.ctx()) {
            let wheel = ui.input_mut(|state| {
                if state.modifiers.is_none() {
                    std::mem::take(&mut state.smooth_scroll_delta.y)
                } else {
                    0.
                }
            });
            factor = (wheel * 0.004).exp();
        }
        if self.active() {
            drag = hit.drag_delta();
            if hit.has_focus() {
                ui.input_mut(|input| {
                    for (key, direction) in [
                        (eg::Key::ArrowLeft, eg::vec2(36., 0.)),
                        (eg::Key::ArrowRight, eg::vec2(-36., 0.)),
                        (eg::Key::ArrowUp, eg::vec2(0., 36.)),
                        (eg::Key::ArrowDown, eg::vec2(0., -36.)),
                    ] {
                        if input.consume_key(eg::Modifiers::NONE, key) {
                            drag += direction;
                        }
                    }
                });
            }
        }
        if factor == 1. && !self.active() {
            return false;
        }
        let fit = fitted_rect(area, texture.size_vec2()).size();
        let (image, uv) = self.crop(area, fit, pointer, factor, drag);
        if !self.active() {
            return false;
        }
        ui.painter().add(
            eg::epaint::RectShape::filled(image, 6, eg::Color32::WHITE)
                .with_texture(texture.id(), uv),
        );
        self.overview(ui, p, area, texture, uv);
        true
    }

    // Briefly show the full picture with the visible section outlined.
    // This is the same GPU texture. Hide it at rest, including on still slides.
    fn overview(
        &self,
        ui: &eg::Ui,
        p: Palette,
        area: eg::Rect,
        texture: &eg::TextureHandle,
        uv: eg::Rect,
    ) {
        if area.width() < 245. || area.height() < 160. {
            return;
        }
        let remaining = self
            .until
            .and_then(|until| until.checked_duration_since(Instant::now()));
        if let Some(delay) = remaining {
            ui.ctx().request_repaint_after(delay);
        }
        let alpha = crate::motion::toggle(
            ui.ctx(),
            ui.id().with("overview"),
            remaining.is_some(),
            crate::motion::TAP,
        );
        if alpha <= 0. {
            return;
        }
        let size = (area.size() * 0.28).min(eg::vec2(156., 90.));
        let bounds =
            eg::Rect::from_min_size(area.right_bottom() - size - eg::Vec2::splat(16.), size);
        let thumb = fitted_rect(bounds, texture.size_vec2());
        let tint = eg::Color32::from_black_alpha(138);
        let mut draw = ui.painter().clone();
        draw.set_opacity(alpha);
        let mut card = thumb.expand(5.);
        card.min.y -= 21.;
        draw.rect_filled(card, 8, eg::Color32::from_black_alpha(215));
        draw.text(
            card.center_top() + eg::vec2(0., 13.),
            eg::Align2::CENTER_CENTER,
            format!("{:.0}%", self.scale * 100.),
            eg::FontId::proportional(13.),
            eg::Color32::WHITE,
        );
        w::picture(&draw, thumb, texture, 3);
        let view = eg::Rect::from_min_size(
            thumb.min + thumb.size() * uv.min.to_vec2(),
            thumb.size() * uv.size(),
        )
        .intersect(thumb);
        for outside in [
            eg::Rect::from_min_max(thumb.min, eg::pos2(thumb.right(), view.top())),
            eg::Rect::from_min_max(eg::pos2(thumb.left(), view.bottom()), thumb.max),
            eg::Rect::from_min_max(eg::pos2(thumb.left(), view.top()), view.left_bottom()),
            eg::Rect::from_min_max(view.right_top(), eg::pos2(thumb.right(), view.bottom())),
        ] {
            if outside.is_positive() {
                draw.rect_filled(outside, 0, tint);
            }
        }
        draw.rect_stroke(
            view,
            2,
            eg::Stroke::new(2_f32, p.accent),
            eg::StrokeKind::Inside,
        );
    }

    #[cfg(feature = "preview-examples")]
    pub(in crate::voice::screen) fn example() -> Self {
        Self {
            scale: 2.5,
            centre: eg::vec2(0.77, 0.5),
            until: Some(Instant::now() + Duration::from_secs(60)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        voice::screen::{tests::viewer, viewer::Rendered},
        widgets::dialog::harness::Dialog,
    };
    use serde_json::json;

    #[test]
    fn zoom_anchors_at_the_pointer_and_keeps_wide_and_portrait_video_in_bounds() {
        let mut zoom = Zoom::default();
        let area = eg::Rect::from_min_size(eg::pos2(80., 120.), eg::vec2(800., 500.));
        let pointer = area.center() + eg::vec2(150., -70.);
        let fit = area.size();
        let (dest, uv) = zoom.crop(area, fit, pointer, 2., eg::Vec2::ZERO);
        assert_eq!(dest, area);
        let before = (pointer - area.min) / fit;
        let after = uv.min.to_vec2() + (pointer - dest.min) / dest.size() * uv.size();
        assert!((after - before).length() < 0.00001);
        let full = eg::Rect::from_min_max(eg::Pos2::ZERO, eg::pos2(1., 1.));
        for size in [
            eg::vec2(320., 1440.),
            eg::vec2(2240., 480.),
            eg::vec2(1280., 720.),
        ] {
            let fit = fitted_rect(area, size).size();
            for (factor, pan) in [(8., 3000.), (0.45, -5000.), (0.01, 99.)] {
                let (dest, uv) = zoom.crop(area, fit, pointer, factor, eg::Vec2::splat(pan));
                assert!((1.0..=4.0).contains(&zoom.scale));
                assert!(area.expand(0.01).contains_rect(dest));
                assert!(full.expand(0.00001).contains_rect(uv));
                let scale = dest.size() / (uv.size() * fit);
                assert!((scale - eg::Vec2::splat(zoom.scale)).length() < 0.001);
            }
            assert!(!zoom.active());
            assert_eq!(zoom.centre, eg::Vec2::splat(0.5));
        }
    }

    #[test]
    fn zoom_drag_fit_and_minimise_do_not_rejoin_or_change_stream_audio() {
        for size in [eg::vec2(520., 480.), eg::vec2(1040., 700.)] {
            let (mut s, mut rx) = viewer();
            s.receive(
                "screen-share-started",
                &json!({"userId":2,"username":"Maya","streamId":"game","hasAudio":true}),
            );
            s.toggle_screen(2, &eg::Context::default());
            s.sink.set_sample(
                Feed::Screen(2),
                Rendered {
                    frame: Some(eg::ColorImage::filled([160, 90], eg::Color32::BLUE).into()),
                    count: 1,
                    error: None,
                },
            );
            s.present(Stage::Window);
            assert_eq!(rx.try_recv().unwrap().0, "stream-watch");
            assert_eq!(rx.try_recv().unwrap().0, "request-video-keyframe");
            let mut panel = Dialog::new(s, size, |screen, ctx, p| {
                eg::Area::new("watch-zoom".into())
                    .fixed_pos(eg::Pos2::ZERO)
                    .show(ctx, |ui| {
                        ui.set_min_size(ctx.content_rect().size());
                        ui.set_max_width(ctx.content_rect().width());
                        screen.viewport_contents(ui, p);
                    });
            });
            panel.click(&i::ZOOM_IN.to_string());
            assert_eq!(panel.item.zoom.scale, 2.);
            let from = (size * 0.5).to_pos2();
            panel.drag(from, from + eg::vec2(-44., 0.));
            assert!(panel.item.zoom.centre.x > 0.5);
            panel.click(&i::ZOOM_OUT.to_string());
            assert!(!panel.item.zoom.active());
            panel.click(&i::ZOOM_IN.to_string());
            panel.click(&i::MINIMIZE_2.to_string());
            assert_eq!(panel.item.stage, Stage::Picture);
            assert!(!panel.item.zoom.active());
            assert!(panel.item.audio.screen_audio(2, "game", &[]));
            assert!(rx.try_recv().is_err());
        }
    }
}
