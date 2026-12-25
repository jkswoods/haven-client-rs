//! Account-scoped mutes affect alerts, including spoken and in-game messages.
//! A channel override is a REST write. Keep the last confirmed choice on
//! failure and silence new alerts during a pending mute.
use super::*;
use crate::{eg, widgets as w};
use serde_json::json;

pub(super) struct Change {
    pub code: String,
    muted: bool,
    result: Receiver<bool>,
}

impl Mutes {
    pub(super) fn update(&mut self, key: &str, value: &str) {
        match key {
            "server_mute" => {
                self.server = match value {
                    "all" | "mentions" => value.into(),
                    _ => String::new(),
                }
            }
            "muted_users" => {
                self.users = serde_json::from_str::<Vec<Value>>(value)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
                    .filter(|id| *id > 0)
                    .take(500)
                    .collect()
            }
            _ => {}
        }
    }
    fn set(&mut self, code: &str, muted: bool) {
        if muted {
            self.channels.insert(code.into());
            self.unmuted.remove(code);
        } else {
            self.channels.remove(code);
            self.unmuted.insert(code.into());
        }
    }
    pub(super) fn muted(&self, ch: &Value) -> bool {
        let code = s(ch, "code");
        self.saving.as_ref().is_some_and(|c| c.code == code)
            || self.channels.contains(code)
            || !self.unmuted.contains(code)
                && (flag(ch, "muted") || ch["default_notify"] == "muted")
    }
    pub(super) fn saved(&mut self) -> Option<bool> {
        let saving = self.saving.as_ref()?;
        let ok = match saving.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return None,
            v => v.unwrap_or(false),
        };
        let change = self.saving.take()?;
        if ok {
            self.loading = None;
            self.set(&change.code, change.muted);
        }
        Some(ok)
    }
}
impl App {
    pub(crate) fn server_quiet(&self) -> &str {
        &self.feedback.mutes.server
    }
    pub(crate) fn room_quiet(&self, ch: &Value) -> bool {
        self.feedback.mutes.muted(ch)
    }
    pub(crate) fn can_quiet_room(&self) -> bool {
        self.connected
            && !self.token.is_empty()
            && self.feedback.mutes.loading.is_none()
            && self.feedback.mutes.saving.is_none()
    }
    pub(crate) fn save_room_mute(&mut self, code: &str, muted: bool) {
        if !self.can_quiet_room()
            || code.is_empty()
            || code.len() > 64
            || !self.channels.iter().any(|c| c["code"] == code)
        {
            return;
        }
        let host = self.host.clone();
        let token = self.token.clone();
        let wake = self.wake.clone();
        let (tx, result) = mpsc::channel();
        self.feedback.mutes.saving = Some(Change {
            code: code.into(),
            muted,
            result,
        });
        if let Some(call) = self.call.as_mut().filter(|c| c.code == code && muted) {
            call.overlay_chat.invalidate("preferences", &Value::Null);
        }
        let body = json!({"code":code,"muted":muted});
        std::thread::spawn(move || {
            let ok = crate::protocol::http()
                .post(format!("{host}/api/user/channel-prefs/mute"))
                .header("Authorization", format!("Bearer {token}"))
                .send_json(body)
                .ok()
                .filter(|r| r.status().is_success())
                .and_then(|mut r| {
                    r.body_mut()
                        .with_config()
                        .limit(4096)
                        .read_json::<Value>()
                        .ok()
                })
                .is_some_and(|r| flag(&r, "ok"));
            let _ = tx.send(ok);
            wake.request();
        });
    }
    pub(crate) fn person_mute_button(&mut self, ui: &mut eg::Ui, id: i64) {
        if id <= 0 || !self.connected || self.identity["id"] == id {
            return;
        }
        let muted = self.feedback.mutes.users.contains(&id);
        let caption = if muted {
            "Unmute message alerts"
        } else {
            "Mute message alerts"
        };
        let ready = self.preferences_ready("muted_users")
            && (muted || self.feedback.mutes.users.len() < 500);
        if w::hand(ui.add_enabled(ready,eg::Button::new(caption).frame(false)))
            .on_hover_text("Only affects notifications from this person on this server. Call audio stays the same.").clicked() {
            self.change_user_mute(id);
        }
    }
    fn change_user_mute(&mut self, id: i64) {
        if id <= 0
            || self.identity["id"] == id
            || self.profiles.card.as_ref().is_none_or(|u| u["id"] != id)
        {
            return;
        }
        let mut users = self.feedback.mutes.users.clone();
        if !users.remove(&id) && users.len() < 500 {
            users.insert(id);
        }
        let mut users: Vec<_> = users.into_iter().collect();
        users.sort_unstable();
        self.account_option(
            "muted_users",
            if users.is_empty() {
                String::new()
            } else {
                json!(users).to_string()
            },
        );
    }
}

