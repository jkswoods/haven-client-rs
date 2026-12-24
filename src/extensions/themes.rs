//! Theme tiles are painted entirely from the catalogue palette. No demo
//! account, network fetch, texture cache or temporary global style changes.
use super::*;
use crate::{eg, icons as i, motion, theme, widgets as w};
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(super) enum Filter {
    #[default]
    All,
    Light,
    Dark,
    Editor,
}
impl Filter {
    pub(super) fn accepts(self, item: &Item) -> bool {
        match self {
            Self::All => true,
            Self::Editor => {
                item.origin == Origin::BuiltIn
                    && theme::EDITORS.iter().any(|(name, _)| item.name == *name)
            }
            Self::Light | Self::Dark => (self == Self::Light) == theme::light(item.preview.bg),
        }
    }
}

const GAP: f32 = 10.;
const HEIGHT: f32 = 116.;

impl Manager {
    pub(crate) fn open_gallery(&mut self, query: &str) {
        self.open = true;
        self.plugins = query == "plugins";
        self.search.clear();
        self.filter = match query {
            "light" => Filter::Light,
            "dark" => Filter::Dark,
            "editor" => Filter::Editor,
            _ => {
                if let Some((name, _)) =
                    theme::presets().find(|(n, _)| n.eq_ignore_ascii_case(query))
                {
                    self.search.push_str(name);
                }
                Filter::All
            }
        };
    }

    pub(crate) fn gallery_choice(&self, ui: &mut eg::Ui, p: Palette) -> eg::Response {
        let width = ui.available_width();
        let title = "Themes & plugins";
        let wide = width >= 490.;
        let size = if wide {
            eg::vec2(186., 82.)
        } else {
            eg::vec2(111., 54.)
        };
        let (bounds, r) = w::dialog::choice_frame(ui, p, eg::vec2(width, size.y + 24.), title);
        let preview = eg::Rect::from_min_size(bounds.min + eg::Vec2::splat(12.), size);
        sample(ui.painter(), preview, p);
        ui.painter().rect_stroke(
            preview,
            p.radius.clamp(3, 9),
            w::stroke(p),
            eg::StrokeKind::Outside,
        );
        let label = if self.prefs.safe {
            "Safe mode".to_owned()
        } else {
            let mode = if theme::light(p.bg) { "Light" } else { "Dark" };
            let name = self
                .items
                .iter()
                .find(|it| it.key == self.prefs.theme && it.preview == p)
                .or_else(|| {
                    self.items
                        .iter()
                        .find(|it| it.kind == Kind::Theme && it.preview == p)
                })
                .map_or("Harbour", |it| &it.name);
            format!("{name}  ·  {mode}")
        };
        let mut copy = w::dialog::region(
            ui,
            eg::Rect::from_min_max(
                preview.right_center() + eg::vec2(16., if wide { -34. } else { -21. }),
                bounds.max - eg::vec2(33., 0.),
            ),
            "current-theme",
        );
        copy.spacing_mut().item_spacing.y = 4.;
        copy.add(
            eg::Label::new(theme::bold(title, 16.))
                .selectable(false)
                .truncate(),
        );
        copy.add(
            eg::Label::new(theme::bold(&label, 13.).color(p.accent))
                .selectable(false)
                .truncate(),
        );
        if wide {
            copy.add(
                eg::Label::new(
                    eg::RichText::new("Appearance, client plugins and server extensions")
                        .color(p.secondary)
                        .size(13.),
                )
                .selectable(false)
                .truncate(),
            );
        }
        r.on_hover_text(label)
    }
}

