//! Recover an unconfirmed send without automatically sending it twice.
//! Haven has no per-send client nonce. Match a self echo against the exact
//! transmitted body (ciphertext for DMs) before any local message decoding.
mod delay;
use crate::{dm, files::Pending, notifications::Cue, s, theme::Palette, widgets, App, Value};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Outbox {
    delayed: VecDeque<delay::Delayed>,
    pending: VecDeque<Post>,
    sequence: u64,
}
const RESIDENT_LIMIT: usize = 48 * 1024 * 1024;
struct Post {
    delivery: crate::composer::Delivery,
    code: String,
    room: Option<i64>,
    partner: Option<i64>,
    content: String,
    reply: Option<i64>,
    file: Option<Arc<Pending>>,
    fingerprint: String,
    after: Option<i64>,
    at: Instant,
    uncertain: bool,
}
impl Post {
    fn same_room(&self, channel: &Value) -> bool {
        self.code == s(channel, "code")
            && self.room == channel["id"].as_i64()
            && self.partner == channel["dm_target"]["id"].as_i64()
    }
    fn size(&self) -> usize {
        self.content.len() + self.file.as_deref().map_or(0, Pending::resident_bytes)
    }
    fn needs_review(&self) -> bool {
        self.uncertain || self.at.elapsed() > Duration::from_secs(15)
    }
}

fn fingerprint(content: &str) -> String {
    let text = content.trim();
    let plain = text
        .split_once(char::is_whitespace)
        .filter(|(prefix, _)| prefix.eq_ignore_ascii_case("@silent") || *prefix == "/break")
        .map_or(text, |(_, rest)| rest.trim());
    // Haven may defang a mention with a zero-width space.
    dm::digest(plain.replace("@\u{200b}", "@").as_bytes())
}

impl Outbox {
    pub fn needs_tick(&self) -> bool {
        self.waiting() || self.pending.iter().any(|post| !post.needs_review())
    }
    pub fn has_work(&self) -> bool {
        !self.pending.is_empty() || !self.delayed.is_empty()
    }

    pub fn uncertain(&mut self) {
        self.pause_sends();
        for post in &mut self.pending {
            post.uncertain = true;
        }
    }

    fn confirm(&mut self, code: &str, message: &Value, user: i64, history: bool) -> Option<Cue> {
        let id = message["id"].as_i64()?;
        if id <= 0
            || user <= 0
            || message["user_id"] != user
            || !self.pending.iter().any(|p| p.code == code)
        {
            return None;
        }
        let key = fingerprint(s(message, "content"));
        let index = self.pending.iter().position(|p| {
            p.code == code && p.fingerprint == key && p.after.map_or(!history, |last| id > last)
        })?;
        let post = self.pending.remove(index)?;
        // Seeing this receipt again in history must not acknowledge a second
        // identical message. Only advance matching entries in the same room.
        for other in self
            .pending
            .iter_mut()
            .filter(|p| p.code == code && p.fingerprint == key)
        {
            other.after = Some(other.after.unwrap_or_default().max(id));
        }
        Some(if post.file.is_some() {
            Cue::Upload
        } else {
            Cue::Sent
        })
    }
}

impl App {
    pub fn dispatch_post(&mut self, payload: Value, content: String, file: Option<Arc<Pending>>) {
        let after = if self.nav.current_slice {
            None
        } else {
            self.messages.last().and_then(|m| m["id"].as_i64())
        };
        self.dispatch_to(
            payload,
            content,
            file,
            self.active["id"].as_i64(),
            self.active["dm_target"]["id"].as_i64(),
            after,
        );
    }
    pub(crate) fn dispatch_to(
        &mut self,
        payload: Value,
        content: String,
        file: Option<Arc<Pending>>,
        room: Option<i64>,
        partner: Option<i64>,
        after: Option<i64>,
    ) {
        let mut post = Post {
            delivery: crate::composer::Delivery::from_payload(&payload),
            code: s(&payload, "code").into(),
            room,
            partner,
            reply: payload["replyTo"].as_i64(),
            fingerprint: fingerprint(s(&payload, "content")),
            content,
            file,
            after,
            at: Instant::now(),
            uncertain: false,
        };
        post.uncertain = !self
            .tx
            .as_ref()
            .is_some_and(|tx| tx.send(("send-message", payload)).is_ok());
        let list = &mut self.outbox.pending;
        list.push_back(post);
        while list.len() > 16
            || (list.len() > 1 && list.iter().map(Post::size).sum::<usize>() > RESIDENT_LIMIT)
        {
            list.pop_front();
        }
    }

