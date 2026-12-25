//! Device preference for the native shell. Text chosen by users and
//! identifiers sent over the Haven protocol stay in their original language.
mod labels;
use crate::{
    eg,
    theme::{bold, Palette},
    widgets as w,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
pub(crate) enum Language {
    #[serde(rename = "es")]
    Spanish,
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "de")]
    German,
    #[default]
    #[serde(rename = "en", other)]
    English,
}
impl Language {
    pub(crate) fn tr(self, english: &'static str) -> &'static str {
        if matches!(self, Self::English) {
            english
        } else {
            labels::translate(self, english)
        }
    }
    pub(crate) fn reading_query(query: &str) -> bool {
        !query.is_empty()
            && [
                "language",
                "interface language",
                "langue",
                "idioma",
                "sprache",
                "english",
                "español",
                "espanol",
                "français",
                "francais",
                "deutsch",
                "lesen",
                "lecture",
                "lectura",
            ]
            .iter()
            .any(|term| term.contains(query))
    }
    pub(crate) fn picker(&mut self, ui: &mut eg::Ui, p: Palette) {
        w::dialog::group(ui, p, |ui| {
            ui.label(bold(self.tr("Interface language"), 15.));
            ui.horizontal_wrapped(|ui| {
                for (language, name) in [
                    (Self::English, "English"),
                    (Self::Spanish, "Español"),
                    (Self::French, "Français"),
                    (Self::German, "Deutsch"),
                ] {
                    w::dialog::tab(ui, p, self, language, name);
                }
            });
            w::dialog::hint(ui,p,self.tr("Preview for navigation, chat and calls. Some controls and help stay in English."));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn choice_is_local_and_unknown_languages_keep_other_privacy_options() {
        use crate::preferences::Preferences;
        let settings: Preferences =
            serde_json::from_str(r#"{"language":"unrecognised","streamer":true}"#).unwrap();
        assert_eq!(settings.language, Language::English);
        assert!(settings.streamer);
        for language in [
            Language::Spanish,
            Language::French,
            Language::German,
            Language::English,
        ] {
            let value = serde_json::to_string(&language).unwrap();
            assert_eq!(serde_json::from_str::<Language>(&value).unwrap(), language);
            assert_eq!(language.tr("Custom label"), "Custom label");
            assert!(!language.tr("Reading").is_empty());
        }
    }
    #[test]
    fn choice_is_reversible_and_the_current_language_is_easy_to_find() {
        use crate::widgets::dialog::harness::Dialog;
        for size in [eg::vec2(520., 480.), eg::vec2(1240., 840.)] {
            let mut view = Dialog::new(Language::English, size, |lang, ctx, p| {
                eg::Window::new("Language")
                    .default_width(322.)
                    .show(ctx, |ui| lang.picker(ui, p));
            });
            for (name, title) in [
                ("Español", "Idioma de la interfaz"),
                ("Français", "Langue de l’interface"),
                ("Deutsch", "Anzeigesprache"),
                ("English", "Interface language"),
            ] {
                view.click(name);
                assert!(view.visible(title));
            }
        }
    }
}
