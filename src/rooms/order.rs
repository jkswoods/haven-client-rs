//! Account-scoped sidebar preferences. User order is a view over the complete
//! channel list. A filtered list must never overwrite the hidden entries.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

const PINS: &str = "pinned_dms";
const SORT: &str = "dm_sort";
const ORDER: &str = "dm_order";
const ROOMS: &str = "channel_order";
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Order {
    cats: Vec<String>,
    ch: BTreeMap<String, Vec<String>>,
}
#[derive(Default)]
pub(crate) struct Personal {
    pins: Vec<String>,
    manual: Vec<String>,
    mode: String,
    rooms: Order,
    ready: bool,
    waiting: HashMap<&'static str, Instant>,
    read_all: Option<(u64, Instant)>,
}
fn category(ch: &Value) -> String {
    match s(ch, "category").trim() {
        "" => "__untagged__".into(),
        name => name.to_lowercase(),
    }
}
fn ranks(order: &[String]) -> HashMap<&str, usize> {
    order
        .iter()
        .enumerate()
        .map(|(i, c)| (c.as_str(), i))
        .collect()
}
fn parent(ch: &Value) -> Option<i64> {
    ch["parent_channel_id"].as_i64().filter(|id| *id > 0)
}

impl Personal {
    fn load(&mut self, key: &str, value: &str) -> bool {
        self.waiting.remove(key);
        match key {
            PINS => self.pins = serde_json::from_str(value).unwrap_or_default(),
            SORT => self.mode = value.to_owned(),
            ORDER => self.manual = serde_json::from_str(value).unwrap_or_default(),
            ROOMS => self.rooms = serde_json::from_str(value).unwrap_or_default(),
            _ => return false,
        }
        true
    }
    fn mode(&self) -> &str {
        match self.mode.as_str() {
            "recent" | "alpha" | "manual" => self.mode.as_str(),
            _ if !self.manual.is_empty() => "manual",
            _ => "recent",
        }
    }
    pub(super) fn pinned(&self, ch: &Value) -> bool {
        flag(ch, "is_dm") && self.pins.iter().any(|c| c == s(ch, "code"))
    }
    pub(super) fn apply(&self, channels: &[Value], groups: &mut [RoomGroup]) {
        let cats = ranks(&self.rooms.cats);
        if !cats.is_empty() {
            groups.sort_by_cached_key(|g| {
                let pos = g
                    .channels
                    .first()
                    .and_then(|&i| cats.get(category(&channels[i]).as_str()))
                    .copied();
                (g.dm, pos.unwrap_or(usize::MAX))
            });
        }
        for group in groups {
            if group.dm {
                let pins = ranks(&self.pins);
                let order = ranks(&self.manual);
                let mode = self.mode();
                group.channels.sort_by_cached_key(|&i| {
                    let c = &channels[i];
                    let code = s(c, "code");
                    let pin = pins.get(code).copied().unwrap_or(usize::MAX);
                    let custom = if mode == "manual" {
                        order.get(code).copied().unwrap_or(usize::MAX)
                    } else {
                        0
                    };
                    let recent = if mode == "recent" {
                        c["latestMessageId"].as_i64().unwrap_or(0)
                    } else {
                        0
                    };
                    let name = if mode == "manual" {
                        String::new()
                    } else {
                        room_name(c).to_lowercase()
                    };
                    (pin, custom, std::cmp::Reverse(recent), name)
                });
                continue;
            }
            let Some(&first) = group.channels.first() else {
                continue;
            };
            let Some(order) = self.rooms.ch.get(&category(&channels[first])) else {
                continue;
            };
            // Keep children with their parent, preserving the server's sibling order.
            let ranks = ranks(order);
            let positions: HashMap<_, _> = group
                .channels
                .iter()
                .enumerate()
                .filter_map(|(pos, &i)| {
                    let c = &channels[i];
                    Some((
                        c["id"].as_i64()?,
                        (ranks.get(s(c, "code")).copied().unwrap_or(usize::MAX), pos),
                    ))
                })
                .collect();
            group.channels.sort_by_cached_key(|&i| {
                let c = &channels[i];
                let parent = parent(c);
                let position = parent
                    .or_else(|| c["id"].as_i64())
                    .and_then(|id| positions.get(&id).copied())
                    .unwrap_or((
                        ranks.get(s(c, "code")).copied().unwrap_or(usize::MAX),
                        usize::MAX,
                    ));
                (position, parent.is_some())
            });
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum Change {
    Float,
    Pin,
    Sort(&'static str),
    Move(isize),
    Category(isize),
    Reset,
    Read,
    Mute(bool),
}

fn moved(mut codes: Vec<String>, code: &str, by: isize) -> Option<Vec<String>> {
    let current = codes.iter().position(|c| c == code)?;
    let next = current
        .checked_add_signed(by)
        .filter(|&i| i < codes.len())?;
    codes.swap(current, next);
    Some(codes)
}
fn option(ui: &mut eg::Ui, label: &str, enabled: bool) -> bool {
    let clicked = w::hand(ui.add_enabled(enabled, eg::Button::new(label))).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

impl App {
    pub(crate) fn account_option(&mut self, key: &'static str, value: String) {
        if !self.preferences_ready(key) {
            return;
        }
        if value.len() > 20_000 {
            self.status = "This preference would exceed Haven’s size limit.".into();
            return;
        }
        self.personal.waiting.insert(key, Instant::now());
        if value.is_empty() {
            self.emit("delete-preference", json!({"key":key}));
        } else {
            self.emit("set-preference", json!({"key":key,"value":value}));
        }
    }
    pub(crate) fn preferences_ready(&self, key: &str) -> bool {
        self.connected
            && self.tx.is_some()
            && self.personal.ready
            && self
                .personal
                .waiting
                .get(key)
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(10))
    }
    pub(crate) fn personal_event(&mut self, event: &str, data: &Value) {
        match event {
            "preferences" => {
                for key in [PINS, ORDER, SORT, ROOMS] {
                    self.personal.load(key, s(data, key));
                }
                self.personal.ready = true;
                self.nav.rooms = Default::default();
            }
            "preference-saved" | "preference-deleted" => {
                if self.personal.load(
                    s(data, "key"),
                    if event == "preference-saved" {
                        s(data, "value")
                    } else {
                        ""
                    },
                ) {
                    self.nav.rooms = Default::default();
                }
            }
            "preference-refused" if self.personal.waiting.remove(s(data, "key")).is_some() => {
                self.status = "Haven declined that preference.".into();
            }
            "new-message" if data["message"]["thread_id"].is_null() => {
                if let Some(ch) = self
                    .channels
                    .iter_mut()
                    .find(|c| c["code"] == data["channelCode"])
                {
                    let id = data["message"]["id"].as_i64().unwrap_or(0);
                    if id > ch["latestMessageId"].as_i64().unwrap_or(0) {
                        ch["latestMessageId"] = json!(id);
                        if flag(ch, "is_dm") && self.personal.mode() == "recent" {
                            self.nav.rooms = Default::default();
                        }
                    }
                }
            }
            "channel-read" => {
                let code = s(data, "channelCode");
                let Some(id) = data["messageId"].as_i64().filter(|v| *v > 0) else {
                    return;
                };
                let Some(ch) = self.channels.iter_mut().find(|c| c["code"] == code) else {
                    return;
                };
                self.inbox.read(code, id);
                if id < ch["latestMessageId"].as_i64().unwrap_or(0) {
                    return;
                }
                ch["unreadCount"] = json!(0);
                self.nav.unread_total.take();
                if self.active["code"] == code {
                    self.nav.last_read = self.nav.last_read.max(id);
                    self.nav.waiting = 0;
                    self.nav.unread_start = None;
                }
            }
            _ => {}
        }
    }
    pub(crate) fn sidebar_reply(&mut self, id: u64, v: &Value) -> bool {
        if !self
            .personal
            .read_all
            .is_some_and(|(request, _)| request == id)
        {
            return false;
        }
        self.personal.read_all = None;
        if flag(v, "ok") {
            self.emit("get-channels", json!({}));
        } else {
            self.status = "Haven couldn’t mark everything read.".into();
        }
        true
    }
    pub(super) fn server_quiet_menu(&mut self, ui: &mut eg::Ui) {
        if !self.connected || self.tx.is_none() {
            return;
        }
        let can_read = self
            .personal
            .read_all
            .is_none_or(|(_, when)| when.elapsed() > Duration::from_secs(12));
        if option(ui, self.prefs.language.tr("Mark all as read"), can_read) {
            self.personal.read_all =
                Some((self.request("mark-all-read", json!({})), Instant::now()));
        }
        ui.menu_button(self.prefs.language.tr("Server notifications"), |ui| {
            for (mode, name) in [
                ("", self.prefs.language.tr("Channel defaults")),
                ("mentions", self.prefs.language.tr("Mentions only")),
                ("all", self.prefs.language.tr("Mute server")),
            ] {
                if w::hand(ui.add_enabled(
                    self.preferences_ready("server_mute"),
                    eg::Button::selectable(self.server_quiet() == mode, name),
                ))
                .clicked()
                {
                    self.account_option("server_mute", mode.into());
                    ui.close();
                }
            }
            ui.weak(self.prefs.language.tr("Direct messages are separate."));
        });
    }
    fn positions(&self, ch: &Value, categories: bool) -> Vec<String> {
        let mut groups = room_groups(&self.channels, "");
        self.personal.apply(&self.channels, &mut groups);
        if categories {
            return groups
                .iter()
                .filter(|g| !g.dm)
                .filter_map(|g| g.channels.first().map(|&i| category(&self.channels[i])))
                .collect();
        }
        let pinned = self.personal.pinned(ch);
        groups
            .into_iter()
            .find(|g| {
                g.channels
                    .iter()
                    .any(|&i| self.channels[i]["code"] == ch["code"])
            })
            .into_iter()
            .flat_map(|g| g.channels)
            .map(|i| &self.channels[i])
            .filter(|c| parent(c).is_none() && self.personal.pinned(c) == pinned)
            .map(|c| s(c, "code").to_owned())
            .collect()
    }
    pub(super) fn arrange_menu(
        &self,
        ui: &mut eg::Ui,
        ch: &Value,
        choice: &mut Option<(String, Change)>,
    ) {
        let code = s(ch, "code");
        if let Some(link) = self.share_link(ch, None) {
            if option(ui, self.prefs.language.tr("Copy channel link"), true) {
                ui.ctx().copy_text(link);
            }
        }
        if !self.connected || self.tx.is_none() {
            return;
        }
        let mut choose = |action| *choice = Some((code.to_owned(), action));
        let dm = flag(ch, "is_dm");
        let pinned = self.personal.pinned(ch);
        if dm
            && self.can_float(ch)
            && option(ui, self.prefs.language.tr("Float conversation"), true)
        {
            choose(Change::Float)
        }
        if option(
            ui,
            self.prefs.language.tr("Mark as read"),
            ch["unreadCount"].as_u64().unwrap_or_default() > 0,
        ) {
            choose(Change::Read)
        }
        let muted = self.room_quiet(ch);
        if option(
            ui,
            if muted {
                self.prefs.language.tr("Unmute notifications")
            } else {
                self.prefs.language.tr("Mute notifications")
            },
            self.can_quiet_room(),
        ) {
            choose(Change::Mute(!muted))
        }
        if !self.personal.ready {
            return;
        }
        if dm
            && option(
                ui,
                if pinned {
                    self.prefs.language.tr("Unpin conversation")
                } else {
                    self.prefs.language.tr("Pin conversation")
                },
                self.preferences_ready(PINS) && (pinned || self.personal.pins.len() < 50),
            )
        {
            choose(Change::Pin)
        }
        ui.menu_button(self.prefs.language.tr("Arrange my sidebar"), |ui| {
            if dm {
                for (mode, label) in [
                    ("recent", self.prefs.language.tr("Most recent")),
                    ("alpha", self.prefs.language.tr("Alphabetical")),
                    ("manual", self.prefs.language.tr("Manual order")),
                ] {
                    if w::hand(ui.add_enabled(
                        self.preferences_ready(SORT),
                        eg::Button::selectable(self.personal.mode() == mode, label),
                    ))
                    .clicked()
                    {
                        choose(Change::Sort(mode));
                        ui.close();
                    }
                }
                ui.separator();
            }
            if parent(ch).is_none() {
                let list = self.positions(ch, false);
                let allowed = if !dm {
                    self.preferences_ready(ROOMS)
                } else if pinned {
                    self.preferences_ready(PINS)
                } else {
                    self.preferences_ready(ORDER) && self.preferences_ready(SORT)
                };
                for (by, label) in [
                    (-1, self.prefs.language.tr("Move up")),
                    (1, self.prefs.language.tr("Move down")),
                ] {
                    if option(
                        ui,
                        label,
                        allowed && moved(list.clone(), code, by).is_some(),
                    ) {
                        choose(Change::Move(by))
                    }
                }
            }
            if !dm {
                let list = self.positions(ch, true);
                for (by, label) in [
                    (-1, self.prefs.language.tr("Move category up")),
                    (1, self.prefs.language.tr("Move category down")),
                ] {
                    if option(
                        ui,
                        label,
                        self.preferences_ready(ROOMS)
                            && moved(list.clone(), &category(ch), by).is_some(),
                    ) {
                        choose(Change::Category(by))
                    }
                }
                if option(
                    ui,
                    self.prefs.language.tr("Use server order"),
                    self.preferences_ready(ROOMS)
                        && (!self.personal.rooms.cats.is_empty()
                            || !self.personal.rooms.ch.is_empty()),
                ) {
                    choose(Change::Reset)
                }
            }
        });
    }
    pub(super) fn change_room(&mut self, code: &str, action: Change) {
        if !self.connected || self.tx.is_none() {
            return;
        }
        let Some(ch) = self.channels.iter().find(|c| c["code"] == code) else {
            return;
        };
        let dm = flag(ch, "is_dm");
        match action {
            Change::Float if self.can_float(ch) => self.float_dm(),
            Change::Read => {
                self.emit("mark-read-channel", json!({"code":code}));
                if flag(ch, "is_forum") {
                    self.emit("mark-forum-read", json!({"code":code}));
                }
            }
            Change::Mute(muted) => self.save_room_mute(code, muted),
            Change::Pin if dm => {
                let mut pins = self.personal.pins.clone();
                if self.personal.pinned(ch) {
                    pins.retain(|c| c != code);
                } else if pins.len() < 50 {
                    pins.push(code.into());
                } else {
                    return;
                }
                self.account_option(
                    PINS,
                    if pins.is_empty() {
                        String::new()
                    } else {
                        json!(pins).to_string()
                    },
                );
            }
            Change::Sort(mode) if dm => self.account_option(SORT, mode.into()),
            Change::Reset if !dm => self.account_option(ROOMS, String::new()),
            Change::Move(by) if parent(ch).is_none() => {
                let Some(order) = moved(self.positions(ch, false), code, by) else {
                    return;
                };
                if order.len() > 500 {
                    self.status = "Haven can store up to 500 entries in this list.".into();
                    return;
                }
                if dm {
                    if self.personal.pinned(ch) {
                        self.account_option(PINS, json!(order).to_string());
                    } else if self.preferences_ready(ORDER) && self.preferences_ready(SORT) {
                        self.account_option(ORDER, json!(order).to_string());
                        if self.personal.mode() != "manual" {
                            self.account_option(SORT, "manual".into());
                        }
                    }
                } else {
                    let mut rooms = self.personal.rooms.clone();
                    rooms.ch.insert(category(ch), order);
                    self.account_option(ROOMS, json!(rooms).to_string());
                }
            }
            Change::Category(by) if !dm => {
                let Some(cats) = moved(self.positions(ch, true), &category(ch), by) else {
                    return;
                };
                let rooms = Order {
                    cats,
                    ..self.personal.rooms.clone()
                };
                self.account_option(ROOMS, json!(rooms).to_string());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> App {
        let mut app = App {
            connected: true,
            identity: json!({"id":7}),
            channels: vec![
                json!({"id":1,"code":"aa111111","category":"Rooms","name":"Art"}),
                json!({"id":2,"code":"bb111111","category":"Rooms","name":"Writing"}),
                json!({"id":3,"code":"cc111111","category":"Rooms","parent_channel_id":2,"name":"Ideas"}),
                json!({"id":4,"code":"dd111111","category":"Games","name":"Arena"}),
                json!({"id":5,"code":"d1","is_dm":1,"dm_target":{"username":"Anna"},"latestMessageId":7}),
                json!({"id":6,"code":"d2","is_dm":1,"dm_target":{"username":"Bert"},"latestMessageId":15}),
                json!({"id":7,"code":"d3","is_dm":1,"is_group":1,"name":"Team","latestMessageId":9}),
            ],
            ..Default::default()
        };
        app.packet("preferences",&json!({"pinned_dms":"[\"d3\"]","channel_order":r#"{"cats":["games","rooms"],"ch":{"rooms":["bb111111","aa111111"]}}"#}));
        app
    }
    fn shown(app: &mut App) -> String {
        app.nav.rooms.update(&app.channels, &app.personal, "");
        app.nav
            .rooms
            .groups
            .iter()
            .flat_map(|g| g.channels.iter())
            .map(|&idx| s(&app.channels[idx], "code"))
            .collect::<Vec<_>>()
            .join(" ")
    }
    #[test]
    fn orders_parents_with_their_children_without_moving_server_channels() {
        let mut app = fixture();
        assert_eq!(
            shown(&mut app),
            "dd111111 bb111111 cc111111 aa111111 d3 d2 d1"
        );
        app.packet("preference-deleted", &json!({"key":"channel_order"}));
        assert_eq!(
            shown(&mut app),
            "aa111111 bb111111 cc111111 dd111111 d3 d2 d1"
        );
        assert_eq!(app.channels[0]["name"], "Art");
        app.packet(
            "new-message",
            &json!({"channelCode":"d1","message":{"id":29,"user_id":2,"content":"hello"}}),
        );
        assert!(shown(&mut app).ends_with("d3 d1 d2"));
        app.packet(
            "preference-saved",
            &json!({"key":"dm_sort","value":"manual"}),
        );
        app.packet(
            "preference-saved",
            &json!({"key":"dm_order","value":"[\"d2\",\"d1\"]"}),
        );
        assert!(shown(&mut app).ends_with("d3 d2 d1"));
        app.packet(
            "preference-saved",
            &json!({"key":"dm_sort","value":"alpha"}),
        );
        assert!(shown(&mut app).ends_with("d3 d1 d2"));
    }
    #[test]
    fn filtered_moves_use_the_complete_account_order_and_pin_only_dms() {
        let mut app = fixture();
        let (tx, mut rx) = crate::protocol::commands();
        app.tx = Some(tx);
        app.nav.rooms.update(&app.channels, &app.personal, "art");
        app.change_room("aa111111", Change::Move(-1));
        let (name, data) = rx.try_recv().unwrap();
        assert_eq!(name, "set-preference");
        assert_eq!(data["key"], "channel_order");
        let saved: Value = serde_json::from_str(s(&data, "value")).unwrap();
        assert_eq!(saved["ch"]["rooms"], json!(["aa111111", "bb111111"]));
        assert_eq!(saved["cats"], json!(["games", "rooms"]));
        app.change_room("aa111111", Change::Pin);
        app.change_room("d3", Change::Pin);
        assert_eq!(
            rx.try_recv().unwrap(),
            ("delete-preference", json!({"key":"pinned_dms"}))
        );
        app.connected = false;
        app.change_room("d1", Change::Read);
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn delayed_read_from_another_device_never_hides_newer_unread() {
        let mut app = fixture();
        app.channels[4]["unreadCount"] = json!(1);
        assert_eq!(app.unread_total(), 1);
        for (id, count) in [(6, 1), (7, 0)] {
            app.packet("channel-read", &json!({"channelCode":"d1","messageId":id}));
            assert_eq!(app.unread_total(), count);
        }
    }
}

#[test]
#[ignore = "requires a new Haven fixture with at least two channels and DMs"]
fn sidebar_settings_round_trip() {
    use crate::loopback::{feature_room, scratch_room, until};
    let _ = scratch_room("sidebar");
    let mut a = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let mut b = feature_room("HAVEN_TEST_SECOND", "clubhouse");
    until(&mut a, "channel settings", |a| a.preferences_ready(ROOMS));
    until(&mut b, "second account", |b| b.preferences_ready(ROOMS));
    let room = a.active.clone();
    let order = a.positions(&room, false);
    assert!(order.len() >= 2);
    let before = order[1].clone();
    a.change_room(&before, Change::Move(-1));
    until(&mut a, "reorder", |a| {
        a.preferences_ready(ROOMS) && a.positions(&room, false).first() == Some(&before)
    });
    assert_eq!(b.positions(&room, false), order);
    a.change_room(&before, Change::Reset);
    until(&mut a, "original layout", |a| {
        a.preferences_ready(ROOMS) && a.positions(&room, false) == order
    });
    for client in [&mut a, &mut b] {
        until(client, "DM keys", |c| c.dm.fixture_key());
    }
    let bid = b.identity["id"].as_i64().unwrap();
    a.start_dm(bid);
    until(&mut a, "private room", |a| {
        a.active["dm_target"]["id"] == bid && !a.nav.loading
    });
    let dm = a.active.clone();
    let code = s(&dm, "code");
    a.change_room(code, Change::Pin);
    until(&mut a, "pinned", |a| a.personal.pinned(&dm));
    a.change_room(code, Change::Sort("alpha"));
    until(&mut a, "alphabetic", |a| a.personal.mode() == "alpha");
    a.change_room(code, Change::Pin);
    until(&mut a, "unpinned", |a| !a.personal.pinned(&dm));
}