pub(super) fn sample(painter: &eg::Painter, bounds: eg::Rect, p: Palette) {
    let draw = painter.with_clip_rect(painter.clip_rect().intersect(bounds));
    let left = bounds.left();
    let top = bounds.top();
    let wide = bounds.width() >= 165.;
    let large = bounds.width() >= 250. && bounds.height() >= 102.;
    let rail = if large {
        29.
    } else if wide {
        22.
    } else {
        14.
    };
    let nav = if wide {
        bounds.width() * 0.23
    } else {
        bounds.width() * 0.25
    };
    let x = left + rail + nav;
    let dot = if large {
        8.
    } else if wide {
        5.8
    } else {
        3.6
    };
    let corner = p.radius.clamp(3, 9);
    draw.rect_filled(bounds, corner, p.rail);
    draw.rect_filled(
        bounds.with_min_x(left + rail),
        eg::CornerRadius {
            nw: 0,
            sw: 0,
            ne: corner,
            se: corner,
        },
        p.nav,
    );
    draw.rect_filled(
        bounds.with_min_x(x),
        eg::CornerRadius {
            nw: 0,
            sw: 0,
            ne: corner,
            se: corner,
        },
        p.bg,
    );
    let pos = |dx, dy| eg::pos2(left + dx, top + dy);
    let bar = |x, y, width, height, colour| {
        draw.rect_filled(
            eg::Rect::from_min_size(pos(x, y), eg::vec2(width, height)),
            2,
            colour,
        );
    };
    for (n, col) in [p.accent, p.input, p.input].into_iter().enumerate() {
        draw.circle_filled(
            pos(rail * 0.5, dot + 5. + n as f32 * (dot * 2. + 5.)),
            dot,
            col,
        );
    }
    let text = |origin, label: &str, size, strong, color| {
        let font = if strong {
            eg::FontId::new(size, eg::FontFamily::Name("Semibold".into()))
        } else {
            eg::FontId::proportional(size)
        };
        draw.text(origin, eg::Align2::LEFT_TOP, label, font, color);
    };
    if !wide {
        bar(rail + 3., 7., nav - 6., 4., p.accent);
        bar(rail + 3., 15., nav - 7., 2., p.muted);
        bar(rail + 3., 22., nav - 9., 2., p.muted);
        let start = nav + rail + 5.;
        let width = bounds.width() - start - 5.;
        bar(start, 7., width * 0.68, 4., p.accent);
        bar(start, 16., width, 3., p.text);
        bar(start, 23., width * 0.78, 3., p.link);
        bar(start, bounds.height() - 13., width, 8., p.input);
        return;
    }
    text(
        pos(rail + 6., 6.),
        "Haven",
        if large { 11. } else { 9.5 },
        true,
        p.text,
    );
    bar(
        rail + 3.,
        22.,
        nav - 6.,
        if large { 18. } else { 13. },
        p.active,
    );
    for (n, percent) in [0.92, 0.68, 0.85].into_iter().enumerate() {
        let y = if large {
            31. + 20. * n as f32
        } else {
            28.5 + 14. * n as f32
        };
        let color = if n == 0 { p.accent } else { p.muted };
        w::icon(&draw, pos(rail + 10., y), i::HASH, 8., color);
        if large {
            text(
                pos(rail + 17., y - 6.),
                ["games", "music", "chat"][n],
                10.,
                false,
                color,
            );
        } else {
            bar(rail + 17., y - 1.5, (nav - 22.) * percent, 3., color);
        }
    }
    draw.circle_filled(pos(rail + 10., bounds.height() - 10.), 3.2, p.success);
    bar(
        rail + 17.,
        bounds.height() - 11.5,
        nav - 26.,
        3.,
        p.secondary,
    );
    let author = eg::pos2(x + 24., top + 6.);
    let size = if large { 12. } else { 10. };
    draw.circle_filled(eg::pos2(x + 12., top + 13.), 6., p.accent);
    text(author, "Riley", size, true, p.accent);
    if large {
        text(author + eg::vec2(35., 1.), "18:45", 10., false, p.muted);
    }
    text(
        author + eg::vec2(0., size + 4.),
        "Game tonight?",
        size,
        false,
        p.text,
    );
    text(
        author + eg::vec2(0., 2. * (size + 4.)),
        "View invite",
        size,
        false,
        p.link,
    );
    if large {
        draw.circle_filled(eg::pos2(x + 12., top + 68.), 6., p.success);
        text(author + eg::vec2(0., 54.), "Alex", size, true, p.success);
        text(author + eg::vec2(33., 54.), "I’m in!", size, false, p.text);
    }
    let input = eg::Rect::from_min_max(
        eg::pos2(x + 6., bounds.bottom() - 22.),
        bounds.right_bottom() - eg::vec2(6., 6.),
    );
    draw.rect_filled(input, corner.min(5), p.input);
    if large {
        text(
            input.left_center() + eg::vec2(20., -6.),
            "Message #games",
            10.,
            false,
            p.muted,
        );
    }
    w::icon(
        &draw,
        input.left_center() + eg::vec2(9., 0.),
        i::PLUS,
        10.,
        p.muted,
    );
    let button = input.right_center() - eg::vec2(9., 0.);
    draw.circle_filled(button, 5.5, p.accent);
    w::icon(&draw, button, i::ARROW_UP, 8., p.on_accent);
}

