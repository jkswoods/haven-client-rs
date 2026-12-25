//! Rating checks for full messages and partial search, reply and pin rows.
//! A missing flag in a summary does not imply the original was unmarked.
use super::*;

pub(crate) fn sensitive(m: &Value) -> bool {
    flag(m, "nsfw") || flag(m, "is_nsfw") || flag(&m["thread"], "nsfw")
}

/// Use the full history row, when available, to check an abbreviated reply.
/// Marks are authoritative. Stale edits, mismatched channels and old partial
/// results without a rating must never start automatic media fetches.
pub(crate) fn verified_excerpt(
    active: &Value,
    messages: &[Value],
    code: &str,
    row: &Value,
) -> bool {
    if sensitive(row)
        || temporary(row)
        || code.is_empty()
        || row["id"].as_i64().is_none_or(|id| id <= 0)
    {
        return false;
    }
    if active["code"] == code {
        if let Some(source) = messages.iter().rev().find(|m| m["id"] == row["id"]) {
            return !sensitive(source)
                && !temporary(source)
                && !flag(source, "_unverified")
                && source["content"] == row["content"]
                && (!source["channel_code"].is_string() || source["channel_code"] == code);
        }
    }
    row["nsfw"] == false || row["nsfw"] == 0
}

pub(crate) fn check_excerpt(active: &Value, messages: &[Value], code: &str, row: &mut Value) {
    if !row.is_object() {
        return;
    }
    let verified = verified_excerpt(active, messages, code, row);
    if !verified
        && active["code"] == code
        && messages
            .iter()
            .rev()
            .any(|m| m["id"] == row["id"] && (sensitive(m) || temporary(m)))
    {
        row["nsfw"] = json!(true);
    }
    row["_unchecked_preview"] = json!(!verified);
}

pub(crate) fn summary(m: &Value) -> String {
    if sensitive(m) {
        return "Sensitive content".into();
    }
    if temporary(m) || dm::protected(m) || flag(m, "_unverified") {
        return "Open the original message".into();
    }
    let text = dm::readable(m);
    if text.contains("/uploads/") {
        "Attachment".into()
    } else {
        crate::rich::excerpt(text)
    }
}

/// A deliberate, text-only peek for partial responses. Never parse markup,
/// activate links, fetch a thumbnail or offer actions on a partial message.
pub(crate) fn peek(ui: &mut eg::Ui, excerpt: &str) {
    let button = w::hand(ui.small_button("Preview text"))
        .on_hover_text("The server omitted the content warning. This may be sensitive.");
    eg::Popup::menu(&button).show(|ui| {
        ui.set_max_width(310.);
        ui.label(eg::RichText::new(excerpt));
    });
}

impl App {
    pub(crate) fn covered(&self, m: &Value) -> bool {
        sensitive(m)
            && (self.prefs.streamer
                || m["id"]
                    .as_i64()
                    .is_none_or(|id| !self.discussions.revealed.contains(&id)))
    }

    pub(super) fn cover_row(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        m: &Value,
        search: bool,
    ) -> Option<Action> {
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(w::glyph(i::EYE_OFF, 16., p.muted));
            let name = preview(s(m, "username"), 32);
            if !name.is_empty() {
                ui.label(bold(name, 13.).color(p.secondary));
            }
            ui.label(
                R::new(time_ui::clock(s(m, "created_at")))
                    .size(12.)
                    .color(p.muted),
            );
            if sensitive(m) {
                ui.label("Sensitive content");
                if !self.prefs.streamer
                    && !flag(m, "_unchecked_preview")
                    && w::hand(ui.button("Show")).clicked()
                {
                    action = Some(Action::ShowContent);
                }
            } else {
                ui.label("Content warning unknown");
                if !self.prefs.streamer {
                    peek(ui, &summary(m));
                }
            }
            if search && w::hand(ui.button("Jump to message")).clicked() {
                action = Some(Action::Jump);
            }
        });
        action
    }

    pub(crate) fn sensitivity_event(&mut self, event: &str, data: &Value) {
        if event != "message-nsfw" {
            return;
        }
        let (Some(id), Some(mark), Some(code)) = (
            data["messageId"].as_i64().filter(|id| *id > 0),
            data["nsfw"].as_bool(),
            data["channelCode"].as_str().filter(|c| !c.is_empty()),
        ) else {
            return;
        };
        if let Some(rows) = self.nav.lookup.as_mut() {
            for row in rows
                .iter_mut()
                .filter(|m| m["channel_code"] == code && m["id"] == id)
            {
                row["nsfw"] = json!(mark);
            }
        }
        if self.active["code"] != code {
            return;
        }
        self.discussions.revealed.remove(&id);
        for row in self
            .messages
            .iter_mut()
            .chain(self.nav.pins.iter_mut().flatten())
        {
            if row["id"] == id {
                row["nsfw"] = json!(mark);
            }
            if row["replyContext"]["id"] == id {
                row["replyContext"]["nsfw"] = json!(mark);
            }
        }
        if mark {
            // A full-size viewer may have been opened before the warning.
            self.media.close_viewers();
            if self.nav.reply.as_ref().is_some_and(|m| m["id"] == id) {
                self.nav.reply = None;
            }
            if self.nav.delete.as_ref().is_some_and(|m| m["id"] == id) {
                self.nav.delete = None;
            }
            if self.nav.edit.as_ref().is_some_and(|(m, _)| m["id"] == id) {
                self.nav.edit = None;
            }
        } else {
            self.media.shared_media_changed();
        }
        self.feed.changed();
    }
}

