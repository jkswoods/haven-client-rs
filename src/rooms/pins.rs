//! Keep a single movable reference panel per server. Store only excerpts,
//! drop them on revocation and always reopen through the normal history path.
use super::*;

struct Pin {
    id: i64,
    author: String,
    body: String,
    unchecked: bool,
}
#[derive(Default)]
pub(crate) struct Panel {
    code: String,
    channel: i64,
    rows: Vec<Pin>,
    waiting: Option<Instant>,
}
fn excerpts(values: &[Value]) -> Vec<Pin> {
    values
        .iter()
        .filter(|m| crate::inbox::valid(m))
        .take(200)
        .map(|m| {
            let text = dm::readable(m);
            Pin {
                id: m["id"].as_i64().unwrap(),
                author: preview(s(m, "username"), 40),
                unchecked: flag(m, "_unchecked_preview"),
                body: if text.contains("/uploads/") {
                    "Attachment".into()
                } else {
                    crate::rich::excerpt(text)
                },
            }
        })
        .collect()
}
impl App {
    fn pin_source(&self, code: &str, id: i64) -> Option<&Value> {
        if self.prefs.streamer
            || !self.connected
            || self.retry.is_some()
            || id <= 0
            || code.is_empty()
        {
            return None;
        }
        self.channels.iter().find(|ch| {
            ch["id"] == id
                && ch["code"] == code
                && !flag(ch, "is_calendar")
                && !flag(ch, "is_forum")
                && crate::chat::public_channel(ch, &self.channels)
        })
    }
    pub(super) fn movable_pins(&self) -> bool {
        self.pin_source(
            s(&self.active, "code"),
            self.active["id"].as_i64().unwrap_or_default(),
        )
        .is_some()
    }
    pub(super) fn pop_pins(&mut self) {
        if !self.movable_pins() {
            return;
        }
        let Some(values) = self.nav.pins.take() else {
            return;
        };
        let code = s(&self.active, "code").to_owned();
        let channel = self.active["id"].as_i64().unwrap();
        self.nav.member_drawer = false;
        self.nav.floating_pins = Some(Panel {
            code,
            channel,
            rows: excerpts(&values),
            waiting: None,
        });
    }
    pub(crate) fn pin_event(&mut self, event: &str, data: &Value) {
        let Some(panel) = &mut self.nav.floating_pins else {
            return;
        };
        if data["channelCode"] != panel.code {
            return;
        }
        match event {
            "pinned-messages" => {
                if let Some(rows) = data["pins"].as_array() {
                    let mut safe = rows.iter().take(200).cloned().collect::<Vec<_>>();
                    for row in &mut safe {
                        crate::messages::sensitivity::check_excerpt(
                            &self.active,
                            &self.messages,
                            &panel.code,
                            row,
                        );
                    }
                    panel.rows = excerpts(&safe);
                    panel.waiting = None;
                }
            }
            "messages-moved" => {
                if let Some(ids) = data["messageIds"].as_array() {
                    panel.rows.retain(|pin| !ids.iter().any(|id| *id == pin.id));
                }
            }
            "message-unpinned" | "message-deleted" | "message-nsfw" | "message-burned" => {
                panel
                    .rows
                    .retain(|pin| data["messageId"] != pin.id && data["id"] != pin.id);
            }
            "message-edited" | "message-pinned" => {
                let affected = panel.rows.iter().any(|pin| data["messageId"] == pin.id);
                if affected {
                    panel.rows.retain(|pin| data["messageId"] != pin.id);
                }
                if (affected || event == "message-pinned")
                    && panel.waiting.is_none()
                    && self.nav.pins.is_none()
                {
                    panel.waiting = Some(Instant::now());
                    let code = panel.code.clone();
                    self.emit("get-pinned-messages", json!({"code":code}));
                }
            }
            _ => {}
        }
    }
    pub(super) fn pinned_window(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(mut panel) = self.nav.floating_pins.take() else {
            return;
        };
        let Some(room) = self.pin_source(&panel.code, panel.channel) else {
            return;
        };
        let mut open = true;
        let mut jump = None;
        let mut dock = false;
        let max = (ctx.content_rect().size() - eg::vec2(46., 90.)).max(eg::vec2(210., 150.));
        let name = format!("Pins · {}", title(room));
        let here = self.active["code"] == panel.code;
        eg::Window::new(name)
            .id(eg::Id::new(("floating-pins", self.session_id)))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .max_size(max)
            .min_size(max.min(eg::vec2(250., 166.)))
            .default_size(max.min(eg::vec2(326., 374.)))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if w::hand(ui.button("Return to channel")).clicked() {
                        dock = true;
                    }
                    if panel
                        .waiting
                        .is_some_and(|t| t.elapsed() > Duration::from_secs(8))
                    {
                        panel.waiting = None;
                    }
                    if panel.waiting.is_some() {
                        ui.spinner();
                    } else if w::hand(ui.button("Refresh")).clicked() {
                        panel.waiting = Some(Instant::now());
                        self.emit("get-pinned-messages", json!({"code":panel.code}));
                    }
                });
                eg::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if panel.rows.is_empty() {
                            ui.weak("No public pins to show.");
                        }
                        for pin in &panel.rows {
                            ui.separator();
                            ui.label(bold(&pin.author, 13.).color(p.secondary));
                            if w::hand(
                                ui.add(
                                    eg::Label::new(if pin.unchecked {
                                        "Open the original message"
                                    } else {
                                        &pin.body
                                    })
                                    .wrap()
                                    .sense(eg::Sense::click())
                                    .selectable(false),
                                ),
                            )
                            .on_hover_text("Jump to message")
                            .clicked()
                            {
                                jump = Some(pin.id);
                            }
                            if pin.unchecked {
                                ui.push_id(pin.id, |ui| {
                                    crate::messages::sensitivity::peek(ui, &pin.body)
                                });
                            }
                        }
                    });
            });
        if dock || jump.is_some() {
            let room = room.clone();
            self.filter.clear();
            self.nav.lookup = None;
            self.nav.narrow = false;
            if !here {
                self.select_around(room, jump);
            } else if let Some(id) = jump {
                self.history(None, Some(id));
            }
            if dock {
                self.nav.pins = Some(vec![]);
                self.emit("get-pinned-messages", json!({"code":panel.code}));
                return;
            }
        }
        if open {
            self.nav.floating_pins = Some(panel);
        }
    }
}

