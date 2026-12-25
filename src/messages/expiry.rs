use super::*;
use time::OffsetDateTime as Stamp;

fn burn(m: &Value) -> Option<u64> {
    m["burn_seconds"].as_u64().filter(|&s| s > 0 && s <= 300)
}
pub(crate) fn hidden(m: &Value, own: &Value) -> bool {
    burn(m).is_some() && m["user_id"] != *own && !m["burning_started_at"].is_string()
}
pub(crate) fn temporary(m: &Value) -> bool {
    flag(m, "ephemeral") || burn(m).is_some() || m["destruct_at"].is_string()
}
fn deadline(m: &Value) -> Option<i64> {
    if let Some(t) = m["destruct_at"].as_str().and_then(time_ui::date) {
        return Some(t.unix_timestamp_nanos().div_euclid(1_000_000) as i64);
    }
    let seconds = burn(m)?;
    let start = time_ui::date(s(m, "burning_started_at"))?;
    Some((start.unix_timestamp_nanos() / 1_000_000) as i64 + seconds as i64 * 1000)
}
fn millis() -> i64 {
    (Stamp::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}
impl App {
    pub(super) fn marker(&self, ui: &mut eg::Ui, p: Palette, m: &Value) {
        if !temporary(m) && !flag(m, "silent") && !m["highlight"].is_object() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            if flag(m, "ephemeral") {
                ui.label(bold("Only visible to you", 12.).color(p.accent));
            }
            if m["highlight"].is_object() {
                ui.label(w::glyph(i::BADGE_CHECK, 15., p.accent));
                ui.label(bold("Official", 12.).color(p.accent));
            }
            if flag(m, "silent") {
                ui.label(w::glyph(i::BELL_OFF, 14., p.muted))
                    .on_hover_text("Sent silently");
            }
            if let Some(end) = deadline(m) {
                let left = ((end - millis()).max(0) + 999) / 1000;
                let text = if left > 3600 {
                    format!("{}h {}m", left / 3600, left / 60 % 60)
                } else {
                    format!("{}:{:02}", left / 60, left % 60)
                };
                ui.label(w::glyph(i::TIMER, 14., p.secondary));
                ui.label(
                    R::new(format!("Disappears in {text}"))
                        .size(12.)
                        .color(p.secondary),
                );
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            } else if let Some(sec) = burn(m) {
                ui.label(w::glyph(i::TIMER, 14., p.secondary));
                ui.label(
                    R::new(format!("{sec}s after opening"))
                        .size(12.)
                        .color(p.secondary),
                );
            }
        });
    }
    // Adding an ordinary message needs no timestamp parsing or history scan.
    pub(crate) fn note_deadline(&mut self, m: &Value) {
        if let Some(end) = deadline(m) {
            self.nav.expire_at = Some(self.nav.expire_at.map_or(end, |due| due.min(end)));
        }
    }
    pub(crate) fn expire_messages(&mut self, ctx: &eg::Context) {
        let Some(due) = self.nav.expire_at else {
            return;
        };
        let now = millis();
        if due > now {
            ctx.request_repaint_after(Duration::from_millis((due - now) as u64));
            return;
        }
        let mut expired = std::collections::HashSet::new();
        let mut earliest = None::<i64>;
        for m in self
            .messages
            .iter()
            .chain(self.nav.pins.iter().flatten())
            .chain(self.nav.lookup.iter().flatten())
        {
            if let (Some(end), Some(id)) = (deadline(m), m["id"].as_i64()) {
                if end <= now {
                    expired.insert(id);
                } else {
                    earliest = Some(earliest.map_or(end, |before| before.min(end)));
                }
            }
        }
        if !expired.is_empty() {
            self.purge_messages(|id| expired.contains(&id));
            self.feed.changed();
        }
        self.nav.expire_at = earliest;
        if let Some(end) = earliest {
            ctx.request_repaint_after(Duration::from_millis((end - now) as u64));
        }
    }
    pub(crate) fn remove_message(&mut self, id: &Value) {
        if let Some(removed) = id.as_i64() {
            self.purge_messages(|id| id == removed);
        }
    }
    pub(super) fn purge_messages(&mut self, removed: impl Fn(i64) -> bool) {
        self.nav.motion.forget(&removed);
        let hit = |value: &Value| value.as_i64().is_some_and(&removed);
        let gone = |m: &Value| hit(&m["id"]);
        // Batch simultaneous expirations. Each collection is compacted once,
        // and quoted text, moderation controls and audio disappear with it.
        let mut close_viewer = false;
        for list in std::iter::once(&mut self.messages)
            .chain(self.nav.pins.iter_mut())
            .chain(self.nav.lookup.iter_mut())
        {
            list.retain_mut(|m| {
                if gone(m) {
                    close_viewer |= temporary(m);
                    return false;
                }
                if hit(&m["replyContext"]["id"]) || hit(&m["reply_to"]) {
                    m["replyContext"] = Value::Null;
                    m["reply_to"] = Value::Null;
                }
                true
            });
        }
        self.media.shared_media_changed();
        if close_viewer {
            self.media.viewer = None;
        }
        if self.nav.reply.as_ref().is_some_and(gone) {
            self.nav.reply = None;
        }
        if self.nav.edit.as_ref().is_some_and(|(m, _)| gone(m)) {
            self.nav.edit = None;
        }
        if self.nav.delete.as_ref().is_some_and(gone) {
            self.nav.delete = None;
        }
        if self
            .player
            .active
            .as_ref()
            .is_some_and(|p| matches!(p.key,crate::notes::Key::Message(id,_) if removed(id)))
        {
            self.player.stop();
        }
        self.addons.dirty = true;
    }
    pub(crate) fn apply_message_state(&mut self, event: &str, data: &Value) {
        let id = &data["messageId"];
        if !id.is_i64() {
            return;
        }
        // Each view holds at most one copy. Most events target recent posts.
        for m in std::iter::once(&mut self.messages)
            .chain(self.nav.lookup.iter_mut())
            .chain(self.nav.pins.iter_mut())
            .filter_map(|rows| rows.iter_mut().rfind(|m| m["id"] == *id))
        {
            match event {
                "message-burning"
                    if burn(m).is_some()
                        && time_ui::date(s(data, "burningStartedAt")).is_some() =>
                {
                    m["burning_started_at"] = data["burningStartedAt"].clone();
                    self.dm.dirty = true;
                    self.nav.expire_at = Some(0);
                }
                "poll-updated" if m["poll"].is_object() && data["votes"].is_object() => {
                    m["poll"]["votes"] = data["votes"].clone();
                    m["poll"]["totalVotes"] = data["totalVotes"].clone();
                }
                "reactions-updated" => m["reactions"] = data["reactions"].clone(),
                "message-highlighted" => m["highlight"] = data["highlight"].clone(),
                _ => {}
            }
        }
        // Votes and reactions leave grouping, clocks and search matches intact.
        // Visible rows are measured on every draw, including the first/last chip.
        if matches!(event, "message-burning" | "message-highlighted") {
            self.feed.changed();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn burn_stays_hidden_until_server_starts_it_and_clears_all_views() {
        let mut app = App {
            identity: json!({"id":2}),
            active: json!({"code":"room","is_dm":1}),
            ..Default::default()
        };
        let pending = json!({"id":7,"user_id":5,"burn_seconds":30,"content":"locked"});
        app.messages.push(pending.clone());
        app.nav.lookup = Some(vec![pending.clone()]);
        app.nav.pins = Some(vec![pending.clone()]);
        assert!(hidden(&pending, &json!(2)));
        assert!(!hidden(&pending, &json!(5)));
        let event = json!({"channelCode":"another","messageId":7,"burningStartedAt":"2020-01-01T00:00:00Z"});
        app.packet("message-burning", &event);
        assert!(hidden(&app.messages[0], &json!(2)));
        let mut event = event;
        event["channelCode"] = json!("room");
        app.packet("message-burning", &event);
        assert!(!hidden(&app.messages[0], &json!(2)));
        app.expire_messages(&eg::Context::default());
        assert!(
            app.messages.is_empty()
                && app.nav.lookup.unwrap().is_empty()
                && app.nav.pins.unwrap().is_empty()
        );
    }

    #[test]
    fn purge_many_expired_posts_in_one_pass_and_preserve_the_next_deadline() {
        let mut app = App::default();
        for id in 0..1200 {
            app.messages
                .push(json!({"id":id,"destruct_at":"2021-01-01 00:00:00"}));
        }
        let later = json!({"id":1201,"destruct_at":"2099-11-01T03:04:05Z","reply_to":50,"replyContext":{"id":50,"content":"old"}});
        app.messages.push(later.clone());
        app.nav.reply = Some(app.messages[0].clone());
        app.nav.lookup = Some(app.messages.clone());
        app.nav.pins = Some(app.messages.clone());
        app.note_deadline(&later);
        assert_eq!(app.nav.expire_at, deadline(&later));
        app.note_deadline(&json!({"id":12,"destruct_at":"2021-01-01 00:00:00"}));
        app.expire_messages(&eg::Context::default());
        for list in [
            &app.messages,
            app.nav.pins.as_ref().unwrap(),
            app.nav.lookup.as_ref().unwrap(),
        ] {
            assert_eq!(list.len(), 1);
            assert_eq!(list[0]["id"], 1201);
            assert!(list[0]["replyContext"].is_null() && list[0]["reply_to"].is_null());
        }
        assert_eq!(app.nav.expire_at, deadline(&later));
        assert!(app.nav.reply.is_none());
    }
}
