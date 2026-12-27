//! Shared building blocks for Haven's native dialogs. Each owner keeps its
//! navigation, drafts, permissions and dismissal policy.
use super::*;
use crate::{icons as i, motion, R};
#[cfg(test)]
pub(crate) mod harness;

pub(crate) fn modal(ctx: &eg::Context, id: eg::Id, p: Palette) -> eg::Modal {
    eg::Modal::new(id)
        .area(eg::Modal::default_area(id).fade_in(!motion::reduced(ctx)))
        .frame(panel(p).inner_margin(0))
        .backdrop_color(C::from_black_alpha(if crate::theme::light(p.bg) {
            86
        } else {
            130
        }))
}

pub(crate) fn region(ui: &mut eg::Ui, rect: eg::Rect, id: impl std::hash::Hash) -> eg::Ui {
    let mut child = ui.new_child(
        eg::UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(eg::Layout::top_down(eg::Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child
}

pub(crate) fn done(ui: &mut eg::Ui, p: Palette) -> bool {
    done_in(ui, p, crate::language::Language::English)
}
pub(crate) fn done_in(ui: &mut eg::Ui, p: Palette, lang: crate::language::Language) -> bool {
    hand(ui.button(bold(lang.tr("Done"), 14.).color(p.accent)))
        .on_hover_text(format!("{} · Esc", lang.tr("Close")))
        .clicked()
}

pub(crate) fn tab<T: PartialEq>(
    ui: &mut eg::Ui,
    p: Palette,
    current: &mut T,
    value: T,
    label: &str,
) -> bool {
    let text = bold(label, 14.).color(if *current == value {
        p.accent
    } else {
        p.secondary
    });
    hand(ui.selectable_value(current, value, text)).changed()
}

/// Search keeps the same width after typing. Reserve both icons inside the
/// field, so clicking Clear can't move adjacent controls under the pointer.
pub(crate) fn search(
    ui: &mut eg::Ui,
    p: Palette,
    value: &mut String,
    width: f32,
    hint: &str,
) -> eg::Response {
    search_field(ui, p, value, width, hint, true)
}

/// A sidebar can share the window with a conversation that owns Ctrl/Cmd+F.
pub(crate) fn search_field(
    ui: &mut eg::Ui,
    p: Palette,
    value: &mut String,
    width: f32,
    hint: &str,
    shortcut: bool,
) -> eg::Response {
    let id = ui.make_persistent_id(("find", hint));
    let focused = ui.memory(|m| m.has_focus(id));
    let escape = ui.is_enabled()
        && focused
        && !value.is_empty()
        && ui.input_mut(|i| i.consume_key(eg::Modifiers::NONE, eg::Key::Escape));
    let focus = shortcut
        && ui.is_enabled()
        && ui.input_mut(|i| i.consume_key(eg::Modifiers::COMMAND, eg::Key::F));
    let mut input = ui.edit(
        eg::TextEdit::singleline(value)
            .id(id)
            .hint_text(hint)
            .char_limit(100)
            .margin(eg::Margin {
                left: 30,
                right: 28,
                top: 8,
                bottom: 8,
            })
            .desired_width(width.max(88.)),
    );
    icon(
        ui.painter(),
        input.rect.left_center() + eg::vec2(15., 0.),
        i::SEARCH,
        15.,
        if input.has_focus() { p.accent } else { p.muted },
    );
    let clear = !value.is_empty() && {
        let rect = eg::Rect::from_center_size(
            input.rect.right_center() - eg::vec2(15., 0.),
            eg::Vec2::splat(26.),
        );
        let r = hand(ui.interact(rect, id.with("clear"), eg::Sense::click()))
            .on_hover_text("Clear search");
        r.widget_info(|| {
            eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), "Clear search")
        });
        icon(
            ui.painter(),
            rect.center(),
            i::X,
            15.,
            if r.hovered() || r.has_focus() {
                p.text
            } else {
                p.muted
            },
        );
        r.clicked()
    };
    if clear || escape {
        value.clear();
        input.mark_changed();
    }
    if focus || escape || clear {
        input.request_focus();
    }
    input
}

pub(crate) fn group(ui: &mut eg::Ui, p: Palette, contents: impl FnOnce(&mut eg::Ui)) {
    eg::Frame::new()
        .fill(p.card)
        .stroke(stroke(p))
        .corner_radius(p.radius.clamp(6, 12))
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 7.;
            ui.visuals_mut().widgets.inactive.bg_fill = p.line;
            contents(ui);
        });
}

pub(crate) fn hint(ui: &mut eg::Ui, p: Palette, text: &str) {
    ui.label(R::new(text).color(p.secondary).size(13.));
}

