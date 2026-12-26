//! Haven Theme API v1 maps colour and size tokens to egui. No stylesheets are
//! executed. Images, scripts and external font URLs are never loaded.
mod variables;
use eframe::egui::{self as eg, Color32 as C, FontFamily, RichText, Stroke};
use std::collections::HashMap;
pub fn fonts(ctx: &eg::Context) {
    let mut f = eg::FontDefinitions::default();
    let icons = "Lucide".to_owned();
    f.font_data.insert(
        icons.clone(),
        eg::FontData::from_static(include_bytes!("../assets/Lucide.ttf")).into(),
    );
    f.families
        .insert(FontFamily::Name("Icons".into()), vec![icons]);
    let regular = "Inter".to_string();
    let bold = "Inter Semibold".to_string();
    f.font_data.insert(
        regular.clone(),
        eg::FontData::from_static(include_bytes!("../assets/Inter-Regular.ttf")).into(),
    );
    f.font_data.insert(
        bold.clone(),
        eg::FontData::from_static(include_bytes!("../assets/Inter-Semibold.ttf")).into(),
    );
    let mut family = f.families[&FontFamily::Proportional].clone();
    family.insert(0, bold);
    f.families
        .insert(FontFamily::Name("Semibold".into()), family);
    f.families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, regular);
    ctx.set_fonts(f);
}
pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text)
        .family(FontFamily::Name("Semibold".into()))
        .size(size)
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: C,
    pub nav: C,
    pub rail: C,
    pub input: C,
    pub card: C,
    pub hover: C,
    pub active: C,
    pub accent: C,
    pub on_accent: C,
    pub text: C,
    pub secondary: C,
    pub muted: C,
    pub link: C,
    pub line: C,
    pub success: C,
    pub danger: C,
    pub accent_hover: C,
    pub line_light: C,
    pub online: C,
    pub offline: C,
    pub warning: C,
    pub small_radius: u8,
    pub radius: u8,
    pub avatar: f32,
    pub gap: f32,
}
fn hex(n: u32) -> C {
    C::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
pub fn light(c: C) -> bool {
    u32::from(c.r()) * 299 + u32::from(c.g()) * 587 + u32::from(c.b()) * 114 > 150000
}
impl Default for Palette {
    fn default() -> Self {
        Self {
            bg: hex(0x191c24),
            nav: hex(0x12151c),
            rail: hex(0x0e1016),
            input: hex(0x252a35),
            card: hex(0x20242e),
            hover: hex(0x282e3b),
            active: hex(0x1f3837),
            accent: hex(0x79e5bf),
            on_accent: hex(0x0d2825),
            text: hex(0xeff4fa),
            secondary: hex(0xd3dae6),
            muted: hex(0x979fb1),
            link: hex(0x89c5ff),
            line: hex(0x2b313d),
            success: hex(0x60d7a2),
            danger: hex(0xff8896),
            accent_hover: hex(0x79e5bf),
            line_light: hex(0x2b313d),
            online: hex(0x60d7a2),
            offline: hex(0x979fb1),
            warning: hex(0xf4bb57),
            small_radius: 9,
            radius: 9,
            avatar: 39.,
            gap: 12.,
        }
    }
}
// Preset names double as persisted catalogue keys. Keep Harbour first for
// profiles that haven't made a selection.
pub const BUILTINS: &[(&str, &str)] = &[
    ("Harbour", ""),
    (
        "Daylight",
        include_str!("../assets/themes/Daylight.theme.css"),
    ),
    (
        "Midnight",
        include_str!("../assets/themes/Midnight.theme.css"),
    ),
    ("Ember", include_str!("../assets/themes/Ember.theme.css")),
    ("Onyx", include_str!("../assets/themes/Onyx.theme.css")),
    ("Cobalt", include_str!("../assets/themes/Cobalt.theme.css")),
    ("Canopy", include_str!("../assets/themes/Canopy.theme.css")),
    ("Linen", include_str!("../assets/themes/Linen.theme.css")),
    (
        "Blossom",
        include_str!("../assets/themes/Blossom.theme.css"),
    ),
    ("Frost", include_str!("../assets/themes/Frost.theme.css")),
    (
        "Wisteria",
        include_str!("../assets/themes/Wisteria.theme.css"),
    ),
    ("Meadow", include_str!("../assets/themes/Meadow.theme.css")),
];
pub const EDITORS: &[(&str, &str)] = &[
    (
        "Darcula",
        include_str!("../assets/themes/Darcula.theme.css"),
    ),
    (
        "Dracula",
        include_str!("../assets/themes/Dracula.theme.css"),
    ),
    ("Nord", include_str!("../assets/themes/Nord.theme.css")),
    (
        "Gruvbox",
        include_str!("../assets/themes/Gruvbox.theme.css"),
    ),
    (
        "Solarized Dark",
        include_str!("../assets/themes/Solarized Dark.theme.css"),
    ),
    (
        "Solarized Light",
        include_str!("../assets/themes/Solarized Light.theme.css"),
    ),
];
pub fn presets() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    BUILTINS.iter().chain(EDITORS)
}
pub fn metadata<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    let (_, after) = content.split_once("/**")?;
    let block = after.split_once("*/")?.0;
    block.split('@').skip(1).find_map(|chunk| {
        let (tag, data) = chunk.split_once(char::is_whitespace)?;
        if !tag.eq_ignore_ascii_case(key) {
            return None;
        }
        data.trim()
            .lines()
            .next()
            .map(|v| v.trim_end_matches('*').trim())
            .filter(|v| !v.is_empty())
    })
}
fn root_values(css: &str) -> HashMap<&str, &str> {
    let mut result = HashMap::new();
    for block in css.split('}') {
        let Some((sel, body)) = block.rsplit_once('{') else {
            continue;
        };
        if !sel.split(',').any(|sel| {
            matches!(sel.trim(), ":root" | "html" | "body") || sel.trim().starts_with(":root[")
        }) {
            continue;
        }
        for pair in body.split(';') {
            if let Some((key, value)) = pair.split_once(':') {
                let name = key.trim();
                if name.starts_with("--") && name.len() < 80 && value.len() < 180 {
                    result.insert(name, value.split('!').next().unwrap_or("").trim());
                }
            }
        }
    }
    result
}
fn uncom(css: &str) -> String {
    let mut out = String::new();
    let mut rest = css;
    while let Some((plain, tail)) = rest.split_once("/*") {
        out.push_str(plain);
        rest = tail.split_once("*/").map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}
pub fn color(literal: &str) -> Option<C> {
    let [r, g, b, a] = literal.parse::<csscolorparser::Color>().ok()?.to_rgba8();
    // Fully transparent text and panels would make recovery controls inaccessible.
    if a < 64 {
        return None;
    }
    Some(C::from_rgb(r, g, b))
}
fn pixels(s: &str) -> Option<f32> {
    let n = if let Some(n) = s.strip_suffix("rem") {
        n.parse::<f32>().ok()? * 16.
    } else {
        s.trim_end_matches("px").parse().ok()?
    };
    n.is_finite().then_some(n)
}
impl Palette {
    pub fn from_css(css: &str) -> Result<Self, String> {
        if metadata(css, "haven-theme-api").is_some_and(|x| x != "1") {
            return Err("This theme needs another version of Haven’s theme API.".into());
        }
        let clean = uncom(css);
        let vars = root_values(&clean);
        let mut p = Self::default();
        let mut found = 0;
        for (key, field) in [
            ("--bg-primary", &mut p.bg),
            ("--bg-secondary", &mut p.nav),
            ("--bg-tertiary", &mut p.rail),
            ("--bg-input", &mut p.input),
            ("--bg-card", &mut p.card),
            ("--bg-hover", &mut p.hover),
            ("--bg-active", &mut p.active),
            ("--accent", &mut p.accent),
            ("--accent-text", &mut p.on_accent),
            ("--text-primary", &mut p.text),
            ("--text-secondary", &mut p.secondary),
            ("--text-muted", &mut p.muted),
            ("--text-link", &mut p.link),
            ("--border", &mut p.line),
            ("--success", &mut p.success),
            ("--danger", &mut p.danger),
        ] {
            if let Some(c) = variables::get(&vars, key).and_then(color) {
                *field = c;
                found += 1;
            }
        }
        found += variables::regions(&mut p, &vars, &clean);
        for (key, field, fallback) in [
            ("--led-on", &mut p.online, p.success),
            ("--led-off", &mut p.offline, p.muted),
            (
                "--warning",
                &mut p.warning,
                if light(p.bg) {
                    hex(0x94560a)
                } else {
                    hex(0xf4bb57)
                },
            ),
            ("--accent-hover", &mut p.accent_hover, p.accent),
            ("--border-light", &mut p.line_light, p.line),
        ] {
            if let Some(c) = variables::get(&vars, key).and_then(color) {
                *field = c;
                found += 1;
            } else {
                *field = fallback;
            }
        }
        if found == 0 {
            return Err("No supported Haven palette tokens were found in :root.".into());
        }
        if variables::get(&vars, "--accent-text")
            .and_then(color)
            .is_none()
        {
            p.on_accent = if light(p.accent) {
                hex(0x121821)
            } else {
                C::WHITE
            }
        }
        if let Some(n) = variables::get(&vars, "--radius").and_then(pixels) {
            p.radius = n.clamp(0., 20.) as u8
        }
        p.small_radius = variables::get(&vars, "--radius-sm")
            .and_then(pixels)
            .map_or(p.radius, |n| n.clamp(0., 20.) as u8);
        if let Some(n) = variables::get(&vars, "--msg-avatar").and_then(pixels) {
            p.avatar = n.clamp(24., 54.)
        }
        if let Some(n) = variables::get(&vars, "--msg-gap").and_then(pixels) {
            p.gap = n.clamp(3., 28.)
        }
        Ok(p)
    }
    pub(crate) fn high_contrast(self) -> Self {
        let white = C::WHITE;
        let black = C::BLACK;
        if light(self.bg) {
            Self {
                bg: white,
                nav: hex(0xf5f6f8),
                rail: hex(0xfafafa),
                card: white,
                input: white,
                hover: hex(0xe0ebfa),
                active: hex(0xcbdffc),
                text: black,
                secondary: hex(0x111827),
                muted: hex(0x343944),
                line: hex(0x555e6f),
                accent: hex(0x003c98),
                link: hex(0x003586),
                on_accent: white,
                success: hex(0x006020),
                danger: hex(0xa40015),
                accent_hover: hex(0x003c98),
                online: hex(0x006020),
                offline: hex(0x343944),
                line_light: hex(0x555e6f),
                warning: hex(0x6a3a00),
                ..self
            }
        } else {
            Self {
                bg: black,
                nav: black,
                rail: black,
                card: hex(0x101116),
                input: hex(0x101116),
                hover: hex(0x202431),
                active: hex(0x243452),
                text: white,
                secondary: hex(0xf4f6ff),
                muted: hex(0xd6dbee),
                line: hex(0x9199ad),
                accent: hex(0x86ffdc),
                link: hex(0x9ce4ff),
                on_accent: black,
                success: hex(0x86ff97),
                danger: hex(0xffa6b2),
                accent_hover: hex(0x86ffdc),
                online: hex(0x86ff97),
                offline: hex(0xd6dbee),
                line_light: hex(0x9199ad),
                warning: hex(0xffda79),
                ..self
            }
        }
    }
    pub fn apply(self, ctx: &eg::Context) {
        ctx.global_style_mut(|style| {
            let mut v = if light(self.bg) {
                eg::Visuals::light()
            } else {
                eg::Visuals::dark()
            };
            v.interact_cursor = Some(eg::CursorIcon::PointingHand);
            v.panel_fill = self.bg;
            v.window_fill = self.card;
            v.faint_bg_color = self.nav;
            v.extreme_bg_color = self.input;
            v.hyperlink_color = self.link;
            v.warn_fg_color = self.warning;
            v.selection.bg_fill = self.active;
            v.selection.stroke = Stroke::new(1.4_f32, self.accent);
            v.window_stroke = Stroke::new(1.0_f32, self.line);
            v.window_corner_radius = self.radius.into();
            v.popup_shadow = eg::epaint::Shadow::NONE;
            for (w, fill, fg, line) in [
                (
                    &mut v.widgets.inactive,
                    self.card,
                    self.secondary,
                    self.line_light,
                ),
                (&mut v.widgets.noninteractive, self.bg, self.text, self.line),
                (
                    &mut v.widgets.hovered,
                    self.hover,
                    self.text,
                    self.accent_hover,
                ),
                (&mut v.widgets.active, self.active, self.text, self.accent),
                (&mut v.widgets.open, self.active, self.accent, self.line),
            ] {
                w.weak_bg_fill = fill;
                w.bg_fill = fill;
                w.fg_stroke = Stroke::new(1.4_f32, fg);
                w.bg_stroke = Stroke::new(1.0_f32, line);
                w.corner_radius = self.small_radius.into();
                w.expansion = 0.;
            }
            style.visuals = v;
            style.spacing.item_spacing = eg::vec2(8., 7.);
            style.spacing.button_padding = eg::vec2(10., 7.);
            style.spacing.interact_size = eg::vec2(32., 27.);
            style
                .text_styles
                .insert(eg::TextStyle::Body, eg::FontId::proportional(14.));
            style
                .text_styles
                .insert(eg::TextStyle::Button, eg::FontId::proportional(14.));
            style
                .text_styles
                .insert(eg::TextStyle::Small, eg::FontId::proportional(12.));
        });
    }
}
#[cfg(test)]
pub(crate) fn contrast(a: C, b: C) -> f32 {
    let luminance = |v: C| {
        let linear = |c: u8| {
            let n = f32::from(c) / 255.;
            if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(v.r()) + 0.7152 * linear(v.g()) + 0.0722 * linear(v.b()) + 0.05
    };
    let (a, b) = (luminance(a), luminance(b));
    a.max(b) / a.min(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_have_distinct_readable_light_and_dark_surfaces() {
        let mut backgrounds = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        let mut modes = [0, 0];
        for &(name, css) in presets() {
            let p = if name == "Harbour" {
                Palette::default()
            } else {
                assert_eq!(metadata(css, "name"), Some(name));
                Palette::from_css(css).unwrap()
            };
            assert!(names.insert(name) && backgrounds.insert(p.bg));
            modes[usize::from(light(p.bg))] += 1;
            assert!(contrast(p.on_accent, p.accent) >= 4.5, "{name} button");
            for surface in [p.bg, p.card, p.nav, p.input] {
                for ink in [p.text, p.secondary, p.link] {
                    assert!(
                        contrast(ink, surface) >= 4.5,
                        "{name} ink {ink:?} on {surface:?}"
                    );
                }
            }
            for ink in [p.accent, p.success, p.danger] {
                assert!(contrast(ink, p.card) >= 4.5, "{name} accent {ink:?}");
            }
        }
        assert!(modes.iter().all(|n| *n >= 6));
    }
    #[test]
    fn palette_tokens() {
        let p=Palette::from_css("/** @name Moon @haven-theme-api 1 */ :root{/* ignored */ --x:#369;--bg-primary:var(--x);--accent:rgb(19, 28, 50);--radius:.5rem;--msg-gap:70px} .test{--accent:#fff}").unwrap();
        assert_eq!(p.bg, hex(0x336699));
        assert_eq!(p.accent, C::from_rgb(19, 28, 50));
        assert_eq!(p.radius, 8);
        assert_eq!(p.gap, 28.);
        assert!(Palette::from_css("/** @haven-theme-api 2 */ :root{--accent:#fff}").is_err());
        assert!(Palette::from_css("body{background:url(remote)}").is_err());
        assert!(Palette::from_css(":root{--accent:var(--accent)}").is_err());
        for (_, css) in &BUILTINS[1..] {
            Palette::from_css(css).unwrap();
        }
    }
}
