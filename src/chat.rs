mod rotation;
use crate::{flag, s, App};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    time::Instant,
};
/// A hidden parent makes its children private too. Fail closed while the
/// channel list is incomplete or if the server sends a cyclic hierarchy.
pub(crate) fn public_channel(room: &Value, channels: &[Value]) -> bool {
    let mut current = room;
    for _ in 0..=channels.len().min(32) {
        if restricted(current) {
            return false;
        }
        let parent_id = &current["parent_channel_id"];
        if parent_id.is_null() || parent_id == 0 {
            return true;
        }
        let Some(id) = parent_id.as_i64().filter(|n| *n > 0) else {
            return false;
        };
        let Some(parent) = channels.iter().find(|ch| ch["id"] == id) else {
            return false;
        };
        current = parent;
    }
    false
}
pub(crate) fn restricted(ch: &Value) -> bool {
    ch["code_visibility"] == "private"
        || !ch["role_gate"].is_null()
        || !ch["roleGate"].is_null()
        || [
            "is_dm",
            "is_group",
            "is_private",
            "is_nsfw",
            "encrypted",
            "e2e_enabled",
            "private",
        ]
        .iter()
        .any(|key| flag(ch, key))
}

/// Only a server-provided, one-to-one room is a contact. A group can have
/// dm_target set to one of its members, and a self-DM points back at us.
pub(crate) fn direct_peer(ch: &Value, own: i64) -> Option<i64> {
    if !flag(ch, "is_dm")
        || flag(ch, "is_group")
        || flag(ch, "is_self_dm")
        || s(ch, "code").is_empty()
        || ch["id"].as_i64()? <= 0
    {
        return None;
    }
    ch["dm_target"]["id"]
        .as_i64()
        .filter(|id| *id > 0 && *id != own)
}

#[derive(Default)]
pub(crate) struct Unread {
    total: u64,
    pub direct: u64,
    pub contacts: Vec<usize>,
}

/// Present only while the desktop draws a chat from Direct Messages.
pub(crate) struct DirectView {
    pub server: String,
    pub compact: bool,
}

