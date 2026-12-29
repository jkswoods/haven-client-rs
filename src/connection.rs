//! A broken connection keeps a read-only view and the local composer.
//! Hold back the new command sender until authenticated channel membership
//! arrives. Never replay commands, reopen a microphone or restart a capture.
use crate::{access, eg, notifications::Cue, protocol, s, theme::Palette, widgets, App, Event};
use std::{
    sync::{mpsc, Arc, OnceLock},
    time::{Duration, Instant},
};

#[derive(Default, Clone)]
pub struct Wake(Arc<OnceLock<eg::Context>>);
impl Wake {
    pub fn bind(&self, ctx: &eg::Context) {
        self.0.get_or_init(|| ctx.clone());
    }
    pub fn request(&self) {
        if let Some(ctx) = self.0.get() {
            ctx.request_repaint();
        }
    }
}

pub struct Retry {
    tries: u32,
    next: Instant,
    waiting: Option<protocol::CommandSender>,
}
impl Retry {
    fn after_failure(tries: u32) -> Self {
        let seconds = (1u64 << tries.min(5)).min(30);
        Self {
            tries,
            next: Instant::now() + Duration::from_secs(seconds),
            waiting: None,
        }
    }
}

impl App {
    pub fn auth_ended(&mut self) {
        let reason = self
            .access
            .revoke()
            .err()
            .unwrap_or("This session ended. Sign in again.");
        self.disconnect();
        self.status = reason.into();
    }

    pub fn failed(&mut self, reason: String) {
        if self.deletion_interrupted() {
            return;
        }
        if !self.connected || self.token.is_empty() {
            self.disconnect();
            self.status = reason;
            return;
        }
        self.entry.guest_voice = false;
        self.security.hide();
        self.selection = Default::default();
        self.tx = None;
        self.rx = None;
        self.nav.motion = Default::default();
        self.floating_dm = None;
        self.access_rights = Default::default();
        self.options
            .switch(s(&self.active, "code"), s(&self.active, "code"), true);
        self.admin = Default::default();
        self.warnings = Default::default();
        if let Some(session) = self.identity.as_object_mut() {
            for k in [
                "isAdmin",
                "is_admin",
                "permissions",
                "globalPermissions",
                "effectiveLevel",
                "roles",
            ] {
                session.remove(k);
            }
        }
        if let Some(retry) = self.retry.take() {
            self.retry = Some(Retry::after_failure(retry.tries));
            return;
        }

        self.board.stop(self.call.as_ref());
        self.board.open = false;
        self.board.cancel_recording();
        self.board.invalidate();
        self.call = None;
        self.groups = Default::default();
        self.bots = Default::default();
        self.role_choice = None;
        self.activity_disconnected();
        self.receipts = Default::default();
        self.discussions.offline();
        self.calendar.leave();
        self.devices.close();
        self.player.stop();
        self.note = None;
        self.media.suspend();
        self.return_upload();
        self.outbox.uncertain();
        self.people.clear();
        self.profiles = Default::default();
        self.nav.typing.clear();
        self.nav.dm_request = None;
        self.nav.pending.clear();
        self.nav.history = None;
        self.nav.loading = false;
        self.nav.sent_typing = None;
        self.nav.edit = None;
        self.nav.delete = None;
        self.nav.add = None;
        self.nav.floating_pins = None;
        self.nav.pins = None;
        self.nav.live_in_channel.clear();
        for channel in &mut self.channels {
            if let Some(fields) = channel.as_object_mut() {
                fields.remove("voiceUsers");
                fields.remove("_voiceCount");
            }
        }
        self.feedback = Default::default();
        self.personal = Default::default();
        self.feedback.queue(Cue::Offline);
        self.retry = Some(Retry::after_failure(0));
    }