pub(crate) struct Change {
    request: u64,
    at: std::time::Instant,
}
impl App {
    pub(super) fn can_mark(&self, m: &Value) -> bool {
        if !self.connected
            || self.retry.is_some()
            || self.prefs.streamer
            || self.guest()
            || temporary(m)
            || dm::protected(m)
            || flag(m, "_unverified")
            || s(&self.active, "code").is_empty()
            || !self.identity["id"].as_i64().is_some_and(|id| id > 0)
            || flag(m, "_unchecked_preview")
            || flag(m, "is_system")
            || flag(m, "is_deleted")
            || m["id"].as_i64().is_none_or(|id| id <= 0)
            || self
                .nav
                .rating
                .as_ref()
                .is_some_and(|pending| pending.at.elapsed() < Duration::from_secs(15))
        {
            return false;
        }
        let author = m["user_id"] == self.identity["id"];
        let moderator = self.channel_permission("delete_message");
        if !(moderator
            || author
                && (!sensitive(m) || m["nsfw_by"].is_null() || m["nsfw_by"] == self.identity["id"]))
        {
            return false;
        }
        self.channels
            .iter()
            .any(|c| c["id"] == self.active["id"] && c["code"] == self.active["code"])
            && self.messages.iter().any(|source| {
                source["id"] == m["id"]
                    && source["user_id"] == m["user_id"]
                    && source["content"] == m["content"]
                    && source["nsfw_by"] == m["nsfw_by"]
                    && sensitive(source) == sensitive(m)
                    && !temporary(source)
                    && !dm::protected(source)
            })
    }

    pub(super) fn set_content_warning(&mut self, m: &Value, mark: bool) {
        if mark == sensitive(m) || !self.can_mark(m) {
            return;
        }
        self.nav.rating = Some(Change {
            request: self.request("set-message-nsfw", json!({"messageId":m["id"],"nsfw":mark})),
            at: std::time::Instant::now(),
        });
    }

