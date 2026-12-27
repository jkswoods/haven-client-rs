//! The editor and in-game HUD share angles, slot numbers, names and waveforms.
use super::*;
use std::f32::consts::{FRAC_PI_2, TAU};

const STEP: f32 = TAU / COUNT as f32;
fn angle(n: usize) -> f32 {
    n as f32 * STEP - FRAC_PI_2
}
pub(super) fn pick(vector: eg::Vec2) -> usize {
    ((vector.angle() + FRAC_PI_2 + STEP * 0.5).rem_euclid(TAU) / STEP).floor() as usize % COUNT
}
pub(super) fn hit(vector: eg::Vec2, r: f32) -> Option<usize> {
    (vector.length() >= r * 0.39 && vector.length() <= r).then(|| pick(vector))
}
/// The in-game wheel always has a dark backing. In the library and
/// editor, keep the same eight hues legible on the current theme.
pub(super) fn colour(n: usize, surface: C) -> C {
    let rgb = if crate::theme::light(surface) {
        [
            [0, 83, 70],
            [6, 72, 128],
            [67, 43, 147],
            [121, 16, 120],
            [137, 19, 53],
            [127, 47, 0],
            [99, 66, 0],
            [28, 79, 20],
        ]
    } else {
        [
            [94, 238, 205],
            [105, 194, 255],
            [179, 169, 255],
            [237, 154, 243],
            [255, 149, 167],
            [255, 179, 113],
            [247, 215, 114],
            [155, 224, 139],
        ]
    }[n % COUNT];
    C::from_rgb(rgb[0], rgb[1], rgb[2])
}
fn shade(bg: C, fg: C, t: f32) -> C {
    let blend = |a: u8, b: u8| eg::lerp(a as f32..=b as f32, t) as u8;
    C::from_rgb(
        blend(bg.r(), fg.r()),
        blend(bg.g(), fg.g()),
        blend(bg.b(), fg.b()),
    )
}
fn label(draw: &eg::Painter, pos: eg::Pos2, text: &str, size: f32, width: f32, fg: C) {
    let font = eg::FontId::new(size, eg::FontFamily::Name("Semibold".into()));
    let mut layout = eg::text::LayoutJob::simple(text.to_owned(), font, fg, width);
    layout.halign = eg::Align::Center;
    layout.wrap.max_rows = 2;
    layout.wrap.overflow_character = Some('…');
    let text = draw.layout_job(layout);
    draw.galley(pos - eg::vec2(0., text.size().y * 0.5), text, fg);
}
pub(super) fn waveform(
    draw: &eg::Painter,
    pos: eg::Pos2,
    peaks: &[f32; 13],
    width: f32,
    height: f32,
    fg: C,
) {
    let step = width / 13.;
    for (n, peak) in peaks.iter().enumerate() {
        let mid = pos + eg::vec2((n as f32 - 6.) * step, 0.);
        let half = eg::vec2(0., (height * 0.5 * peak).max(0.6));
        draw.line_segment(
            [mid - half, mid + half],
            eg::Stroke::new((step * 0.59).clamp(1., 3.), fg),
        );
    }
}