/// Paint the shared focus, hover and hit area for a choice with a custom preview.
pub(crate) fn choice_frame(
    ui: &mut eg::Ui,
    p: Palette,
    size: eg::Vec2,
    title: &str,
) -> (eg::Rect, eg::Response) {
    let (rect, r) = ui.allocate_exact_size(size, eg::Sense::click());
    r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), title));
    let hot = motion::toggle(
        ui.ctx(),
        r.id.with("hover"),
        r.hovered() || r.has_focus(),
        motion::HOVER,
    );
    let draw = ui.painter();
    draw.rect_filled(rect, 10, p.card.lerp_to_gamma(p.active, hot));
    draw.rect_stroke(
        rect,
        10,
        eg::Stroke::new(1_f32 + hot, p.line.lerp_to_gamma(p.accent, hot)),
        eg::StrokeKind::Inside,
    );
    icon(
        draw,
        rect.right_top() + eg::vec2(-20., 28.),
        i::CHEVRON_RIGHT,
        16.,
        p.muted.lerp_to_gamma(p.accent, hot),
    );
    (rect, hand(r))
}

/// One of a short set of choices. Leave room for scope or limits below the verb.
pub(crate) fn choice(
    ui: &mut eg::Ui,
    p: Palette,
    width: f32,
    glyph: char,
    title: &str,
    detail: &str,
) -> eg::Response {
    let (rect, r) = choice_frame(ui, p, eg::vec2(width, 112.), title);
    let draw = ui.painter();
    let at = rect.left_top() + eg::vec2(14., 13.);
    draw.rect_filled(
        eg::Rect::from_min_size(at, eg::Vec2::splat(32.)),
        8,
        p.accent.gamma_multiply(0.12),
    );
    icon(draw, at + eg::Vec2::splat(16.), glyph, 18., p.accent);
    for (text, y, font, ink, lines) in [
        (
            title,
            38.,
            eg::FontId::new(15., eg::FontFamily::Name("Semibold".into())),
            p.text,
            1,
        ),
        (detail, 60., eg::FontId::proportional(12.5), p.secondary, 2),
    ] {
        let mut job = eg::text::LayoutJob::simple_singleline(text.to_string(), font, ink);
        job.wrap.max_width = (width - 28.).max(1.);
        job.wrap.max_rows = lines;
        let galley = draw.layout_job(job);
        draw.galley(at + eg::vec2(0., y), galley, ink);
    }
    r
}

/// A switch represents an immediate preference. The label and the painted
/// track form a single keyboard-accessible target.
pub(crate) fn switch(ui: &mut eg::Ui, p: Palette, value: &mut bool, label: &str) -> eg::Response {
    let width = ui.available_width();
    let galley = ui.painter().layout(
        label.into(),
        eg::FontId::new(15., eg::FontFamily::Name("Semibold".into())),
        p.text,
        (width - 56.).max(1.),
    );
    let (rect, mut r) = ui.allocate_exact_size(
        eg::vec2(width, galley.size().y.max(26.)),
        eg::Sense::click(),
    );
    if r.clicked() {
        *value = !*value;
        r.mark_changed();
    }
    ui.painter().galley(
        rect.left_center() - eg::vec2(0., galley.size().y / 2.),
        galley,
        p.text,
    );
    track(ui, p, rect, r, *value, label)
}

/// For a list item with a separate title and other actions. The caller
/// commits the change and can keep the previous state if the write fails.
pub(crate) fn row_switch(ui: &mut eg::Ui, p: Palette, value: bool, label: &str) -> eg::Response {
    let (rect, r) = ui.allocate_exact_size(eg::vec2(40., 30.), eg::Sense::click());
    track(ui, p, rect, r, value, label)
}

fn track(
    ui: &eg::Ui,
    p: Palette,
    rect: eg::Rect,
    r: eg::Response,
    value: bool,
    label: &str,
) -> eg::Response {
    r.widget_info(|| eg::WidgetInfo::selected(eg::WidgetType::Checkbox, r.enabled(), value, label));
    let t = motion::smooth(motion::toggle(
        ui.ctx(),
        r.id.with("switch"),
        value,
        motion::TAP,
    ));
    let track =
        eg::Rect::from_center_size(rect.right_center() - eg::vec2(20., 0.), eg::vec2(38., 22.));
    let ink = p.muted.lerp_to_gamma(p.accent, t);
    let draw = ui.painter();
    draw.rect_filled(track, 11, p.input.lerp_to_gamma(p.accent, t));
    draw.rect_stroke(
        track,
        11,
        eg::Stroke::new(1_f32, ink),
        eg::StrokeKind::Inside,
    );
    if r.has_focus() || r.hovered() {
        draw.rect_stroke(
            track.expand(2.),
            13,
            eg::Stroke::new(1.5_f32, p.accent),
            eg::StrokeKind::Outside,
        );
    }
    draw.circle_filled(
        track.left_center() + eg::vec2(11. + 16. * t, 0.),
        7.,
        p.secondary.lerp_to_gamma(p.on_accent, t),
    );
    hand(r)
}
