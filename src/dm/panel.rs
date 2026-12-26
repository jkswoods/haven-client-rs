//! A movable excerpt of the current one-to-one DM. No separate subscription,
//! read cursor or preview loader. Switching rooms transfers the shared draft
//! through Nav just as it does for the main composer.
use super::{incoming, reveal, Cipher};
use crate::{
    chat::preview,
    eg, flag, s,
    theme::{bold, Palette},
    title,
    widgets::{hand, EditMenu as _},
    App,
};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

struct Line {
    id: i64,
    mine: bool,
    body: Zeroizing<String>,
}

#[derive(PartialEq)]
struct Contact {
    room: i64,
    own: i64,
    peer: i64,
    key: [u8; 32],
}
pub(crate) struct Floating {
    code: String,
    contact: Contact,
    lines: Vec<Line>,
    pending: Option<(Instant, Zeroizing<String>)>,
    error: Option<&'static str>,
}

impl Contact {
    fn new(app: &App, ch: &Value) -> Option<Self> {
        let target = &ch["dm_target"];
        let own = app.identity["id"].as_i64().filter(|v| *v > 0)?;
        let peer = target["id"].as_i64().filter(|v| *v > 0 && *v != own)?;
        if !app.connected
            || app.tx.is_none()
            || app.retry.is_some()
            || app.prefs.streamer
            || app.sharing_display()
            || !flag(ch, "is_dm")
            || flag(ch, "is_group")
            || flag(ch, "is_nsfw")
            || s(ch, "code").is_empty()
            || [
                "is_bot",
                "isBot",
                "bot_account",
                "botAccount",
                "blocked",
                "is_blocked",
                "is_guest",
                "isGuest",
            ]
            .iter()
            .any(|k| flag(target, k))
        {
            return None;
        }
        Some(Self {
            room: ch["id"].as_i64().filter(|v| *v > 0)?,
            own,
            peer,
            key: app.dm.cipher(ch)?.id(),
        })
    }
}
impl Floating {
    fn room<'a>(&self, app: &'a App) -> Option<&'a Value> {
        let ch = app.channels.iter().find(|c| c["code"] == self.code)?;
        (Contact::new(app, ch)? == self.contact).then_some(ch)
    }
    fn opened(&self, m: &Value) -> Option<Line> {
        if !flag(m, "_opened") || !crate::inbox::valid(m) || m["_bot_parts"].is_array() {
            return None;
        }
        let sender = m["user_id"].as_i64()?;
        if sender != self.contact.own && sender != self.contact.peer {
            return None;
        }
        let body = super::readable(m);
        let text = if body.contains("/uploads/") {
            "Attachment".into()
        } else {
            crate::rich::excerpt(body)
        };
        (!text.trim().is_empty()).then(|| Line {
            id: m["id"].as_i64().unwrap(),
            mine: sender == self.contact.own,
            body: Zeroizing::new(text),
        })
    }
    fn receive(&mut self, key: &Cipher, event: &str, data: &Value) {
        match event {
            "new-message" => {
                let mut m = data["message"].clone();
                incoming(&mut m, false);
                if crate::messages::temporary(&m) || crate::messages::sensitive(&m) {
                    return;
                }
                reveal(&mut m, key);
                if let Some(line) = self.opened(&m) {
                    if !self.lines.iter().any(|l| l.id == line.id) {
                        self.lines.push(line);
                        if self.lines.len() > 30 {
                            self.lines.remove(0);
                        }
                    }
                }
            }
            "message-edited" => {
                if let Some(i) = self.lines.iter().position(|l| l.id == data["messageId"]) {
                    let line = self.lines.remove(i);
                    let sender = if line.mine {
                        self.contact.own
                    } else {
                        self.contact.peer
                    };
                    let mut m = json!({"user_id":sender,"id":line.id,"content":data["content"],"nsfw":data["nsfw"]});
                    reveal(&mut m, key);
                    if let Some(new) = self.opened(&m) {
                        self.lines.insert(i, new);
                    }
                }
            }
            "message-burned" | "message-burning" | "message-deleted" | "message-nsfw" => {
                self.lines
                    .retain(|l| l.id != data["messageId"] && l.id != data["id"]);
            }
            "messages-moved" | "messages-deleted" => {
                if let Some(ids) = data["messageIds"].as_array() {
                    self.lines.retain(|l| !ids.iter().any(|id| *id == l.id));
                }
            }
            _ => {}
        }
    }
    fn allows_reply(&self, app: &App, ch: &Value) -> bool {
        app.active["code"] != self.code
            && !flag(ch, "read_only")
            && ch["text_enabled"] != 0
            && ch["text_enabled"] != false
            && !app.files.attachments.contains_key(&self.code)
            && !app.options.has_saved_delivery(&self.code)
    }
    fn send(&self, app: &mut App) -> super::Result<()> {
        let ch = self
            .room(app)
            .filter(|ch| self.allows_reply(app, ch))
            .ok_or("Open this chat to review your draft.")?;
        let text = app
            .nav
            .drafts
            .get(&self.code)
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .ok_or("Type a reply.")?;
        if text.starts_with('/')
            || text.starts_with("::")
            || text
                .get(..7)
                .is_some_and(|s| s.eq_ignore_ascii_case("@silent"))
            || text.chars().count() > 2000
        {
            return Err("Open the chat to send this draft.");
        }
        let mut body = json!({"code":self.code, "content":text});
        app.protect_in(ch, &mut body)?;
        app.dispatch_to(
            body,
            text.to_owned(),
            None,
            Some(self.contact.room),
            Some(self.contact.peer),
            self.lines.last().map(|l| l.id),
        );
        app.nav.drafts.remove(&self.code);
        Ok(())
    }
    fn editor(&mut self, ui: &mut eg::Ui, app: &mut App) {
        let now = Instant::now();
        let mut send = false;
        if let Some((due, draft)) = &self.pending {
            let remaining = due.saturating_duration_since(now);
            let same = app.nav.drafts.get(&self.code) == Some(&**draft);
            let mut undo = false;
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Sending in {}s",
                    remaining.as_millis().div_ceil(1000)
                ));
                undo = hand(ui.button("Undo")).clicked();
                send = hand(ui.button("Send now")).clicked();
            });
            if !same || undo || send || remaining.is_zero() {
                self.pending = None;
                send = same && !undo;
            } else {
                ui.ctx()
                    .request_repaint_after(remaining.min(Duration::from_secs(1)));
            }
        } else {
            let draft = app.nav.drafts.entry(self.code.clone()).or_default();
            ui.horizontal(|ui| {
                let id = ui.id().with("direct-reply");
                let enter = ui.memory(|m| m.has_focus(id))
                    && ui.input_mut(|i| i.consume_key(eg::Modifiers::NONE, eg::Key::Enter));
                let field = ui.edit(
                    eg::TextEdit::singleline(draft)
                        .id(id)
                        .hint_text("Encrypted reply")
                        .desired_width((ui.available_width() - 62.).max(70.)),
                );
                if field.changed() {
                    self.error = None;
                }
                let ready = !draft.trim().is_empty();
                let clicked = hand(ui.add_enabled(ready, eg::Button::new("Send"))).clicked();
                if ready && (enter || clicked) {
                    field.request_focus();
                    if app.prefs.undo_seconds == 0 {
                        send = true;
                    } else {
                        self.pending = Some((
                            now + Duration::from_secs(u64::from(app.prefs.undo_seconds)),
                            Zeroizing::new(draft.clone()),
                        ));
                        ui.ctx().request_repaint();
                    }
                }
            });
        }
        if send {
            self.error = self.send(app).err();
        }
    }
}