    pub(crate) fn rating_reply(&mut self, id: u64, data: &Value) -> bool {
        if self
            .nav
            .rating
            .as_ref()
            .is_none_or(|change| change.request != id)
        {
            return false;
        }
        self.nav.rating = None;
        // The channel broadcast is authoritative, including for a moderator
        // changing a warning at the same time as the author.
        if data["success"] != true {
            self.status =
                "Haven declined the content warning change. Check your permissions.".into();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::dialog::harness::Dialog;

    fn fixture() -> App {
        let ch = json!({"id":4,"code":"clubhouse","name":"Clubhouse"});
        App {
            connected: true,
            identity: json!({"id":9,"username":"River"}),
            active: ch.clone(),
            channels: vec![ch],
            messages: vec![
                json!({"id":5,"user_id":9,"username":"River","nsfw":true,"content":"Hidden photo caption"}),
            ],
            ..Default::default()
        }
    }
    fn draw(app: &mut App, ctx: &eg::Context, p: Palette) {
        eg::Area::new("row".into())
            .fixed_pos(eg::Pos2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(ctx.content_rect().width() - 40.);
                let m = app.messages[0].clone();
                if let Some(a) = app.row(ui, p, Layout::Standard, &m, false, Some("19:35")).0 {
                    app.action(ctx, m, a);
                }
            });
    }
    #[test]
    fn a_live_warning_recloses_its_row_at_both_widths() {
        for size in [eg::vec2(520., 480.), eg::vec2(1100., 680.)] {
            let mut ui = Dialog::new(fixture(), size, draw);
            assert!(!ui.visible("Hidden photo caption"));
            ui.click("Show");
            assert!(ui.visible("Hidden photo caption"));
            ui.click("Hide sensitive content");
            assert!(!ui.visible("Hidden photo caption"));
            ui.click("Show");
            let app = &mut ui.item;
            app.nav.pins = Some(app.messages.clone());
            app.nav.reply = Some(app.messages[0].clone());
            app.packet(
                "message-nsfw",
                &json!({"channelCode":"wrong","messageId":5,"nsfw":true}),
            );
            assert!(ui.visible("Hidden photo caption"));
            ui.item.packet(
                "message-nsfw",
                &json!({"channelCode":"clubhouse","messageId":5,"nsfw":true}),
            );
            assert!(!ui.visible("Hidden photo caption") && ui.item.nav.reply.is_none());
            ui.item.prefs.streamer = true;
            assert!(!ui.visible("Show"));
        }
    }
    #[test]
    fn older_search_pin_and_reply_previews_use_explicit_or_matching_history_ratings() {
        let mut app = fixture();
        let hit = json!({"id":5,"content":"Hidden photo caption"});
        let verified = |app: &App, code| verified_excerpt(&app.active, &app.messages, code, &hit);
        assert!(!verified(&app, "clubhouse"));
        app.nav.pins = Some(vec![]);
        app.packet(
            "pinned-messages",
            &json!({"channelCode":"clubhouse","pins":[hit,{"id":6,"content":"Older"}]}),
        );
        let pins = app.nav.pins.as_ref().unwrap();
        assert!(sensitive(&pins[0]) && flag(&pins[1], "_unchecked_preview"));
        app.packet(
            "message-nsfw",
            &json!({"channelCode":"clubhouse","messageId":5,"nsfw":false}),
        );
        assert!(verified(&app, "clubhouse"));
        assert!(!verified(&app, "other"));
        app.messages[0]["content"] = json!("Edited");
        assert!(!verified(&app, "clubhouse"));
        assert!(sensitive(&json!({"thread":{"nsfw":true}})));
        app.packet(
            "message-history",
            &json!({"channelCode":"clubhouse","messages":[hit]}),
        );
        assert!(!flag(&app.messages[0], "_unchecked_preview"));
    }
    #[test]
    fn changing_a_warning_needs_live_authorship_or_moderation_and_server_confirmation() {
        let mut app = fixture();
        let (tx, mut rx) = crate::protocol::commands();
        app.tx = Some(tx);
        let m = app.messages[0].clone();
        assert!(app.can_mark(&m));
        app.identity["id"] = json!(7);
        app.set_content_warning(&m, false);
        assert!(rx.try_recv().is_err());
        app.identity["id"] = json!(9);
        app.set_content_warning(&m, false);
        let (_, sent) = rx.try_recv().unwrap();
        assert_eq!(sent[1], "set-message-nsfw");
        assert_eq!(sent[2], json!({"messageId":5,"nsfw":false}));
        assert!(!app.can_mark(&m));
        assert!(app.rating_reply(sent[0].as_u64().unwrap(), &json!({"error":"unchanged"})));
        assert!(sensitive(&app.messages[0]));
        app.messages[0]["nsfw_by"] = json!(7);
        assert!(!app.can_mark(&app.messages[0]));
    }
    #[test]
    #[ignore = "posts and changes a test message's content warning on a disposable clubhouse channel"]
    fn content_warning_round_trip() {
        use crate::loopback::{feature_room, until};
        let mut owner = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
        let mut reader = feature_room("HAVEN_TEST_SECOND", "clubhouse");
        let title = format!("Sensitive example {}", std::process::id());
        owner.draft = title.clone();
        owner.submit();
        for app in [&mut owner, &mut reader] {
            until(app, "Test post", |a| {
                a.messages.iter().any(|m| m["content"] == title)
            });
        }
        let source = |app: &App| {
            app.messages
                .iter()
                .find(|m| m["content"] == title)
                .cloned()
                .unwrap()
        };
        for mark in [true, false] {
            let m = source(&owner);
            owner.set_content_warning(&m, mark);
            assert!(owner.nav.rating.is_some());
            until(&mut owner, "Author confirmation", |a| {
                a.nav.rating.is_none() && sensitive(&source(a)) == mark
            });
            until(&mut reader, "New rating", |a| a.covered(&source(a)) == mark);
        }
    }
}