pub(super) struct Wheel<'a> {
    pub deck: &'a Board,
    pub items: &'a [Option<Item>; COUNT],
    pub caption: Option<String>,
    pub live: bool,
    pub hover: Option<usize>,
    pub selected: Option<usize>,
    pub pointer: Option<eg::Vec2>,
    pub theme: Palette,
}
impl Wheel<'_> {
    pub fn paint(&self, ui: &eg::Ui, c: eg::Pos2, r: f32) {
        self.draw(ui.painter(), ui.id(), c, r);
    }

    /// Scale the real wheel as a single paint layer. Re-laying it out at a
    /// smaller radius would switch to the compact labels during the flight.
    pub fn fold(
        &self,
        ctx: &eg::Context,
        from: eg::Pos2,
        radius: f32,
        to: eg::Pos2,
        start: Instant,
    ) {
        let t = crate::motion::progress(ctx, start, crate::motion::TRAVEL);
        if t >= 1. {
            return;
        }
        let u = crate::motion::smooth(t);
        let centre = from.lerp(to, u);
        let scale = eg::lerp(1. ..=10. / radius, u);
        let layer = eg::LayerId::new(
            eg::Order::Foreground,
            eg::Id::new(("fold-wheel", ctx.viewport_id())),
        );
        let mut draw = ctx.layer_painter(layer);
        draw.set_opacity((1. - t.powi(4)).clamp(0., 1.));
        self.draw(&draw, layer.id, from, radius);
        let mut transform = crate::motion::around(from, scale);
        transform.translation += centre - from;
        ctx.transform_layer_shapes(layer, transform);
    }
    fn draw(&self, draw: &eg::Painter, id: eg::Id, c: eg::Pos2, r: f32) {
        let p = self.theme;
        let scale = r / 200.;
        let base = if self.live {
            C::from_rgb(13, 18, 30)
        } else {
            p.rail
        };
        let fg = if self.live {
            C::from_rgb(244, 248, 255)
        } else {
            p.text
        };
        let quiet = if self.live {
            C::from_rgb(169, 181, 203)
        } else {
            p.muted
        };
        let under = if self.live {
            C::from_rgb(27, 35, 51)
        } else {
            p.input
        };
        for (spread, alpha) in [(12., 12), (7., 25), (3., 42)] {
            draw.circle_filled(
                c + eg::vec2(0., 2.),
                r + spread * scale,
                C::from_black_alpha(alpha),
            );
        }
        draw.circle_filled(c, r, base);
        draw.circle_stroke(c, r, eg::Stroke::new(1_f32, shade(base, quiet, 0.4)));
        for n in 0..COUNT {
            let item = self.items[n].as_ref();
            let assigned = item.is_some();
            let active = self.hover == Some(n);
            let current = !self.live && self.selected == Some(n);
            let t = crate::motion::toggle(
                draw.ctx(),
                id.with(("radial", self.live, n)),
                active,
                crate::motion::HOVER,
            );
            let tint = colour(n, base);
            let angle = angle(n);
            let u = eg::Vec2::angled(angle);
            let inner = r * 0.392;
            let outer = r * (0.978 + 0.030 * t);
            let mid = if assigned {
                shade(under, tint, if current { 0.23 } else { 0.045 })
            } else {
                shade(base, under, 0.47)
            };
            let inside = shade(mid, tint, t * 0.24);
            let outside = shade(mid, tint, t * if self.live { 0.51 } else { 0.32 });
            let mut mesh = eg::Mesh::default();
            let mut arc = Vec::with_capacity(37);
            for k in 0..=36u32 {
                let frac = k as f32 / 36. - 0.5;
                let start = eg::Vec2::angled(angle + frac * (STEP - 0.037));
                let end = eg::Vec2::angled(angle + frac * (STEP - 0.018));
                mesh.colored_vertex(c + start * inner, inside);
                mesh.colored_vertex(c + end * outer, outside);
                arc.push(c + end * outer);
                if k > 0 {
                    let q = k * 2;
                    mesh.add_triangle(q - 2, q - 1, q);
                    mesh.add_triangle(q - 1, q + 1, q);
                }
            }
            draw.add(eg::Shape::mesh(mesh));
            let stroke = if active || current {
                tint
            } else if assigned {
                shade(mid, tint, 0.62)
            } else {
                shade(mid, quiet, 0.14)
            };
            draw.add(eg::Shape::line(
                arc,
                eg::Stroke::new((2.6 + 2.2 * t) * scale, stroke),
            ));
            let center = c + u * (r * (0.705 + 0.014 * t));
            let small = r < 143.;
            let key = center - eg::vec2(0., if small { 8. } else { 26. * scale });
            let fill = if active || current {
                tint
            } else {
                shade(base, mid, 0.2)
            };
            let key_ink = if active || current {
                if crate::theme::light(base) {
                    C::WHITE
                } else {
                    C::from_rgb(16, 23, 34)
                }
            } else if assigned {
                tint
            } else {
                quiet
            };
            draw.rect_filled(
                eg::Rect::from_center_size(key, eg::vec2(21., 18.) * scale.max(0.81)),
                5,
                fill,
            );
            draw.text(
                key,
                eg::Align2::CENTER_CENTER,
                (n + 1).to_string(),
                eg::FontId::proportional((12. * scale).max(11.)),
                key_ink,
            );
            match item {
                Some(entry) => {
                    let name = entry.title(self.deck);
                    let label_width = if n == 2 || n == 6 {
                        r * 0.51
                    } else {
                        r * 0.475
                    };
                    if !small {
                        label(
                            draw,
                            center + eg::vec2(0., 1. * scale),
                            name,
                            (13.6 * scale).max(9.5),
                            label_width,
                            fg,
                        );
                    }
                    let wave = center + eg::vec2(0., if small { 10. } else { 29. * scale });
                    let Some(id) = entry.sound() else {
                        let icon = match entry {
                            Item::Folder(_) => i::FOLDER_OPEN,
                            Item::Back => i::ARROW_LEFT,
                            _ => i::CHEVRON_RIGHT,
                        };
                        w::icon(draw, wave, icon, (17. * scale).max(12.), tint);
                        continue;
                    };
                    match self.deck.sample(id) {
                        Some(Sample::Ready(data)) => waveform(
                            draw,
                            wave,
                            &data.peaks,
                            51. * scale.max(0.72),
                            11. * scale.max(0.75),
                            tint,
                        ),
                        Some(Sample::Failed(_)) => {
                            w::icon(draw, wave, i::REFRESH_CW, 12. * scale, p.danger);
                        }
                        _ => {
                            draw.text(
                                wave,
                                eg::Align2::CENTER_CENTER,
                                "•••",
                                eg::FontId::proportional(11. * scale),
                                quiet,
                            );
                        }
                    }
                }
                None => {
                    w::icon(
                        draw,
                        center + eg::vec2(0., 7. * scale),
                        if self.live || self.caption.is_some() {
                            i::VOLUME_X
                        } else {
                            i::PLUS
                        },
                        20. * scale,
                        quiet,
                    );
                }
            }
        }
        let accent = self
            .hover
            .or(self.selected)
            .map_or(p.accent, |n| colour(n, base));
        draw.circle_stroke(
            c,
            r * 0.359,
            eg::Stroke::new(1.6 * scale, shade(base, accent, 0.52)),
        );
        let active = self
            .hover
            .or(self.selected)
            .and_then(|n| self.items[n].as_ref());
        let nav = if self.deck.assigning && !self.live {
            self.deck
                .folders
                .pin
                .as_deref()
                .map(|path| (folders::leaf(path), "Choose slot"))
        } else if let Some(entry) = active {
            entry.sound().is_none().then(|| {
                (
                    entry.title(self.deck),
                    if self.live { "Hold here" } else { "Select" },
                )
            })
        } else {
            self.caption
                .as_deref()
                .map(|name| (name, if self.live { "8  ·  Back" } else { "Back" }))
        };
        let item = if self.deck.assigning && !self.live {
            self.deck.selected
        } else {
            active.and_then(Item::sound)
        };
        if let Some((name, instruction)) = nav {
            label(
                draw,
                c - eg::vec2(0., 9. * scale),
                name,
                (15. * scale).max(10.),
                r * 0.60,
                fg,
            );
            label(
                draw,
                c + eg::vec2(0., 21. * scale),
                instruction,
                (12. * scale).max(9.),
                r * 0.54,
                accent,
            );
        } else if let Some(id) = item {
            let caption = match self.deck.sample(id) {
                Some(Sample::Ready(clip)) => format!("{:.1} s", clip.duration()),
                Some(Sample::Failed(_)) => "Unavailable".into(),
                _ => "Loading…".into(),
            };
            let text = wheel_label(self.deck.sound_title(id), 13);
            label(
                draw,
                c - eg::vec2(0., 10. * scale),
                &text,
                (15. * scale).max(10.),
                r * 0.595,
                fg,
            );
            draw.text(
                c + eg::vec2(0., 21. * scale),
                eg::Align2::CENTER_CENTER,
                caption,
                eg::FontId::proportional((12.5 * scale).max(9.)),
                accent,
            );
        } else {
            w::icon(
                draw,
                c - eg::vec2(0., 12. * scale),
                i::AUDIO_LINES,
                33. * scale,
                accent,
            );
            let hint = if self.hover.is_some() {
                "Empty slot"
            } else if self.live && self.pointer.is_none() {
                "Soundboard"
            } else if self.live {
                "Aim to play"
            } else {
                "My wheel"
            };
            label(
                draw,
                c + eg::vec2(0., 18. * scale),
                hint,
                (13. * scale).max(10.),
                r * 0.59,
                quiet,
            );
        }
        if let Some(dir) = self.pointer.filter(|v| v.length() > 4.) {
            let unit = dir.normalized();
            let mid = c + unit * (r * 0.367);
            let perp = eg::vec2(-unit.y, unit.x);
            draw.add(eg::Shape::convex_polygon(
                vec![
                    mid + unit * 11. * scale,
                    mid - perp * 6. * scale - unit * 3. * scale,
                    mid + perp * 6. * scale - unit * 3. * scale,
                ],
                accent,
                eg::Stroke::NONE,
            ));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_numbers_and_folder_icons_remain_readable_in_every_theme() {
        use crate::theme::{contrast, presets};
        for &(name, css) in presets() {
            let p = Palette::from_css(css).unwrap_or_default();
            for n in 0..COUNT {
                let tint = colour(n, p.bg);
                let chip = p.rail.lerp_to_gamma(tint, 0.1);
                let wheel = shade(p.rail, shade(p.input, tint, 0.045), 0.2);
                for surface in [chip, wheel, p.card] {
                    assert!(
                        contrast(tint, surface) >= 4.5,
                        "{name} slot {} on {surface:?}",
                        n + 1
                    );
                }
            }
        }
    }

    #[test]
    fn compass_order_gaps_and_cancel() {
        for i in 0..COUNT {
            let v = eg::Vec2::angled(angle(i));
            assert_eq!(hit(v * 90., 100.), Some(i));
            assert_eq!(hit(v * 30., 100.), None);
            assert_eq!(hit(v * 120., 100.), None);
        }
        assert_eq!(pick(eg::vec2(0., -1.)), 0);
        assert_eq!(pick(eg::vec2(1., 0.)), 2);
        assert_eq!(pick(eg::vec2(0., 1.)), 4);
        assert_eq!(pick(eg::vec2(-1., 0.)), 6);
    }
}