#[test]
fn floating_pins_follow_live_grants_and_only_a_jump_changes_the_conversation() {
    use crate::widgets::dialog::harness::Dialog;
    for size in [eg::vec2(520., 480.), eg::vec2(1160., 770.)] {
        let source = json!({"id":1,"code":"source","name":"source"});
        let target = json!({"id":2,"code":"target","name":"target"});
        let mut app = App {
            connected: true,
            active: source.clone(),
            channels: vec![source, target.clone()],
            ..Default::default()
        };
        app.nav.pins = Some(vec![
            json!({"id":41,"content":"Public pin","username":"River"}),
            json!({"id":42,"content":"temporary","destruct_at":"soon"}),
            json!({"id":43,"nsfw":true,"content":"restricted"}),
        ]);
        app.pop_pins();
        app.active = target;
        app.draft = "other channel".into();
        let mut ui = Dialog::new(app, size, App::pinned_window);
        assert!(ui.visible("Public pin"));
        assert!(!ui.visible("temporary") && !ui.visible("restricted"));
        assert_eq!(ui.item.active["id"], 2);
        ui.click("Public pin");
        assert_eq!(ui.item.active["id"], 1);
        ui.item.channels[0]["is_private"] = json!(true);
        assert!(!ui.visible("Public pin") && ui.item.nav.floating_pins.is_none());
    }
}
