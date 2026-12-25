//! Two transient, text-only excerpts. The queue belongs to one call and only
//! accepts live deliveries while the click-through overlay is visible.
use super::*;
use crate::{
    chat::{preview, public_channel},
    s,
};
use std::collections::VecDeque;

const TIMEOUT: Duration = Duration::from_secs(7);
const CAPACITY: usize = 2;
#[derive(Default)]
pub(crate) struct Chat {
    enabled: bool,
    pub(super) items: VecDeque<Line>,
}
pub(super) struct Line {
    id: i64,
    pub author: String,
    pub body: String,
    until: Instant,
}
impl Line {
    pub fn sample() -> Self {
        Self {
            id: 0,
            author: "Maya".into(),
            body: "Meet at the bridge?".into(),
            until: Instant::now(),
        }
    }
}
impl Chat {
    pub(super) fn visible(&mut self, enabled: bool, now: Instant) -> Option<Duration> {
        self.enabled = enabled;
        self.items.retain(|v| enabled && v.until > now);
        self.items
            .front()
            .map(|v| v.until.saturating_duration_since(now))
    }
    pub(crate) fn invalidate(&mut self, event: &str, data: &Value) {
        if self.items.is_empty() {
            return;
        }
        match event {
            "message-deleted" | "message-burned" | "message-edited" | "message-nsfw" => {
                self.items.retain(|v| data["messageId"] != v.id);
            }
            "channels-list" | "messages-cleared" | "messages-deleted" | "channel-purged"
            | "preferences" | "preference-saved" | "user-blocked" => self.items.clear(),
            _ => {}
        }
    }
    pub(crate) fn push(&mut self, ch: &Value, channels: &[Value], msg: &Value, now: Instant) {
        if !self.enabled
            || !public_channel(ch, channels)
            || !crate::inbox::valid(msg)
            || flag(msg, "silent")
            || flag(msg, "ephemeral")
            || flag(msg, "is_nsfw")
            || flag(msg, "_opened")
            || flag(msg, "encrypted")
            || msg["poll"].is_object()
            || msg["embed"].is_object()
            || msg["components"].is_array()
        {
            return;
        }
        let body = s(msg, "content").trim();
        if body.is_empty()
            || body.contains("||")
            || body.contains("spoiler-img:")
            || body.contains("/uploads/")
            || body.contains("://")
            || body.starts_with("data:")
        {
            return;
        }
        let body = crate::rich::excerpt(body);
        let id = msg["id"].as_i64().unwrap_or_default();
        if body.is_empty() || self.items.iter().any(|v| v.id == id) {
            return;
        }
        let author = preview(name(msg), 28);
        if self.items.len() >= CAPACITY {
            self.items.pop_front();
        }
        self.items.push_back(Line {
            id,
            author,
            body,
            until: now + TIMEOUT,
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn live_public_text_only_with_a_small_per_call_lifetime() {
        let mut chat = Chat::default();
        let now = Instant::now();
        let room = json!({"code":"stage"});
        let msg = |id| json!({"user_id":2,"id":id,"username":"Maya","content":"**Go** left"});
        chat.push(&room, &[], &msg(1), now);
        assert!(chat.items.is_empty());
        chat.visible(true, now);
        for ch in [
            json!({"is_dm":true}),
            json!({"parent_channel_id":1}),
            json!({"is_private":true}),
            json!({"is_nsfw":true}),
        ] {
            chat.push(&ch, &[], &msg(1), now);
        }
        for (key, value) in [
            ("silent", json!(true)),
            ("nsfw", json!(1)),
            ("burn_seconds", json!(10)),
            ("encrypted", json!(1)),
            ("content", json!("||hidden||")),
            ("content", json!("/uploads/hidden.jpg")),
        ] {
            let mut bad = msg(1);
            bad[key] = value;
            chat.push(&room, &[], &bad, now);
        }
        assert!(chat.items.is_empty());
        for id in [1, 2, 3, 3] {
            chat.push(&room, &[], &msg(id), now);
        }
        assert_eq!(chat.items.len(), 2);
        assert_eq!(chat.items[0].body, "Go left");
        assert_eq!(chat.items[1].id, 3);
        chat.invalidate("message-edited", &json!({"messageId":2}));
        assert_eq!(chat.items.len(), 1);
        assert_eq!(chat.visible(true, now), Some(TIMEOUT));
        assert_eq!(chat.visible(true, now + TIMEOUT), None);
        chat.push(&room, &[], &msg(4), now + TIMEOUT);
        assert!(chat.visible(false, now + TIMEOUT).is_none());
        assert!(chat.items.is_empty());
    }
}
