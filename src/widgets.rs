//! Small shared native controls. Keep hit areas larger than their glyphs.
pub(crate) mod dialog;
mod edit;
use crate::{
    eg,
    theme::{bold, Palette},
    C,
};
pub(crate) use edit::{input as edit_input, EditMenu};

pub fn icon_font(size: f32) -> eg::FontId {
    eg::FontId::new(size, eg::FontFamily::Name("Icons".into()))
}
pub fn icon(at: &eg::Painter, center: eg::Pos2, glyph: char, size: f32, color: C) {
    at.text(
        center,
        eg::Align2::CENTER_CENTER,
        glyph,
        icon_font(size),
        color,
    );
}
pub fn glyph(g: char, size: f32, color: C) -> eg::RichText {
    eg::RichText::new(g).font(icon_font(size)).color(color)
}

/// The actual mute/deafen state drives the slash, including changes via
/// shortcuts and the tray. Reveal the muted glyph over the normal one so the
/// stroke and its cutout match the icon exactly, even on a translucent panel.
pub fn control_icon(ui: &eg::Ui, id: eg::Id, rect: eg::Rect, glyph: char, size: f32, color: C) {
    use crate::{icons as i, motion};
    let at = rect.center();
    let draw = ui.painter();
    if !matches!(glyph, i::MIC | i::MIC_OFF) {
        icon(draw, at, glyph, size, color);
        return;
    }
    let t = motion::toggle(
        ui.ctx(),
        id.with("mic-slash"),
        glyph == i::MIC_OFF,
        motion::TAP,
    );
    if t == 0. || t == 1. {
        icon(
            draw,
            at,
            if t == 0. { i::MIC } else { i::MIC_OFF },
            size,
            color,
        );
        return;
    }
    let edge = at.x + size * (motion::smooth(t) - 0.5);
    let (left, right) = rect.split_left_right_at_x(edge);
    icon(&draw.with_clip_rect(left), at, i::MIC_OFF, size, color);
    icon(&draw.with_clip_rect(right), at, i::MIC, size, color);
}
pub fn hand(r: eg::Response) -> eg::Response {
    if r.enabled() {
        r.on_hover_cursor(eg::CursorIcon::PointingHand)
    } else {
        r
    }
}
pub fn tool(ui: &mut eg::Ui, p: Palette, g: char, label: &str, selected: bool) -> eg::Response {
    tool_at(
        ui,
        p,
        g,
        label,
        selected,
        if ui.spacing().interact_size.y >= 32. {
            34.
        } else {
            30.
        },
        18.,
        if selected { p.accent } else { p.secondary },
    )
}
#[allow(clippy::too_many_arguments)]
pub fn tool_at(
    ui: &mut eg::Ui,
    p: Palette,
    g: char,
    label: &str,
    selected: bool,
    side: f32,
    size: f32,
    color: C,
) -> eg::Response {
    let (rect, r) = ui.allocate_exact_size(eg::vec2(side, side), eg::Sense::click());
    r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), label));
    if r.hovered() || selected || r.has_focus() {
        ui.painter().rect_filled(
            rect,
            p.radius.min(8),
            if selected { p.active } else { p.hover },
        );
    }
    control_icon(
        ui,
        r.id,
        rect,
        g,
        size,
        if r.hovered() && color == p.secondary {
            p.text
        } else {
            color
        },
    );
    hand(r).on_hover_text(label)
}
pub fn labeled(
    ui: &mut eg::Ui,
    p: Palette,
    g: char,
    label: &str,
    primary: bool,
    width: f32,
    height: f32,
) -> eg::Response {
    let (rect, r) = ui.allocate_exact_size(eg::vec2(width, height), eg::Sense::click());
    r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), label));
    let bg = if primary {
        if r.hovered() || r.has_focus() {
            p.accent.gamma_multiply(0.89)
        } else {
            p.accent
        }
    } else if r.hovered() || r.has_focus() {
        p.hover
    } else {
        p.input
    };
    ui.painter().rect_filled(rect, p.radius, bg);
    if r.has_focus() {
        ui.painter().rect_stroke(
            rect,
            p.radius,
            eg::Stroke::new(1.5_f32, if primary { p.on_accent } else { p.accent }),
            eg::StrokeKind::Inside,
        );
    }
    let fg = if primary { p.on_accent } else { p.text };
    let font = eg::FontId::new(14., eg::FontFamily::Name("Semibold".into()));
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
    let x = rect.center().x - (galley.size().x + 25.) * 0.5;
    icon(ui.painter(), eg::pos2(x + 8., rect.center().y), g, 17., fg);
    ui.painter().galley(
        eg::pos2(x + 25., rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    hand(r)
}
pub fn caption(ui: &mut eg::Ui, p: Palette, label: &str) {
    ui.label(bold(label.to_uppercase(), 11.).color(p.muted));
}
pub fn stroke(p: Palette) -> eg::Stroke {
    eg::Stroke::new(1_f32, p.line)
}
pub fn text_width(ui: &eg::Ui, t: &str, font: eg::FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(t.into(), font, C::WHITE)
        .size()
        .x
}
pub fn panel(p: Palette) -> eg::Frame {
    eg::Frame::new()
        .fill(p.bg)
        .corner_radius(16)
        .inner_margin(20)
        .stroke(stroke(p))
}
pub fn dim(p: Palette) -> eg::Frame {
    eg::Frame::new()
        .fill(p.nav)
        .corner_radius(p.radius)
        .inner_margin(13)
}
pub fn shortcut(key: &str) -> String {
    format!(
        "{}{}",
        if cfg!(target_os = "macos") {
            "⌘ "
        } else {
            "Ctrl + "
        },
        key
    )
}
/// Privacy toggles and pickers should run once per deliberate key press.
/// egui's consume_key also accepts held-key repeats and extra Alt modifiers.
pub fn command_shift(ctx: &eg::Context, key: eg::Key) -> bool {
    ctx.input_mut(|input| {
        if !input.focused {
            return false;
        }
        let mut pressed = false;
        input.events.retain(|event| {
            if let eg::Event::Key {
                key: k,
                pressed: true,
                modifiers,
                repeat,
                ..
            } = event
            {
                if *k == key
                    && modifiers.matches_exact(eg::Modifiers::COMMAND | eg::Modifiers::SHIFT)
                {
                    pressed |= !*repeat;
                    return false;
                }
            }
            true
        });
        pressed
    })
}
#[test]
fn holding_the_privacy_shortcut_cannot_turn_streamer_mode_back_off() {
    let ctx = eg::Context::default();
    let key = eg::Key::Y;
    let combo = eg::Modifiers::COMMAND | eg::Modifiers::SHIFT;
    let press = |modifiers, repeat, focused| {
        ctx.input_mut(|input| {
            input.focused = focused;
            input.events = vec![eg::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                modifiers,
                repeat,
            }];
        });
        command_shift(&ctx, key)
    };
    assert!(press(combo, false, true));
    assert!(!command_shift(&ctx, key));
    assert!(!press(combo, true, true));
    assert!(!press(combo | eg::Modifiers::ALT, false, true));
    assert!(!press(combo, false, false));
    assert!(press(combo, false, true));
}
pub fn keycap(ui: &mut eg::Ui, p: Palette, text: &str) {
    eg::Frame::new()
        .inner_margin(eg::Margin::symmetric(6, 3))
        .corner_radius(5)
        .stroke(stroke(p))
        .fill(p.input)
        .show(ui, |ui| {
            ui.label(bold(text, 11.).color(p.secondary));
        });
}
pub fn picture(painter: &eg::Painter, rect: eg::Rect, tex: &eg::TextureHandle, round: u8) {
    let uv = cover(tex.size_vec2(), rect.size());
    painter.add(eg::epaint::RectShape::filled(rect, round, C::WHITE).with_texture(tex.id(), uv));
}
pub fn cover(size: eg::Vec2, area: eg::Vec2) -> eg::Rect {
    let scale = (area.x / size.x).max(area.y / size.y).max(0.001);
    eg::Rect::from_center_size(eg::pos2(0.5, 0.5), area / size / scale)
}
