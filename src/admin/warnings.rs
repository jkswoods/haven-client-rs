//! Only the recipient can mark a warning read. Suppress it during capture,
//! and never forward staff text to plugins, toasts, or the game overlay.
use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(crate) struct Warnings {
    loaded: bool,
    request: Option<u64>,
    queue: VecDeque<(i64, String, String)>,
}
impl Warnings {
    pub fn push(&mut self, row: &Value) {
        let Some(id) = row["id"].as_i64().filter(|n| *n > 0) else {
            return;
        };
        let reason = s(row, "reason").trim();
        if reason.is_empty()
            || self.queue.len() >= 50
            || self.queue.iter().any(|(n, _, _)| *n == id)
        {
            return;
        }
        self.queue
            .push_back((id, preview(reason, 500), preview(s(row, "createdAt"), 35)));
    }
    pub fn response(&mut self, id: u64, data: &Value) -> bool {
        if self.request != Some(id) {
            return false;
        }
        self.request = None;
        if data["ok"] == true {
            for row in operations::field(data, "warnings").iter().take(50) {
                self.push(row);
            }
        }
        true
    }
}
impl App {
    pub(crate) fn sharing_display(&self) -> bool {
        self.call
            .as_ref()
            .is_some_and(|c| c.screen.live() || c.screen.requesting() || c.screen.choosing())
    }
    pub(crate) fn warning_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        if self.prefs.streamer
            || self.sharing_display()
            || !self.connected
            || self.tx.is_none()
            || self.retry.is_some()
            || self.guest()
        {
            return;
        }
        if !self.warnings.loaded {
            self.warnings.loaded = true;
            self.warnings.request = Some(self.request("get-pending-warnings", json!({})));
        }
        let Some((id, reason, when)) = self.warnings.queue.front() else {
            return;
        };
        let id = *id;
        let acknowledge =
            w::dialog::modal(ctx, eg::Id::new(("server_warning", self.session_id, id)), p)
                .show(ctx, |ui| {
                    eg::Frame::NONE
                        .inner_margin(16)
                        .show(ui, |ui| {
                            ui.set_width((ctx.content_rect().width() - 68.).clamp(230., 424.));
                            ui.label(bold("Warning from server staff", 18.));
                            ui.label(
                                R::new(format!(
                                    "{}  ·  {}",
                                    preview(&self.nav.server, 60),
                                    crate::time_ui::local(when)
                                ))
                                .color(p.secondary),
                            );
                            ui.add_space(8.);
                            eg::ScrollArea::vertical()
                                .max_height((ctx.content_rect().height() - 220.).max(70.))
                                .show(ui, |ui| {
                                    ui.label(reason);
                                });
                            ui.add_space(12.);
                            w::hand(ui.button("Mark as read")).clicked()
                        })
                        .inner
                })
                .inner;
        if acknowledge {
            self.emit("ack-mod-warning", json!({"id":id}));
            self.warnings.queue.pop_front();
            if self.warnings.queue.len() == 49 {
                self.warnings.loaded = false;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::dialog::harness::Dialog;
    #[test]
    fn unseen_and_live_warning_coalesce_and_only_a_read_click_acknowledges() {
        let (tx, mut rx) = crate::protocol::commands();
        let app = App {
            connected: true,
            identity: json!({"id":33}),
            tx: Some(tx),
            ..Default::default()
        };
        let mut ui = Dialog::new(app, eg::vec2(520., 480.), |app, ctx, p| {
            app.warning_dialog(ctx, p)
        });
        ui.item.prefs.streamer = true;
        let notice = json!({"id":3,"reason":"An example warning"});
        ui.item.packet("mod-warning", &notice);
        assert!(ui.matches("An example warning").is_empty());
        assert!(rx.try_recv().is_err());
        ui.item.prefs.streamer = false;
        assert_eq!(ui.matches("An example warning").len(), 1);
        let req = rx.try_recv().unwrap().1;
        assert_eq!(req[1], "get-pending-warnings");
        ui.item.warnings.response(
            req[0].as_u64().unwrap(),
            &json!({"ok":true,"warnings":[notice]}),
        );
        assert_eq!(ui.item.warnings.queue.len(), 1);
        ui.click("Mark as read");
        assert_eq!(rx.try_recv().unwrap(), ("ack-mod-warning", json!({"id":3})));
        assert!(rx.try_recv().is_err());
    }
}