    pub fn check_delivery(&mut self, event: &str, data: &Value) {
        if !self.outbox.has_work() {
            return;
        }
        let Some(user) = self.identity["id"].as_i64() else {
            return;
        };
        let code = s(data, "channelCode");
        match event {
            "new-message" => {
                if let Some(cue) = self.outbox.confirm(code, &data["message"], user, false) {
                    self.feedback.queue(cue);
                }
            }
            "message-history" => {
                if let Some(rows) = data["messages"].as_array() {
                    for row in rows {
                        self.outbox.confirm(code, row, user, true);
                        if !self.outbox.has_work() {
                            break;
                        }
                    }
                }
            }
            "error-msg" => {
                if let Some(post) = self.outbox.pending.iter_mut().find(|p| !p.needs_review()) {
                    post.uncertain = true;
                }
            }
            _ => {}
        }
    }

    fn can_restore(&self) -> bool {
        self.draft.is_empty()
            && self.options.delivery.plain()
            && self.files.pending.is_none()
            && !self.files.busy()
            && !self.files.picture.open()
            && self.note.is_none()
            && self.nav.reply.is_none()
            && self.can_post()
    }

    fn restore_post(&mut self, index: usize) {
        if !self.can_restore()
            || !self
                .outbox
                .pending
                .get(index)
                .is_some_and(|p| p.same_room(&self.active) && p.needs_review())
        {
            return;
        }
        let Some(post) = self.outbox.pending.remove(index) else {
            return;
        };
        self.draft = post.content;
        self.options.delivery = post.delivery;
        self.files.pending = post.file.map(Arc::unwrap_or_clone);
        self.nav.reply = post
            .reply
            .and_then(|id| self.messages.iter().find(|m| m["id"] == id).cloned());
        self.nav.composer_focus = true;
        self.status.clear();
    }