#[derive(Default)]
pub struct State {
    pub motion: crate::motion::Chat,
    pub expire_at: Option<i64>,
    pub server: String,
    pub icon: String,
    pub banner: String,
    pub drafts: HashMap<String, String>,
    pub selected: u8,
    pub members: Option<bool>,
    pub member_drawer: bool,
    pub direct: Option<DirectView>,
    /// A saved sign-in opened from the DM directory has no foreground room.
    pub defer_room: bool,
    pub narrow: bool,
    pub settings: bool,
    pub manage: bool,
    pub gif_search: Option<bool>,
    pub max_poll_options: usize,
    pub signout: bool,
    pub other_voice: bool,
    pub live_in_channel: std::collections::BTreeSet<i64>,
    pub reveal_room: bool,
    pub rooms: crate::rooms::RoomIndex,
    pub unread_total: std::cell::OnceCell<Unread>,
    pub find: bool,
    pub search_ui: crate::rooms::Search,
    pub focus_find: bool,
    pub collapsed: std::collections::HashSet<String>,
    pub pending: String,
    /// Per-user deadlines. Parked sessions also expire these in App::pump.
    pub typing: BTreeMap<String, Instant>,
    pub sent_typing: Option<Instant>,
    pub last_read: i64,
    pub reply: Option<Value>,
    pub quote: Option<(i64, String)>,
    pub no_reply_ping: bool,
    pub edit: Option<(Value, String)>,
    pub delete: Option<Value>,
    pub add: Option<bool>,
    pub extra: String,
    pub pins: Option<Vec<Value>>,
    pub rating: Option<crate::messages::sensitivity::Change>,
    pub arrived: Option<i64>,
    pub floating_pins: Option<crate::rooms::pins::Panel>,
    pub history: Option<Instant>,
    pub loading: bool,
    pub older: bool,
    pub older_requested: bool,
    pub after: Option<i64>,
    pub lookup: Option<Vec<Value>>,
    pub lookup_token: u64,
    pub composer_focus: bool,
    pub input_time: Option<Instant>,
    pub total: i64,
    pub anchor: Option<i64>,
    pub scroll_latest: bool,
    pub flash: Option<(i64, Instant)>,
    pub unread_start: Option<i64>,
    pub waiting: usize,
    pub waiting_first: Option<i64>,
    pub places: HashMap<String, crate::messages::Place>,
    pub restore: Option<crate::messages::Place>,
    pub initial_unread: Option<usize>,
    pub current_slice: bool,
    pub folded: bool,
    pub nsfw: bool,
    pub dm_request: Option<i64>,
    pub mentions: Vec<Value>,
}
pub fn preview(text: &str, limit: usize) -> String {
    let text = if crate::files::sticker(text.trim()) {
        "Sticker"
    } else {
        text
    };
    if text.len() <= limit && !text.contains(['\n', '\r']) {
        return text.to_owned();
    }
    let mut short = String::with_capacity(text.len().min(limit));
    for (i, ch) in text.chars().enumerate() {
        if i == limit {
            short.push('…');
            break;
        }
        short.push(if matches!(ch, '\n' | '\r') { ' ' } else { ch });
    }
    short
}
impl App {
    pub fn can_post(&self) -> bool {
        let ch = &self.active;
        ch["code"].is_string()
            && (if flag(ch, "is_dm") {
                self.dm.cipher(ch).is_some()
            } else {
                !flag(ch, "is_group") && !flag(ch, "encrypted") && !flag(ch, "e2e_enabled")
            })
            && (!flag(ch, "read_only")
                || flag(ch, "canOverrideReadOnly")
                || self.access_rights.owner)
            && !["is_forum", "is_calendar"].iter().any(|k| flag(ch, k))
            && (self.text_post() || self.can_upload() && flag(ch, "media_enabled"))
            && (!flag(ch, "is_nsfw") || self.nav.nsfw)
    }
    pub fn select(&mut self, c: Value) {
        self.select_around(c, None);
    }
    pub(crate) fn select_around(&mut self, c: Value, around: Option<i64>) {
        if self.retry.is_some() {
            self.status = "Reconnect to switch channels.".into();
            return;
        }
        if std::mem::take(&mut self.nav.defer_room) {
            self.request_voice_roster();
        }
        self.groups.close();
        self.bots = Default::default();
        self.role_choice = None;
        self.receipts.close();
        self.discussions.leave();
        self.calendar.leave();
        self.outbox.pause_sends();
        self.player.stop();
        self.note = None;
        self.return_upload();
        self.files.leave_draft();
        self.options.switch(
            s(&self.active, "code"),
            s(&c, "code"),
            !self.draft.is_empty() || self.files.pending.is_some(),
        );
        if self.active["code"].is_string() {
            let previous = s(&self.active, "code").to_owned();
            if let Some(place) = self
                .nav
                .restore
                .or(self.feed.resume)
                .or_else(|| self.feed.reading(self.nav.current_slice))
            {
                self.nav.places.insert(previous.clone(), place);
            } else if !self.nav.loading {
                self.nav.places.remove(&previous);
            }
            if !self.draft.is_empty() {
                self.nav
                    .drafts
                    .insert(previous, std::mem::take(&mut self.draft));
            } else {
                self.nav.drafts.remove(&previous);
            }
        }
        self.draft = self.nav.drafts.remove(s(&c, "code")).unwrap_or_default();
        if let Some(file) = self.files.pending.take() {
            self.files
                .attachments
                .insert(s(&self.active, "code").into(), file);
        }
        self.files.pending = self.files.attachments.remove(s(&c, "code"));
        self.picker.close();
        self.complete = Default::default();
        self.nav.mentions.clear();
        self.media.close_viewers();
        self.nav.live_in_channel.clear();
        self.active = c;
        self.nav.selected = u8::from(flag(&self.active, "is_dm"));
        self.nav.narrow = false;
        self.clear_search();
        self.dm.open = false;
        self.request_partner();
        self.addons.dirty = true;
        self.nav.reply = None;
        self.nav.quote = None;
        self.nav.edit = None;
        self.nav.delete = None;
        self.nav.lookup = None;
        self.nav.pins = None;
        self.nav.rating = None;
        self.nav.motion = Default::default();
        self.nav.member_drawer = false;
        self.nav.expire_at = None;
        self.nav.nsfw = false;
        self.nav.typing.clear();
        self.nav.last_read = 0;
        self.nav.anchor = None;
        self.nav.initial_unread = self.active["unreadCount"].as_u64().map(|v| v as usize);
        self.nav.unread_start = None;
        self.nav.waiting = 0;
        self.nav.waiting_first = None;
        self.nav.restore = self.nav.places.remove(s(&self.active, "code"));
        self.nav.scroll_latest = true;
        self.nav.flash = None;
        self.feed = Default::default();
        self.nav.current_slice = false;
        self.nav.older_requested = false;
        self.nav.after = None;
        self.messages.clear();
        self.people.clear();
        self.reset_profile();
        self.nav.arrived = None;
        self.selection = Default::default();
        self.filter.clear();
        self.status.clear();
        if around.is_some() {
            self.nav.restore = None;
            self.nav.initial_unread = None;
            self.nav.scroll_latest = false;
        }
        self.enter_selected(around);
    }
    fn enter_selected(&mut self, around: Option<i64>) {
        if self.active["code"].is_string() {
            let code = &self.active["code"];
            self.emit("enter-channel", json!({"code":code}));
            self.emit("request-online-users", json!({"code":code}));
            self.emit("get-channel-members", json!({"code":code}));
            if voice_available(&self.active) {
                // Only observe the room. Haven may rejoin a user who claims iAmInVoice.
                self.emit("request-voice-users", json!({"code":code}));
            }
            if !flag(&self.active, "is_nsfw") || self.nav.nsfw {
                self.history(None, around)
            }
        }
    }
    pub fn history(&mut self, before: Option<i64>, around: Option<i64>) {
        if self.retry.is_some() {
            return;
        }
        if flag(&self.active, "is_calendar") {
            self.nav.loading = false;
            return;
        }
        self.nav.loading = true;
        self.nav.history = Some(Instant::now());
        self.nav.older_requested = before.is_some();
        self.nav.after = None;
        self.nav.anchor = around;
        if before.is_none() && around.is_none() {
            self.nav.scroll_latest = true;
        }
        if before.is_none() {
            self.nav.current_slice = around.is_some();
        }
        self.emit(
            "get-messages",
            json!({"code":self.active["code"],"limit":80,"before":before,"around":around}),
        );
    }
    pub fn newer(&mut self) {
        if self.retry.is_some() || self.nav.loading || !self.nav.current_slice {
            return;
        }
        let Some(last) = self.messages.last().and_then(|m| m["id"].as_i64()) else {
            self.history(None, None);
            return;
        };
        self.nav.loading = true;
        self.nav.history = Some(Instant::now());
        self.nav.after = Some(last);
        self.emit(
            "get-messages",
            json!({"code":self.active["code"],"limit":80,"after":last}),
        );
    }

