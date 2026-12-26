//! The server owns receipt preferences and mutual consent. Never infer
//! delivery from presence or add a read marker when looking up a receipt.
use super::*;
use std::time::Instant;
const WAIT: Duration = Duration::from_secs(12);
const DM: &str = "read_receipts";
const ROOM: &str = "channel_read_receipts";
#[derive(Default)]
pub(crate) struct Receipts {
    loaded: bool,
    dm: bool,
    channels: bool,
    saving: Option<(&'static str, Instant)>,
    last: Option<(String, i64)>,
    request: Option<(u64, Instant)>,
    status: Option<Value>,
    readers: Option<Readers>,
}
struct Readers {
    code: String,
    post: i64,
    request: Option<(u64, Instant)>,
    list: Vec<(String, String)>,
    more: bool,
    failed: bool,
}
impl Receipts {
    pub fn close(&mut self) {
        self.last = None;
        self.request = None;
        self.status = None;
        self.readers = None;
    }
}
impl App {
    pub(crate) fn feature(&self, name: &str) -> bool {
        self.identity["features"]
            .as_array()
            .is_some_and(|f| f.iter().any(|v| v == name))
    }
    fn receipt_enabled(&self) -> bool {
        self.connected
            && !self.prefs.streamer
            && self.retry.is_none()
            && self.receipts.loaded
            && if flag(&self.active, "is_dm") {
                self.feature("dm_receipts") && self.receipts.dm
            } else {
                self.feature(ROOM) && self.receipts.channels
            }
    }
    pub(crate) fn receipt_settings(&mut self, ui: &mut eg::Ui, p: Palette) {
        if self.prefs.streamer
            || !self.connected
            || (!self.feature("dm_receipts") && !self.feature(ROOM))
        {
            return;
        }
        w::dialog::group(ui, p, |ui| {
            ui.label(bold("Read receipts", 15.));
            w::dialog::hint(ui,p,"These settings apply to your account on this server. Other opted-in people can see when you read their messages.");
            if let Some((_, at)) = self.receipts.saving {
                let left = WAIT.saturating_sub(at.elapsed());
                if left.is_zero() {
                    self.receipts.saving = None;
                    self.receipts.loaded = false;
                    self.emit("get-preferences", json!({}));
                } else {
                    ui.ctx().request_repaint_after(left);
                }
            }
            for (feature, key, mut enabled, label) in [
                (
                    "dm_receipts",
                    DM,
                    self.receipts.dm,
                    "Direct and group messages",
                ),
                (ROOM, ROOM, self.receipts.channels, "Channel messages"),
            ] {
                if !self.feature(feature) {
                    continue;
                }
                ui.add_enabled_ui(
                    self.receipts.saving.is_none() && self.retry.is_none() && self.receipts.loaded,
                    |ui| {
                        if w::dialog::switch(ui, p, &mut enabled, label).changed() {
                            self.save_receipt(key, enabled);
                        }
                    },
                );
            }
            if self.receipts.saving.is_some() {
                ui.label("Saving…");
            } else if !self.receipts.loaded && w::hand(ui.button("Reload settings")).clicked() {
                self.emit("get-preferences", json!({}));
            }
        });
    }
    fn save_receipt(&mut self, key: &'static str, enabled: bool) {
        if !self.connected
            || self.retry.is_some()
            || self.prefs.streamer
            || self.receipts.saving.is_some()
            || !self.receipts.loaded
            || !match key {
                DM => self.feature("dm_receipts"),
                ROOM => self.feature(ROOM),
                _ => false,
            }
        {
            return;
        }
        self.emit(
            "set-preference",
            json!({"key":key,"value":if enabled{"on"}else{"off"}}),
        );
        self.receipts.saving = Some((key, Instant::now()));
        self.receipts.close();
    }
    pub(crate) fn receipt_event(&mut self, event: &str, data: &Value) {
        match event {
            "preferences" => {
                self.receipts.loaded = true;
                self.receipts.dm = data[DM] == "on";
                self.receipts.channels = data[ROOM] == "on";
                self.receipts.close();
            }
            "preference-saved" | "preference-deleted" if matches!(s(data, "key"), DM | ROOM) => {
                let key = s(data, "key");
                if self.receipts.saving.is_some_and(|p| p.0 == key) {
                    self.receipts.saving = None;
                }
                let on = data["value"] == "on";
                if key == DM {
                    self.receipts.dm = on;
                } else {
                    self.receipts.channels = on;
                }
                self.receipts.close();
            }
            "dm-receipt"
                if self.receipt_enabled()
                    && flag(&self.active, "is_dm")
                    && !flag(&self.active, "is_group")
                    && self.active["code"] == data["code"]
                    && self
                        .receipts
                        .last
                        .as_ref()
                        .is_some_and(|(c, _)| *c == data["code"]) =>
            {
                self.receipts.request = None;
                self.receipts.status = (!flag(data, "off")).then(|| data.clone());
                self.feed.changed();
            }
            "message-deleted" | "message-burned"
                if self
                    .receipts
                    .readers
                    .as_ref()
                    .is_some_and(|r| data["messageId"] == r.post) =>
            {
                self.receipts.readers = None;
            }
            _ => {}
        }
    }
    pub(crate) fn receipt_response(&mut self, id: u64, data: &Value) -> bool {
        if self.receipts.request.is_some_and(|p| p.0 == id) {
            self.receipts.request = None;
            self.receipt_event("dm-receipt", data);
            return true;
        }
        if !self.receipt_enabled() {
            return false;
        }
        let Some(view) = self
            .receipts
            .readers
            .as_mut()
            .filter(|v| v.request.is_some_and(|p| p.0 == id) && v.code == self.active["code"])
        else {
            return false;
        };
        view.request = None;
        view.failed = flag(data, "off") || !data["readers"].is_array();
        if !view.failed {
            view.more = flag(data, "more");
            view.list = data["readers"]
                .as_array()
                .into_iter()
                .flatten()
                .take(500)
                .map(|v| {
                    (
                        preview(crate::people::display(v), 72),
                        time_ui::local(s(v, "readAt")),
                    )
                })
                .collect();
        }
        true
    }
    pub(crate) fn update_receipt(&mut self, ctx: &eg::Context) {
        if !self.receipt_enabled() || self.receipts.saving.is_some() {
            self.receipts.close();
            return;
        }
        if !flag(&self.active, "is_dm")
            || flag(&self.active, "is_group")
            || self.nav.current_slice
            || !self.filter.is_empty()
        {
            return;
        }
        let Some(id) = self
            .messages
            .last()
            .filter(|m| {
                self.identity["id"].is_number()
                    && m["user_id"] == self.identity["id"]
                    && !temporary(m)
            })
            .and_then(|m| m["id"].as_i64())
            .filter(|n| *n > 0)
        else {
            self.receipts.last = None;
            self.receipts.status = None;
            self.receipts.request = None;
            return;
        };
        if !self
            .receipts
            .last
            .as_ref()
            .is_some_and(|(code, last)| self.active["code"] == *code && *last == id)
        {
            let code = s(&self.active, "code");
            self.receipts.request = Some((
                self.request("get-dm-receipt", json!({"code":code})),
                Instant::now(),
            ));
            self.receipts.last = Some((code.into(), id));
            self.receipts.status = None;
        }
        if let Some((_, at)) = self.receipts.request {
            let left = WAIT.saturating_sub(at.elapsed());
            if left.is_zero() {
                self.receipts.request = None;
            } else {
                ctx.request_repaint_after(left);
            }
        }
    }
    pub(super) fn receipt_label(&self, m: &Value) -> Option<String> {
        if !self.receipt_enabled() || self.nav.current_slice || !self.filter.is_empty() {
            return None;
        }
        let (code, id) = self.receipts.last.as_ref()?;
        let status = self.receipts.status.as_ref()?;
        if m["id"] != *id
            || m["user_id"] != self.identity["id"]
            || self.active["code"] != *code
            || status["code"] != *code
        {
            return None;
        }
        if status["read"].as_i64().unwrap_or(0) >= *id {
            let when = time_ui::local(s(status, "readAt"));
            Some(if when.is_empty() {
                "Seen".into()
            } else {
                format!("Seen · {when}")
            })
        } else if status["delivered"].as_i64().unwrap_or(0) >= *id {
            Some("Delivered".into())
        } else {
            Some("Sent".into())
        }
    }
    pub(super) fn can_show_readers(&self, m: &Value) -> bool {
        self.receipt_enabled()
            && self.receipts.saving.is_none()
            && self.identity["id"].is_number()
            && m["user_id"] == self.identity["id"]
            && (!flag(&self.active, "is_dm") || flag(&self.active, "is_group"))
            && !temporary(m)
            && m["id"].as_i64().is_some_and(|n| n > 0)
            && (!m["channel_code"].is_string() || self.active["code"] == m["channel_code"])
    }
    pub(super) fn show_readers(&mut self, m: &Value) {
        if !self.can_show_readers(m) {
            return;
        }
        let Some(post) = m["id"].as_i64() else { return };
        let request = self.request("get-message-readers", json!({"messageId":post}));
        self.receipts.readers = Some(Readers {
            code: s(&self.active, "code").into(),
            post,
            request: Some((request, Instant::now())),
            list: vec![],
            failed: false,
            more: false,
        });
    }
    pub(super) fn readers_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        if !self.receipt_enabled() {
            self.receipts.readers = None;
            return;
        }
        let Some(v) = self.receipts.readers.as_mut() else {
            return;
        };
        let mut close = false;
        let result = w::dialog::modal(ctx, eg::Id::new(("seen-by", self.session_id, v.post)), p)
            .frame(w::panel(p).inner_margin(15))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 76.).clamp(210., 365.));
                ui.horizontal(|ui| {
                    ui.label(bold("Seen by", 18.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::dialog::done(ui, p);
                    });
                });
                if let Some((_, at)) = v.request {
                    let wait = WAIT.saturating_sub(at.elapsed());
                    if wait.is_zero() {
                        v.request = None;
                        v.failed = true;
                    } else {
                        ctx.request_repaint_after(wait);
                        ui.label("Loading…");
                    }
                }
                if v.failed {
                    ui.label("Read receipts are unavailable.");
                } else if v.request.is_none() {
                    w::dialog::hint(ui, p, "Only people who share read receipts appear here.");
                    if v.list.is_empty() {
                        ui.label("No receipts yet.");
                    }
                    eg::ScrollArea::vertical()
                        .max_height((ctx.content_rect().height() - 168.).max(100.))
                        .show(ui, |ui| {
                            for (name, seen) in &v.list {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(name);
                                    ui.colored_label(p.muted, seen);
                                });
                            }
                            if v.more {
                                ui.label("Only the first readers are shown.");
                            }
                        });
                }
            });
        if close || result.should_close() {
            self.receipts.readers = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{commands, drain};
    #[test]
    #[ignore = "requires a fresh Haven fixture with receipts and two accounts"]
    fn receipt_preferences_round_trip() {
        use crate::loopback::{feature_room, scratch_room, until};
        fn set(app: &mut App, key: &'static str, enabled: bool) {
            app.save_receipt(key, enabled);
            assert!(app.receipts.saving.is_some());
            until(app, "receipt preference", |a| {
                a.receipts.saving.is_none()
                    && (if key == DM {
                        a.receipts.dm
                    } else {
                        a.receipts.channels
                    }) == enabled
            });
        }
        fn post(sender: &mut App, receiver: &mut App, text: &str) -> Value {
            sender.draft = text.to_owned();
            sender.submit();
            let contains = |a: &mut App| {
                a.messages
                    .iter()
                    .any(|m| !temporary(m) && crate::dm::readable(m) == text)
            };
            until(sender, "sent", contains);
            until(receiver, "received", contains);
            sender
                .messages
                .iter()
                .find(|m| crate::dm::readable(m) == text)
                .unwrap()
                .clone()
        }
        fn read(app: &App, msg: &Value) {
            app.emit(
                "mark-read",
                json!({"code":app.active["code"],"messageId":msg["id"]}),
            );
        }
        fn readers(app: &mut App, msg: &Value) -> Vec<(String, String)> {
            app.show_readers(msg);
            until(app, "confirmed readers", |a| {
                a.receipts
                    .readers
                    .as_ref()
                    .is_some_and(|r| r.request.is_none())
            });
            let view = app.receipts.readers.take().unwrap();
            assert!(!view.failed);
            view.list
        }
        let label = scratch_room("receipts");
        let mut a = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
        let mut b = feature_room("HAVEN_TEST_SECOND", "clubhouse");
        for client in [&mut a, &mut b] {
            until(client, "preferences and keys", |c| {
                c.receipts.loaded && c.dm.fixture_key()
            });
            assert!(client.feature("dm_receipts") && client.feature(ROOM));
            assert!(!client.receipts.dm && !client.receipts.channels);
        }
        set(&mut a, ROOM, true);
        set(&mut b, ROOM, true);
        let public = post(&mut a, &mut b, &label);
        assert!(!b.can_show_readers(&public));
        assert!(readers(&mut a, &public).is_empty());
        read(&b, &public);
        // Wait for a server response on the reader's connection before
        // checking from a different socket.
        b.receipts.loaded = false;
        b.emit("get-preferences", json!({}));
        until(&mut b, "reader round trip", |b| b.receipts.loaded);
        let list = readers(&mut a, &public);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].0, crate::people::display(&b.identity));
        set(&mut b, ROOM, false);
        assert!(readers(&mut a, &public).is_empty());

        let aid = a.identity["id"].as_i64().unwrap();
        let bid = b.identity["id"].as_i64().unwrap();
        a.start_dm(bid);
        until(&mut a, "contact", |c| {
            c.active["dm_target"]["id"] == bid && c.can_post() && !c.nav.loading
        });
        b.start_dm(aid);
        until(&mut b, "contact", |c| {
            c.active["dm_target"]["id"] == aid && c.can_post() && !c.nav.loading
        });
        let ctx = eg::Context::default();
        set(&mut a, DM, true);
        let private = post(&mut a, &mut b, "private receipt");
        a.update_receipt(&ctx);
        until(&mut a, "one-sided receipt", |a| {
            a.receipts.request.is_none()
        });
        assert!(a.receipt_label(&private).is_none());
        set(&mut b, DM, true);
        let seen = post(&mut a, &mut b, "mutual receipt");
        a.update_receipt(&ctx);
        until(&mut a, "delivered", |a| {
            a.receipt_label(&seen).as_deref() == Some("Delivered")
        });
        read(&b, &seen);
        until(&mut a, "seen", |a| {
            a.receipt_label(&seen)
                .is_some_and(|v| v.starts_with("Seen"))
        });
        set(&mut a, DM, false);
        assert!(a.receipt_label(&seen).is_none());
    }

    #[test]
    fn read_receipts_require_opt_in_and_a_matching_room_and_never_emit_mark_read() {
        let (tx, mut rx) = commands();
        let ctx = eg::Context::default();
        let mut app = App {
            connected: true,
            tx: Some(tx),
            identity: json!({"id":1,"features":["dm_receipts","channel_read_receipts"]}),
            active: json!({"code":"room","is_dm":true}),
            messages: vec![json!({"id":42,"user_id":1})],
            ..Default::default()
        };
        app.update_receipt(&ctx);
        assert!(drain(&mut rx).next().is_none());
        app.receipt_event("preferences", &json!({"read_receipts":"on"}));
        for _ in 0..3 {
            app.update_receipt(&ctx);
        }
        let sent: Vec<_> = drain(&mut rx).collect();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1[1], "get-dm-receipt");
        app.receipt_response(
            sent[0].1[0].as_u64().unwrap(),
            &json!({"code":"room","delivered":42,"read":40}),
        );
        assert_eq!(
            app.receipt_label(&app.messages[0]).as_deref(),
            Some("Delivered")
        );
        app.receipt_event(
            "dm-receipt",
            &json!({"code":"other","delivered":42,"read":42}),
        );
        assert_eq!(
            app.receipt_label(&app.messages[0]).as_deref(),
            Some("Delivered")
        );
        app.receipt_event(
            "dm-receipt",
            &json!({"code":"room","delivered":42,"read":42}),
        );
        assert_eq!(app.receipt_label(&app.messages[0]).as_deref(), Some("Seen"));
        app.receipt_event(
            "preference-saved",
            &json!({"key":"read_receipts","value":"off"}),
        );
        assert!(app.receipt_label(&app.messages[0]).is_none());
        assert!(drain(&mut rx).next().is_none());
        app.active = json!({"code":"room"});
        assert!(!app.can_show_readers(&app.messages[0]));
        app.receipt_event(
            "preference-saved",
            &json!({"key":"channel_read_receipts","value":"on"}),
        );
        assert!(app.can_show_readers(&app.messages[0]));
        assert!(!app.can_show_readers(&json!({"user_id":3,"id":99})));
        app.prefs.streamer = true;
        assert!(!app.can_show_readers(&app.messages[0]));
    }
}