fn tile(ui: &eg::Ui, b: eg::Rect, p: Palette, item: &Item, selected: bool) -> bool {
    let id = ui.id().with(&item.key);
    let r = w::hand(ui.interact(b, id, eg::Sense::click()));
    r.widget_info(|| {
        eg::WidgetInfo::selected(
            eg::WidgetType::RadioButton,
            r.enabled(),
            selected,
            &item.name,
        )
    });
    if r.gained_focus() {
        r.scroll_to_me(None)
    }
    let clicked = r.clicked();
    if !ui.is_rect_visible(b) {
        return clicked;
    }
    let heat = motion::toggle(
        ui.ctx(),
        id.with("hover"),
        r.hovered() || r.has_focus(),
        motion::HOVER,
    );
    let draw = ui.painter();
    let backdrop = if selected {
        p.active
    } else {
        p.card.lerp_to_gamma(p.hover, heat)
    };
    draw.rect_filled(b, 11, backdrop);
    let line = if selected {
        p.accent
    } else {
        p.line.lerp_to_gamma(p.accent, heat * 0.85)
    };
    draw.rect_stroke(
        b,
        11,
        eg::Stroke::new(if selected { 2_f32 } else { 1_f32 }, line),
        eg::StrokeKind::Inside,
    );
    sample(
        draw,
        b.shrink(5.).with_max_y(b.bottom() - 35.),
        item.preview,
    );
    let y = b.bottom() - 17.5;
    let icon = if theme::light(item.preview.bg) {
        i::SUN
    } else {
        i::MOON
    };
    w::icon(
        draw,
        eg::pos2(b.left() + 17., y),
        icon,
        14.,
        if selected { p.accent } else { p.muted },
    );
    draw.text(
        eg::pos2(b.left() + 31., y),
        eg::Align2::LEFT_CENTER,
        &item.name,
        eg::FontId::new(13.5, eg::FontFamily::Name("Semibold".into())),
        p.text,
    );
    let right = eg::pos2(b.right() - 18., y);
    if selected {
        draw.circle_filled(right, 9., p.accent);
        w::icon(draw, right, i::CHECK, 13., p.on_accent);
    } else {
        for (n, col) in [item.preview.accent, item.preview.link, item.preview.success]
            .into_iter()
            .enumerate()
        {
            let centre = right - eg::vec2((2 - n) as f32 * 10., 0.);
            draw.circle_filled(centre, 6.5, backdrop);
            draw.circle_filled(centre, 5., col);
        }
    }
    if !item.detail.is_empty() {
        r.on_hover_text(&item.detail);
    }
    clicked
}

impl Manager {
    pub(super) fn theme_grid(&mut self, ui: &mut eg::Ui, items: &[usize], available: f32) {
        let p = self.palette;
        let width = ui.available_width();
        let roomy = width >= 540. && items.len() <= 6 && available >= 446.;
        let height = if roomy {
            ((available - 2. * GAP) / 3.).floor().min(158.)
        } else {
            HEIGHT
        };
        let columns = if width >= 570. && !roomy {
            3
        } else if width >= 362. {
            2
        } else {
            1
        };
        let w = (width - GAP * (columns - 1) as f32) / columns as f32;
        let n = items.len().div_ceil(columns) as f32;
        let mut chosen = None;
        ui.add_enabled_ui(!self.prefs.safe, |ui| {
            let (_, bounds) = ui.allocate_space(eg::vec2(width, n * (height + GAP) - GAP));
            for (index, &i) in items.iter().enumerate() {
                let pos = bounds.min
                    + eg::vec2(
                        (index % columns) as f32 * (w + GAP),
                        (index / columns) as f32 * (height + GAP),
                    );
                let b = eg::Rect::from_min_size(pos, eg::vec2(w, height));
                let item = &self.items[i];
                let selected = if self.prefs.safe || self.prefs.theme.is_empty() {
                    i == 0
                } else {
                    item.key == self.prefs.theme
                };
                if tile(ui, b, p, item, selected) && (!selected || self.loading_theme.is_some()) {
                    chosen = Some(item.key.clone())
                }
            }
        });
        if let Some(key) = chosen {
            self.choose(&key, false);
            ui.ctx().request_repaint();
        }
    }

    #[cfg(any(feature = "preview-examples", test))]
    pub(crate) fn example_themes(&mut self, palette: Palette) {
        self.open = true;
        self.items = catalog::builtins();
        self.palette = palette;
        let current = self
            .items
            .iter()
            .find(|item| item.preview == palette)
            .unwrap();
        self.prefs.theme = current.key.clone();
        self.filter = if Filter::Editor.accepts(current) {
            Filter::Editor
        } else {
            Filter::All
        };
    }
}