    pub(crate) fn unread_total(&self) -> u64 {
        self.unread().total
    }
    pub(crate) fn unread(&self) -> &Unread {
        // Share the server badge's scan and all of its invalidation paths.
        self.nav.unread_total.get_or_init(|| {
            let mut counts = Unread::default();
            let own = self.identity["id"].as_i64().unwrap_or_default();
            for (index, room) in self.channels.iter().enumerate() {
                let n = room["unreadCount"].as_u64().unwrap_or_default();
                counts.total = counts.total.saturating_add(n);
                if direct_peer(room, own).is_some() {
                    counts.direct = counts.direct.saturating_add(n);
                    counts.contacts.push(index);
                }
            }
            counts
        })
    }
    fn note_unread(&mut self, code: &Value) {
        if let Some(ch) = self.channels.iter_mut().find(|c| c["code"] == *code) {
            ch["unreadCount"] = json!(ch["unreadCount"].as_u64().unwrap_or(0).saturating_add(1));
            self.nav.unread_total.take();
        }
    }
    fn first_room(&self) -> Option<&Value> {
        self.channels
            .iter()
            .find(|c| !flag(c, "is_dm") && !flag(c, "is_nsfw"))
            .or_else(|| self.channels.first())
    }

    pub(crate) fn open_server_rooms(&mut self) {
        if self.nav.defer_room && self.connected && self.retry.is_none() {
            if let Some(room) = self.first_room().cloned() {
                self.select(room);
            }
        }
        // If still signing in, let the incoming list select the usual room.
        self.nav.defer_room = false;
    }

    fn request_voice_roster(&self) {
        // Haven sends one voice-count-update with names per occupied, visible room.
        if self.channels.iter().any(voice_available) {
            self.emit("get-voice-counts", json!({}));
        }
    }

