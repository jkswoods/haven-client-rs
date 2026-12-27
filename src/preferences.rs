//! Device-wide chat preferences. Account data lives in separate profiles.
use crate::{
    configuration, eg,
    theme::{bold, Palette},
    widgets as w, R,
};
mod reading;
pub(crate) use reading::Reading;
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Preferences {
    pub undo_seconds: u8,
    pub streamer: bool,
    pub global_screenshot: bool,
    pub provider_previews: bool,
    pub reduce_motion: bool,
    pub game_mode: bool,
    pub reading: Reading,
    pub language: crate::language::Language,
    pub close_to_tray: bool,
    pub tray_badge: bool,
}
const DELAYS: [u8; 5] = [0, 3, 5, 10, 15];
fn preference_directory() -> std::path::PathBuf {
    // Parallel UI tests must not change each other's language or privacy defaults.
    #[cfg(test)]
    {
        configuration().join(format!("settings-{:?}", std::thread::current().id()))
    }
    #[cfg(not(test))]
    {
        configuration()
    }
}
impl Preferences {
    pub fn load() -> Self {
        let bytes = fs::read(preference_directory().join("chat.json")).unwrap_or_default();
        Self::from_bytes(&bytes)
    }
    fn from_bytes(bytes: &[u8]) -> Self {
        let mut prefs: Self = serde_json::from_slice(bytes).unwrap_or_default();
        if !DELAYS.contains(&prefs.undo_seconds) {
            prefs.undo_seconds = 0;
        }
        prefs.reading.constrain();
        prefs
    }
    pub fn save(&self) -> std::io::Result<()> {
        let root = preference_directory();
        fs::create_dir_all(&root)?;
        let temp = root.join("chat.json.tmp");
        fs::write(&temp, serde_json::to_vec(self)?)?;
        fs::rename(temp, root.join("chat.json"))
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(crate) enum Panel {
    #[default]
    General,
    Reading,
    Links,
    Screenshots,
}

impl Panel {
    pub(crate) fn from_query(query: &str) -> Self {
        if query.is_empty() {
            return Self::General;
        }
        if crate::language::Language::reading_query(query) {
            return Self::Reading;
        }
        let matches = |labels: &[&str]| labels.iter().any(|v| v.contains(query));
        if matches(&[
            "reading",
            "font",
            "text size",
            "line spacing",
            "letter spacing",
            "underline links",
            "high contrast",
            "larger buttons",
            "monospace",
            "semibold",
        ]) {
            Self::Reading
        } else if matches(&[
            "link previews",
            "rich cards",
            "clear cache",
            "storage",
            "public images",
            "steam",
            "youtube",
            "tiktok",
            "github",
            "google maps",
            "urban dictionary",
            "twitch",
            "spotify",
            "twitter",
            "reddit",
            "workshop",
            "load extra details automatically",
            "x",
        ]) {
            Self::Links
        } else if matches(&[
            "screenshots",
            "screen capture",
            "global shortcut",
            "other apps and games",
        ]) {
            Self::Screenshots
        } else {
            Self::General
        }
    }
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Reading => "Reading",
            Self::Links => "Link previews",
            Self::Screenshots => "Screenshots",
        }
    }
    pub(crate) fn tabs(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        lang: crate::language::Language,
    ) -> bool {
        let mut changed = false;
        ui.spacing_mut().button_padding.x = if ui.available_width() < 360. { 2. } else { 5. };
        ui.spacing_mut().item_spacing.x = 3.;
        for panel in [Self::General, Self::Links, Self::Screenshots, Self::Reading] {
            changed |= w::dialog::tab(ui, p, self, panel, lang.tr(panel.title()));
        }
        changed
    }
}

