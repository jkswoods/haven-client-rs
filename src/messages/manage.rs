//! Selection holds ids only. Rebuild the candidate set from live messages,
//! channel access and current permissions again when the person confirms.
use super::*;
use std::{collections::BTreeSet, time::Instant};
const LIMIT: usize = 200;
#[derive(Default)]
pub(crate) struct Selection {
    code: String,
    ids: BTreeSet<i64>,
    parent: Option<i64>,
    open: bool,
    pick: Option<Operation>,
    filter: String,
    waiting: Option<(u64, Instant)>,
    error: String,
}
#[derive(Clone, PartialEq, Eq)]
enum Operation {
    Move(String, i64),
    Thread(i64),
    Unthread(i64),
    Delete,
    Archive(bool),
}
impl Operation {
    fn label(&self) -> &'static str {
        match self {
            Self::Move(..) => "Move messages",
            Self::Thread(_) => "Move into thread",
            Self::Unthread(_) => "Return to channel",
            Self::Delete => "Delete permanently",
            Self::Archive(true) => "Archive message",
            Self::Archive(false) => "Remove from archive",
        }
    }
    fn command(&self, selection: &Selection) -> (&'static str, Value) {
        let ids = &selection.ids;
        let code = &selection.code;
        match self {
            Self::Move(to, _) => (
                "move-messages",
                json!({"messageIds":ids,"fromChannel":code,"toChannel":to}),
            ),
            Self::Thread(root) => (
                "move-messages-to-thread",
                json!({"messageIds":ids,"code":code,"rootId":root}),
            ),
            Self::Unthread(parent) => (
                "move-messages-out-of-thread",
                json!({"messageIds":ids,"parentId":parent}),
            ),
            Self::Delete => ("delete-messages", json!({"code":code,"messageIds":ids})),
            Self::Archive(on) => (
                if *on {
                    "archive-message"
                } else {
                    "unarchive-message"
                },
                json!({"messageId":ids.first()}),
            ),
        }
    }
}
fn regular(ch: &Value) -> bool {
    ![
        "is_forum",
        "is_calendar",
        "is_dm",
        "is_group",
        "encrypted",
        "e2e_enabled",
    ]
    .iter()
    .any(|k| flag(ch, k))
}
fn available(m: &Value) -> bool {
    crate::inbox::valid(m) && !flag(m, "is_system") && !flag(m, "is_deleted")
}
impl App {
    fn manage_here(&self) -> bool {
        self.connected
            && self.retry.is_none()
            && !self.prefs.streamer
            && !self.guest()
            && self.identity["id"].is_i64()
            && self.access_rights.id > 0
            && self.identity["id"] == self.access_rights.id
            && regular(&self.active)
            && (!flag(&self.active, "is_nsfw") || self.nav.nsfw)
            && self.channels.iter().any(|c| {
                c["code"] == self.active["code"] && c["id"] == self.active["id"] && regular(c)
            })
    }
    pub(super) fn selectable_message(&self, m: &Value) -> bool {
        available(m)
            && self.manage_here()
            && ["delete_message", "move_messages", "archive_messages"]
                .iter()
                .any(|k| self.channel_permission(k))
    }
    pub(crate) fn can_unthread(&self, m: &Value) -> bool {
        available(m) && self.manage_here() && self.channel_permission("move_messages")
    }
    pub(crate) fn choose_reply(&mut self, parent: i64, m: &Value) {
        if !self.can_unthread(m) || self.selection.waiting.is_some() {
            return;
        }
        let Some(id) = m["id"].as_i64() else { return };
        self.selection = Selection {
            code: s(&self.active, "code").into(),
            ids: BTreeSet::from([id]),
            parent: Some(parent),
            open: true,
            pick: Some(Operation::Unthread(parent)),
            ..Default::default()
        };
    }
    pub(super) fn selected(&self, id: Option<i64>) -> bool {
        !self.selection.ids.is_empty()
            && id.is_some_and(|id| self.selection.ids.contains(&id))
            && self.active["code"] == self.selection.code
    }
    pub(super) fn selecting(&self) -> bool {
        !self.selection.ids.is_empty() && self.selection.waiting.is_none()
    }
    pub(super) fn choose_message(&mut self, m: &Value) {
        if !self.selectable_message(m)
            || self.selection.waiting.is_some()
            || self.selection.parent.is_some()
        {
            return;
        }
        let Some(id) = m["id"]
            .as_i64()
            .filter(|id| self.messages.iter().any(|v| v["id"] == *id && available(v)))
        else {
            return;
        };
        let state = &mut self.selection;
        if self.active["code"] != state.code {
            *state = Selection {
                code: s(&self.active, "code").to_owned(),
                ..Default::default()
            };
        }
        state.pick = None;
        state.error.clear();
        if !state.ids.remove(&id) {
            if state.ids.len() < LIMIT {
                state.ids.insert(id);
            } else {
                self.status = format!("Select up to {LIMIT} messages.");
            }
        }
    }
    pub(crate) fn management_event(&mut self, event: &str, v: &Value) {
        if v["channelCode"] != self.active["code"]
            || !v["channelCode"].is_string()
            || !regular(&self.active)
        {
            return;
        }
        match event {
            "messages-moved" => {
                let ids: BTreeSet<_> = v["messageIds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(500)
                    .filter_map(Value::as_i64)
                    .filter(|id| *id > 0)
                    .collect();
                if ids.is_empty() {
                    return;
                }
                self.purge_messages(|n| ids.contains(&n));
                if self.selection.waiting.is_none() {
                    self.selection.ids.retain(|id| !ids.contains(id));
                }
            }
            "messages-received" | "messages-unthreaded" => {
                self.nav.arrived = v["messageIds"]
                    .as_array()
                    .and_then(|ids| ids.first())
                    .and_then(Value::as_i64)
                    .filter(|id| *id > 0);
            }
            "message-archived" | "message-unarchived" if v["messageId"].is_i64() => {
                for row in self
                    .messages
                    .iter_mut()
                    .chain(self.nav.pins.iter_mut().flatten())
                    .filter(|m| m["id"] == v["messageId"])
                {
                    row["is_archived"] = json!(event == "message-archived");
                    if event == "message-archived" {
                        row["destruct_at"] = Value::Null;
                    }
                }
                self.feed.changed();
            }
            _ => {}
        }
    }
    pub(super) fn selection_bar(&mut self, ui: &mut eg::Ui, p: Palette) {
        if let Some(id) = self
            .nav
            .arrived
            .filter(|_| !self.prefs.streamer && self.retry.is_none())
        {
            ui.horizontal(|ui| {
                if w::hand(ui.button("Show messages moved here")).clicked() {
                    self.nav.arrived = None;
                    self.history(None, Some(id));
                }
                if w::tool(ui, p, i::X, "Dismiss", false).clicked() {
                    self.nav.arrived = None;
                }
            });
        }
        if self.selection.ids.is_empty() {
            return;
        }
        if self.selection.code != self.active["code"] || !self.manage_here() {
            self.selection = Default::default();
            return;
        }
        if let Some((_, at)) = self.selection.waiting {
            if at.elapsed() > Duration::from_secs(12) {
                self.status =
                    "Couldn’t confirm the action. Check the channel before trying again.".into();
                self.selection = Default::default();
            } else {
                ui.ctx().request_repaint_after(Duration::from_secs(1));
                ui.label("Waiting for Haven…");
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(bold(format!("{} selected", self.selection.ids.len()), 14.).color(p.accent));
            if w::hand(ui.button("Review selection")).clicked() {
                self.selection.open = true;
            }
            if w::hand(ui.button("Clear")).clicked() {
                self.selection = Default::default();
            }
        });
    }
    pub(crate) fn management_result(&mut self, id: u64, v: &Value) -> bool {
        if !self.selection.waiting.is_some_and(|(key, _)| key == id) {
            return false;
        }
        let mut state = std::mem::take(&mut self.selection);
        if !self.manage_here() || self.active["code"] != state.code {
            return true;
        }
        if v["success"] != true {
            state.waiting = None;
            state.pick = None;
            state.error = preview(
                v["error"]
                    .as_str()
                    .unwrap_or("Haven did not confirm this action."),
                160,
            );
            if state.parent.is_none() {
                state.open = true;
                self.selection = state;
            } else {
                self.status = state.error;
            }
        } else {
            let kept = v["kept"].as_u64().unwrap_or(0);
            let skipped = v["skipped"].as_u64().unwrap_or(0);
            let count = v["deleted"]
                .as_u64()
                .or_else(|| v["moved"].as_u64())
                .unwrap_or(0);
            if kept > 0 || skipped > 0 || count < state.ids.len() as u64 {
                self.status = format!(
                    "Haven changed {count} messages. Check any protected or skipped posts."
                );
            }
        }
        true
    }
    pub(super) fn manage_selection(&mut self, ctx: &eg::Context, p: Palette) {
        if !self.selection.open {
            return;
        }
        let mut state = std::mem::take(&mut self.selection);
        if !self.manage_here() || state.code != self.active["code"] {
            return;
        }
        let mut close = false;
        let mut send = false;
        let width = (ctx.content_rect().width() - 80.).clamp(255., 480.);
        let modal = w::dialog::modal(ctx, eg::Id::new(("manage-messages", self.session_id)), p)
            .frame(w::panel(p).inner_margin(17))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.label(bold(
                        format!(
                            "{} · {} selected",
                            preview(&title(&self.active), 26),
                            state.ids.len()
                        ),
                        17.,
                    ));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::tool(ui, p, i::X, "Close", false).clicked();
                    });
                });
                ui.separator();
                let h = (ctx.content_rect().height() - 183.).clamp(110., 380.);
                if !state.error.is_empty() {
                    ui.colored_label(p.danger, &state.error);
                }
                if let Some(action) = &state.pick {
                    let enabled = state.allowed(self, action);
                    let button = action.label();
                    if let Some(reason) = state.explain(self, action).filter(|_| enabled) {
                        ui.label(reason);
                    } else {
                        ui.colored_label(
                            p.danger,
                            "The selection or your permissions changed. Review the channel again.",
                        );
                    }
                    ui.add_space(8.);
                    ui.horizontal_wrapped(|ui| {
                        let back = w::hand(ui.button("Back")).clicked();
                        send = w::hand(ui.add_enabled(enabled, eg::Button::new(button))).clicked();
                        if back {
                            if state.parent.is_some() {
                                close = true;
                            } else {
                                state.pick = None;
                            }
                        }
                    });
                } else {
                    eg::ScrollArea::vertical().max_height(h).show(ui, |ui| {
                        ui.set_width(width - 11.);
                        state.choose(ui, p, self);
                    });
                }
            });
        if send {
            state.issue(self);
        }
        if close || modal.should_close() {
            if state.parent.is_some() && state.waiting.is_none() {
                return;
            }
            state.open = false;
            state.pick = None;
        }
        self.selection = state;
    }
}
impl Selection {
    fn target<'a>(&self, app: &'a App, code: &str, id: i64) -> Option<&'a Value> {
        app.channels.iter().find(|c| {
            id > 0
                && c["id"] == id
                && c["code"] == code
                && code != self.code
                && regular(c)
                && (!flag(c, "read_only")
                    || app.access_rights.owner
                    || flag(c, "canOverrideReadOnly"))
                && crate::chat::public_channel(c, &app.channels)
                && crate::chat::public_channel(&app.active, &app.channels)
        })
    }
    fn root<'a>(&self, app: &'a App, id: i64) -> Option<&'a Value> {
        app.messages.iter().find(|m| {
            m["id"] == id && !self.ids.contains(&id) && available(m) && !flag(m, "thread_locked")
        })
    }
    fn allowed(&self, app: &App, action: &Operation) -> bool {
        if self.waiting.is_some()
            || self.ids.is_empty()
            || self.ids.len() > LIMIT
            || self.code != app.active["code"]
            || !app.manage_here()
        {
            return false;
        }
        if let Operation::Unthread(parent) = action {
            return self.parent == Some(*parent)
                && app.channel_permission("move_messages")
                && self.ids.iter().all(|id| app.movable_reply(*parent, *id));
        }
        if self.parent.is_some() {
            return false;
        }
        let rows: Vec<_> = app
            .messages
            .iter()
            .filter(|m| m["id"].as_i64().is_some_and(|id| self.ids.contains(&id)) && available(m))
            .collect();
        if rows.len() != self.ids.len() {
            return false;
        }
        match action {
            Operation::Delete => {
                app.channel_permission("delete_message")
                    && rows.iter().all(|v| !flag(v, "is_archived"))
            }
            Operation::Archive(on) => {
                app.channel_permission("archive_messages")
                    && rows.len() == 1
                    && flag(rows[0], "is_archived") != *on
            }
            Operation::Move(code, id) => {
                app.channel_permission("move_messages") && self.target(app, code, *id).is_some()
            }
            Operation::Thread(id) => {
                app.channel_permission("move_messages") && self.root(app, *id).is_some()
            }
            Operation::Unthread(_) => false,
        }
    }
    fn issue(&mut self, app: &App) {
        let Some(action) = &self.pick else {
            return;
        };
        if !self.allowed(app, action) || app.tx.is_none() {
            self.error = "Recheck the selection and permissions.".into();
            return;
        }
        let (event, payload) = action.command(self);
        if matches!(action, Operation::Archive(_)) {
            app.emit(event, payload);
            *self = Self::default();
        } else {
            self.waiting = Some((app.request(event, payload), Instant::now()));
            self.open = false;
        }
    }
    fn explain(&self, app: &App, action: &Operation) -> Option<String> {
        let n = self.ids.len();
        Some(match action{
            Operation::Delete=>format!("Permanently delete {n} selected messages and their thread replies? This cannot be undone."),
            Operation::Move(to,id)=>format!("Move {n} messages and their replies to {}? Everyone with access there will be able to read them.",title(self.target(app,to,*id)?)),
            Operation::Thread(root)=>format!("Move {n} messages under “{}” as replies? Their existing replies may move too.",preview(&crate::rich::excerpt(dm::readable(self.root(app,*root)?)),95)),
            Operation::Unthread(_)=>"Move this reply back to the main conversation?".to_string(),
            Operation::Archive(true)=>"Protect this message from automatic cleanup?".into(),
            Operation::Archive(false)=>"Stop protecting this message from cleanup?".into(),
        })
    }
    fn choose(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        let selected = app
            .messages
            .iter()
            .filter(|m| m["id"].as_i64().is_some_and(|id| self.ids.contains(&id)) && available(m))
            .collect::<Vec<_>>();
        if selected.len() != self.ids.len() {
            ui.weak(
                "A selected message changed or left the feed. Clear the selection and start again.",
            );
            return;
        }
        ui.collapsing("Selected messages", |ui| {
            for row in &selected {
                ui.label(crate::rich::excerpt(dm::readable(row)));
            }
        });
        if app.channel_permission("move_messages") {
            w::dialog::search(
                ui,
                p,
                &mut self.filter,
                ui.available_width(),
                "Find a channel or thread parent",
            );
            let filter = self.filter.to_lowercase();
            w::caption(ui, p, "Move to a public channel");
            let mut found = false;
            for ch in &app.channels {
                let id = ch["id"].as_i64().unwrap_or_default();
                let code = s(ch, "code");
                if self.target(app, code, id).is_none()
                    || !title(ch).to_lowercase().contains(&filter)
                {
                    continue;
                }
                found = true;
                if w::hand(ui.button(title(ch))).clicked() {
                    self.pick = Some(Operation::Move(code.into(), id));
                }
            }
            if !found {
                ui.weak("No matching public destination.");
            }
            ui.collapsing("Move under a message in this channel", |ui| {
                for m in app.messages.iter().rev().filter(|m| {
                    available(m) && m["id"].as_i64().is_some_and(|id| !self.ids.contains(&id))
                }) {
                    let text = format!(
                        "{} · {}",
                        preview(s(m, "username"), 25),
                        preview(&crate::rich::excerpt(dm::readable(m)), 75)
                    );
                    if text.to_lowercase().contains(&filter) && w::hand(ui.button(text)).clicked() {
                        self.pick = m["id"].as_i64().map(Operation::Thread);
                    }
                }
            });
        }
        if selected.len() == 1 && app.channel_permission("archive_messages") {
            let op = Operation::Archive(!flag(selected[0], "is_archived"));
            if w::hand(ui.button(op.label())).clicked() {
                self.pick = Some(op);
            }
        }
        if self.allowed(app, &Operation::Delete)
            && w::hand(ui.button(R::new("Delete selected…").color(p.danger))).clicked()
        {
            self.pick = Some(Operation::Delete);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (App, crate::protocol::CommandReceiver) {
        let (tx, rx) = crate::protocol::commands();
        let source = json!({"id":12,"name":"chat","code":"aaaa0001"});
        let destination = json!({"id":13,"name":"help","code":"bbbb0002"});
        let member = json!({"id":5,"globalPermissions":["move_messages","delete_message","archive_messages"]});
        let app = App {
            connected: true,
            access_rights: crate::admin::Access::from_session(&member),
            identity: member,
            active: source.clone(),
            messages: vec![
                json!({"id":8,"content":"one"}),
                json!({"id":9,"content":"two"}),
                json!({"id":10,"content":"root"}),
            ],
            channels: vec![source, destination],
            tx: Some(tx),
            ..Default::default()
        };
        (app, rx)
    }
    #[test]
    fn revoked_access_changed_destinations_or_expiring_messages_block_confirmation() {
        let (mut app, mut rx) = fixture();
        app.choose_message(&app.messages[0].clone());
        let mut state = std::mem::take(&mut app.selection);
        let op = Operation::Move("bbbb0002".into(), 13);
        state.pick = Some(op.clone());
        assert!(state.allowed(&app, &op));
        app.channels[1]["is_private"] = json!(true);
        state.issue(&app);
        app.channels[1]["is_private"] = json!(false);
        app.messages[0]["destruct_at"] = json!("soon");
        state.issue(&app);
        app.messages[0]["destruct_at"] = Value::Null;
        app.active["permissions"] = json!([]);
        state.issue(&app);
        assert!(rx.try_recv().is_err());
        app.active["permissions"] = json!(["move_messages"]);
        state.issue(&app);
        state.issue(&app);
        assert_eq!(rx.try_recv().unwrap().1[1], "move-messages");
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn moving_messages_requires_review_and_preserves_anchor_until_requested() {
        use crate::widgets::dialog::harness::Dialog;
        for size in [eg::vec2(520., 480.), eg::vec2(1110., 800.)] {
            let (mut app, mut rx) = fixture();
            for i in 0..2 {
                app.choose_message(&app.messages[i].clone());
            }
            app.selection.open = true;
            let mut ui = Dialog::new(app, size, App::manage_selection);
            ui.click("#help");
            assert!(rx.try_recv().is_err());
            ui.click("Move messages");
            assert!(ui.item.selection.waiting.is_some());
            let action = rx.try_recv().unwrap();
            assert_eq!(action.1[1], "move-messages");
            assert_eq!(action.1[2]["messageIds"], json!([8, 9]));
            ui.item.management_event(
                "messages-moved",
                &json!({"channelCode":"aaaa0001","messageIds":[8,9]}),
            );
            assert_eq!(ui.item.messages.len(), 1);
            ui.item.management_event(
                "messages-received",
                &json!({"channelCode":"aaaa0001","messageIds":[11]}),
            );
            assert_eq!(ui.item.nav.arrived, Some(11));
            assert!(rx.try_recv().is_err());
        }
    }
}

#[test]
#[ignore = "creates two rooms on an ephemeral server, threads, unthreads, moves, archives and deletes only this test’s messages"]
fn message_management_round_trip() {
    use crate::loopback::{create_scratch_room, feature_room, until};
    let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let target = create_scratch_room(&mut app, "destination", false);
    let channel = app.active.clone();
    let source = create_scratch_room(&mut app, "source", false);
    assert_ne!(target, source);
    let mut send = |text: &str| {
        app.draft = text.into();
        app.submit();
        until(&mut app, "posted synthetic message", |a| {
            a.messages.iter().any(|m| m["content"] == text)
        });
        app.messages
            .iter()
            .find(|m| m["content"] == text)
            .cloned()
            .unwrap()
    };
    let root = send("Trip ideas");
    let one = send("Along the coast");
    let two = send("Across the hills");
    let root_id = root["id"].as_i64().unwrap();
    let id = one["id"].as_i64().unwrap();
    let issue = |app: &mut App, action: Operation| {
        let mut state = std::mem::take(&mut app.selection);
        assert!(state.allowed(app, &action), "{}", action.label());
        state.pick = Some(action);
        state.issue(app);
        assert!(state.error.is_empty());
        app.selection = state;
        until(app, "server acknowledged selection", |a| {
            a.selection.waiting.is_none()
        });
        assert!(app.selection.error.is_empty());
    };
    for archived in [true, false] {
        app.choose_message(&one);
        issue(&mut app, Operation::Archive(archived));
        until(&mut app, "archive state", |a| {
            a.messages
                .iter()
                .any(|r| r["id"] == id && flag(r, "is_archived") == archived)
        });
    }
    app.choose_message(&one);
    issue(&mut app, Operation::Thread(root_id));
    until(&mut app, "threaded post left the timeline", |a| {
        !a.messages.iter().any(|r| r["id"] == id)
    });
    let home = app.active.clone();
    app.select(channel.clone());
    until(&mut app, "other channel", |a| {
        a.active["id"] == target && !a.nav.loading
    });
    app.revisit(home, Some(root_id));
    until(&mut app, "reply available in the thread", |a| {
        a.movable_reply(root_id, id)
    });
    let reply = app.discussion_message(id).unwrap().clone();
    app.choose_reply(root_id, &reply);
    issue(&mut app, Operation::Unthread(root_id));
    until(&mut app, "reply returned to the channel", |a| {
        a.nav.arrived == Some(id)
    });
    app.history(None, Some(id));
    until(&mut app, "reload the returned post", |a| {
        a.messages.iter().any(|r| r["id"] == id)
    });
    app.choose_message(&one);
    app.choose_message(&two);
    assert_eq!(app.selection.ids.len(), 2);
    issue(
        &mut app,
        Operation::Move(s(&channel, "code").into(), target),
    );
    let chosen = |m: &Value| m["id"] == one["id"] || m["id"] == two["id"];
    until(&mut app, "moved rows leave the source", |a| {
        !a.messages.iter().any(chosen)
    });
    assert!(app.messages.iter().any(|m| m["id"] == root_id));
    app.select(channel);
    until(&mut app, "moved rows visible together", |a| {
        a.messages.iter().filter(|m| chosen(m)).count() == 2
    });
    app.choose_message(&one);
    app.choose_message(&two);
    issue(&mut app, Operation::Delete);
    until(&mut app, "bulk removal", |a| !a.messages.iter().any(chosen));
}
