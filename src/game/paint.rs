use super::*;
use crate::{icons as i, theme::Palette, widgets as w, C};

/// Draw the same shapes in the settings preview and the transparent viewport.
/// Opacity applies to the background. Names keep their contrast during play.
pub(super) fn list(
    ui: &eg::Ui,
    area: eg::Rect,
    app: &App,
    prefs: Prefs,
    rows: &[Row<'_>],
    extra: usize,
    messages: &std::collections::VecDeque<chat::Line>,
) {
    let p = Palette::default();
    let count = rows.len() + usize::from(extra > 0);
    let size = prefs.size(count + 2 * messages.len());
    let unit = (area.width() / size.x).min(area.height() / size.y);
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    let alpha = (prefs.opacity * 255 / 100) as u8;
    let base = C::from_rgba_unmultiplied(9, 14, 23, alpha);
    let lit = C::from_rgba_unmultiplied(8, 46, 40, alpha.saturating_add(16));
    let font = eg::FontId::new(13.5 * unit, eg::FontFamily::Name("Semibold".into()));
    let at = |n: usize| {
        let start = if prefs.corner.bottom() {
            2 * messages.len()
        } else {
            0
        };
        let y = (n + start) as f32 * ROW + ROW * 0.5;
        area.left_top() + eg::vec2(19.5, y) * unit
    };
    let mint = C::from_rgb(107, 243, 187);
    for (index, row) in rows.iter().enumerate() {
        let center = at(index);
        let active = matches!(row.status, Status::Talking(_));
        let warning = row.status == Status::SpeakingMuted;
        let ink = if warning {
            C::WHITE
        } else if active {
            mint
        } else {
            C::from_rgb(245, 247, 255)
        };
        let rect = eg::Rect::from_min_size(
            center - eg::Vec2::splat(17. * unit),
            eg::vec2(if prefs.names { WIDTH - 5. } else { 34. }, 34.) * unit,
        );
        let radius = (17. * unit).round() as u8;
        let chip = if warning {
            C::from_rgb(143, 41, 50)
        } else if active {
            lit
        } else {
            base
        };
        painter.rect_filled(rect, radius, chip);
        if active && prefs.names {
            painter.rect_stroke(
                rect,
                radius,
                eg::Stroke::new(1_f32, mint.gamma_multiply(0.52)),
                eg::StrokeKind::Inside,
            );
        }
        let shape = app.avatar_shape(row.user);
        shape.fill(
            &painter,
            eg::Rect::from_center_size(center, eg::Vec2::splat(27. * unit)),
            p.bg,
        );
        app.avatar_at(
            ui,
            p,
            row.user,
            eg::Rect::from_center_size(center, eg::Vec2::splat(25. * unit)),
            chip,
            false,
        );
        if active {
            shape.outline(
                &painter,
                eg::Rect::from_center_size(center, eg::Vec2::splat(29. * unit)),
                eg::Stroke::new(2.1 * unit, mint),
            );
        }
        if prefs.names {
            let mut job = eg::text::LayoutJob::simple_singleline(
                crate::chat::preview(row.label, 64),
                font.clone(),
                ink,
            );
            job.wrap.max_width = (WIDTH - 79.) * unit;
            job.wrap.max_rows = 1;
            job.wrap.overflow_character = Some('…');
            let text = painter.layout_job(job);
            let start = center + eg::vec2(23. * unit, -text.size().y * 0.5);
            painter.galley_with_override_text_color(
                start + eg::vec2(0., unit),
                text.clone(),
                C::from_black_alpha(155),
            );
            painter.galley(start, text, ink);
        }
        let end = if prefs.names {
            rect.right_center() - eg::vec2(19. * unit, 0.)
        } else {
            center + eg::vec2(13., 9.) * unit
        };
        if !prefs.names && row.status != Status::Quiet {
            painter.circle_filled(end, 8. * unit, p.rail);
        }
        let size = if prefs.names { 15. } else { 11. } * unit;
        let mark = |glyph, tint| w::icon(&painter, end, glyph, size, tint);
        match row.status {
            Status::Deaf => mark(i::HEADPHONE_OFF, p.danger),
            Status::Muted => mark(i::MIC_OFF, p.danger),
            Status::SpeakingMuted => mark(i::MIC_OFF, C::WHITE),
            Status::LocalMute => mark(i::VOLUME_X, p.secondary),
            Status::Talking(level) => {
                let slot = eg::Rect::from_center_size(end, eg::Vec2::splat(size));
                let animate = prefs.mode != Mode::Off
                    && (app.call.is_some() || settings::preview_motion(ui, slot));
                crate::motion::speaking_wave(
                    &painter,
                    slot,
                    mint,
                    row.user["id"].as_i64().unwrap_or_default(),
                    level,
                    animate,
                );
            }
            Status::Quiet => {}
        }
    }
    for (n, line) in messages.iter().enumerate() {
        let start = if prefs.corner.bottom() { 0 } else { count };
        let pos = area.left_top() + eg::vec2(2.5, (start + 2 * n) as f32 * ROW + 3.) * unit;
        let rect = eg::Rect::from_min_size(pos, eg::vec2(WIDTH - 5., ROW * 2. - 6.) * unit);
        painter.rect_filled(rect, (11. * unit) as u8, base);
        for (text, font, color, offset, lines) in [
            (&line.author, font.clone(), mint, 7., 1),
            (
                &line.body,
                eg::FontId::proportional(13. * unit),
                C::WHITE,
                26.,
                2,
            ),
        ] {
            let mut job = eg::text::LayoutJob::simple_singleline(text.clone(), font, color);
            job.wrap.max_width = (WIDTH - 27.) * unit;
            job.wrap.max_rows = lines;
            job.wrap.overflow_character = Some('…');
            painter.galley(
                pos + eg::vec2(11., offset) * unit,
                painter.layout_job(job),
                color,
            );
        }
    }
    if extra > 0 {
        let center = at(rows.len());
        let label = if prefs.names {
            format!("+{extra} in call")
        } else {
            format!("+{extra}")
        };
        let text = painter.layout_no_wrap(label, eg::FontId::proportional(12.5 * unit), p.text);
        let start = center + eg::vec2(-8. * unit, -text.size().y * 0.5);
        painter.rect_filled(
            eg::Rect::from_min_size(start, text.size()).expand2(eg::vec2(9., 6.) * unit),
            (13. * unit) as u8,
            base,
        );
        painter.galley(start, text, p.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_current_speakers_animate_in_named_and_avatar_only_overlays() {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let mut app = App {
            call: Some(Voice::test_call()),
            identity: json!({"id":1, "username":"Local"}),
            ..App::default()
        };
        let call = app.call.as_mut().unwrap();
        call.roster = vec![json!({"id":7,"username":"Really long name for a caller"})];
        call.receive("voice-speaking", &json!({"userId":7,"speaking":true}));
        let ctrl = call.audio.clone();
        ctrl.level.store(83, Relaxed);
        ctrl.speaking.store(true, Relaxed);
        let draw = |app: &App, names, scale, time| {
            let prefs = Prefs {
                names,
                ..Default::default()
            };
            let rows = callers(app, app.call.as_ref().unwrap());
            let area = eg::Rect::from_min_size(eg::pos2(10., 10.), prefs.size(rows.len()) * scale);
            let output = ctx.run_ui(
                eg::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    list(ui, area, app, prefs, &rows, 0, &Default::default());
                },
            );
            let mut bars = vec![];
            for item in output.shapes {
                if let eg::Shape::Rect(r) = item.shape {
                    if r.fill == C::from_rgb(107, 243, 187) {
                        assert!(area.contains_rect(r.rect));
                        bars.push(r.rect);
                    }
                }
            }
            bars
        };
        let mut time = 0.;
        for names in [false, true] {
            for scale in [0.75, 1.5] {
                let a = draw(&app, names, scale, time);
                assert_eq!(a.len(), 10);
                time += 0.09;
                let b = draw(&app, names, scale, time);
                assert_ne!(&a[..5], &b[..5]);
                assert_ne!(&a[5..], &b[5..]);
                time += 0.09;
            }
        }
        ctrl.mute.store(true, Relaxed);
        assert_eq!(draw(&app, true, 1., 1.).len(), 5);
        let call = app.call.as_mut().unwrap();
        call.roster[0]["isDeafened"] = json!(true);
        assert!(draw(&app, true, 1., 1.1).is_empty());
        ctrl.mute.store(false, Relaxed);
        assert_eq!(draw(&app, true, 1., 1.2).len(), 5);
        crate::motion::set_reduced(&ctx);
        let sample = draw(&app, false, 1., 1.3);
        ctrl.level.store(3, Relaxed);
        assert_eq!(sample, draw(&app, false, 1., 1.6));
        ctrl.speaking.store(false, Relaxed);
        assert!(draw(&app, false, 1., 1.7).is_empty());
    }
}
