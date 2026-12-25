//! Activity is opt-in per connection. A title can follow the end of a share
//! or local playback. This never starts a background scanner or IPC server.
use super::*;
use std::time::Duration;
const KEYS: [&str; 3] = [
    "share_activity",
    "share_game_activity",
    "share_music_activity",
];
const GAP: Duration = Duration::from_millis(2200);

#[derive(Default)]
pub(super) struct Activity {
    public: Option<[bool; 3]>,
    pending: Option<Instant>,
    manual: Option<usize>,
    link: Option<Origin>,
    last: Option<Instant>,
}
#[derive(Default)]
pub(super) struct Draft {
    fields: [Option<bool>; 3],
    slot: usize,
    title: String,
    share: bool,
    link: Option<Origin>,
}
/// An optional end condition for one title the person has reviewed.
/// Another share, even with the same game or track name, needs a new opt-in.
#[derive(Clone, PartialEq)]
struct Origin {
    call: Instant,
    slot: usize,
    key: String,
    title: String,
}
impl Origin {
    fn same(&self, app: &App) -> bool {
        app.call_activity(self.slot)
            .is_some_and(|(call, key, title)| {
                call == self.call && key == self.key && title == self.title
            })
    }
}
impl Draft {
    fn use_call_title(&mut self, origin: Origin) {
        self.share = false;
        self.slot = origin.slot;
        self.title = origin
            .title
            .chars()
            .filter(|c| {
                !c.is_control() && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
            .take(120)
            .collect();
        self.link = Some(origin);
    }
    fn unlink(&mut self) {
        self.link = None;
        self.title.clear();
        self.share = false;
    }
}

pub(super) fn name(person: &Value) -> &str {
    let a = &person["activity"];
    ["playing", "listening", "game"]
        .into_iter()
        .map(|key| s(&a[key], "name"))
        .find(|n| !n.is_empty())
        .unwrap_or("")
}
pub(super) fn view(ui: &mut eg::Ui, p: Palette, person: &Value) {
    for (key, label) in [("playing", "Playing"), ("listening", "Listening to")] {
        let a = &person["activity"][key];
        let title = s(a, "name");
        if title.is_empty() {
            continue;
        }
        w::caption(ui, p, if flag(a, "paused") { "Paused" } else { label });
        ui.label(bold(preview(title, 120), 15.));
        let details = s(a, "details");
        if !details.is_empty() {
            ui.weak(preview(details, 120));
        }
    }
}

impl App {
    fn call_activity(&self, slot: usize) -> Option<(Instant, &str, &str)> {
        if !self.connected || self.prefs.streamer || self.retry.is_some() {
            return None;
        }
        let call = self.call.as_ref().filter(|c| c.joined())?;
        let (key, title) = match slot {
            0 => call.screen.shared_application()?,
            1 if self.music_allowed() => call.queue.now_listening()?,
            _ => return None,
        };
        Some((call.start, key, title))
    }
    pub(crate) fn update_linked_activity(&mut self) {
        if self
            .profiles
            .activity
            .link
            .as_ref()
            .is_some_and(|v| !v.same(self))
        {
            self.stop_activity();
        }
        if self
            .profiles
            .manual
            .link
            .as_ref()
            .is_some_and(|v| !v.same(self))
        {
            self.profiles.manual.unlink();
        }
    }
    pub(crate) fn stop_activity(&mut self) {
        self.profiles.activity.link = None;
        if self.profiles.activity.manual.take().is_some() {
            self.emit("set-app-activity", json!({}));
            self.profiles.activity.last = Some(Instant::now());
        }
    }
    pub(super) fn activity_event(&mut self, event: &str, data: &Value) {
        let a = &mut self.profiles.activity;
        match event {
            "preferences" => {
                a.public = Some(KEYS.map(|k| data[k] != "false"));
                a.pending = None;
            }
            "preference-saved" | "preference-deleted" => {
                let Some(index) = KEYS.iter().position(|key| data["key"] == *key) else {
                    return;
                };
                if let Some(p) = &mut a.public {
                    p[index] = data["value"] != "false";
                }
                if a.pending.is_some() {
                    a.public = None;
                    self.emit("get-preferences", json!({}));
                }
            }
            _ => return,
        }
        let a = &self.profiles.activity;
        if a.manual
            .is_some_and(|i| a.public.is_none_or(|p| !p[0] || !p[i]))
        {
            self.stop_activity();
        }
    }
    pub(super) fn edit_activity(&mut self, ui: &mut eg::Ui, p: Palette) {
        if flag(&self.identity, "isGuest") {
            ui.weak("Activity sharing requires a member account.");
            return;
        }
        if self.security_available() && w::hand(ui.button("Manage linked accounts")).clicked() {
            self.open_connections();
            return;
        }
        let slot = self.profiles.manual.slot;
        let current = self.call_activity(slot).map(|(call, key, title)| Origin {
            slot,
            call,
            key: key.into(),
            title: title.into(),
        });
        let a = &mut self.profiles.activity;
        if a.pending
            .is_some_and(|at| at.elapsed() >= Duration::from_secs(7))
        {
            a.pending = None;
            a.public = None;
        }
        let Some(base) = a.public.filter(|_| a.pending.is_none()) else {
            if a.pending.is_some() {
                ui.label("Saving activity settings…");
            } else if w::hand(ui.button("Load activity settings")).clicked() {
                self.emit("get-preferences", json!({}));
            }
            return;
        };
        let draft = &mut self.profiles.manual;
        ui.weak("These settings also apply to activity from linked accounts on this server.");
        for (i, label) in ["Show my activity", "Games", "Music"]
            .into_iter()
            .enumerate()
        {
            if i != 0 && !draft.fields[0].unwrap_or(base[0]) {
                break;
            }
            let mut active = draft.fields[i].unwrap_or(base[i]);
            if w::dialog::switch(ui, p, &mut active, label).changed() {
                draft.fields[i] = Some(active);
            }
        }
        if a.manual.is_some() {
            if w::hand(ui.button("Stop sharing now")).clicked() {
                self.stop_activity();
            }
            return;
        }
        if draft
            .fields
            .iter()
            .enumerate()
            .any(|(i, o)| o.is_some_and(|v| v != base[i]))
        {
            ui.weak("Save your privacy settings before adding activity.");
            draft.share = false;
            return;
        }
        if !base[0] || (!base[1] && !base[2]) {
            return;
        }
        if !base[draft.slot + 1] {
            draft.slot = usize::from(!base[1]);
        }
        ui.horizontal(|ui| {
            for (i, label) in ["Playing", "Listening to"].into_iter().enumerate() {
                if base[i + 1] {
                    w::dialog::tab(ui, p, &mut draft.slot, i, label);
                }
            }
        });
        if draft.slot != slot {
            draft.unlink();
        } else if let Some(current) = current {
            if draft.link.as_ref() == Some(&current) {
                if w::hand(ui.button("Use a different title")).clicked() {
                    draft.unlink();
                }
            } else {
                let label = if slot == 0 {
                    "Use the app I’m sharing"
                } else {
                    "Use this Listen Together track"
                };
                if w::hand(ui.button(label)).clicked() {
                    draft.use_call_title(current);
                }
            }
        }
        ui.edit(
            eg::TextEdit::singleline(&mut draft.title)
                .char_limit(120)
                .margin(6)
                .desired_width(ui.available_width() - 14.)
                .hint_text("Enter a title to share"),
        );
        ui.add_enabled_ui(!draft.title.trim().is_empty(), |ui| {
            w::dialog::switch(
                ui,
                p,
                &mut draft.share,
                match draft.link.as_ref().map(|o| o.slot) {
                    Some(0) => "Share on save until screen sharing ends",
                    Some(_) => "Share on save while this track plays",
                    None => "Share on save until I stop or disconnect",
                },
            );
        });
        if draft.share && a.last.is_some_and(|t| t.elapsed() < GAP) {
            ui.weak("Wait a moment before sharing again.");
            ui.ctx().request_repaint_after(GAP);
        }
    }
    pub(super) fn save_activity(&mut self) {
        let d = &self.profiles.manual;
        let a = &self.profiles.activity;
        let Some(p) = a.public.filter(|_| a.pending.is_none()) else {
            return;
        };
        if !self.connected
            || self.retry.is_some()
            || self.prefs.streamer
            || flag(&self.identity, "isGuest")
        {
            return;
        }
        let mut privacy = false;
        for (i, key) in KEYS.iter().enumerate() {
            if let Some(value) = d.fields[i].filter(|v| *v != p[i]) {
                privacy = true;
                self.emit(
                    "set-preference",
                    json!({"key":key,"value":value.to_string()}),
                );
            }
        }
        if privacy {
            self.stop_activity();
            self.profiles.activity.pending = Some(Instant::now());
            self.emit("get-preferences", json!({}));
            return;
        }
        if d.link
            .as_ref()
            .is_some_and(|link| link.slot != d.slot || !link.same(self))
        {
            self.profiles.manual.unlink();
            self.profiles.note = "That activity has ended.".into();
            return;
        }
        if !d.share || d.title.trim().is_empty() || !p[0] || !p[d.slot + 1] || a.manual.is_some() {
            return;
        }
        if a.last.is_some_and(|at| at.elapsed() < GAP) {
            self.profiles.note = "Activity unchanged. Try again in a moment.".into();
            return;
        }
        let key = ["playing", "listening"][d.slot];
        let body = json!({(key):{"name":d.title.trim()}});
        if self
            .tx
            .as_ref()
            .is_some_and(|tx| tx.send(("set-app-activity", body)).is_ok())
        {
            self.profiles.activity.link = d.link.clone();
            self.profiles.activity.manual = Some(d.slot + 1);
            self.profiles.activity.last = Some(Instant::now());
            self.profiles.manual.unlink();
        }
    }
    pub(super) fn stop_activity_button(&mut self, ui: &mut eg::Ui) {
        if self.profiles.activity.manual.is_some()
            && w::hand(ui.button("Stop sharing activity")).clicked()
        {
            self.stop_activity();
        }
    }
    pub(crate) fn activity_disconnected(&mut self) {
        self.profiles.activity = Default::default();
        self.profiles.manual = Default::default();
    }
}

#[test]
fn manual_activity_needs_explicit_consent_and_clears_in_streamer_mode() {
    let (tx, mut rx) = crate::protocol::commands();
    let mut app = App {
        connected: true,
        tx: Some(tx),
        ..Default::default()
    };
    app.profiles.manual.title = "Example game".into();
    app.save_activity();
    app.presence("preferences", &json!({"share_activity":"false"}));
    app.profiles.manual.share = true;
    app.save_activity();
    assert!(rx.try_recv().is_err());
    app.presence("preferences", &json!({"share_activity":"true"}));
    app.save_activity();
    assert_eq!(
        rx.try_recv().unwrap(),
        (
            "set-app-activity",
            json!({"playing":{"name":"Example game"}})
        )
    );
    let mut prefs = app.prefs;
    prefs.streamer = true;
    app.set_preferences(prefs);
    assert_eq!(rx.try_recv().unwrap(), ("set-app-activity", json!({})));
    app.activity_disconnected();
    app.presence("preferences", &json!({}));
    app.save_activity();
    assert!(rx.try_recv().is_err());
    assert_eq!(
        name(&json!({"activity":{"listening":{"name":"Title"}}})),
        "Title"
    );
}

#[test]
fn activity_type_controls_match_their_own_privacy_switch() {
    use crate::widgets::dialog::harness::Dialog;
    fn show(a: &mut App, ctx: &eg::Context, p: Palette) {
        eg::Window::new("Activity")
            .default_width(345.)
            .show(ctx, |ui| a.edit_activity(ui, p));
    }
    let mut app = App::default();
    app.profiles.activity.public = Some([true, true, false]);
    let mut ui = Dialog::new(app, eg::vec2(520., 480.), show);
    assert!(ui.visible("Playing"));
    assert!(!ui.visible("Listening to"));
    ui.item.profiles.activity.public = Some([true, false, true]);
    assert!(!ui.visible("Playing"));
    assert!(ui.visible("Listening to"));
    assert_eq!(ui.item.profiles.manual.slot, 1);
}

#[test]
#[ignore = "requires a fresh local Haven fixture with activity enabled"]
fn activity_privacy_round_trip() {
    use crate::loopback::{feature_room, scratch_room, until};
    let title = scratch_room("game");
    let mut author = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let mut viewer = feature_room("HAVEN_TEST_SECOND", "clubhouse");
    let id = author.identity["id"].clone();
    until(&mut author, "share settings", |a| {
        a.profiles.activity.public.is_some()
    });
    until(&mut viewer, "other account", |a| a.person(&id).is_some());
    author.profiles.manual.title = title.clone();
    author.profiles.manual.share = true;
    author.save_activity();
    assert!(author.profiles.activity.manual.is_some());
    until(&mut viewer, "shared title", |a| {
        a.person(&id).is_some_and(|u| name(u) == title)
    });
    let mut prefs = author.prefs;
    prefs.streamer = true;
    author.set_preferences(prefs);
    until(&mut viewer, "activity hidden", |a| {
        a.person(&id).is_some_and(|u| name(u).is_empty())
    });
    assert!(author.profiles.activity.manual.is_none());
}
#[test]
fn a_share_title_is_reviewed_and_cannot_outlive_its_source() {
    let (tx, mut rx) = crate::protocol::commands();
    let mut a = App {
        connected: true,
        tx: Some(tx),
        ..Default::default()
    };
    a.presence("preferences", &json!({}));
    let item = Origin {
        call: Instant::now(),
        key: "one".into(),
        title: "Harbour\u{202e} Racers".into(),
        slot: 0,
    };
    a.profiles.manual.use_call_title(item.clone());
    assert!(!a.profiles.manual.share);
    assert_eq!(a.profiles.manual.title, "Harbour Racers");
    // The app exited or the room changed before the user clicked Save.
    a.profiles.manual.share = true;
    a.save_activity();
    assert!(rx.try_recv().is_err());
    assert!(a.profiles.manual.link.is_none());
    a.profiles.activity.link = Some(item);
    a.profiles.activity.manual = Some(1);
    a.update_linked_activity();
    a.update_linked_activity();
    assert_eq!(rx.try_recv().unwrap(), ("set-app-activity", json!({})));
    assert!(rx.try_recv().is_err());
}