    fn joined(&mut self, data: &Value, restored: bool) {
        let mut rooms = data.as_array().cloned().unwrap_or_default();
        if self.guest() {
            rooms.retain(|room| !flag(room, "is_dm") && !flag(room, "is_group"));
        }
        let rotated = self.rotate_drafts(&rooms);
        self.channels = rooms;
        self.sync_call_access();
        self.update_channel_tags();
        self.discussions.prune(&self.channels);
        self.calendar.sync(&self.channels);
        if restored && self.nav.no_reply_ping {
            self.emit("reply-ping", json!({"on":false}));
        }
        self.nav.rooms = Default::default();
        self.nav.unread_total.take();
        if self.nav.defer_room {
            // Do not open the first room, request its history or mark anything
            // as read just because a member is browsing other servers' DMs.
            self.nav.pending.clear();
            return;
        }
        if restored
            || !self
                .channels
                .iter()
                .any(|c| c["code"] == self.active["code"] && voice_available(c))
        {
            self.nav.live_in_channel.clear();
        }
        // A fresh list replaces the sidebar, including on reconnect and after role changes.
        self.request_voice_roster();
        let current = if self.nav.pending.is_empty() {
            s(&self.active, "code")
        } else {
            &self.nav.pending
        };
        let selected = self
            .channels
            .iter()
            .find(|c| s(c, "code") == current)
            .or_else(|| self.first_room())
            .cloned()
            .unwrap_or_default();
        self.nav.pending.clear();
        if rotated
            || self.active["code"] != selected["code"]
            || flag(&self.active, "is_dm") != flag(&selected, "is_dm")
            || flag(&self.active, "is_group") != flag(&selected, "is_group")
            || !flag(&selected, "is_group")
                && self.active["dm_target"]["id"] != selected["dm_target"]["id"]
            || self.active["id"] != selected["id"]
        {
            self.select(selected)
        } else {
            if !flag(&self.active, "is_nsfw") && flag(&selected, "is_nsfw") {
                self.nav.nsfw = false;
                self.media.close_viewers();
                self.messages.clear();
            }
            self.active = selected;
            if restored {
                self.nav.restore = self
                    .nav
                    .restore
                    .or(self.feed.resume)
                    .or_else(|| self.feed.reading(self.nav.current_slice));
                self.nav.initial_unread = self.active["unreadCount"].as_u64().map(|v| v as usize);
                self.nav.waiting = 0;
                self.nav.waiting_first = None;
                self.nav.unread_start = None;
                self.nav.last_read = 0;
                self.nav.lookup = None;
                self.nav.pins = None;
                self.status.clear();
                self.request_partner();
                self.enter_selected(None);
            }
        }
    }
    // A role change applies even when navigation is deferred or there are
    // no remaining channels to select.
    fn sync_call_access(&mut self) {
        let Some(call) = &mut self.call else { return };
        let Some(ch) = self
            .channels
            .iter()
            .find(|ch| ch["code"] == call.code && voice_available(ch))
        else {
            self.call = None;
            return;
        };
        if !soundboard_available(ch) {
            call.stop_sound();
        }
        call.screen.has_streams = (ch["streams_enabled"] != 0 && ch["streams_enabled"] != false)
            || flag(&self.identity, "isAdmin")
            || flag(&self.identity, "is_admin");
        if !call.screen.has_streams {
            call.screen.stop_camera();
            call.screen.stop();
        }
    }
    fn sidebar_voice(&mut self, event: &str, data: &Value) {
        let Some(code) = data["channelCode"]
            .as_str()
            .or_else(|| data["code"].as_str())
            .filter(|code| !code.is_empty())
        else {
            return;
        };
        let Some(ch) = self
            .channels
            .iter_mut()
            .find(|c| c["code"] == code && voice_available(c))
        else {
            return;
        };
        let count = data["count"].as_u64();
        let users = data["users"].as_array();
        if let Some(n) = count.filter(|&n| n > 0 && users.is_none_or(Vec::is_empty)) {
            // Legacy servers sometimes return just the headcount, including
            // in response to our request. Never request names from a reply.
            let request = event == "voice-count-update" && ch["_voiceCount"] != n;
            ch["voiceUsers"] = json!([]);
            ch["_voiceCount"] = json!(n);
            if request {
                self.emit("request-voice-users", json!({"code":code}));
            }
            return;
        }
        let users = match (count, users) {
            (Some(0), _) => &[][..],
            (_, Some(users)) => users.as_slice(),
            _ => return,
        };
        let mut seen = std::collections::HashSet::new();
        ch["voiceUsers"] = Value::Array(
            users
                .iter()
                .filter(|user| {
                    !crate::people::display(user).is_empty()
                        && user["id"].as_i64().is_some_and(|id| seen.insert(id))
                })
                .cloned()
                .collect(),
        );
        if let Some(fields) = ch.as_object_mut() {
            fields.remove("_voiceCount");
        }
        if self.active["code"] == code {
            self.nav.live_in_channel.retain(|id| seen.contains(id));
        }
    }
    pub fn packet(&mut self, event: &str, data: &Value) {
        if matches!(event, "connections" | "connect-token") {
            self.connection_event(event, data);
            return;
        }
        if matches!(event, "force-logout" | "banned") {
            self.auth_ended();
            return;
        }
        if event == "new-message" && flag(&data["message"], "ephemeral") {
            let mut m = data["message"].clone();
            if !self.prefs.streamer
                && self.connected
                && self.active["code"] == data["channelCode"]
                && self.active["code"].is_string()
                && !self.nav.current_slice
                && flag(&m, "bot")
                && (m["recipient_id"] == self.identity["id"] || m["user_id"] == self.identity["id"])
                && self.identity["id"].is_i64()
                && m["id"].as_i64().is_some_and(|n| n < 0)
                && !self.messages.iter().any(|v| v["id"] == m["id"])
            {
                crate::dm::incoming(&mut m, flag(&self.active, "is_group"));
                if flag(&self.active, "is_dm") {
                    self.dm.dirty = true;
                }
                if self
                    .messages
                    .iter()
                    .filter(|v| flag(v, "ephemeral"))
                    .count()
                    >= 30
                {
                    if let Some(old) = self.messages.iter().position(|v| flag(v, "ephemeral")) {
                        self.messages.remove(old);
                    }
                }
                self.messages.push(m);
                self.feed.changed();
            }
            return;
        }
        self.sensitivity_event(event, data);
        self.bot_event(event, data);
        let restored = event == "channels-list" && self.restore_connection();
        self.admin_packet(event, data);
        if event == "mod-warning" {
            self.warnings.push(data);
        }
        self.composer_packet(event, data);
        self.discussion_event(event, data);
        if matches!(event, "calendar-changed" | "calendar-removed") {
            self.calendar.event(event, data);
        }
        self.crypt_packet(event, data);
        self.group_menu_event(event, data);
        self.receipt_event(event, data);
        self.role_event(event, data);
        self.personal_event(event, data);
        self.catalog_update(event, data);
        match event {
            "server-settings" => self.files.configure(data),
            "server-setting-changed" => self.files.setting(data),
            _ => {}
        }
        self.pin_event(event, data);
        self.floating_event(event, data);
        self.management_event(event, data);
        self.presence(event, data);
        if matches!(
            event,
            "sessions-list" | "encrypted-key-result" | "encrypted-key-stored"
        ) {
            self.security_tick(event, data);
        }
        self.extension_event(event, data);
        self.process_voice(event, data);
        let here = data["channelCode"] == self.active["code"] && self.active["code"].is_string();
        if (here && matches!(event, "message-history" | "pinned-messages"))
            || event == "search-results"
        {
            self.nav.expire_at = Some(0);
        }
        if (here && matches!(event, "message-history" | "message-edited"))
            || event == "channels-list"
        {
            self.media.shared_media_changed();
        }
        if here && voice_available(&self.active) {
            if let Some(screens) = crate::voice::screen::stream_list(event, data) {
                self.nav.live_in_channel = screens
                    .into_keys()
                    .filter(|id| self.identity["id"] != *id)
                    .collect();
            } else if matches!(event, "voice-user-left" | "screen-share-stopped") {
                if let Some(id) = data["userId"]
                    .as_i64()
                    .or_else(|| data["user"]["id"].as_i64())
                {
                    self.nav.live_in_channel.remove(&id);
                }
            }
        }
        self.audio_changes(event, data);
        self.check_delivery(event, data);
        self.inbox_packet(event, data, here);
        self.notify_packet(event, data, here);
        if (here
            && matches!(
                event,
                "message-history"
                    | "message-edited"
                    | "message-deleted"
                    | "message-burned"
                    | "message-pinned"
                    | "message-unpinned"
            ))
            || event == "search-results"
        {
            self.feed.changed();
        }
        let group = flag(&self.active, "is_group");
        if here
            && flag(&self.active, "is_dm")
            && matches!(
                event,
                "message-history" | "new-message" | "message-edited" | "pinned-messages"
            )
        {
            self.dm.dirty = true;
        }
        match event {
            "channels-list" => {
                if (restored || !self.connected) && !self.prefs.streamer && !self.guest() {
                    self.emit("get-group-invites", json!({}));
                }
                if !self.connected {
                    if !self.token.is_empty() {
                        self.media
                            .start(self.host.clone(), self.token.clone(), &self.identity);
                    }
                    self.addons.start(&self.host, &self.user);
                    self.status.clear();
                    self.signed_in();
                }
                if restored || !self.connected {
                    self.emit("get-server-settings", json!({}));
                }
                self.connected = true;
                self.joined(data, restored);
                self.offer_invite();
                self.sync_inbox();
            }
            "library-updated" if s(data, "kind") == "emojis" => self.media.reload_emoji(),
            "library-updated" if s(data, "kind") == "sounds" => {
                self.board.stop(self.call.as_ref());
                self.board.invalidate();
            }
            "server-setting-changed" => match s(data, "key") {
                "max_sound_kb" => self.board.configure(&json!({"max_sound_kb":data["value"]})),
                "guests_allow_voice" if self.guest() => {
                    self.entry.guest_voice = data["value"] == true || data["value"] == "true";
                    if !self.entry.guest_voice {
                        self.call = None;
                    }
                }
                "server_name" | "server_name_effective" => {
                    self.nav.server = preview(s(data, "value"), 52)
                }
                "server_icon" => self.nav.icon = s(data, "value").into(),
                "server_banner" => self.nav.banner = s(data, "value").into(),
                "max_poll_options" => {
                    self.nav.max_poll_options =
                        s(data, "value").parse::<usize>().unwrap_or(10).clamp(2, 25)
                }
                "gif_search_available" => {
                    self.nav.gif_search = Some(s(data, "value") == "true" || flag(data, "value"))
                }
                _ => {}
            },
            "server-settings" => {
                if self.guest() && data.is_object() {
                    self.entry.guest_voice = data["guests_allow_voice"] != false
                        && data["guests_allow_voice"] != "false";
                    if !self.entry.guest_voice {
                        self.call = None;
                    }
                }
                self.board.configure(data);
                self.nav.gif_search = data
                    .get("gif_search_available")
                    .map(|v| v == "true" || v == true);
                self.nav.max_poll_options = s(data, "max_poll_options")
                    .parse::<usize>()
                    .unwrap_or(10)
                    .clamp(2, 25);
                self.nav.icon = s(data, "server_icon").into();
                self.nav.banner = s(data, "server_banner").into();
                self.nav.server = preview(
                    if s(data, "server_name").is_empty() {
                        s(data, "server_name_effective")
                    } else {
                        s(data, "server_name")
                    },
                    52,
                );
            }
            "dm-opened" => {
                if self
                    .nav
                    .dm_request
                    .take()
                    .is_some_and(|id| data["dm_target"]["id"] == id)
                {
                    self.nav.pending = s(data, "code").into();
                    self.nav.selected = 1;
                }
                self.emit("get-channels", json!({}))
            }
            "temp-channel-created"
            | "temp-channel-deleted"
            | "channel-merged"
            | "channel-code-rotated" => {
                // A room can change codes or disappear while its timeline is open.
                // Never join a call or restart a capture on a server broadcast.
                self.emit("get-channels", json!({}));
            }
            "channel-created" | "channel-joined" => {
                if event == "channel-joined" || data["created_by"] == self.identity["id"] {
                    self.nav.pending = s(data, "code").into();
                }
                self.emit("get-channels", json!({}));
            }
            "channel-deleted" | "channel-updated" | "channel-kicked" | "channel-left" => {
                self.emit("get-channels", json!({}))
            }
            "error-msg" => {
                self.nav.motion = Default::default();
                self.status = preview(data.as_str().unwrap_or("Request refused."), 240);
                self.nav.loading = false;
            }
            "voice-count-update" | "voice-users-update" | "voice-users" => {
                self.sidebar_voice(event, data)
            }
            "message-history" if here => {
                let mut rows = data["messages"].as_array().cloned().unwrap_or_default();
                for row in &mut rows {
                    crate::dm::incoming(row, group);
                }
                if let Some(after) = self.nav.after.take() {
                    self.nav.loading = false;
                    let at_end = rows.len() < 80;
                    rows.retain(|m| m["id"].as_i64().is_some_and(|id| id > after));
                    if at_end || rows.is_empty() {
                        self.nav.current_slice = false;
                        self.feed.return_live();
                    }
                    self.messages.extend(rows);
                    self.addons.dirty = true;
                    return;
                }
                self.nav.older = if let Some(center) = data["around"].as_i64() {
                    rows.iter().take_while(|m| m["id"] != center).count() >= 40
                } else {
                    rows.len() >= 80
                };
                self.nav.loading = false;
                if !self.nav.older_requested {
                    if let Some(place) = self.nav.restore.take() {
                        if rows.iter().any(|m| m["id"] == place.message) {
                            self.nav.anchor = None;
                            self.feed.resume = Some(place);
                        } else if self.nav.current_slice {
                            // Access changed or the saved message disappeared.
                            self.history(None, None);
                            return;
                        } else if self.nav.older {
                            self.nav.restore = Some(place);
                            self.history(None, Some(place.message));
                            self.nav.anchor = None;
                            return;
                        }
                    }
                }
                if self.nav.older_requested {
                    let seen: std::collections::HashSet<_> = self
                        .messages
                        .iter()
                        .filter_map(|m| m["id"].as_i64())
                        .collect();
                    rows.retain(|v| v["id"].as_i64().is_none_or(|n| !seen.contains(&n)));
                    self.nav.older &= !rows.is_empty();
                    rows.append(&mut self.messages);
                }
                self.nav.older_requested = false;
                if self.nav.current_slice
                    && self.nav.initial_unread.is_none()
                    && self
                        .nav
                        .anchor
                        .is_some_and(|id| !rows.iter().any(|m| m["id"] == id))
                {
                    self.nav.anchor = None;
                    self.status = "This message is no longer available.".into();
                }
                if !self.nav.current_slice
                    && self.feed.resume.is_none()
                    && self.nav.initial_unread.is_some_and(|n| n > 80)
                {
                    if let Some(last) = data["lastReadMessageId"].as_i64().filter(|v| {
                        *v > 0
                            && rows
                                .first()
                                .is_some_and(|m| m["id"].as_i64().is_some_and(|id| id > *v))
                    }) {
                        self.history(None, Some(last));
                        return;
                    }
                }
                if let Some(count) = self.nav.initial_unread.take().filter(|c| *c > 0) {
                    let after = data["lastReadMessageId"].as_i64().filter(|v| *v > 0);
                    let first = after
                        .and_then(|last| {
                            rows.iter().find(|m| {
                                m["id"].as_i64().is_some_and(|id| id > last)
                                    && m["user_id"] != self.identity["id"]
                            })
                        })
                        .or_else(|| rows.get(rows.len().saturating_sub(count)));
                    self.nav.unread_start = first.and_then(|m| m["id"].as_i64());
                    if self.feed.resume.is_none() {
                        self.nav.anchor = None;
                        self.feed.resume =
                            self.nav.unread_start.map(|message| crate::messages::Place {
                                message,
                                delta: -78.,
                            });
                    }
                }
                self.messages = rows;
                self.history_link(data);
                self.addons.dirty = true;
            }
            "new-message" | "group-notice" if here && !self.nav.current_slice => {
                let mut msg = data["message"].clone();
                crate::dm::incoming(&mut msg, group);
                if !msg["id"].is_null() && !self.messages.iter().any(|m| m["id"] == msg["id"]) {
                    self.nav.typing.remove(s(&msg, "username"));
                    if event == "new-message"
                        && msg["user_id"] != self.identity["id"]
                        && (!self.feed.following()
                            || !self.filter.is_empty()
                            || !self.feedback.focused)
                    {
                        if self.nav.waiting == 0 {
                            self.nav.waiting_first = msg["id"].as_i64();
                            if self
                                .nav
                                .unread_start
                                .is_none_or(|id| id <= self.nav.last_read)
                            {
                                self.nav.unread_start = self.nav.waiting_first;
                            }
                        }
                        self.nav.waiting = self.nav.waiting.saturating_add(1);
                        self.note_unread(&data["channelCode"]);
                    }
                    self.note_deadline(&msg);
                    self.messages.push(msg);
                    if self.messages.len() > 1200 && self.feed.following() {
                        self.messages.drain(..300);
                        self.media.shared_media_changed();
                        self.nav.older = true;
                    }
                }
            }
            "new-message" if data["message"]["user_id"] != self.identity["id"] => {
                self.note_unread(&data["channelCode"]);
            }
            "message-deleted" | "message-burned" if here => self.remove_message(&data["messageId"]),
            "message-burning" | "poll-updated" | "message-highlighted" | "reactions-updated"
                if here =>
            {
                if event == "reactions-updated" {
                    self.nav.motion.confirm(event, data, &self.identity["id"]);
                }
                self.apply_message_state(event, data)
            }
            "message-edited" | "message-pinned" | "message-unpinned" if here => {
                self.nav.motion.confirm(event, data, &self.identity["id"]);
                if let Some(m) = self
                    .messages
                    .iter_mut()
                    .find(|m| m["id"] == data["messageId"])
                {
                    match event {
                        "message-edited" => {
                            m["content"] = data["content"].clone();
                            crate::dm::incoming(m, group);
                            m["edited_at"] = data["editedAt"].clone();
                        }
                        _ => m["pinned"] = json!(event == "message-pinned"),
                    }
                }
                if event == "message-edited" {
                    for m in &mut self.messages {
                        if m["replyContext"]["id"].is_number()
                            && m["replyContext"]["id"] == data["messageId"]
                        {
                            let reply = &mut m["replyContext"];
                            reply["content"] = data["content"].clone();
                            crate::dm::incoming(reply, group);
                        }
                    }
                }
                if self.nav.pins.is_some() {
                    self.emit("get-pinned-messages", json!({"code":self.active["code"]}));
                }
            }
            "pinned-messages" if here && self.nav.pins.is_some() => {
                let mut rows = data["pins"].as_array().cloned().unwrap_or_default();
                for row in &mut rows {
                    crate::dm::incoming(row, group);
                    crate::messages::sensitivity::check_excerpt(
                        &self.active,
                        &self.messages,
                        s(&self.active, "code"),
                        row,
                    );
                }
                self.nav.pins = Some(rows)
            }
            "channel-members" if here => {
                self.nav.mentions = data["members"].as_array().cloned().unwrap_or_default()
            }

            "user-typing" if here => {
                let until = Instant::now() + std::time::Duration::from_millis(3400);
                self.nav.typing.insert(s(data, "username").into(), until);
            }
            "search-results" | "search-throttled" => self.search_reply(event, data),
            _ => {}
        }
    }
}
pub(crate) fn voice_available(channel: &Value) -> bool {
    !s(channel, "code").is_empty()
        && channel["voice_enabled"] != 0
        && channel["voice_enabled"] != false
}

