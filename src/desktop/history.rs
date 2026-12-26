//! The back stack contains room and root IDs, never a message, title or join
//! code. Resolve a visit against today's membership and signed-in identity.
use super::*;

#[derive(Clone, PartialEq)]
struct Visit {
    host: String,
    account: i64,
    room: i64,
    topic: Option<i64>,
}

#[derive(Default)]
pub(super) struct History {
    locations: Vec<Visit>,
    index: usize,
}
impl History {
    pub(super) fn record(&mut self, app: &App) {
        if app.host.is_empty() || !app.connected || app.retry.is_some() || app.prefs.streamer {
            return;
        }
        let (Some(room), Some(account)) = (app.active["id"].as_i64(), app.identity["id"].as_i64())
        else {
            return;
        };
        if room <= 0 || account <= 0 {
            return;
        }
        let topic = app.current_thread();
        if self.locations.get(self.index).is_some_and(|prev| {
            prev.host == app.host
                && prev.room == room
                && prev.account == account
                && prev.topic == topic
        }) {
            return;
        }
        self.locations.truncate(self.index + 1);
        self.locations.push(Visit {
            host: app.host.clone(),
            account,
            room,
            topic,
        });
        if self.locations.len() > 64 {
            self.locations.remove(0);
        }
        self.index = self.locations.len() - 1;
    }
    pub(super) fn can(&self, delta: isize) -> bool {
        self.index
            .checked_add_signed(delta)
            .is_some_and(|n| n < self.locations.len())
    }
    fn step(&mut self, delta: isize) -> Option<Visit> {
        if delta == 0 || !self.can(delta) {
            return None;
        }
        self.index = self.index.checked_add_signed(delta)?;
        self.locations.get(self.index).cloned()
    }
}
impl Desktop {
    pub(super) fn history_button_reserved(&self, name: &str) -> bool {
        self.overlay.uses_pointer(name)
            || std::iter::once(&self.active)
                .chain(self.parked.values())
                .any(|a| {
                    a.call.is_some()
                        && !a.devices.devices.input.push
                        && a.devices.devices.mute_key.as_deref() == Some(name)
                })
    }
    pub(super) fn travel(&mut self, delta: isize) {
        if self.prefs.streamer || !matches!(delta, -1 | 1) {
            return;
        }
        // Forget inaccessible steps. An old visit cannot open a sign-in
        // window or switch to someone else's account on the same server.
        while let Some(visit) = self.history.step(delta) {
            let app = if self.current == visit.host {
                Some(&self.active)
            } else {
                self.parked.get(&visit.host)
            };
            let target = app
                .filter(|a| a.connected && a.retry.is_none() && a.identity["id"] == visit.account)
                .and_then(|a| {
                    a.channels
                        .iter()
                        .find(|ch| ch["id"] == visit.room && ch["code"].is_string())
                })
                .cloned();
            if let Some(ch) = target {
                self.switch(visit.host);
                self.active.revisit(ch, visit.topic);
                return;
            }
            let i = self.history.index;
            self.history.locations.remove(i);
            // Return to the same cursor before looking for the next step.
            if delta > 0 {
                self.history.index = i - 1;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn app() -> App {
        let a = json!({"id":1,"code":"aa000001"});
        let b = json!({"id":2,"code":"aa000002"});
        App {
            connected: true,
            identity: json!({"id":3}),
            host: "https://example.org".into(),
            active: a.clone(),
            channels: vec![a, b],
            ..Default::default()
        }
    }
    #[test]
    fn history_truncates_after_back_and_ignores_a_replaced_code() {
        let mut state = app();
        let mut h = History::default();
        for id in [1, 2, 3, 3] {
            state.active["id"] = json!(id);
            h.record(&state);
        }
        assert_eq!(h.step(-1).unwrap().room, 2);
        state.active = json!({"id":2,"code":"ee000004"});
        h.record(&state);
        assert!(h.can(1));
        state.active["id"] = json!(4);
        h.record(&state);
        assert!(!h.can(1));
        assert_eq!(h.step(-1).unwrap().room, 2);
    }
    fn desktop() -> Desktop {
        let ctx = eg::Context::default();
        let image = ctx.load_texture(
            "test",
            eg::ColorImage::filled([2, 2], C::WHITE),
            Default::default(),
        );
        let mut ui = Desktop::new(image);
        ui.active = app();
        ui.current.clone_from(&ui.active.host);
        ui
    }
    #[test]
    fn back_and_forward_skip_lost_rooms_and_accounts() {
        let mut ui = desktop();
        for room in [1, 4, 5, 2] {
            ui.active.active["id"] = json!(room);
            ui.history.record(&ui.active);
        }
        ui.active.active = ui.active.channels[1].clone();
        ui.travel(-1);
        assert_eq!(ui.active.active["id"], 1);
        ui.travel(1);
        assert_eq!(ui.active.active["id"], 2);
        ui.active.identity["id"] = json!(4);
        ui.travel(-1);
        assert_eq!(ui.active.active["id"], 2);
        assert!(!ui.history.can(-1));
    }
    #[test]
    fn go_back_to_a_thread_and_forward_to_its_channel_without_losing_the_draft() {
        let mut ui = desktop();
        let post = json!({"id":18,"content":"Movie night","user_id":4,"thread":{"count":1}});
        ui.active.messages.push(post.clone());
        ui.history.record(&ui.active);
        ui.active.open_thread(&post, None);
        ui.history.record(&ui.active);
        assert_eq!(ui.active.current_thread(), Some(18));
        ui.active.discussions.leave();
        ui.history.record(&ui.active);
        ui.active.draft = "Keep this".into();
        ui.travel(-1);
        assert_eq!(ui.active.current_thread(), Some(18));
        ui.travel(1);
        assert!(ui.active.current_thread().is_none());
        assert_eq!(ui.active.draft, "Keep this");
    }
}