impl Preferences {
    pub fn page(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        section: Panel,
        shortcut_error: &str,
        cache: &mut crate::media::CacheControls,
    ) {
        use w::dialog::{group, hint, switch};
        let lang = self.language;
        match section {
            Panel::Reading => {
                self.language.picker(ui, p);
                self.reading.page(ui, p, self.language);
            }
            Panel::General => {
                group(ui, p, |ui| {
                    switch(ui, p, &mut self.streamer, lang.tr("Streamer Mode"));
                    hint(ui,p,lang.tr("Hide DMs, private channels, server details, profiles and caller names. Silence notifications and spoken messages on all servers."));
                    ui.label(
                        R::new(lang.tr(
                            "Public messages, author names and your public drafts stay visible.",
                        ))
                        .color(p.muted)
                        .size(12.),
                    );
                    ui.horizontal_wrapped(|ui| {
                        w::keycap(ui, p, &w::shortcut("Shift + Y"));
                        hint(ui, p, lang.tr("Toggle while Haven is focused"));
                    });
                });
                group(ui, p, |ui| {
                    ui.label(bold(lang.tr("Undo send"), 15.).color(p.text));
                    hint(ui,p,lang.tr("Hold messages and attachments on this device before sending. Leaving the conversation pauses the send. Commands run immediately."));
                    ui.horizontal(|ui| {
                        for delay in DELAYS {
                            let label = if delay == 0 {
                                lang.tr("Off").into()
                            } else {
                                format!("{delay}s")
                            };
                            w::dialog::tab(ui, p, &mut self.undo_seconds, delay, &label);
                        }
                    });
                });
                group(ui, p, |ui| {
                    switch(ui, p, &mut self.reduce_motion, lang.tr("Reduce motion"));
                    hint(
                        ui,
                        p,
                        lang.tr(
                            "Skip animations while keeping playback and mute indicators visible.",
                        ),
                    );
                    if crate::motion::system_reduced(ui.ctx()) {
                        hint(ui, p, lang.tr("Your system is already reducing motion."));
                    }
                });
            }
            Panel::Links => {
                group(ui, p, |ui| {
                    switch(
                        ui,
                        p,
                        &mut self.provider_previews,
                        lang.tr("Load extra details automatically"),
                    );
                    hint(ui,p,"Leave this off to choose on each public link. Steam, GitHub, TikTok, Urban Dictionary, Twitch, Spotify and Google Maps can see your IP address and the item requested.");
                    hint(ui,p,"Direct lookups stay off in private conversations and Streamer Mode. Map tiles come from OpenStreetMap. Only Browse tracks sends an album link to MusicBrainz.");
                });
                group(ui, p, |ui| cache.show(ui, p));
            }
            Panel::Screenshots => {
                group(ui, p, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(bold(lang.tr("Take a screenshot"), 15.).color(p.text));
                        w::keycap(ui, p, &w::shortcut("Shift + P"));
                    });
                    hint(ui,p,lang.tr("Pick a screen or window, edit it and attach it to the current chat. You choose when to send."));
                    ui.separator();
                    switch(
                        ui,
                        p,
                        &mut self.global_screenshot,
                        lang.tr("Use this shortcut in other apps and games"),
                    );
                    if self.global_screenshot && self.streamer {
                        ui.colored_label(p.muted, lang.tr("Unavailable in Streamer Mode."));
                    } else if self.global_screenshot && !shortcut_error.is_empty() {
                        ui.colored_label(p.danger, shortcut_error);
                    }
                });
            }
        }
    }
}

#[test]
fn preferences_upgrade_independently_and_shortcuts_are_opt_in() {
    let old = Preferences::from_bytes(br#"{"streamer":true,"undo_seconds":40}"#);
    assert_eq!(
        old,
        Preferences {
            streamer: true,
            ..Default::default()
        }
    );
    for undo_seconds in DELAYS {
        let prefs = Preferences {
            streamer: true,
            undo_seconds,
            global_screenshot: true,
            provider_previews: true,
            reduce_motion: true,
            game_mode: true,
            close_to_tray: true,
            tray_badge: true,
            ..Default::default()
        };
        assert_eq!(
            Preferences::from_bytes(&serde_json::to_vec(&prefs).unwrap()),
            prefs
        );
    }
    assert_eq!(Preferences::from_bytes(b"{}"), Preferences::default());
}