pub(crate) fn soundboard_available(channel: &Value) -> bool {
    voice_available(channel)
        && channel["soundboard_enabled"] != 0
        && channel["soundboard_enabled"] != false
}

#[cfg(test)]
mod tests {
    use super::*;
    fn room(id: u64) -> Value {
        json!({"name":"Room","id":id,"code":format!("{id:08x}"),"text_enabled":1})
    }
    #[test]
    fn only_a_visible_typing_indicator_needs_a_deadline() {
        use std::time::Duration;
        let ctx = crate::eg::Context::default();
        crate::theme::fonts(&ctx);
        crate::theme::Palette::default().apply(&ctx);
        let mut app = App {
            connected: true,
            identity: json!({"id":1,"username":"reader"}),
            active: room(1),
            channels: vec![room(1)],
            ..Default::default()
        };
        let frame = |app: &mut App, visible: bool| {
            let output = ctx.run_ui(Default::default(), |ui| {
                app.pump(ui.ctx());
                if visible {
                    app.chat(ui);
                }
            });
            output.viewport_output[&crate::eg::ViewportId::ROOT].repaint_delay
        };
        let activity = json!({"channelCode":"00000001", "username":"Ash"});
        let measure = |app: &mut App, visible| {
            app.packet("user-typing", &activity);
            for _ in 0..5 {
                frame(app, visible);
            }
            // Warming up fonts and layout can consume the original deadline
            // under load. Measure a fresh event with the view already settled.
            app.packet("user-typing", &activity);
            frame(app, visible)
        };
        assert!(measure(&mut app, false) > Duration::from_secs(8));
        let delay = measure(&mut app, true);
        assert!(
            (Duration::from_secs(1)..=Duration::from_millis(3400)).contains(&delay),
            "{delay:?}"
        );
        app.nav
            .typing
            .insert("Ash".into(), Instant::now() - Duration::from_secs(1));
        for _ in 0..3 {
            frame(&mut app, false);
        }
        assert!(app.nav.typing.is_empty());
        assert!(frame(&mut app, false) > Duration::from_secs(8));
    }