impl App {
    pub(crate) fn can_float(&self, ch: &Value) -> bool {
        ch["code"] == self.active["code"]
            && !self.nav.loading
            && !self.nav.current_slice
            && Contact::new(self, ch).is_some_and(|c| Contact::new(self, &self.active) == Some(c))
    }
    pub(crate) fn float_dm(&mut self) {
        let Some(ch) = self.channels.iter().find(|c| self.can_float(c)) else {
            return;
        };
        let Some(contact) = Contact::new(self, ch) else {
            return;
        };
        let mut panel = Floating {
            code: s(ch, "code").into(),
            contact,
            lines: vec![],
            pending: None,
            error: None,
        };
        panel.lines = self
            .messages
            .iter()
            .rev()
            .filter_map(|m| panel.opened(m))
            .take(30)
            .collect();
        panel.lines.reverse();
        self.floating_dm = Some(panel);
    }
    pub(crate) fn floating_event(&mut self, event: &str, data: &Value) {
        if !self
            .floating_dm
            .as_ref()
            .is_some_and(|f| f.code == data["channelCode"])
        {
            return;
        }
        let Some(mut panel) = self.floating_dm.take() else {
            return;
        };
        let Some(key) = panel.room(self).and_then(|c| self.dm.cipher(c)) else {
            return;
        };
        panel.receive(key, event, data);
        self.floating_dm = Some(panel);
    }
    pub(crate) fn show_floating_dm(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(mut panel) = self.floating_dm.take() else {
            return;
        };
        let Some(ch) = panel.room(self) else { return };
        let peer = preview(&title(ch), 32);
        let here = self.active["code"] == panel.code;
        let can_reply = panel.allows_reply(self, ch);
        if !can_reply {
            panel.pending = None;
        }
        let max = (ctx.content_rect().size() - eg::vec2(50., 92.)).max(eg::vec2(208., 166.));
        let mut open = true;
        let mut dock = false;
        eg::Window::new(format!("Private · {peer}"))
            .id(eg::Id::new((
                "direct-popout",
                self.session_id,
                &panel.code,
                panel.contact.peer,
            )))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .max_size(max)
            .min_size(max.min(eg::vec2(260., 174.)))
            .default_size(max.min(eg::vec2(332., 322.)))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    dock = hand(ui.button(if here { "Dock" } else { "Open chat" })).clicked();
                    ui.colored_label(
                        p.muted,
                        if here {
                            "Switch rooms to reply here"
                        } else {
                            "Keeps messages unread"
                        },
                    );
                });
                if let Some(error) = panel.error {
                    ui.colored_label(p.danger, error);
                }
                let height = (ui.available_height() - 36.).max(62.);
                eg::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .max_height(height)
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width());
                        if panel.lines.is_empty() {
                            ui.colored_label(p.muted, "New encrypted messages will appear here.");
                        }
                        for line in &panel.lines {
                            ui.label(
                                bold(if line.mine { "You" } else { peer.as_str() }, 12.)
                                    .color(if line.mine { p.muted } else { p.accent }),
                            );
                            ui.add(eg::Label::new(line.body.as_str()).wrap());
                        }
                    });
                if can_reply && !dock {
                    panel.editor(ui, self);
                } else if !here {
                    ui.colored_label(p.muted, "Open the chat to review this conversation.");
                }
            });
        if dock {
            if let Some(ch) = panel.room(self).filter(|_| !here) {
                self.select(ch.clone());
            }
        } else if open {
            self.floating_dm = Some(panel);
        }
    }
}