    pub fn unconfirmed(&mut self, ui: &mut crate::eg::Ui, p: Palette) {
        let Some((index, post)) = self
            .outbox
            .pending
            .iter()
            .enumerate()
            .find(|(_, p)| p.same_room(&self.active) && p.needs_review())
        else {
            return;
        };
        let hint = if self.can_post() {
            if post.content.is_empty() {
                post.file.as_ref().map(|v| v.name()).unwrap_or_default()
            } else {
                crate::chat::preview(&post.content, 80)
            }
        } else {
            String::new()
        };
        let ready = self.can_restore();
        ui.horizontal_wrapped(|ui| {
            let label = if ui.available_width() < 480. {
                "Delivery unconfirmed"
            } else {
                "Delivery unconfirmed · Check chat first"
            };
            ui.colored_label(p.secondary, label)
                .on_hover_text(format!("Check chat before sending again.\n{hint}"));
            let restore = ui
                .add_enabled(ready, crate::eg::Button::new("Restore draft").small())
                .on_disabled_hover_text("Finish the current draft or unlock this chat first.");
            if widgets::hand(restore).clicked() {
                self.restore_post(index);
            } else if widgets::hand(ui.small_button("Dismiss")).clicked() {
                self.outbox.pending.remove(index);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> (App, crate::protocol::CommandReceiver) {
        let (tx, rx) = crate::protocol::commands();
        (
            App {
                tx: Some(tx),
                connected: true,
                token: "fixture".into(),
                identity: json!({"id":1}),
                active: json!({"code":"blue","id":42}),
                messages: vec![json!({"id":8,"content":"earlier","user_id":1})],
                draft: "hello".into(),
                ..Default::default()
            },
            rx,
        )
    }
    fn echo(id: i64, who: i64, content: &str) -> Value {
        json!({"channelCode":"blue","message":{"id":id,"content":content,"user_id":who}})
    }

    #[test]
    fn unrelated_replies_and_old_echoes_cannot_confirm_a_send() {
        let (mut app, mut rx) = fixture();
        app.submit();
        assert_eq!(rx.try_recv().unwrap().0, "send-message");
        app.check_delivery("new-message", &echo(10, 2, "hello"));
        app.check_delivery("new-message", &echo(11, 1, "another device"));
        app.check_delivery("new-message", &echo(5, 1, "hello"));
        app.check_delivery(
            "new-message",
            &json!({"channelCode":"red","message":echo(15,1,"hello")["message"]}),
        );
        assert!(app.outbox.has_work());
        assert!(app.feedback.drain().next().is_none());
        app.check_delivery("new-message", &echo(15, 1, "hello"));
        assert!(!app.outbox.has_work());
        assert_eq!(app.feedback.drain().collect::<Vec<_>>(), [Cue::Sent]);
    }

    #[test]
    fn repeated_history_doesnt_clear_a_second_identical_send_or_play_cues() {
        let (mut app, _rx) = fixture();
        app.submit();
        app.draft = "hello".into();
        app.submit();
        app.outbox.uncertain();
        let history = |id| json!({"channelCode":"blue","messages":[echo(id,1,"hello")["message"]]});
        app.check_delivery("message-history", &history(10));
        app.check_delivery("message-history", &history(10));
        assert_eq!(app.outbox.pending.len(), 1);
        app.check_delivery("message-history", &history(11));
        assert!(!app.outbox.has_work());
        assert!(app.feedback.drain().next().is_none());
    }

    #[test]
    fn uncertain_attachment_returns_only_to_its_own_empty_composer() {
        let (mut app, mut rx) = fixture();
        app.draft.clear();
        let picture = Arc::new(Pending::Edited {
            bytes: Arc::from([72, 73]),
            jpeg: false,
        });
        app.dispatch_post(
            json!({"code":"blue","content":"wire","replyTo":8}),
            "caption".into(),
            Some(picture.clone()),
        );
        let _ = rx.try_recv().unwrap();
        app.restore_post(0);
        assert!(app.files.pending.is_none());
        app.check_delivery("error-msg", &json!("Slow mode"));
        app.active["id"] = json!(171);
        app.restore_post(0);
        assert!(app.files.pending.is_none());
        app.active["id"] = json!(42);
        app.draft = "newer".into();
        app.restore_post(0);
        assert_eq!(app.draft, "newer");
        app.draft.clear();
        app.restore_post(0);
        assert_eq!(app.draft, "caption");
        assert!(app.files.pending.as_ref().unwrap().same_source(&picture));
        assert_eq!(app.nav.reply.unwrap()["id"], 8);
        assert!(!app.outbox.has_work() && rx.try_recv().is_err());
    }

    #[test]
    fn the_wire_body_confirms_a_dm_before_decryption() {
        let (mut app, _rx) = fixture();
        app.active["is_dm"] = json!(1);
        app.active["dm_target"] = json!({"id":32});
        app.dispatch_post(
            json!({"code":"blue","content":"sealed"}),
            "draft".into(),
            None,
        );
        app.check_delivery("new-message", &echo(10, 1, "draft"));
        assert!(app.outbox.has_work());
        app.check_delivery("new-message", &echo(11, 1, "sealed"));
        assert!(!app.outbox.has_work());
    }
}