    #[test]
    fn live_channel_changes_revoke_voice_and_soundboard_for_both_flag_formats() {
        for disabled in [json!(0), json!(false)] {
            let call = crate::voice::Voice::test_call();
            assert!(call.play(vec![0.1; 960].into()));
            let mut app = App {
                call: Some(call),
                ..App::default()
            };
            let mut channel = room(1);
            app.packet("channels-list", &json!([channel]));
            assert_eq!(app.call.as_ref().unwrap().playing_clip(), (true, true));
            channel["soundboard_enabled"] = disabled.clone();
            app.packet("channels-list", &json!([channel]));
            assert_eq!(app.call.as_ref().unwrap().playing_clip(), (false, false));
            channel["voice_enabled"] = disabled;
            app.packet("channels-list", &json!([channel]));
            assert!(app.call.is_none());

            app.call = Some(crate::voice::Voice::test_call());
            app.nav.defer_room = true;
            app.packet("channels-list", &json!([]));
            assert!(app.call.is_none());
        }
    }

    #[test]
    fn count_only_voice_replies_do_not_loop_or_keep_stale_names() {
        let (tx, mut rx) = crate::protocol::commands();
        let mut app = App {
            tx: Some(tx),
            connected: true,
            channels: vec![room(1)],
            ..App::default()
        };
        let list = json!({"channelCode":"00000001","users":[{"id":7,"username":"Robin"}]});
        app.packet("voice-users", &list);
        let count = json!({"code":"00000001","count":3});
        app.packet("voice-count-update", &count);
        assert_eq!(
            rx.try_recv().unwrap(),
            ("request-voice-users", json!({"code":"00000001"}))
        );
        app.packet("voice-users", &count);
        app.packet("voice-count-update", &count);
        assert!(rx.try_recv().is_err());
        assert_eq!(app.channels[0]["voiceUsers"], json!([]));
        assert_eq!(app.channels[0]["_voiceCount"], 3);
        app.packet("voice-users-update", &list);
        assert_eq!(app.channels[0]["voiceUsers"], list["users"]);
        assert!(app.channels[0]["_voiceCount"].is_null());
        app.packet("voice-count-update", &count);
        app.packet("voice-count-update", &json!({"code":"00000001","count":0}));
        assert!(app.channels[0]["_voiceCount"].is_null());
    }

