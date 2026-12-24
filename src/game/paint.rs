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
) {
    let p = Palette::default();
    let size = prefs.size(rows.len() + usize::from(extra > 0));
    let unit = (area.width() / size.x).min(area.height() / size.y);
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    let alpha = (prefs.opacity * 255 / 100) as u8;
    let base = C::from_rgba_unmultiplied(9, 14, 23, alpha);
    let lit = C::from_rgba_unmultiplied(8, 46, 40, alpha.saturating_add(16));
    let font = eg::FontId::new(13.5 * unit, eg::FontFamily::Name("Semibold".into()));
    let at = |n: usize| {
        let y = n as f32 * ROW + ROW * 0.5;
        area.left_top() + eg::vec2(19.5, y) * unit
    };
    let mint = C::from_rgb(107, 243, 187);
    for (index, row) in rows.iter().enumerate() {
        let center = at(index);
        let active = row.status == Status::Talking;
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
        let mark = |glyph, tint| {
            w::icon(
                &painter,
                end,
                glyph,
                if prefs.names { 15. } else { 11. } * unit,
                tint,
            )
        };
        match row.status {
            Status::Deaf => mark(i::HEADPHONE_OFF, p.danger),
            Status::Muted => mark(i::MIC_OFF, p.danger),
            Status::SpeakingMuted => mark(i::MIC_OFF, C::WHITE),
            Status::LocalMute => mark(i::VOLUME_X, p.secondary),
            Status::Talking => mark(i::AUDIO_LINES, mint),
            Status::Quiet => {}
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