    pub fn try_connection(&mut self, ctx: &eg::Context) {
        let Some(retry) = &mut self.retry else { return };
        let now = Instant::now();
        if retry.next > now {
            ctx.request_repaint_after((retry.next - now).min(Duration::from_secs(1)));
            return;
        }
        if retry.waiting.is_some() {
            self.failed("Connection timed out.".into());
            ctx.request_repaint();
            return;
        }
        retry.tries = retry.tries.saturating_add(1);
        retry.next = now + Duration::from_secs(32);
        let (tx, recv) = protocol::commands();
        retry.waiting = Some(tx);
        let (send, rx) = mpsc::channel();
        self.rx = Some(rx);
        let (host, token, user, wake) = (
            self.host.clone(),
            self.token.clone(),
            self.user.clone(),
            self.wake.clone(),
        );
        std::thread::spawn(move || {
            let failure = match access::verify(&host, &token, &user) {
                Err(access::VerificationError::Expired) => Event::Rejected,
                Err(access::VerificationError::Unavailable(reason)) => {
                    Event::Failure(reason.into())
                }
                Ok(_) => {
                    if recv.is_closed() {
                        return;
                    }
                    match protocol::session_ui(&host, token, send.clone(), recv, &wake) {
                        Ok(()) => return,
                        Err(reason) => Event::Failure(reason),
                    }
                }
            };
            let _ = send.send(failure);
            wake.request();
        });
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    pub fn restore_connection(&mut self) -> bool {
        let Some(tx) = self.retry.as_mut().and_then(|r| r.waiting.take()) else {
            return false;
        };
        self.retry = None;
        self.tx = Some(tx);
        self.media
            .start(self.host.clone(), self.token.clone(), &self.identity);
        self.feedback.queue(Cue::Online);
        self.refresh_mutes();
        self.emit("get-server-settings", serde_json::json!({}));
        true
    }

    pub fn connection_bar(&mut self, root: &mut eg::Ui, p: Palette) {
        let ctx = &root.ctx().clone();
        let Some(retry) = &mut self.retry else { return };
        eg::Panel::top("offline")
            .show_separator_line(false)
            .frame(
                eg::Frame::new()
                    .fill(p.nav)
                    .inner_margin(eg::Margin::symmetric(14, 6)),
            )
            .show_inside(root, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(p.secondary, "Offline · Drafts kept here");
                    if retry.waiting.is_some() {
                        ui.colored_label(p.muted, "Reconnecting…");
                    } else {
                        let wait = retry
                            .next
                            .saturating_duration_since(Instant::now())
                            .as_secs_f32()
                            .ceil() as u32;
                        ui.colored_label(p.muted, format!("Retry in {wait}s"));
                        if widgets::hand(ui.link("Retry now")).clicked() {
                            retry.next = Instant::now();
                            ctx.request_repaint();
                        }
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn active() -> App {
        App {
            token: "test".into(),
            connected: true,
            active: json!({"code":"one","id":1}),
            identity: json!({"username":"guest","id":17}),
            user: "guest".into(),
            messages: vec![json!({"id":7,"content":"still here"})],
            draft: "writing".into(),
            ..Default::default()
        }
    }

    #[test]
    fn outage_discards_the_command_path_but_preserves_local_work() {
        let mut app = active();
        let (tx, mut rx) = crate::protocol::commands();
        app.tx = Some(tx);
        app.files.pending = Some(crate::files::Pending::Pasted(Arc::from([123])));
        app.nav.reply = Some(json!({"id":7}));
        app.nav.drafts.insert("two".into(), "other room".into());
        app.channels = vec![
            json!({"code":"one","voiceUsers":[{"id":7,"username":"Robin"}]}),
            json!({"code":"two","_voiceCount":3}),
        ];
        app.nav.live_in_channel.insert(7);
        app.failed("lost".into());
        assert!(app.connected && app.retry.is_some());
        assert!(app.nav.live_in_channel.is_empty());
        assert!(app.channels[0]["voiceUsers"].is_null());
        assert!(app.channels[1]["_voiceCount"].is_null());
        assert!(app.tx.is_none() && app.rx.is_none());
        app.draft.push_str(" offline");
        app.submit();
        app.history(None, None);
        app.select(json!({"code":"two"}));
        app.join_voice();
        app.action(
            &eg::Context::default(),
            json!({"id":7}),
            crate::messages::Action::Delete,
        );
        assert!(app.call.is_none() && app.nav.delete.is_none() && !app.nav.loading);
        assert_eq!(app.active["code"], "one");
        assert_eq!(app.nav.reply.as_ref().unwrap()["id"], 7);
        assert_eq!(app.messages.len(), 1);
        assert_eq!(app.draft, "writing offline");
        assert_eq!(app.nav.drafts["two"], "other room");
        assert_eq!(app.files.pending.as_ref().unwrap().bytes().unwrap(), [123]);
        assert!(rx.try_recv().is_err());
        assert_eq!(app.feedback.drain().collect::<Vec<_>>(), [Cue::Offline]);
        // An attempt's sender is quarantined until the server confirms membership.
        let (tx, mut rx) = crate::protocol::commands();
        app.retry.as_mut().unwrap().waiting = Some(tx);
        app.submit();
        assert!(rx.try_recv().is_err());
        app.packet("channels-list", &json!([{"code":"one","id":1}]));
        assert!(app.retry.is_none() && app.tx.is_some() && app.nav.loading);
        assert_eq!(app.draft, "writing offline");
        assert_eq!(app.nav.reply.as_ref().unwrap()["id"], 7);
        assert_eq!(app.feedback.drain().collect::<Vec<_>>(), [Cue::Online]);
        let commands = crate::protocol::drain(&mut rx)
            .map(|(op, _)| op)
            .collect::<Vec<_>>();
        assert!(commands.contains(&"get-messages") && commands.contains(&"enter-channel"));
        assert!(!commands
            .iter()
            .any(|op| matches!(*op, "send-message" | "voice-join" | "screen-share-started")));
    }

    #[test]
    fn a_revoked_session_drops_drafts_credentials_and_retries() {
        for denial in ["force-logout", "banned", "reject"] {
            let mut app = active();
            app.failed("lost".into());
            if denial == "reject" {
                app.receive(Event::Rejected);
            } else {
                app.packet(denial, &json!({}));
            }
            assert!(!app.connected && app.retry.is_none() && app.token.is_empty());
            assert!(app.draft.is_empty() && app.messages.is_empty() && app.tx.is_none());
        }
    }

    #[test]
    fn a_missing_room_cannot_inherit_a_draft_on_reconnect() {
        let mut app = active();
        app.failed("lost".into());
        app.retry.as_mut().unwrap().waiting = Some(protocol::commands().0);
        app.packet("channels-list", &json!([{"code":"two","id":2}]));
        assert_eq!(app.active["code"], "two");
        assert!(app.draft.is_empty() && app.messages.is_empty());
        assert_eq!(app.nav.drafts["one"], "writing");
    }

    #[test]
    fn retry_delay_grows_and_has_a_ceiling() {
        for (tries, seconds) in [(0, 1), (1, 2), (2, 4), (4, 16), (5, 30), (u32::MAX, 30)] {
            let wait = Retry::after_failure(tries)
                .next
                .saturating_duration_since(Instant::now());
            assert!(
                wait <= Duration::from_secs(seconds) && wait > Duration::from_secs(seconds - 1)
            );
        }
    }

    #[test]
    fn an_idle_client_can_sleep_until_a_worker_wakes_it() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let ctx = eg::Context::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let callback = calls.clone();
        ctx.set_request_repaint_callback(move |_| {
            callback.fetch_add(1, Ordering::Relaxed);
        });
        let mut app = active();
        let mut next = Duration::ZERO;
        for _ in 0..6 {
            let frame = ctx.run_ui(Default::default(), |root| app.pump(root.ctx()));
            next = frame.viewport_output[&eg::ViewportId::ROOT].repaint_delay;
        }
        assert!(next >= Duration::from_millis(9500), "{next:?}");
        let initial = calls.load(Ordering::Relaxed);
        let w = app.wake.clone();
        std::thread::spawn(move || w.request()).join().unwrap();
        assert!(calls.load(Ordering::Relaxed) > initial);
    }
}