    #[test]
    fn a_replacement_roster_retires_only_the_departed_streamers() {
        let mut app = App {
            active: room(1),
            channels: vec![room(1), room(2)],
            ..App::default()
        };
        app.nav.live_in_channel = [7, 8].into();
        app.packet(
            "voice-users-update",
            &json!({"channelCode":"00000002", "users":[]}),
        );
        assert_eq!(app.nav.live_in_channel, [7, 8].into());
        app.packet(
            "voice-users-update",
            &json!({"channelCode":"00000001", "users":[{"id":7,"username":"Robin"}]}),
        );
        assert_eq!(app.nav.live_in_channel, [7].into());
        app.packet("voice-users", &json!({"code":"00000001", "users":[]}));
        assert!(app.nav.live_in_channel.is_empty());
    }

    #[test]
    fn voice_rosters_are_visible_before_joining_and_scoped_to_accessible_rooms() {
        let (tx, mut rx) = crate::protocol::commands();
        let mut app = App {
            tx: Some(tx),
            connected: true,
            ..App::default()
        };
        let mut disabled = room(3);
        disabled["voice_enabled"] = json!(0);
        let rooms = json!([room(1), room(2), disabled]);
        app.packet("channels-list", &rooms);
        let events = crate::protocol::drain(&mut rx).collect::<Vec<_>>();
        assert!(events.contains(&("get-voice-counts", json!({}))));
        assert!(events.contains(&("request-voice-users", json!({"code":"00000001"}))));
        assert!(events
            .iter()
            .all(|(name, _)| *name != "voice-join" && *name != "voice-rejoin"));
        let user = json!({"id":7, "username":"Robin","isMuted":true});
        for code in ["00000002", "00000003", "00000004"] {
            app.packet(
                "voice-count-update",
                &json!({"code":code,"count":1,"users":[user]}),
            );
        }
        assert_eq!(app.channels[1]["voiceUsers"], json!([user]));
        assert!(app.channels[0]["voiceUsers"].is_null() && app.channels[2]["voiceUsers"].is_null());
        assert_eq!(app.active["code"], "00000001");
        assert!(app.call.is_none());
        app.packet(
            "voice-users-update",
            &json!({"channelCode":"00000001","users":[user,user,{}]}),
        );
        assert_eq!(app.channels[0]["voiceUsers"], json!([user]));
        app.packet("voice-count-update", &json!({"code":"00000002","count":0}));
        assert_eq!(app.channels[1]["voiceUsers"], json!([]));
        app.packet("voice-count-update", &json!({"code":"00000002","count":1}));
        assert_eq!(
            rx.try_recv().unwrap(),
            ("request-voice-users", json!({"code":"00000002"}))
        );
        app.packet(
            "voice-users",
            &json!({"channelCode":"00000002","users":[user]}),
        );
        assert_eq!(app.channels[1]["voiceUsers"], json!([user]));
        app.packet("channels-list", &json!([room(1)]));
        assert_eq!(app.channels.len(), 1);
        assert!(app.channels[0]["voiceUsers"].is_null());
        assert!(crate::protocol::drain(&mut rx).any(|(event, _)| event == "get-voice-counts"));
    }
    #[test]
    fn live_badges_follow_only_the_current_room_and_never_join_a_call() {
        let mut app = App {
            identity: json!({"id":1}),
            ..App::default()
        };
        app.packet("channels-list", &json!([room(1), room(2)]));
        let mut data = json!({"channelCode":"00000002","streams":[
            {"userId":1,"type":"screen"},
            {"userId":7,"type":"screen"},
            {"userId":8,"type":"webcam"}
        ]});
        app.packet("stream-info", &data);
        assert!(app.nav.live_in_channel.is_empty());
        data["channelCode"] = json!("00000001");
        app.packet("stream-info", &data);
        assert_eq!(app.nav.live_in_channel, [7].into());
        app.packet(
            "voice-user-left",
            &json!({"channelCode":"00000001","user":{"id":7}}),
        );
        assert!(app.nav.live_in_channel.is_empty());
        app.packet(
            "stream-viewers-update",
            &json!({"channelCode":"00000001","streams":[{"sharerId":8}]}),
        );
        assert_eq!(app.nav.live_in_channel, [8].into());
        app.packet("voice-count-update", &json!({"code":"00000001","count":0}));
        assert!(app.nav.live_in_channel.is_empty());
        app.packet("stream-info", &data);
        app.select(room(2));
        assert!(app.nav.live_in_channel.is_empty() && app.call.is_none());
    }

