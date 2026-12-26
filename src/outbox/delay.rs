//! The undo window is entirely local. No upload, encryption or socket write
//! starts until the deadline. A cancelled send can only return to its draft.
use super::*;
use crate::{composer::Delivery, eg, flag, icons as i, theme::bold, widgets as w, R};

pub(super) struct Delayed {
    sequence: u64,
    body: Value,
    room: Option<i64>,
    account: i64,
    direct: bool,
    partner: Option<i64>,
    key: Option<[u8; 32]>,
    file: Option<Pending>,
    state: State,
}
enum State {
    Waiting(Instant),
    Uploading,
    Held(&'static str),
}
enum Choice {
    Undo,
    Send,
    Discard,
}

impl Delayed {
    fn row(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
        now: Instant,
        first: bool,
    ) -> Option<Choice> {
        ui.spacing_mut().item_spacing.x = 6.;
        let mut choice = None;
        match self.state {
            State::Uploading => return None,
            State::Waiting(due) => {
                let remaining = due.saturating_duration_since(now);
                let secs = remaining.as_millis().div_ceil(1000);
                let label = if secs > 0 {
                    format!("Sending in {secs}s")
                } else {
                    "Queued".into()
                };
                ui.label(w::glyph(i::CLOCK, 15., p.muted));
                ui.label(bold(label, 13.).color(p.secondary));
                if w::hand(ui.button(bold("Undo", 13.).color(p.accent))).clicked() {
                    choice = Some(Choice::Undo);
                }
                if first
                    && !app.files.busy()
                    && w::tool_at(
                        ui,
                        p,
                        i::SEND_HORIZONTAL,
                        "Send now",
                        false,
                        24.,
                        15.,
                        p.secondary,
                    )
                    .clicked()
                {
                    choice = Some(Choice::Send);
                }
                // Keep the integer countdown correct between irregular repaints.
                if !remaining.is_zero() {
                    let next = remaining - Duration::from_secs(secs.saturating_sub(1) as u64);
                    ui.ctx().request_repaint_after(next);
                }
            }
            State::Held(why) => {
                ui.label(bold(why, 13.).color(p.secondary));
                let restore = ui
                    .add_enabled(app.can_restore(), eg::Button::new("Restore"))
                    .on_disabled_hover_text("Finish your draft or unlock this chat first.");
                if w::hand(restore).clicked() {
                    choice = Some(Choice::Undo);
                }
                if w::tool_at(
                    ui,
                    p,
                    i::X,
                    "Discard unsent message",
                    false,
                    24.,
                    15.,
                    p.muted,
                )
                .clicked()
                {
                    choice = Some(Choice::Discard);
                }
            }
        }
        if app.can_post() && ui.available_width() > 60. {
            let text = R::new(self.summary()).size(12.).color(p.muted);
            ui.add(eg::Label::new(text).truncate());
        }
        choice
    }
    fn size(&self) -> usize {
        s(&self.body, "content").len() + self.file.as_ref().map_or(0, Pending::resident_bytes)
    }
    fn here(&self, app: &App) -> bool {
        self.account == app.identity["id"]
            && self.body["code"] == app.active["code"]
            && self.room == app.active["id"].as_i64()
            && self.direct == flag(&app.active, "is_dm")
            && self.partner == app.active["dm_target"]["id"].as_i64()
    }
    fn allowed(&self, app: &App) -> bool {
        self.here(app)
            && app.connected
            && self
                .file
                .as_ref()
                .is_none_or(|f| app.files.limits.check(f, self.direct).is_ok())
            && app.retry.is_none()
            && app.tx.is_some()
            && self.key == app.dm.cipher(&app.active).map(dm::Cipher::id)
            && Delivery::from_payload(&self.body)
                .check(app, self.file.is_some())
                .is_ok()
            && (app.text_post() || s(&self.body, "content").is_empty())
    }
    fn summary(&self) -> String {
        let text = s(&self.body, "content");
        if text.is_empty() {
            self.file.as_ref().map(Pending::name).unwrap_or_default()
        } else {
            crate::chat::preview(text, 54)
        }
    }
}
impl Outbox {
    // At most one transfer is active. The original stays in this queue
    // until that transfer succeeds, so any newer draft is independent.
    pub(crate) fn finish_upload(&mut self, ok: bool) -> bool {
        let Some(index) = self
            .delayed
            .iter()
            .position(|e| matches!(e.state, State::Uploading))
        else {
            return false;
        };
        if ok {
            self.delayed.remove(index);
        } else {
            self.delayed[index].state = State::Held("Upload interrupted");
        }
        true
    }
    pub(crate) fn rotate_draft(&mut self, id: i64, old: &str, new: &str) {
        for p in &mut self.pending {
            if p.code == old && p.room == Some(id) && p.partner.is_none() {
                p.uncertain = true;
                p.code.clear();
                p.code.push_str(new);
            }
        }
        for p in &mut self.delayed {
            if p.body["code"] == old && p.room == Some(id) && !p.direct {
                p.state = State::Held("Channel code changed");
                p.body["code"] = serde_json::json!(new);
            }
        }
    }
    pub fn pause_sends(&mut self) {
        for entry in &mut self.delayed {
            if matches!(entry.state, State::Waiting(_)) {
                entry.state = State::Held("Not sent");
            }
        }
    }
    pub fn waiting(&self) -> bool {
        self.delayed
            .iter()
            .any(|e| matches!(e.state, State::Waiting(_)))
    }
}
impl App {
    pub(crate) fn delay_post(&mut self, body: Value, seconds: u8) -> Result<(), String> {
        let bytes = s(&body, "content").len()
            + self
                .files
                .pending
                .as_ref()
                .map_or(0, Pending::resident_bytes);
        if self.outbox.delayed.len() >= 16
            || self.outbox.delayed.iter().map(Delayed::size).sum::<usize>() + bytes > RESIDENT_LIMIT
        {
            return Err("Restore or discard an unsent message first.".into());
        }
        if self.tx.is_none() {
            return Err("Reconnect before sending.".into());
        }
        let account = self.identity["id"]
            .as_i64()
            .ok_or("Reconnect before sending.")?;
        let now = Instant::now();
        let due = now + Duration::from_secs(seconds.into());
        // Keep author order if the delay is shortened during a countdown.
        let due = self
            .outbox
            .delayed
            .iter()
            .rev()
            .find_map(|e| match e.state {
                State::Waiting(t) => Some(t.max(due)),
                _ => None,
            })
            .unwrap_or(due);
        if self.files.pending.is_some() {
            self.player.stop_key(&crate::notes::Key::Draft);
            self.files.picture = Default::default();
        }
        self.outbox.sequence = self.outbox.sequence.wrapping_add(1);
        self.outbox.delayed.push_back(Delayed {
            sequence: self.outbox.sequence,
            body,
            account,
            room: self.active["id"].as_i64(),
            partner: self.active["dm_target"]["id"].as_i64(),
            direct: flag(&self.active, "is_dm"),
            key: self.dm.cipher(&self.active).map(dm::Cipher::id),
            file: self.files.pending.take(),
            state: State::Waiting(due),
        });
        self.wake.request();
        Ok(())
    }
    fn restore_delayed(&mut self, index: usize) {
        let Some(entry) = self
            .outbox
            .delayed
            .get(index)
            .filter(|e| e.here(self) && !matches!(e.state, State::Uploading))
        else {
            return;
        };
        if !self.can_restore() {
            // Undo must stop transmission even when the user is typing again.
            self.outbox.delayed[index].state = State::Held("Undone");
            return;
        }
        let reply = entry.body["replyTo"].as_i64();
        let entry = self.outbox.delayed.remove(index).unwrap();
        self.options.delivery = Delivery::from_payload(&entry.body);
        self.draft = s(&entry.body, "content").into();
        self.files.pending = entry.file;
        self.nav.reply = reply.and_then(|id| self.messages.iter().find(|m| m["id"] == id).cloned());
        self.nav.composer_focus = true;
        self.status = if reply.is_some() && self.nav.reply.is_none() {
            "The original message is unavailable. Check the reply before sending.".into()
        } else {
            String::new()
        };
    }
    pub(crate) fn send_due(&mut self, ctx: &eg::Context, now: Instant) {
        while let Some(index) = self
            .outbox
            .delayed
            .iter()
            .position(|e| matches!(e.state, State::Waiting(_)))
        {
            let entry = &self.outbox.delayed[index];
            let State::Waiting(due) = entry.state else {
                break;
            };
            if !entry.allowed(self) || now.saturating_duration_since(due) > Duration::from_secs(15)
            {
                self.outbox.delayed[index].state = State::Held("Not sent");
                continue;
            }
            if let Some(left) = due.checked_duration_since(now).filter(|d| !d.is_zero()) {
                ctx.request_repaint_after(left.min(Duration::from_secs(1)));
                return;
            }
            // Keep uploads in order. poll_files wakes the UI on completion.
            if self.files.busy() {
                return;
            }
            let mut body = entry.body.clone();
            if let Some(path) = entry.file.clone() {
                // Pending only clones an Arc or path. Keep the original with
                // this entry so failure can never replace a newer attachment.
                if self.files.picture.open() || self.note.is_some() {
                    self.outbox.delayed[index].state = State::Held("Not sent");
                    continue;
                }
                self.outbox.delayed[index].state = State::Uploading;
                self.begin_upload(path, body);
                return;
            }
            let content = s(&body, "content").to_owned();
            if self.protect(&mut body).is_err() {
                self.outbox.delayed[index].state = State::Held("Check encryption");
                continue;
            }
            self.outbox.delayed.remove(index);
            self.dispatch_post(body, content, None);
        }
    }
    pub(crate) fn undo_bar(&mut self, ui: &mut eg::Ui, p: Palette) {
        if self.outbox.delayed.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut selected = None;
        let mut entries = self
            .outbox
            .delayed
            .iter()
            .enumerate()
            .filter(|(_, e)| e.here(self) && !matches!(e.state, State::Uploading))
            .peekable();
        if entries.peek().is_none() {
            return;
        }
        // The usual single send takes one line. Bound the height during bursts.
        eg::ScrollArea::vertical()
            .max_height(95.)
            .id_salt(("undo-send", self.session_id, s(&self.active, "code")))
            .stick_to_bottom(true)
            .show(ui, |ui| {
                let mut first = true;
                for (n, e) in entries {
                    ui.push_id(("delayed", e.sequence), |ui| {
                        ui.horizontal(|ui| {
                            if let Some(action) = e.row(ui, p, self, now, first) {
                                selected = Some((n, action));
                            }
                        });
                    });
                    first &= !matches!(e.state, State::Waiting(_));
                }
            });
        match selected {
            Some((n, Choice::Undo)) => self.restore_delayed(n),
            Some((n, Choice::Send)) => {
                self.outbox.delayed[n].state = State::Waiting(now);
                self.send_due(ui.ctx(), now);
            }
            Some((n, Choice::Discard)) => {
                self.outbox.delayed.remove(n);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn ready() -> (App, crate::protocol::CommandReceiver) {
        let (tx, rx) = crate::protocol::commands();
        let mut app = App {
            connected: true,
            identity: json!({"id":8}),
            active: json!({"id":5,"code":"room"}),
            tx: Some(tx),
            draft: "Hello".into(),
            ..App::default()
        };
        app.prefs.undo_seconds = 5;
        (app, rx)
    }
    #[test]
    fn small_window_undo_and_restore_preserve_the_newer_draft() {
        let (mut app, mut rx) = ready();
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let palette = Palette::default();
        palette.apply(&ctx);
        app.active["name"] = json!("Test channel");
        app.channels.push(app.active.clone());
        app.nav.members = Some(true);
        app.submit();
        app.draft = "Newer text".into();
        let frame = |app: &mut App, events| {
            ctx.run_ui(
                eg::RawInput {
                    screen_rect: Some(eg::Rect::from_min_size(
                        eg::Pos2::ZERO,
                        eg::vec2(452., 441.),
                    )),
                    events,
                    ..Default::default()
                },
                |root| app.render(root),
            )
        };
        let click = |app: &mut App, label: &str| {
            for _ in 0..4 {
                frame(app, vec![]);
            }
            let mut at = None;
            for s in frame(app, vec![]).shapes {
                if let eg::Shape::Text(text) = s.shape {
                    assert_ne!(
                        text.galley.text(),
                        "Members",
                        "Resizing opened the member drawer"
                    );
                    if text.galley.text() == label {
                        let center = text.pos + text.galley.size() * 0.5;
                        assert!(s.clip_rect.contains(center) && center.x < 452. && center.y < 441.);
                        at = Some(center);
                    }
                }
            }
            let pos = at.expect("missing action");
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        eg::Event::PointerMoved(pos),
                        eg::Event::PointerButton {
                            pos,
                            pressed,
                            button: eg::PointerButton::Primary,
                            modifiers: eg::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        click(&mut app, "Undo");
        assert_eq!(app.draft, "Newer text");
        assert!(!app.outbox.waiting());
        app.draft.clear();
        click(&mut app, "Restore");
        assert_eq!(app.draft, "Hello");
        assert!(
            !app.outbox.has_work()
                && crate::protocol::drain(&mut rx).all(|(name, _)| name != "send-message")
        );
    }
    #[test]
    fn undo_never_touches_the_network_and_preserves_a_reply_an_attachment_and_delivery_options() {
        let (mut app, mut rx) = ready();
        app.nav.reply = Some(json!({"id":78,"content":"earlier"}));
        app.messages.push(app.nav.reply.clone().unwrap());
        app.files.pending = Some(Pending::Pasted(Arc::from([1, 2, 3])));
        app.options.delivery.silent = true;
        app.submit();
        assert!(app.outbox.waiting() && app.files.pending.is_none() && !app.files.busy());
        app.restore_delayed(0);
        app.send_due(
            &eg::Context::default(),
            Instant::now() + Duration::from_secs(6),
        );
        assert!(rx.try_recv().is_err() && !app.outbox.has_work());
        assert!(app.options.delivery.silent);
        assert_eq!(app.nav.reply.unwrap()["id"], 78);
        assert_eq!(app.files.pending.unwrap().bytes().unwrap(), [1, 2, 3]);
        assert_eq!(app.draft, "Hello");
    }
    #[test]
    fn cancelling_after_typing_never_replaces_the_next_draft() {
        let (mut app, mut rx) = ready();
        app.submit();
        app.draft = "Continue".into();
        app.restore_delayed(0);
        app.send_due(
            &eg::Context::default(),
            Instant::now() + Duration::from_secs(6),
        );
        assert!(rx.try_recv().is_err() && app.outbox.has_work() && !app.outbox.waiting());
        assert_eq!(app.draft, "Continue");
        app.draft.clear();
        app.restore_delayed(0);
        assert_eq!(app.draft, "Hello");
    }
    #[test]
    fn changed_join_codes_hold_the_undo_queue_until_a_fresh_decision() {
        let (mut app, mut rx) = ready();
        app.active["code"] = json!("a0000001");
        app.channels.push(app.active.clone());
        app.submit();
        assert!(app.outbox.waiting());
        assert_eq!(app.outbox.delayed.len(), 1);
        app.packet("channels-list", &json!([{"id":5,"code":"b0000002"}]));
        app.send_due(
            &eg::Context::default(),
            Instant::now() + Duration::from_secs(12),
        );
        let delayed = &app.outbox.delayed[0];
        assert!(delayed.here(&app));
        assert!(matches!(delayed.state, State::Held(_)));
        while let Ok((key, _)) = rx.try_recv() {
            assert_ne!(key, "send-message");
        }
        app.restore_delayed(0);
        assert_eq!(app.draft, "Hello");
    }
    #[test]
    fn delayed_sends_keep_order_and_use_normal_confirmation() {
        let (mut app, mut rx) = ready();
        let t = Instant::now();
        let ctx = eg::Context::default();
        app.submit();
        app.draft = "Second".into();
        app.prefs.undo_seconds = 3;
        app.submit();
        app.send_due(&ctx, t + Duration::from_secs(4));
        assert!(rx.try_recv().is_err());
        for _ in 0..2 {
            app.send_due(&ctx, t + Duration::from_secs(6));
        }
        assert_eq!(
            crate::protocol::drain(&mut rx)
                .map(|(event, payload)| {
                    assert_eq!(event, "send-message");
                    payload["content"].clone()
                })
                .collect::<Vec<_>>(),
            vec!["Hello", "Second"]
        );
        assert!(app.outbox.delayed.is_empty());
        assert_eq!(app.outbox.pending.len(), 2);
    }
    #[test]
    fn interrupted_upload_and_next_draft_cannot_replace_one_another() {
        let (mut app, mut rx) = ready();
        app.files.pending = Some(Pending::Pasted(Arc::from([7, 8, 9])));
        app.options.delivery.silent = true;
        app.submit();
        let entry = app.outbox.delayed.front_mut().unwrap();
        entry.state = State::Uploading;
        app.files.backup = Some(("room".into(), "Hello".into()));
        app.draft = "second message".into();
        app.files.pending = Some(Pending::Pasted(Arc::from([11])));
        app.return_upload();
        assert!(!app.outbox.needs_tick() && app.outbox.has_work());
        assert!(app.options.delivery.plain());
        assert_eq!(app.draft, "second message");
        assert_eq!(app.files.pending.take().unwrap().bytes().unwrap(), [11]);
        app.draft.clear();
        app.restore_delayed(0);
        assert_eq!(app.draft, "Hello");
        assert!(app.options.delivery.silent);
        assert_eq!(
            app.files.pending.take().unwrap().bytes().unwrap(),
            [7, 8, 9]
        );
        assert!(!app.outbox.has_work() && rx.try_recv().is_err());
    }
    #[test]
    fn a_full_queue_keeps_the_entire_next_draft() {
        let (mut app, mut rx) = ready();
        let data: Arc<[u8]> = Arc::from(vec![0u8; 4 * 1024 * 1024]);
        for _ in 0..12 {
            app.draft = "File".into();
            app.files.pending = Some(Pending::Pasted(data.clone()));
            app.submit();
        }
        assert_eq!(app.outbox.delayed.len(), 11);
        assert!(app.files.pending.is_some());
        assert_eq!(app.draft, "File");
        assert!(!app.status.is_empty() && rx.try_recv().is_err());
    }
    #[test]
    fn navigation_permission_loss_reconnect_and_sleep_do_not_replay_a_send() {
        for test in 0..6 {
            let (mut app, mut rx) = ready();
            app.submit();
            match test {
                0 => app.select(json!({"id":9,"code":"other"})),
                1 => app.active["read_only"] = json!(true),
                2 => app.outbox.uncertain(),
                3 => app.identity["id"] = json!(12),
                4 => app.active["is_dm"] = json!(true),
                _ => {}
            }
            let dt = if test == 5 { 30 } else { 6 };
            app.send_due(
                &eg::Context::default(),
                Instant::now() + Duration::from_secs(dt),
            );
            assert!(!crate::protocol::drain(&mut rx).any(|(name, _)| name == "send-message"));
            assert!(!app.outbox.waiting() && app.outbox.has_work());
        }
    }
}
