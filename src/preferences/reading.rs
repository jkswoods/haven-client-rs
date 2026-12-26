//! Device-local chat typography. The sample uses the same text format as
//! chat and the composer, while layout changes preserve the timeline anchor.
use super::*;
use crate::App;
use eg::text::{LayoutJob, TextFormat};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize, Serialize)]
enum Face {
    #[default]
    Inter,
    Semibold,
    Mono,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Reading {
    size: u8,
    lines: u8,
    letters: u8,
    face: Face,
    pub underline: bool,
    pub contrast: bool,
    pub roomy: bool,
}
impl Default for Reading {
    fn default() -> Self {
        Self {
            size: 15,
            lines: 0,
            letters: 0,
            face: Face::Inter,
            underline: false,
            contrast: false,
            roomy: false,
        }
    }
}
impl Reading {
    pub(super) fn constrain(&mut self) {
        self.size = self.size.clamp(13, 24);
        self.letters = self.letters.min(8);
        self.lines = self.lines.min(12);
    }
    pub fn format(self, size: f32, p: Palette) -> TextFormat {
        let size = (size + f32::from(self.size) - 15.).max(12.);
        let font_id = match self.face {
            Face::Inter => eg::FontId::proportional(size),
            Face::Semibold => eg::FontId::new(size, eg::FontFamily::Name("Semibold".into())),
            Face::Mono => eg::FontId::monospace(size),
        };
        TextFormat {
            font_id,
            line_height: Some(size + 6. + f32::from(self.lines)),
            extra_letter_spacing: f32::from(self.letters) * 0.25,
            color: p.text,
            ..Default::default()
        }
    }
    pub fn link(self, format: &mut TextFormat, p: Palette) {
        format.color = p.link;
        if self.underline {
            format.underline = eg::Stroke::new(1.2_f32, p.link);
        }
    }
    pub fn page(&mut self, ui: &mut eg::Ui, p: Palette, lang: crate::language::Language) {
        use w::dialog::{group, switch, tab};
        group(ui, p, |ui| {
            let fmt = self.format(15., p);
            let mut job = LayoutJob::default();
            job.append(lang.tr("Ready for game night?\nMeet in "), 0., fmt.clone());
            let mut link = fmt;
            self.link(&mut link, p);
            job.append("#lounge", 0., link);
            ui.label(job);
        });
        group(ui, p, |ui| {
            ui.label(bold(lang.tr("Message text"), 15.));
            ui.horizontal_wrapped(|ui| {
                for (f, name) in [
                    (Face::Inter, lang.tr("Regular")),
                    (Face::Semibold, lang.tr("Semibold")),
                    (Face::Mono, lang.tr("Mono")),
                ] {
                    tab(ui, p, &mut self.face, f, name);
                }
            });
            ui.spacing_mut().slider_width = ui
                .available_width()
                .min(172.)
                .min((ui.available_width() - 160.).max(80.));
            ui.add(eg::Slider::new(&mut self.size, 13..=24).text(lang.tr("Text size")));
            ui.add(eg::Slider::new(&mut self.lines, 0..=12).text(lang.tr("Line spacing")));
            ui.add(
                eg::Slider::new(&mut self.letters, 0..=8)
                    .text(lang.tr("Letter spacing"))
                    .custom_formatter(|n, _| format!("{:.2}", n * 0.25))
                    .custom_parser(|s| s.parse::<f64>().ok().map(|v| v * 4.)),
            );
        });
        group(ui, p, |ui| {
            switch(ui, p, &mut self.underline, lang.tr("Underline links"));
            switch(ui, p, &mut self.contrast, lang.tr("High contrast"));
            switch(ui, p, &mut self.roomy, lang.tr("Larger buttons"));
        });
        if w::hand(ui.add_enabled(
            *self != Self::default(),
            eg::Button::new(lang.tr("Reset reading settings")),
        ))
        .clicked()
        {
            *self = Self::default();
        }
    }
}
impl App {
    pub(crate) fn colors(&self) -> Palette {
        let p = if self.connected {
            self.addons.palette
        } else {
            Palette::default()
        };
        if self.prefs.reading.contrast {
            p.high_contrast()
        } else {
            p
        }
    }
    pub(crate) fn apply_colors(&mut self, ctx: &eg::Context, p: Palette) {
        if self.applied != Some(p) || self.media.reading != self.prefs.reading {
            self.media.reading = self.prefs.reading;
            p.apply(ctx);
            if self.prefs.reading.roomy {
                ctx.global_style_mut(|style| {
                    style.spacing.interact_size = eg::vec2(36., 32.);
                    style.spacing.button_padding = eg::vec2(11., 8.);
                });
            }
            self.applied = Some(p);
            self.feed.changed();
        }
    }
}
#[test]
fn reading_changes_are_bounded_and_reversible_on_light_and_dark_themes() {
    let settings=Preferences::from_bytes(br#"{"reading":{"size":255,"letters":255,"lines":255,"underline":true,"contrast":true,"roomy":true}}"#);
    assert_eq!(settings.reading.size, 24);
    assert_eq!(settings.reading.letters, 8);
    let ctx = eg::Context::default();
    let mut app = App {
        connected: true,
        prefs: settings,
        ..Default::default()
    };
    for (_, css) in crate::theme::BUILTINS {
        let p = if css.is_empty() {
            Palette::default()
        } else {
            Palette::from_css(css).unwrap()
        };
        app.addons.palette = p;
        let contrast = app.colors();
        for ink in [contrast.text, contrast.muted, contrast.link] {
            assert!(crate::theme::contrast(ink, contrast.bg) >= 7.);
        }
        app.apply_colors(&ctx, contrast);
        assert_eq!(app.media.reading, settings.reading);
        let mut fmt = app.media.reading.format(15., contrast);
        app.media.reading.link(&mut fmt, contrast);
        assert_eq!(fmt.font_id.size, 24.);
        assert!(
            fmt.underline.width > 0.
                && fmt.line_height == Some(42.)
                && fmt.extra_letter_spacing == 2.
        );
        assert_eq!(app.addons.palette, p);
    }
    app.prefs.reading = Reading::default();
    app.apply_colors(&ctx, app.colors());
    assert_eq!(app.colors(), app.addons.palette);
    assert_eq!(
        app.media.reading.format(15., app.colors()).line_height,
        Some(21.)
    );
}