    #[test]
    fn drafts_follow_their_channel() {
        let mut app = App::default();
        app.select(room(1));
        app.draft = "Unsaved note".into();
        app.select(room(2));
        assert!(app.draft.is_empty());
        app.draft = "Second note".into();
        app.select(room(1));
        assert_eq!(app.draft, "Unsaved note");
        app.select(room(2));
        assert_eq!(app.draft, "Second note");
    }
    #[test]
    fn private_posts_fail_closed() {
        let mut app = App::default();
        app.select(room(1));
        assert!(app.can_post());
        for key in [
            "is_dm",
            "is_group",
            "e2e_enabled",
            "is_nsfw",
            "encrypted",
            "read_only",
        ] {
            let mut channel = room(2);
            channel[key] = json!(1);
            app.select(channel);
            assert!(!app.can_post(), "{key}");
        }
    }
    #[test]
    fn message_updates_are_scoped() {
        let mut app = App::default();
        app.select(room(1));
        let data = json!({"channelCode":room(1)["code"],"message":{"id":44,"username":"u","content":"one"}});
        app.packet("new-message", &data);
        app.packet("new-message", &data);
        assert_eq!(app.messages.len(), 1);
        app.packet(
            "message-deleted",
            &json!({"channelCode":room(2)["code"],"messageId":44}),
        );
        assert_eq!(app.messages.len(), 1);
        app.packet(
            "message-edited",
            &json!({"channelCode":room(1)["code"],"messageId":44,"content":"two"}),
        );
        assert_eq!(app.messages[0]["content"], "two");
        app.packet(
            "message-deleted",
            &json!({"channelCode":room(1)["code"],"messageId":44}),
        );
        assert!(app.messages.is_empty());
    }
}
