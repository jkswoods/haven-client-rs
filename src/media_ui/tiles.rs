//! Fixed-size tiles. Videos wait for Play and never start a metadata
//! download in the timeline. A spoiler reserves its final footprint.
use super::*;

pub(super) struct Grid {
    pub cols: usize,
    pub width: f32,
    pub shown: usize,
    expanded: bool,
    id: eg::Id,
}
impl Grid {
    pub fn new(ui: &eg::Ui, width: f32, pics: &[Picture]) -> Self {
        let count = pics.len();
        let cols = match count {
            0 | 1 => 1,
            _ if width < 198. => 1,
            2 | 4 => 2,
            _ if width < 315. => 2,
            _ => 3,
        };
        let id = ui.id().with(("upload-grid", count, &pics[0].url));
        let expanded = count > cols * 3 && ui.data(|d| d.get_temp::<bool>(id).unwrap_or_default());
        Self {
            cols,
            width: ((width - 4. * (cols - 1) as f32) / cols as f32).max(1.),
            shown: if expanded { count } else { count.min(cols * 3) },
            expanded,
            id,
        }
    }
    pub fn more(&self, ui: &mut eg::Ui, count: usize) {
        if !self.expanded && count <= self.shown {
            return;
        }
        let label = if self.expanded {
            "Show fewer".into()
        } else {
            format!("Show {} more", count - self.shown)
        };
        if w::hand(ui.button(label)).clicked() {
            ui.data_mut(|d| d.insert_temp(self.id, !self.expanded));
        }
    }
}

pub(super) fn cover(ui: &eg::Ui, p: Palette, r: eg::Response) -> bool {
    let rect = r.rect;
    let paint = ui.painter_at(rect);
    paint.rect_filled(
        rect,
        p.radius,
        if r.hovered() || r.has_focus() {
            p.hover
        } else {
            p.input
        },
    );
    let label = if rect.width() > 157. {
        "Reveal attachment"
    } else {
        "Reveal"
    };
    let name = rect.height() > 62. && rect.width() > 62.;
    let center = rect.center() - eg::vec2(0., if name { 10. } else { 0. });
    w::icon(&paint, center, i::EYE_OFF, 19., p.secondary);
    if name {
        paint.text(
            center + eg::vec2(0., 23.),
            eg::Align2::CENTER_CENTER,
            label,
            eg::FontId::proportional(13.),
            p.secondary,
        );
    }
    r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, true, "Reveal attachment"));
    w::hand(r).on_hover_text("Reveal this attachment").clicked()
}

pub(super) fn movie(
    ui: &eg::Ui,
    p: Palette,
    file: &Attachment,
    r: eg::Response,
    busy: bool,
    locked: bool,
) -> Option<Action> {
    let rect = r.rect;
    let paint = ui.painter_at(rect);
    let hovered = r.hovered() || r.has_focus();
    paint.rect_filled(rect, p.radius, if hovered { p.hover } else { p.card });
    let label = rect.height() >= 70.;
    let center = rect.center() - eg::vec2(0., if label { 7. } else { 0. });
    paint.circle_filled(
        center,
        if rect.height() > 106. { 21. } else { 16. },
        p.input,
    );
    w::icon(
        &paint,
        center,
        if locked { i::LOCK_KEYHOLE } else { i::PLAY },
        19.,
        if locked { p.muted } else { p.accent },
    );
    if label {
        let name = preview(&file.name, ((rect.width() - 18.) / 8.).max(3.) as usize);
        let text = rect.shrink2(eg::vec2(7., 6.));
        paint.with_clip_rect(text.intersect(ui.clip_rect())).text(
            text.center_bottom(),
            eg::Align2::CENTER_BOTTOM,
            name,
            eg::FontId::proportional(12.),
            p.text,
        );
    }
    if rect.height() >= 98. {
        let badge = if file.encrypted {
            i::LOCK_KEYHOLE
        } else {
            i::CLAPPERBOARD
        };
        w::icon(&paint, rect.min + eg::vec2(17., 17.), badge, 14., p.muted);
        if !busy && !locked {
            let center = rect.right_top() + eg::vec2(-18., 18.);
            let save = ui.interact(
                eg::Rect::from_center_size(center, eg::Vec2::splat(32.)),
                r.id.with("save"),
                eg::Sense::click(),
            );
            save.widget_info(|| {
                eg::WidgetInfo::labeled(eg::WidgetType::Button, true, "Save video")
            });
            w::icon(
                &paint,
                center,
                i::DOWNLOAD,
                16.,
                if save.hovered() {
                    p.accent
                } else {
                    p.secondary
                },
            );
            if w::hand(save).on_hover_text("Save video").clicked() {
                return Some(Action::File(file.clone()));
            }
        }
    }
    r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, !locked, "Play video"));
    if locked {
        r.on_hover_text("Attachment locked");
        return None;
    }
    w::hand(r)
        .on_hover_text(format!("Play {}", file.name))
        .clicked()
        .then(|| Action::Video(file.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::dialog::harness::Dialog;
    use serde_json::json;
    struct Fixture {
        app: App,
        msg: Value,
        action: Option<Action>,
        width: f32,
    }
    fn draw(f: &mut Fixture, ctx: &eg::Context, p: Palette) {
        eg::Area::new("gallery".into())
            .fixed_pos(eg::Pos2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(f.width);
                if let Some(a) = f.app.message_content(ui, p, &f.msg, 14.) {
                    f.action = Some(a);
                }
                ui.label("Next post");
            });
    }

    #[test]
    fn mixed_grid_preserves_order_and_spoiler_size_with_explicit_movie_play() {
        for (size, width) in [(eg::vec2(520., 480.), 351.), (eg::vec2(1080., 780.), 470.)] {
            let msg = json!({"id":12,"content":"/uploads/a.mp4\nspoiler-img:/uploads/secret.png\n/uploads/b.webm"});
            let mut ui = Dialog::new(
                Fixture {
                    app: App::default(),
                    msg,
                    action: None,
                    width,
                },
                size,
                draw,
            );
            let before = ui.matches("Next post")[0];
            let first = ui.matches("a.mp4")[0];
            let middle = ui.matches("Reveal")[0];
            let last = ui.matches("b.webm")[0];
            assert!(first.center().x < middle.center().x && middle.center().x < last.center().x);
            assert!(ui.item.action.is_none() && ui.item.app.media.video.is_none());
            ui.click("Reveal");
            assert!(!ui.visible("Reveal"));
            assert_eq!(ui.matches("Next post")[0], before);
            ui.click("b.webm");
            assert!(
                matches!(&ui.item.action,Some(Action::Video(v)) if v.path == "/uploads/b.webm")
            );
            assert!(ui.item.app.media.video.is_none());
        }
    }

    #[test]
    fn large_uploads_wait_for_expansion_before_drawing_more_than_three_rows() {
        let content = (0..12)
            .map(|i| format!("/uploads/{i}.mp4"))
            .collect::<Vec<_>>()
            .join("\n");
        let msg = json!({"id":16,"content":content});
        let mut ui = Dialog::new(
            Fixture {
                app: App::default(),
                msg,
                action: None,
                width: 390.,
            },
            eg::vec2(520., 700.),
            draw,
        );
        assert!(ui.visible("8.mp4") && !ui.visible("9.mp4"));
        ui.click("Show 3 more");
        assert!(ui.visible("11.mp4"));
        ui.click("Show fewer");
        assert!(!ui.visible("11.mp4"));
    }
}