#[test]
fn failed_mute_preserves_the_last_override_and_pending_mutes_stay_quiet() {
    let mut m = Mutes::default();
    let ch = json!({"code":"lounge","default_notify":"muted"});
    assert!(m.muted(&ch));
    for (muted, ok, expected) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
        (false, false, true),
    ] {
        let (tx, result) = mpsc::channel();
        m.saving = Some(Change {
            code: "lounge".into(),
            muted,
            result,
        });
        assert!(m.quiet(&ch, 2, true, true));
        tx.send(ok).unwrap();
        assert_eq!(m.saved(), Some(ok));
        assert_eq!(m.quiet(&ch, 2, true, true), expected);
        assert_eq!(m.muted(&ch), expected);
    }
}
#[test]
fn server_mute_and_member_changes_are_independent_and_keep_direct_messages() {
    let mut app = App {
        connected: true,
        identity: json!({"id":7}),
        ..Default::default()
    };
    app.packet(
        "preferences",
        &json!({"muted_users":"[4]","server_mute":"all"}),
    );
    let room = json!({"code":"channel"});
    let dm = json!({"code":"private","is_dm":true});
    assert!(app.feedback.mutes.quiet(&room, 5, true, false));
    assert!(!app.feedback.mutes.quiet(&dm, 5, false, false));
    app.packet(
        "preference-saved",
        &json!({"key":"server_mute","value":"mentions"}),
    );
    assert!(!app.feedback.mutes.quiet(&room, 5, true, false));
    assert!(app.feedback.mutes.quiet(&dm, 4, true, false));
    app.packet("preference-deleted", &json!({"key":"muted_users"}));
    assert!(!app.feedback.mutes.quiet(&dm, 4, true, false));
    assert!(app.feedback.mutes.quiet(&room, 4, false, false));
    app.packet("preference-deleted", &json!({"key":"server_mute"}));
    assert!(!app.feedback.mutes.quiet(&room, 4, false, false));
}

#[test]
#[ignore = "requires a disposable Haven server with two users and channel overrides"]
fn notification_settings_round_trip() {
    use crate::loopback::{feature_room, scratch_room, until};
    let _ = scratch_room("mutes");
    let mut a = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let mut b = feature_room("HAVEN_TEST_SECOND", "clubhouse");
    let other = b.identity["id"].as_i64().unwrap();
    let room = a.active.clone();
    let code = s(&room, "code");
    fn ready(a: &mut App) {
        until(a, "mute preferences", |a| {
            a.notice_changes();
            a.can_quiet_room()
                && a.preferences_ready("muted_users")
                && a.preferences_ready("server_mute")
        })
    }
    ready(&mut a);
    ready(&mut b);
    a.open_profile(other);
    a.change_user_mute(other);
    ready(&mut a);
    assert!(a.feedback.mutes.users.contains(&other));
    assert!(a.feedback.mutes.quiet(&room, other, true, false));
    a.change_user_mute(other);
    ready(&mut a);
    assert!(!a.feedback.mutes.quiet(&room, other, true, false));
    a.account_option("server_mute", "mentions".into());
    ready(&mut a);
    assert!(a.feedback.mutes.quiet(&room, other, false, false));
    assert!(!a.feedback.mutes.quiet(&room, other, true, false));
    a.account_option("server_mute", String::new());
    ready(&mut a);
    for mute in [true, false] {
        a.save_room_mute(code, mute);
        assert!(a.room_quiet(&room));
        ready(&mut a);
        assert_eq!(a.room_quiet(&room), mute);
        a.refresh_mutes();
        ready(&mut a);
        assert_eq!(a.room_quiet(&room), mute);
        assert!(!b.room_quiet(&room));
    }
}
