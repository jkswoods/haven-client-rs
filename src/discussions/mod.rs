//! One thread reader per session. A thread never changes the room used by
//! the main composer. Replies and new topics have independent, room-bound drafts.
mod forum;
mod panel;
#[cfg(test)]
mod tests;

use crate::{
    chat::preview,
    dm, eg, flag, icons as i, messages, s,
    theme::{bold, Palette},
    time_ui,
    widgets::{self as w, EditMenu as _},
    App, Value, R,
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
const WAIT: Duration = Duration::from_secs(15);
const LIMIT: usize = 1000;
type Key = (String, i64);
#[derive(Default)]
pub(crate) struct Discussions {
    current: Option<Reader>,
    returning: Option<(i64, Instant)>,
    drafts: BTreeMap<Key, Draft>,
    forum: forum::Forum,
    pub revealed: BTreeSet<i64>,
}
#[derive(Default)]
struct Draft {
    text: String,
    reply: Option<(i64, String)>,
    update: bool,
    sending: Option<(u64, Instant)>,
    uncertain: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Dock,
    Floating,
    Window,
}
struct Reader {
    key: Key,
    parent: Value,
    replies: Vec<Value>,
    loading: Option<Instant>,
    ready: bool,
    blog: bool,
    view: View,
    read_pending: bool,
    jump: Option<i64>,
    expanded: usize,
}
fn id_of(m: &Value) -> Option<i64> {
    m["id"].as_i64().filter(|n| *n > 0)
}
fn available(ch: &Value) -> bool {
    !s(ch, "code").is_empty()
        && ![
            "is_dm",
            "is_group",
            "encrypted",
            "e2e_enabled",
            "is_calendar",
        ]
        .into_iter()
        .any(|key| flag(ch, key))
}
fn valid(m: &Value) -> bool {
    id_of(m).is_some()
        && !messages::temporary(m)
        && !dm::protected(m)
        && !flag(m, "_unverified")
        && !flag(m, "ephemeral")
        && !flag(m, "is_system")
}
fn valid_parent(m: &Value) -> bool {
    valid(m) && m["thread_id"].as_i64().unwrap_or(0) == 0 && !flag(m, "is_archived")
}
fn thread_label(m: &Value) -> String {
    let info = &m["thread"];
    let count = info["comments"]
        .as_u64()
        .or_else(|| info["count"].as_u64())
        .or_else(|| m["thread_count"].as_u64())
        .unwrap_or(0);
    let noun = if info["comments"].is_number() {
        if count == 1 {
            "comment"
        } else {
            "comments"
        }
    } else if count == 1 {
        "reply"
    } else {
        "replies"
    };
    let mut text = format!("{count} {noun}");
    if !flag(info, "muted") {
        if let Some(n) = info["newCount"].as_u64().filter(|n| *n > 0) {
            text.push_str(&format!("  ·  {n} new"))
        } else if flag(info, "unread") {
            text.push_str("  ·  New")
        }
    }
    text
}
fn set_read(m: &mut Value) {
    if !m["thread"].is_object() {
        m["thread"] = json!({});
    }
    m["thread"]["newCount"] = json!(0);
    m["thread"]["unread"] = json!(false);
}
impl Discussions {
    pub fn leave(&mut self) {
        self.current = None;
        self.returning = None;
        self.revealed.clear();
        self.forum.leave();
        self.drafts
            .retain(|_, v| !v.text.is_empty() || v.sending.is_some());
    }
    pub fn offline(&mut self) {
        self.leave();
        for draft in self.drafts.values_mut() {
            if draft.sending.take().is_some() {
                draft.uncertain = true;
            }
        }
        self.forum.offline();
    }
    pub(crate) fn rotate_drafts(&mut self, old: &str, new: &str) {
        let keys: Vec<_> = self.drafts.keys().filter(|k| k.0 == old).cloned().collect();
        for key in keys {
            if let Some(mut draft) = self.drafts.remove(&key) {
                draft.uncertain |= draft.sending.take().is_some();
                self.drafts.insert((new.into(), key.1), draft);
            }
        }
        self.forum.rotate_draft(old, new);
    }
    pub fn prune(&mut self, channels: &[Value]) {
        let live = |code: &str| {
            channels
                .iter()
                .any(|ch| ch["code"] == code && available(ch))
        };
        if self.current.as_ref().is_some_and(|v| !live(&v.key.0)) {
            self.leave();
        }
        self.drafts.retain(|(code, _), _| live(code));
        self.forum.prune(channels);
    }
}
impl App {
    pub(crate) fn can_discuss(&self, m: &Value) -> bool {
        !self.prefs.streamer
            && self.retry.is_none()
            && available(&self.active)
            && (!flag(&self.active, "is_nsfw") || self.nav.nsfw)
            && valid_parent(m)
            && (!m["channel_code"].is_string() || m["channel_code"] == self.active["code"])
            && (!crate::messages::sensitive(m)
                || id_of(m).is_some_and(|id| self.discussions.revealed.contains(&id)))
    }
    fn discussion_access(&self) -> bool {
        self.connected
            && !self.prefs.streamer
            && self.retry.is_none()
            && available(&self.active)
            && (!flag(&self.active, "is_nsfw") || self.nav.nsfw)
            && self.channels.iter().any(|ch| {
                ch["id"] == self.active["id"]
                    && ch["code"] == self.active["code"]
                    && available(ch)
                    && (!flag(ch, "is_nsfw") || self.nav.nsfw)
            })
    }
    fn writable(&self) -> bool {
        self.discussion_access()
            && self.text_post()
            && (!flag(&self.active, "read_only")
                || flag(&self.active, "canOverrideReadOnly")
                || self.channel_permission("read_only_override"))
    }
    fn reply_allowed(&self, r: &Reader) -> bool {
        self.writable()
            && self.can_discuss(&r.parent)
            && r.ready
            && r.key.0 == self.active["code"]
            && (!flag(&r.parent, "closed") || self.channel_permission("delete_message"))
    }
    pub(crate) fn thread_chip(&self, ui: &mut eg::Ui, p: Palette, m: &Value) -> bool {
        if !self.can_discuss(m)
            || m["thread"]["count"]
                .as_u64()
                .or_else(|| m["thread_count"].as_u64())
                .unwrap_or(0)
                == 0
        {
            return false;
        }
        w::hand(ui.link(bold(thread_label(m), 12.5).color(p.link)))
            .on_hover_text("Open thread")
            .clicked()
    }
    pub(crate) fn discussion_message(&self, id: i64) -> Option<&Value> {
        let r = self.discussions.current.as_ref()?;
        if r.key.0 != self.active["code"] || !self.discussion_access() || self.covered(&r.parent) {
            return None;
        }
        std::iter::once(&r.parent)
            .chain(r.replies.iter())
            .find(|m| m["id"] == id && valid(m))
    }
    pub(crate) fn movable_reply(&self, root: i64, id: i64) -> bool {
        self.discussions.current.as_ref().is_some_and(|r| {
            r.key.0 == self.active["code"]
                && r.key.1 == root
                && r.replies
                    .iter()
                    .any(|m| m["id"] == id && self.can_unthread(m))
        })
    }
    pub(crate) fn current_thread(&self) -> Option<i64> {
        let current = self
            .discussions
            .current
            .as_ref()
            .filter(|v| self.active["code"] == v.key.0)
            .map(|v| v.key.1);
        current.or_else(|| {
            self.discussions
                .returning
                .filter(|(_, at)| at.elapsed() < WAIT)
                .map(|p| p.0)
        })
    }

    /// A historical visit stores just the root ID. Reload it when the
    /// original page is gone, and re-check access before showing anything.
    pub(crate) fn revisit(&mut self, ch: Value, topic: Option<i64>) {
        if !self.connected || self.retry.is_some() || self.prefs.streamer {
            return;
        }
        let changed = self.active["id"] != ch["id"] || self.active["code"] != ch["code"];
        if changed {
            self.select_around(ch, topic);
        } else {
            if topic.is_some() && self.current_thread() == topic {
                return;
            }
            self.discussions.leave();
        }
        let Some(id) = topic.filter(|_| self.discussion_access()) else {
            return;
        };
        if let Some(post) = self.messages.iter().find(|m| m["id"] == id).cloned() {
            self.open_thread(&post, None);
            return;
        }
        if !changed {
            self.nav.restore = None;
            self.nav.initial_unread = None;
            self.nav.scroll_latest = false;
            self.history(None, Some(id));
        }
        self.discussions.returning = Some((id, Instant::now()));
    }
    pub(crate) fn open_thread(&mut self, m: &Value, jump: Option<i64>) {
        let Some(id) = id_of(m).filter(|_| self.discussion_access() && self.can_discuss(m)) else {
            return;
        };
        self.discussions.returning = None;
        let key = (s(&self.active, "code").to_owned(), id);
        if self
            .discussions
            .current
            .as_ref()
            .is_some_and(|r| r.key == key && r.ready)
        {
            if let Some(r) = self.discussions.current.as_mut() {
                r.jump = jump;
            }
            return;
        }
        self.discussions
            .drafts
            .retain(|_, v| !v.text.is_empty() || v.sending.is_some());
        self.discussions.current = Some(Reader {
            key,
            parent: m.clone(),
            replies: vec![],
            loading: Some(Instant::now()),
            ready: false,
            blog: false,
            view: View::Dock,
            read_pending: false,
            jump,
            expanded: 80,
        });
        self.nav.pins = None;
        self.nav.member_drawer = false;
        self.emit("get-thread-messages", json!({"parentId":id}));
    }
    pub(crate) fn history_link(&mut self, data: &Value) {
        let reply = &data["threadReply"];
        let visit = self
            .discussions
            .returning
            .take()
            .and_then(|(id, at)| (at.elapsed() < WAIT && data["around"] == id).then_some(id));
        let post = visit.or_else(|| reply["parentId"].as_i64()).or_else(|| {
            flag(&self.active, "is_forum")
                .then(|| data["around"].as_i64())
                .flatten()
        });
        if let Some(id) = post {
            if let Some(m) = self.messages.iter().find(|m| m["id"] == id).cloned() {
                self.nav.anchor = Some(id);
                self.open_thread(&m, reply["messageId"].as_i64());
            }
        }
    }
    fn send_reply(&mut self, r: &Reader) {
        if !self.reply_allowed(r) {
            return;
        }
        let Some(draft) = self.discussions.drafts.get(&r.key) else {
            return;
        };
        let text = draft.text.trim();
        if text.is_empty() || draft.sending.is_some() || draft.uncertain {
            return;
        }
        let reply = draft.reply.as_ref().map(|v| v.0);
        if reply.is_some_and(|id| !r.replies.iter().any(|v| v["id"] == id && valid(v))) {
            self.status = "That reply is no longer available.".into();
            return;
        }
        let mut body = json!({"parentId":r.key.1,"content":text,"replyTo":reply});
        if r.blog
            && r.parent["user_id"] == self.identity["id"]
            && (!draft.update || reply.is_some())
        {
            body["asComment"] = json!(true);
        }
        let request = self.request("send-thread-message", body);
        if let Some(draft) = self.discussions.drafts.get_mut(&r.key) {
            draft.sending = Some((request, Instant::now()));
        }
    }
    pub(crate) fn discussion_ack(&mut self, id: u64, value: &Value) -> bool {
        for draft in self.discussions.drafts.values_mut() {
            if draft.sending.is_some_and(|(n, _)| n == id) {
                if flag(value, "success") {
                    *draft = Draft::default();
                } else {
                    draft.sending = None;
                    draft.uncertain = true;
                    self.status =
                        "Reply not confirmed. Check the thread before trying again.".into();
                }
                return true;
            }
        }
        self.vote_ack(id, value)
    }
    pub(crate) fn discussion_event(&mut self, event: &str, data: &Value) {
        if event == "thread-messages" {
            if !self.discussion_access() {
                return;
            }
            let Some(r) = self.discussions.current.as_mut().filter(|r| {
                r.key.0 == self.active["code"]
                    && data["parentId"] == r.key.1
                    && r.loading.is_some()
                    && (!data["channelCode"].is_string() || data["channelCode"] == r.key.0)
            }) else {
                return;
            };
            let Some(rows) = data["messages"].as_array() else {
                return;
            };
            r.loading = None;
            r.ready = true;
            r.blog = flag(data, "blog");
            r.parent["closed"] = json!(flag(data, "closed"));
            if let Some(content) = data["parentContent"].as_str() {
                r.parent["content"] = json!(content);
            }
            let mut rows: BTreeMap<_, _> = rows
                .iter()
                .chain(&r.replies)
                .filter(|m| valid(m) && (!m["thread_id"].is_number() || m["thread_id"] == r.key.1))
                .filter_map(|v| Some((id_of(v)?, v.clone())))
                .collect();
            if let Some(target) = r.jump {
                if rows.contains_key(&target) {
                    let start = rows.range(..target).count().saturating_sub(LIMIT / 2);
                    if start > 0 {
                        let key = *rows.keys().nth(start).unwrap();
                        rows = rows.split_off(&key);
                    }
                    r.expanded = LIMIT;
                }
            } else {
                while rows.len() > LIMIT {
                    rows.pop_first();
                }
            }
            r.replies = rows.into_values().take(LIMIT).collect();
            if let Some(m) = self.messages.iter_mut().find(|v| v["id"] == r.key.1) {
                set_read(m);
                m["thread"]["count"] = json!(m["thread"]["count"]
                    .as_u64()
                    .unwrap_or(0)
                    .max(r.replies.len() as u64));
            }
            self.feed.changed();
            return;
        }
        if data["channelCode"] != self.active["code"] || !available(&self.active) {
            return;
        }
        if flag(&self.active, "is_forum") {
            self.forum_event(event, data);
        }
        let id = data["parentId"].as_i64().unwrap_or_default();
        match event {
            "messages-threaded" | "messages-unthreaded" | "messages-moved" => {
                if let Some(r) = &mut self.discussions.current {
                    if data["messageIds"]
                        .as_array()
                        .is_some_and(|list| list.iter().any(|mid| *mid == r.key.1))
                    {
                        self.discussions.current = None;
                    } else if r.key.1 == id && id > 0 {
                        r.loading = Some(Instant::now());
                        self.emit("get-thread-messages", json!({"parentId":id}));
                    }
                }
            }
            "thread-read" | "thread-updated" if id > 0 => {
                let Some(m) = self.messages.iter_mut().find(|m| m["id"] == id) else {
                    return;
                };
                if event == "thread-read" {
                    set_read(m);
                } else if data["thread"].is_object() {
                    let prev = &m["thread"];
                    let mut info = data["thread"].clone();
                    let new = info["lastReplyId"]
                        .as_i64()
                        .is_some_and(|n| n > prev["lastReplyId"].as_i64().unwrap_or(0))
                        && info["senderId"] != self.identity["id"];
                    info["muted"] = json!(flag(prev, "muted"));
                    info["newCount"] = json!(prev["newCount"]
                        .as_u64()
                        .unwrap_or_default()
                        .saturating_add(u64::from(new)));
                    info["unread"] = json!(new || flag(prev, "unread"));
                    m["thread"] = info;
                }
                self.feed.changed();
            }
            "new-thread-message" if id > 0 => {
                let msg = &data["message"];
                let Some(r) = self
                    .discussions
                    .current
                    .as_mut()
                    .filter(|v| v.key.1 == id && v.key.0 == data["channelCode"])
                else {
                    return;
                };
                if valid(msg) && !r.replies.iter().any(|m| m["id"] == msg["id"]) {
                    if r.replies.len() >= LIMIT {
                        r.replies.remove(0);
                    }
                    r.replies.push(msg.clone());
                    r.read_pending = true;
                }
            }
            "message-nsfw" => {
                if let (Some(mid), Some(mark)) =
                    (data["messageId"].as_i64(), data["nsfw"].as_bool())
                {
                    if let Some(r) = self.discussions.current.as_mut() {
                        if mid == r.key.1 && mark {
                            self.discussions.current = None;
                            return;
                        }
                        for row in r.replies.iter_mut().chain(std::iter::once(&mut r.parent)) {
                            if row["id"] == mid {
                                row["nsfw"] = json!(mark);
                            }
                            if row["replyContext"]["id"] == mid {
                                row["replyContext"]["nsfw"] = json!(mark);
                            }
                        }
                        if mark {
                            if let Some(draft) = self.discussions.drafts.get_mut(&r.key) {
                                if draft.reply.as_ref().is_some_and(|(id, _)| *id == mid) {
                                    draft.reply = None;
                                }
                            }
                        }
                    }
                }
            }
            "message-bot-parts" => {
                if let Some(r) = self
                    .discussions
                    .current
                    .as_mut()
                    .filter(|r| data["channelCode"] == r.key.0)
                {
                    for m in std::iter::once(&mut r.parent).chain(r.replies.iter_mut()) {
                        crate::bots::replace_parts(m, data);
                    }
                }
            }
            "message-edited" | "message-deleted" | "message-burned" => {
                let Some(mid) = data["messageId"].as_i64() else {
                    return;
                };
                if event != "message-edited" {
                    self.discussions.revealed.remove(&mid);
                    self.discussions
                        .drafts
                        .remove(&(s(&self.active, "code").into(), mid));
                }
                if let Some(r) = self.discussions.current.as_mut() {
                    if event == "message-edited" {
                        for msg in std::iter::once(&mut r.parent).chain(r.replies.iter_mut()) {
                            if msg["id"] == mid {
                                msg["content"] = data["content"].clone();
                            }
                        }
                    } else if r.key.1 == mid {
                        self.discussions.current = None;
                    } else {
                        r.replies.retain(|m| m["id"] != mid);
                        if let Some(draft) = self.discussions.drafts.get_mut(&r.key) {
                            if draft.reply.as_ref().is_some_and(|(id, _)| *id == mid) {
                                draft.reply = None;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
