//! Device-wide chat preferences. Account data lives in separate profiles.
use crate::{
    configuration, eg,
    theme::{bold, Palette},
    widgets as w, R,
};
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
}
const DELAYS: [u8; 5] = [0, 3, 5, 10, 15];
impl Preferences {
    pub fn load() -> Self {
        let bytes = fs::read(configuration().join("chat.json")).unwrap_or_default();
        Self::from_bytes(&bytes)
    }
    fn from_bytes(bytes: &[u8]) -> Self {
        let mut prefs: Self = serde_json::from_slice(bytes).unwrap_or_default();
        if !DELAYS.contains(&prefs.undo_seconds) {
            prefs.undo_seconds = 0;
        }
        prefs
    }
    pub fn save(&self) -> std::io::Result<()> {
        let root = configuration();
        fs::create_dir_all(&root)?;
        let temp = root.join("chat.json.tmp");
        fs::write(&temp, serde_json::to_vec(self)?)?;
        fs::rename(temp, root.join("chat.json"))
    }
    pub fn page(&mut self, ui: &mut eg::Ui, p: Palette, shortcut_error: &str) {
        let help = |ui: &mut eg::Ui, text: &str| {
            ui.label(R::new(text).color(p.secondary).size(13.));
        };
        w::caption(ui, p, "Privacy");
        w::dim(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let label = bold("Streamer Mode", 15.).color(p.text);
            w::hand(ui.checkbox(&mut self.streamer, label));
            help(
                ui,
                concat!(
                    "Hide DMs, private channels, server details, profiles and caller names. ",
                    "Silence notifications and spoken messages on all servers."
                ),
            );
            let visible = "Public messages, author names and your public drafts stay visible.";
            ui.label(R::new(visible).color(p.muted).size(12.));
            ui.horizontal_wrapped(|ui| {
                w::keycap(ui, p, &w::shortcut("Shift + Y"));
                ui.label(
                    R::new("Toggle while Haven is focused")
                        .size(12.)
                        .color(p.muted),
                );
            });
        });
        ui.add_space(10.);
        w::caption(ui, p, "Messages");
        w::dim(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(bold("Undo send", 15.).color(p.text));
            help(
                ui,
                concat!(
                    "Hold messages and attachments on this device before sending. ",
                    "Leaving the conversation pauses the send. Commands run immediately."
                ),
            );
            ui.add_space(3.);
            ui.horizontal_wrapped(|ui| {
                for delay in DELAYS {
                    let label = if delay == 0 {
                        "Off".into()
                    } else {
                        format!("{delay}s")
                    };
                    w::hand(ui.selectable_value(&mut self.undo_seconds, delay, label));
                }
            });
        });
        ui.add_space(10.);
        w::dim(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            w::hand(ui.checkbox(&mut self.reduce_motion, bold("Reduce motion", 15.).color(p.text)));
            help(ui, "Show actions immediately without movement. Keeps playback and mute indicators visible.");
            if crate::motion::system_reduced(ui.ctx()) {
                help(ui, "Your system is already reducing motion.");
            }
        });
        ui.add_space(10.);
        w::caption(ui, p, "Link previews");
        w::dim(p).show(ui, |ui|{
            ui.set_width(ui.available_width());
            w::hand(ui.checkbox(&mut self.provider_previews,bold("Load extra details automatically",15.).color(p.text)));
            help(ui,"Leave this off to choose on each public card. Extra details can contact Steam, GitHub, TikTok, Urban Dictionary, Twitch, Spotify and Google Maps. Each service can see your IP address and the item requested.");
            help(ui,"Map tiles come from OpenStreetMap and are cached on this device. Only Browse tracks sends the album link to MusicBrainz. Direct lookups stay off in private conversations and Streamer Mode.");
        });
        ui.add_space(10.);
        w::caption(ui, p, "Screenshots");
        w::dim(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(bold("Take a screenshot", 15.).color(p.text));
                w::keycap(ui, p, &w::shortcut("Shift + P"));
            });
            help(
                ui,
                concat!(
                    "Pick a screen or window, edit it and attach it to the current chat. ",
                    "You choose when to send."
                ),
            );
            w::hand(ui.checkbox(
                &mut self.global_screenshot,
                "Use this shortcut in other apps and games",
            ));
            if self.global_screenshot && self.streamer {
                ui.colored_label(p.muted, "Unavailable in Streamer Mode.");
            } else if self.global_screenshot && !shortcut_error.is_empty() {
                ui.colored_label(p.danger, shortcut_error);
            }
        });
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
        };
        assert_eq!(
            Preferences::from_bytes(&serde_json::to_vec(&prefs).unwrap()),
            prefs
        );
    }
    assert_eq!(Preferences::from_bytes(b"{}"), Preferences::default());
}
