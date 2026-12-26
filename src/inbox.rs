//! A message library scoped to the current Haven account. The file contains
//! references, collection labels, optional personal notes and times. The client
//! never copies chat text, keys, addresses, names or attachment paths into it.
mod ui;
use crate::{
    chat::preview,
    configuration, dm, eg, flag, icons as i, messages, notifications, s,
    theme::{bold, Palette},
    widgets as w, App, R,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};
use time::OffsetDateTime;
use ui::{Dialog, Tab};

const MAX_SAVED: usize = 2000;
const MAX_REMINDERS: usize = 256;
const MAX_UNREAD: usize = 1000;
const GENERAL: &str = "Unsorted";

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
struct Target {
    room: String,
    id: i64,
}
#[derive(Serialize, Deserialize)]
struct Saved {
    item: Target,
    collection: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    saved_at: i64,
}
#[derive(Serialize, Deserialize)]
struct Reminder {
    item: Target,
    due: i64,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    saved: Vec<Saved>,
    reminders: Vec<Reminder>,
    dismissed: Vec<Target>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Mention,
    Reply,
    Both,
    Unknown,
}
struct Unread {
    item: Target,
    kind: Kind,
}
struct Snippet {
    author: String,
    text: String,
    created: String,
}

#[derive(Default)]
pub(crate) struct Inbox {
    file: Option<PathBuf>,
    scope: String,
    store: Store,
    // Indexed once on load or a local edit so reading a page of history
    // does not scan several thousand bookmarks per message.
    tracked: HashSet<i64>,
    rooms: HashMap<String, String>,
    indices: HashMap<String, usize>,
    previewable: HashSet<String>,
    unread: BTreeMap<i64, Unread>,
    snippets: HashMap<Target, Snippet>,
    search: HashMap<Target, Snippet>,
    query: Option<String>,
    last_query: Option<Instant>,
    read_to: HashMap<String, i64>,
    dialog: Dialog,
    alerted: Option<(Target, i64)>,
    error: bool,
}

fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}
fn room_key(ch: &Value) -> String {
    dm::digest(
        format!(
            "{}\0{}\0{}\0{}",
            s(ch, "code"),
            ch["id"],
            flag(ch, "is_dm"),
            ch["dm_target"]["id"]
        )
        .as_bytes(),
    )
}
fn collection(input: &str) -> String {
    let label = input.split_whitespace().collect::<Vec<_>>().join(" ");
    if label.is_empty() {
        GENERAL.into()
    } else {
        label.chars().take(42).collect()
    }
}
use crate::chat::restricted;
pub(crate) fn valid(m: &Value) -> bool {
    m["id"].as_i64().is_some_and(|v| v > 0)
        && !messages::temporary(m)
        && !dm::protected(m)
        && !flag(m, "_unverified")
        && !crate::messages::sensitive(m)
}
impl Snippet {
    fn new(ch: &Value, m: &Value) -> Option<Self> {
        if restricted(ch) || !valid(m) {
            return None;
        }
        let body = dm::readable(m);
        let text = if body.contains("/uploads/") {
            "Attachment".into()
        } else if m["poll"].is_object() {
            "Poll".into()
        } else {
            crate::rich::excerpt(body)
        };
        Some(Self {
            author: preview(s(m, "username"), 30),
            text,
            created: preview(s(m, "created_at"), 45),
        })
    }
}
impl Inbox {
    fn load(&mut self, host: &str, account: i64) {
        let scope = dm::digest(format!("inbox\0{host}\0{account}").as_bytes());
        if scope == self.scope {
            return;
        }
        *self = Self {
            scope,
            ..Self::default()
        };
        if host.is_empty() || account <= 0 {
            return;
        }
        let path = configuration()
            .join("profiles")
            .join(format!("{}-inbox.json", self.scope));
        let result = fs::read(&path).and_then(|bytes| {
            if bytes.len() > 2 * 1024 * 1024 {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            serde_json::from_slice::<Store>(&bytes).map_err(Into::into)
        });
        match result {
            Ok(mut store) => {
                store.saved.truncate(MAX_SAVED);
                store.reminders.truncate(MAX_REMINDERS);
                store.dismissed.truncate(MAX_UNREAD);
                store.reminders.sort_by_key(|r| r.due);
                self.store = store;
                self.reindex();
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                self.error = true;
                return;
            }
        }
        self.file = Some(path);
    }
    fn reindex(&mut self) {
        self.tracked.clear();
        self.tracked
            .extend(self.store.saved.iter().map(|s| s.item.id));
        self.tracked
            .extend(self.store.reminders.iter().map(|r| r.item.id));
    }
    fn persist(&mut self) {
        self.reindex();
        let Some(path) = &self.file else {
            return;
        };
        let write = || -> std::io::Result<()> {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            let tmp = path.with_extension("json.tmp");
            fs::write(&tmp, serde_json::to_vec(&self.store)?)?;
            fs::rename(tmp, path)
        };
        self.error = write().is_err();
    }
    fn target(&self, code: &str, id: i64) -> Option<Target> {
        if id <= 0 {
            return None;
        }
        Some(Target {
            room: self.rooms.get(code)?.clone(),
            id,
        })
    }
    fn channel<'a>(&self, item: &Target, channels: &'a [Value]) -> Option<&'a Value> {
        let ch = channels.get(*self.indices.get(&item.room)?)?;
        (self.rooms.get(s(ch, "code")) == Some(&item.room)).then_some(ch)
    }
    fn sync(&mut self, channels: &[Value]) {
        self.rooms.clear();
        self.indices.clear();
        self.previewable.clear();
        let mut unread_rooms = HashSet::new();
        for (n, ch) in channels.iter().enumerate() {
            let code = s(ch, "code");
            if code.is_empty() {
                continue;
            }
            let room = room_key(ch);
            self.indices.insert(room.clone(), n);
            self.rooms.insert(code.into(), room.clone());
            if crate::chat::public_channel(ch, channels) {
                self.previewable.insert(room.clone());
            }
            if ch["unreadCount"] != 0 {
                unread_rooms.insert(room);
            }
        }
        // Servers omit unreadMentionIds from some channel-list broadcasts.
        // A zero unread count is authoritative, an absent list is not.
        self.unread
            .retain(|_, u| unread_rooms.contains(&u.item.room));
        self.read_to
            .retain(|room, _| self.indices.contains_key(room));
        let dismissed = self.store.dismissed.iter().cloned().collect::<HashSet<_>>();
        for ch in channels
            .iter()
            .filter(|c| !flag(c, "is_dm") && c["unreadCount"] != 0)
        {
            let Some(room) = self.rooms.get(s(ch, "code")) else {
                continue;
            };
            let read = self.read_to.get(room).copied().unwrap_or_default();
            for id in ch["unreadMentionIds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
                .filter(|&id| id > read)
            {
                let item = Target {
                    room: room.clone(),
                    id,
                };
                if !dismissed.contains(&item) {
                    self.unread.entry(id).or_insert(Unread {
                        item,
                        kind: Kind::Unknown,
                    });
                }
            }
        }
        self.trim();
        let accessible = |item: &Target| self.previewable.contains(&item.room);
        self.snippets.retain(|item, _| accessible(item));
        self.search.retain(|item, _| accessible(item));
        if self
            .dialog
            .target()
            .is_some_and(|item| !self.indices.contains_key(&item.room))
        {
            self.close();
        }
        self.sort_reminders();
    }
    fn trim(&mut self) {
        while self.unread.len() > MAX_UNREAD {
            self.unread.pop_first();
        }
        if self.snippets.len() > MAX_UNREAD + MAX_SAVED + MAX_REMINDERS {
            let kept: HashSet<_> = self
                .store
                .saved
                .iter()
                .map(|s| &s.item)
                .chain(self.store.reminders.iter().map(|r| &r.item))
                .chain(self.unread.values().map(|u| &u.item))
                .collect();
            self.snippets.retain(|t, _| kept.contains(t));
        }
    }
    fn remember(&mut self, item: &Target, ch: &Value, m: &Value) {
        if !self.previewable.contains(&item.room) {
            return;
        }
        if let Some(summary) = Snippet::new(ch, m) {
            self.snippets.insert(item.clone(), summary);
            self.trim();
        }
    }
    fn observe(&mut self, ch: &Value, m: &Value, me: &Value, unread: bool) {
        let Some(id) = m["id"].as_i64().filter(|id| *id > 0) else {
            return;
        };
        let Some(item) = self.target(s(ch, "code"), id) else {
            return;
        };
        if messages::temporary(m) || flag(m, "nsfw") {
            self.remove(&item);
            return;
        }
        if unread
            && m["user_id"] != me["id"]
            && !flag(m, "system")
            && !flag(m, "is_system")
            && !flag(m, "silent")
            && id > self.read_to.get(&item.room).copied().unwrap_or_default()
        {
            let mention = !flag(ch, "is_dm")
                && !dm::protected(m)
                && notifications::mentions(s(m, "content"), me);
            let reply = me["id"].is_number() && m["replyContext"]["user_id"] == me["id"];
            if (mention || reply) && !self.store.dismissed.contains(&item) {
                let kind = match (mention, reply) {
                    (true, true) => Kind::Both,
                    (true, _) => Kind::Mention,
                    _ => Kind::Reply,
                };
                self.unread.insert(
                    id,
                    Unread {
                        item: item.clone(),
                        kind,
                    },
                );
                self.trim();
            }
        }
        if self.unread.contains_key(&id) || self.tracked.contains(&id) {
            self.remember(&item, ch, m);
        }
    }
    fn remove(&mut self, item: &Target) {
        self.snippets.remove(item);
        self.search.remove(item);
        if self.unread.get(&item.id).is_some_and(|u| u.item == *item) {
            self.unread.remove(&item.id);
        }
        let old = self.store.saved.len() + self.store.reminders.len();
        self.store.saved.retain(|s| s.item != *item);
        self.store.reminders.retain(|s| s.item != *item);
        if self.dialog.target() == Some(item) {
            self.close();
        }
        if old != self.store.saved.len() + self.store.reminders.len() {
            self.persist();
        }
    }
    pub fn read(&mut self, code: &str, id: i64) {
        let Some(room) = self.rooms.get(code) else {
            return;
        };
        let last = self.read_to.entry(room.clone()).or_default();
        if id <= *last {
            return;
        }
        *last = id;
        self.unread
            .retain(|_, u| u.item.room != *room || u.item.id > id);
    }
    fn dismiss(&mut self, item: &Target) {
        if self.unread.remove(&item.id).is_some() {
            self.store.dismissed.push(item.clone());
            if self.store.dismissed.len() > MAX_UNREAD {
                self.store.dismissed.remove(0);
            }
            self.persist();
        }
    }
    fn save(&mut self, item: Target, name: &str, note: &str) {
        let saved_at = self
            .store
            .saved
            .iter()
            .find(|s| s.item == item)
            .map(|s| s.saved_at)
            .filter(|n| *n > 0)
            .unwrap_or_else(now);
        self.store.saved.retain(|s| s.item != item);
        self.store.saved.insert(
            0,
            Saved {
                item,
                collection: collection(name),
                note: note
                    .trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(90)
                    .collect(),
                saved_at,
            },
        );
        self.persist();
    }
    fn sort_reminders(&mut self) {
        self.store
            .reminders
            .sort_by_key(|r| (!self.indices.contains_key(&r.item.room), r.due));
    }
    fn remind(&mut self, item: Target, due: i64) {
        self.store.reminders.retain(|r| r.item != item);
        self.store.reminders.push(Reminder { item, due });
        self.sort_reminders();
        self.persist();
    }
    fn first(&self) -> Option<&Reminder> {
        self.store
            .reminders
            .first()
            .filter(|r| self.indices.contains_key(&r.item.room))
    }
    pub fn due(&self) -> bool {
        self.first().is_some_and(|r| r.due <= now())
    }
    pub fn complete(&mut self, snooze: bool) {
        if !self.due() {
            return;
        }
        let item = self.store.reminders.remove(0).item;
        if snooze {
            self.remind(item, now() + 600);
        } else {
            self.persist();
        }
    }
    pub fn close(&mut self) {
        self.dialog = Dialog::default();
        self.search.clear();
        self.query = None;
    }
    pub fn open(&self) -> bool {
        self.dialog.open
    }
    pub fn has_items(&self) -> bool {
        !self.unread.is_empty() || self.due()
    }
    pub fn is_saved(&self, code: &str, m: &Value) -> bool {
        if !m["id"]
            .as_i64()
            .is_some_and(|id| self.tracked.contains(&id))
        {
            return false;
        }
        self.rooms.get(code).is_some_and(|key| {
            self.store
                .saved
                .iter()
                .any(|e| e.item.room == *key && e.item.id == m["id"])
        })
    }
}
impl App {
    pub(crate) fn can_organize(&self, m: &Value) -> bool {
        valid(m)
            && !self.prefs.streamer
            && (!m["channel_code"].is_string() || m["channel_code"] == self.active["code"])
            && self.inbox.rooms.contains_key(s(&self.active, "code"))
    }
    pub(crate) fn sync_inbox(&mut self) {
        let Some(id) = self.identity["id"].as_i64() else {
            return;
        };
        self.inbox.load(&self.host, id);
        self.inbox.sync(&self.channels);
    }
    pub(crate) fn inbox_packet(&mut self, event: &str, data: &Value, here: bool) {
        if matches!(event, "search-results" | "search-throttled")
            && self
                .inbox
                .query
                .as_ref()
                .is_some_and(|q| data["token"] == *q)
        {
            self.inbox.query = None;
            if self.prefs.streamer || !self.inbox.open() {
                return;
            }
            for m in data["results"].as_array().into_iter().flatten().take(50) {
                let Some(item) = self
                    .inbox
                    .target(s(m, "channel_code"), m["id"].as_i64().unwrap_or_default())
                else {
                    continue;
                };
                let Some(ch) = self.inbox.channel(&item, &self.channels) else {
                    continue;
                };
                if !self.inbox.previewable.contains(&item.room) {
                    continue;
                }
                let Some(u) = self
                    .inbox
                    .unread
                    .get_mut(&item.id)
                    .filter(|u| u.item == item)
                else {
                    continue;
                };
                if u.kind == Kind::Unknown {
                    u.kind = if notifications::mentions(s(m, "content"), &self.identity) {
                        Kind::Mention
                    } else {
                        Kind::Reply
                    };
                }
                if let Some(mut snippet) = Snippet::new(ch, m) {
                    if !crate::messages::sensitivity::verified_excerpt(
                        &self.active,
                        &self.messages,
                        s(m, "channel_code"),
                        m,
                    ) {
                        snippet.text = "Open the original message".into();
                    }
                    self.inbox.search.insert(item, snippet);
                }
            }
            return;
        }
        let code = s(data, "channelCode");
        match event {
            "new-message" => {
                if let Some(ch) = self.channels.iter().find(|c| c["code"] == code) {
                    let unseen = !here
                        || !self.feedback.focused
                        || !self.feed.following()
                        || !self.filter.is_empty()
                        || self.nav.current_slice
                        || self.inbox.open();
                    self.inbox
                        .observe(ch, &data["message"], &self.identity, unseen);
                }
            }
            "message-history" if here => {
                let last = data["lastReadMessageId"].as_i64();
                if let Some(id) = last {
                    self.inbox.read(code, id);
                }
                for m in data["messages"].as_array().into_iter().flatten() {
                    if self.nav.anchor.is_some_and(|id| m["id"] == id) {
                        if let Some(t) = self
                            .inbox
                            .target(code, m["id"].as_i64().unwrap_or_default())
                        {
                            self.inbox.dismiss(&t);
                        }
                    }
                    self.inbox.observe(
                        &self.active,
                        m,
                        &self.identity,
                        last.is_some_and(|n| m["id"].as_i64().is_some_and(|id| id > n)),
                    );
                }
            }
            "message-deleted" | "message-burned" | "message-edited" | "message-nsfw" => {
                if let Some(item) = self
                    .inbox
                    .target(code, data["messageId"].as_i64().unwrap_or_default())
                {
                    if matches!(event, "message-edited" | "message-nsfw") {
                        self.inbox.snippets.remove(&item);
                        self.inbox.search.remove(&item);
                    } else {
                        self.inbox.remove(&item);
                    }
                }
            }
            _ => {}
        }
    }
    pub(crate) fn check_reminders(&mut self, ctx: &eg::Context) {
        let Some(next) = self.inbox.first() else {
            return;
        };
        let delta = next.due.saturating_sub(now());
        if delta > 0 {
            ctx.request_repaint_after(Duration::from_secs(delta.min(3600) as u64));
            return;
        }
        if self.prefs.streamer || self.identity["status"] == "dnd" || self.retry.is_some() {
            return;
        }
        if !self
            .inbox
            .alerted
            .as_ref()
            .is_some_and(|(t, d)| *t == next.item && *d == next.due)
        {
            self.inbox.alerted = Some((next.item.clone(), next.due));
            self.feedback.queue(notifications::Cue::Mention);
        }
    }
    pub(crate) fn open_inbox(&mut self, reminders: bool) {
        if self.prefs.streamer {
            return;
        }
        self.inbox.close();
        self.inbox.dialog.open = true;
        self.inbox.dialog.tab = if reminders {
            Tab::Reminders
        } else {
            Tab::Unread
        };
        if !reminders
            && self.retry.is_none()
            && self.inbox.unread.values().any(|u| u.kind == Kind::Unknown)
            && self
                .inbox
                .last_query
                .is_none_or(|t| t.elapsed() > Duration::from_secs(12))
        {
            let token = format!(
                "inbox-{}-{}",
                self.session_id.0,
                OffsetDateTime::now_utc().unix_timestamp_nanos()
            );
            self.emit(
                "search-messages",
                json!({"query":"mentions:me","sort":"newest","page":1,"token":token}),
            );
            self.inbox.query = Some(token);
            self.inbox.last_query = Some(Instant::now());
        }
    }
    fn jump_to_item(&mut self, target: &Target) {
        let Some(ch) = self.inbox.channel(target, &self.channels).cloned() else {
            return;
        };
        if self.retry.is_some() || self.prefs.streamer {
            return;
        }
        if flag(&ch, "is_nsfw") && (self.active["code"] != ch["code"] || !self.nav.nsfw) {
            return;
        }
        self.inbox.close();
        self.filter.clear();
        self.nav.lookup = None;
        self.nav.restore = None;
        self.nav.initial_unread = None;
        self.nav.narrow = false;
        if self.active["code"] == ch["code"] {
            if self.messages.iter().any(|m| m["id"] == target.id) {
                self.inbox.dismiss(target);
                self.nav.anchor = Some(target.id);
                self.nav.scroll_latest = false;
            } else {
                self.history(None, Some(target.id));
            }
        } else {
            self.select_around(ch, Some(target.id));
        }
    }
}

#[cfg(test)]
mod tests;
