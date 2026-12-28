//! Privacy is applied before laying out the page. Private channels have no
//! widgets, hover text, previews or read receipts while the mode is active.
use crate::{
    eg, flag, icons as i, s,
    theme::{bold, Palette},
    widgets as w, App, Value, R,
};
use std::sync::atomic::Ordering::Relaxed;

impl App {
    fn public_room(&self, room: &Value) -> bool {
        if s(room, "code").is_empty() || flag(room, "is_forum") || flag(room, "is_calendar") {
            return false;
        }
        crate::chat::public_channel(room, &self.channels)
    }
    pub(crate) fn set_preferences(&mut self, next: crate::preferences::Preferences) {
        if next.streamer != self.prefs.streamer {
            self.addons.dirty = true;
        }
        if next.streamer && !self.prefs.streamer {
            self.security.hide();
            self.admin.reset();
            self.selection = Default::default();
            self.inbox.close();
            self.groups = Default::default();
            self.floating_dm = None;
            self.bots = Default::default();
            self.role_choice = None;
            self.messages.retain(|m| !crate::flag(m, "ephemeral"));
            self.feed.changed();
            self.receipts.close();
            self.discussions.leave();
            self.calendar.leave();
            self.picker.close();
            self.addons.open = false;
            self.nav.manage = false;
            self.nav.signout = false;
            self.nav.add = None;
            self.nav.extra.clear();
            self.nav.narrow = false;
            self.nav.member_drawer = false;
            self.nav.lookup = None;
            self.nav.pins = None;
            self.nav.floating_pins = None;
            self.nav.motion = Default::default();
            self.nav.edit = None;
            self.nav.delete = None;
            self.nav.find = false;
            self.nav.typing.clear();
            self.filter.clear();
            self.search.clear();
            self.nav.rooms = Default::default();
            self.media.close_viewers();
            self.dm.open = false;
            self.stop_activity();
            self.profiles.card = None;
            self.profiles.new_dm = false;
            self.board.open = false;
            self.board.cancel_recording();
            self.options.close_popups();
            self.files.leave_draft();
            self.player.stop();
            self.note = None;
            self.status.clear();
            self.outbox.pause_sends();
            if let Some(call) = &mut self.call {
                call.screen.unwatch();
                call.screen.close_share_editors();
                call.screen.stop_camera();
                if call.screen.choosing() {
                    call.screen.stop();
                }
            }
        }
        if self.prefs.streamer && !next.streamer && self.connected {
            self.emit("get-group-invites", serde_json::json!({}));
        }
        self.prefs = next;
    }
    pub(crate) fn public_chat(&self) -> bool {
        self.connected
            && self.retry.is_none()
            && self.public_room(&self.active)
            && self.channels.iter().any(|ch| {
                ch["code"] == self.active["code"]
                    && ch["id"] == self.active["id"]
                    && self.public_room(ch)
            })
    }
    pub(crate) fn streamer_chat(&mut self, root: &mut eg::Ui, p: Palette) {
        let ctx = &root.ctx().clone();
        let visible = self.public_chat();
        let mut choose = None;
        let mut leave = false;
        if self.connected {
            eg::Panel::top("streamer-channels")
                .frame(
                    eg::Frame::new()
                        .fill(p.nav)
                        .inner_margin(eg::Margin::symmetric(12, 8)),
                )
                .show_inside(root, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.;
                        let sharing = self
                            .call
                            .as_ref()
                            .is_some_and(|c| c.screen.live() || c.screen.requesting());
                        let width = ui.available_width()
                            - if sharing {
                                152.
                            } else if self.call.is_some() {
                                116.
                            } else {
                                44.
                            };
                        eg::ComboBox::from_id_salt("public-channels")
                            .width(width.clamp(140., 316.))
                            .truncate()
                            .selected_text(if visible {
                                crate::title(&self.active)
                            } else {
                                "Choose a public channel".into()
                            })
                            .show_ui(ui, |ui| {
                                let mut any = false;
                                for ch in self.channels.iter().filter(|c| self.public_room(c)) {
                                    any = true;
                                    if w::hand(ui.selectable_label(
                                        ch["code"] == self.active["code"],
                                        crate::title(ch),
                                    ))
                                    .clicked()
                                    {
                                        choose = Some(ch.clone());
                                    }
                                }
                                if !any {
                                    ui.colored_label(p.muted, "No public channels");
                                }
                            });
                        ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                            if let Some(call) = &mut self.call {
                                leave = w::tool_at(
                                    ui,
                                    p,
                                    i::PHONE_OFF,
                                    "Leave voice",
                                    false,
                                    30.,
                                    18.,
                                    p.danger,
                                )
                                .clicked();
                                let deaf = call.audio.deaf.load(Relaxed);
                                let mute = call.audio.mute.load(Relaxed);
                                if w::tool(
                                    ui,
                                    p,
                                    if deaf {
                                        i::HEADPHONE_OFF
                                    } else {
                                        i::HEADPHONES
                                    },
                                    if deaf { "Undeafen" } else { "Deafen" },
                                    deaf,
                                )
                                .clicked()
                                {
                                    call.deafen(!deaf);
                                }
                                if w::tool(
                                    ui,
                                    p,
                                    if mute || deaf { i::MIC_OFF } else { i::MIC },
                                    if mute { "Unmute" } else { "Mute" },
                                    mute,
                                )
                                .clicked()
                                    && !deaf
                                {
                                    call.mute(!mute);
                                }
                                if sharing
                                    && w::tool_at(
                                        ui,
                                        p,
                                        i::SQUARE_STOP,
                                        "Stop sharing",
                                        true,
                                        30.,
                                        18.,
                                        p.danger,
                                    )
                                    .clicked()
                                {
                                    call.screen.stop();
                                }
                            } else if visible
                                && self.voice_enabled()
                                && w::tool(ui, p, i::PHONE, "Join voice", false).clicked()
                            {
                                self.join_voice();
                            }
                        });
                    });
                });
        }
        if leave {
            self.call = None;
        }
        if let Some(room) = choose {
            self.select(room);
        }
        if self.public_chat() {
            self.message_area(root, p, self.addons.layout);
            self.dialogs(ctx, p);
            self.lightbox(ctx, p);
            self.show_picker(ctx, p);
            self.composer_dialog(ctx, p);
            self.picture_dialog(ctx, p);
            self.note_dialog(ctx, p);
        } else {
            eg::CentralPanel::default()
                .frame(eg::Frame::new().fill(p.bg))
                .show_inside(root, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space((ui.available_height() * 0.35).max(8.));
                        ui.label(w::glyph(i::EYE_OFF, 36., p.accent));
                        ui.add_space(7.);
                        let label = if !self.connected {
                            "Sign-in details hidden"
                        } else if self.retry.is_some() {
                            "Reconnecting…"
                        } else {
                            "Private conversation hidden"
                        };
                        ui.label(bold(label, 19.).color(p.text));
                        ui.label(R::new("Streamer Mode is on").color(p.secondary).size(14.));
                        ui.add_space(9.);
                        if w::hand(ui.button("Chat & privacy settings")).clicked() {
                            self.nav.settings = true;
                        }
                    });
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{json, theme};

    fn frame_text(app: &mut App, size: eg::Vec2) -> String {
        fn collect(out: &mut String, shape: &eg::Shape) {
            match shape {
                eg::Shape::Text(t) => {
                    out.push_str(t.galley.text());
                    out.push('\n');
                }
                eg::Shape::Vec(v) => v.iter().for_each(|s| collect(out, s)),
                _ => {}
            }
        }
        let ctx = eg::Context::default();
        theme::fonts(&ctx);
        Palette::default().apply(&ctx);
        let mut text = String::new();
        for _ in 0..4 {
            let output = ctx.run_ui(
                eg::RawInput {
                    screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |root| app.render(root),
            );
            for s in output.shapes {
                collect(&mut text, &s.shape);
            }
        }
        text
    }

    #[test]
    fn no_private_text_in_streamer_frames_at_either_width() {
        for size in [eg::vec2(416., 500.), eg::vec2(1200., 760.)] {
            let room = json!({"id":1,"code":"public","name":"Workshop"});
            let dm = json!({"id":2,"is_dm":1,"code":"private","name":"HiddenSecret","dm_target":{"username":"HiddenSecret"}});
            let mut app = App {
                identity: json!({"id":25,"username":"HiddenSecret"}),
                host: "https://HiddenSecret.invalid".into(),
                active: dm.clone(),
                channels: vec![room.clone(), dm],
                draft: "HiddenSecret pending draft".into(),
                messages: vec![
                    json!({"id":41,"user_id":8,"username":"HiddenSecret","channel_code":"private","content":"HiddenSecret message"}),
                ],
                ..Default::default()
            };
            app.nav.server = "HiddenSecret".into();
            app.nav.add = Some(false);
            app.nav.extra = "HiddenSecret".into();
            app.nav.signout = true;
            app.set_preferences(crate::preferences::Preferences {
                streamer: true,
                ..Default::default()
            });
            let signed_out = frame_text(&mut app, size);
            assert!(
                signed_out.contains("Sign-in details hidden")
                    && !signed_out.contains("HiddenSecret")
            );
            app.connected = true;
            let chat = frame_text(&mut app, size);
            assert!(chat.contains("Private conversation hidden") && !chat.contains("HiddenSecret"));
            assert_eq!(app.nav.last_read, 0);
            assert_eq!(app.draft, "HiddenSecret pending draft");
            assert!(app.nav.add.is_none() && !app.nav.signout);
            app.active = room;
            app.draft = "Workshop draft".into();
            app.messages = vec![
                json!({"id":3,"user_id":7,"username":"Painter","channel_code":"public","content":"Hello everyone","created_at":"2026-01-01 09:00:00"}),
            ];
            app.status = "HiddenSecret".into();
            let public = frame_text(&mut app, size);
            assert!(
                public.contains("Workshop")
                    && public.contains("Hello everyone")
                    && !public.contains("HiddenSecret"),
                "{public}"
            );
        }
    }

    #[test]
    fn privacy_follows_parent_and_fresh_channel_permissions() {
        let parent = json!({"id":1,"code":"parent","name":"Parent"});
        let child = json!({"id":2,"code":"child","name":"Child","parent_channel_id":1});
        let mut app = App {
            connected: true,
            active: child.clone(),
            channels: vec![parent, child],
            ..Default::default()
        };
        assert!(app.public_chat());
        for (key, flag) in [
            ("code_visibility", json!("private")),
            ("role_gate", json!("{\"roles\":[1]}")),
            ("roleGate", json!({"roles":[1]})),
            ("is_dm", json!(1)),
            ("is_group", json!(true)),
            ("e2e_enabled", json!(1)),
            ("is_private", json!(1)),
            ("is_nsfw", json!(true)),
            ("parent_channel_id", json!(2)),
            ("parent_channel_id", json!(99)),
        ] {
            app.channels[0][key] = flag;
            assert!(!app.public_chat(), "{key}");
            app.channels[0][key] = Value::Null;
        }
        assert!(app.public_chat());
        app.channels[1]["is_private"] = json!(true);
        assert!(!app.public_chat());
        app.channels.clear();
        assert!(!app.public_chat());
    }
}
