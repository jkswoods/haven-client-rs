use crate::{
    chat::{avatar, preview},
    eg,
    extensions::catalog::Layout,
    flag, s,
    theme::{bold, Palette},
    time_ui, title, App,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

enum Action {
    File(crate::files::Attachment, bool),
    Reply,
    Copy,
    Edit,
    Delete,
    Pin,
    React(String),
    Jump,
}
fn body(m: &Value, dm: bool) -> String {
    let content = s(m, "content");
    if dm
        && (content.starts_with("E2E")
            || content.starts_with("[E2E")
            || content.starts_with("ENC:")
            || content.starts_with("e2e:")
            || flag(m, "encrypted"))
    {
        return "Encrypted message · unavailable in this build".into();
    }
    if content.is_empty() {
        return "Attachment".into();
    }
    content.to_string()
}
impl App {
    fn action(&mut self, ctx: &eg::Context, m: Value, a: Action) {
        let id = &m["id"];
        match a {
            Action::File(file, view) => self.retrieve(file, view),
            Action::Copy => ctx.copy_text(s(&m, "content").to_owned()),
            Action::Reply => {
                self.nav.reply = Some(m);
                self.nav.composer_focus = true;
            }
            Action::Edit => self.nav.edit = Some((m.clone(), s(&m, "content").to_owned())),
            Action::Delete => self.nav.delete = Some(m),
            Action::Pin => self.emit(
                if flag(&m, "pinned") {
                    "unpin-message"
                } else {
                    "pin-message"
                },
                json!({"messageId":id}),
            ),
            Action::React(emoji) => {
                let mine = m["reactions"].as_array().is_some_and(|r| {
                    r.iter()
                        .any(|a| a["user_id"] == self.identity["id"] && a["emoji"] == emoji)
                });
                self.emit(
                    if mine {
                        "remove-reaction"
                    } else {
                        "add-reaction"
                    },
                    json!({"messageId":id,"emoji":emoji}),
                );
            }
            Action::Jump => {
                self.filter.clear();
                self.nav.lookup = None;
                self.history(None, id.as_i64());
            }
        }
    }
    fn submit(&mut self) {
        let content = self.draft.trim();
        if !self.can_post()
            || (content.is_empty() && self.files.pending.is_none())
            || self.files.busy()
        {
            return;
        }
        let mut payload = json!({"code":self.active["code"],"content":content});
        if let Some(reply) = self.nav.reply.take() {
            payload["replyTo"] = reply["id"].clone();
        }
        if let Some(path) = self.files.pending.take() {
            self.begin_upload(path, payload)
        } else {
            self.emit("send-message", payload);
        }
        self.draft.clear();
        self.status.clear();
        if self.nav.current_slice || !self.filter.is_empty() {
            self.filter.clear();
            self.nav.lookup = None;
            self.history(None, None);
        }
    }
    fn compose(&mut self, ui: &mut eg::Ui, p: Palette) {
        if !self.status.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("×").clicked() {
                    self.status.clear();
                }
                ui.colored_label(p.danger, &self.status);
            });
        }
        if !self.addons.notice.is_empty() && !self.addons.open {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("×").clicked() {
                    self.addons.notice.clear();
                }
                ui.colored_label(p.secondary, &self.addons.notice);
            });
        }
        if !self.files.note.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(p.muted, &self.files.note);
                if !self.files.busy() && ui.small_button("Dismiss").clicked() {
                    self.files.note.clear()
                }
            });
        }
        if !self.can_post() {
            let msg = if self.active.is_null() {
                "Join a channel to start chatting."
            } else if flag(&self.active, "is_dm") || flag(&self.active, "is_group") {
                "Private chat is read only while native encryption is unavailable."
            } else if flag(&self.active, "is_forum") {
                "Forum posts are read only in this build."
            } else {
                "Read only"
            };
            ui.colored_label(p.muted, msg);
            return;
        }
        if !self.addons.draft.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Plugin draft");
                ui.colored_label(p.muted, preview(&self.addons.draft, 70));
                if ui.small_button("Insert").clicked() {
                    self.draft.push_str(&std::mem::take(&mut self.addons.draft));
                    self.nav.composer_focus = true;
                }
                if ui.small_button("Dismiss").clicked() {
                    self.addons.draft.clear();
                }
            });
        }
        if let Some(reply) = &self.nav.reply {
            let caption = format!(
                "Replying to {}  ·  {}",
                s(reply, "username"),
                preview(s(reply, "content"), 70)
            );
            ui.horizontal(|ui| {
                if ui.small_button("×").clicked() {
                    self.nav.reply = None;
                }
                ui.add(eg::Label::new(eg::RichText::new(caption).color(p.accent)).truncate());
            });
        }
        self.nav
            .typing
            .retain(|_, t| t.elapsed() < Duration::from_millis(3400));
        if !self.nav.typing.is_empty() {
            let names = self
                .nav
                .typing
                .keys()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            ui.colored_label(
                p.muted,
                format!(
                    "{names} {} typing…",
                    if self.nav.typing.len() > 1 {
                        "are"
                    } else {
                        "is"
                    }
                ),
            );
        }
        if let Some(file) = &self.files.pending {
            let title = preview(&file.file_name().unwrap_or_default().to_string_lossy(), 60);
            ui.horizontal(|ui| {
                ui.label(format!("Attached  ·  {title}"));
                if ui.small_button("Remove").clicked() {
                    self.files.pending = None;
                }
            });
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.files.busy(),
                    eg::Button::new(bold("+", 20.)).min_size(eg::vec2(36., 40.)),
                )
                .on_hover_text("Attach file")
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Attach a file")
                    .pick_file()
                {
                    self.files.pending = Some(path);
                }
            }
            let id = eg::Id::new(("composer", s(&self.active, "code")));
            let shortcut = ui.memory(|m| m.has_focus(id))
                && ui.input_mut(|i| i.consume_key(eg::Modifiers::NONE, eg::Key::Enter));
            let width = (ui.available_width() - 113.).max(70.);
            let editor = eg::ScrollArea::vertical()
                .id_salt("input")
                .max_height(132.)
                .max_width(width + 25.)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        eg::TextEdit::multiline(&mut self.draft)
                            .id(id)
                            .desired_rows(1)
                            .desired_width(width)
                            .return_key(eg::KeyboardShortcut::new(
                                eg::Modifiers::SHIFT,
                                eg::Key::Enter,
                            ))
                            .hint_text(format!("Message {}", title(&self.active)))
                            .margin(12),
                    )
                })
                .inner;
            if editor.changed()
                && !self.draft.is_empty()
                && self
                    .nav
                    .sent_typing
                    .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
            {
                self.emit("typing", json!({"code":self.active["code"]}));
                self.nav.sent_typing = Some(Instant::now());
            }
            let send = ui
                .add_enabled(
                    (!self.draft.trim().is_empty() || self.files.pending.is_some())
                        && !self.files.busy(),
                    eg::Button::new(bold("Send", 14.).color(p.on_accent))
                        .fill(p.accent)
                        .min_size(eg::vec2(76., 41.)),
                )
                .on_hover_text("Enter to send · Shift + Enter for a new line");
            if send.clicked() || shortcut {
                self.submit();
                self.nav.composer_focus = true;
            }
            if self.nav.composer_focus {
                editor.request_focus();
                self.nav.composer_focus = false;
            }
        });
    }
    fn row(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        layout: Layout,
        m: &Value,
        search: bool,
    ) -> Option<Action> {
        let mut action = None;
        let name = s(m, "username");
        let own = self.identity["id"].is_number() && self.identity["id"] == m["user_id"];
        let text = body(m, flag(&self.active, "is_dm"));
        let compact = layout == Layout::Compact;
        let anchor = m["id"]
            .as_i64()
            .is_some_and(|id| Some(id) == self.nav.anchor);
        let avatar_width = if compact { 27. } else { p.avatar };
        let fill = if anchor {
            p.active
        } else if layout == Layout::Braid {
            p.card
        } else {
            eg::Color32::TRANSPARENT
        };
        let rect = eg::Frame::new()
            .fill(fill)
            .corner_radius(p.radius)
            .inner_margin(if layout == Layout::Braid { 12 } else { 3 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    avatar(ui, p, name, avatar_width);
                    ui.add_space(if compact { 0. } else { 3. });
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = if compact { 1. } else { 4. };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().interact_size.y = 20.;
                            ui.label(
                                bold(preview(name, 28), if compact { 13. } else { 14. })
                                    .color(if own { p.accent } else { p.text }),
                            );
                            ui.label(
                                eg::RichText::new(time_ui::local(s(m, "created_at")))
                                    .size(12.)
                                    .color(p.muted),
                            )
                            .on_hover_text(s(m, "created_at"));
                            let badge = self.addons.badge(&m["id"]);
                            if !badge.is_empty() {
                                ui.label(eg::RichText::new(badge).size(12.).color(p.link));
                            }
                            if m["edited_at"].is_string() {
                                ui.colored_label(p.muted, "edited");
                            }
                            if flag(m, "pinned") {
                                ui.colored_label(p.accent, "pinned");
                            }
                            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                                ui.menu_button("•••", |ui| {
                                    if ui.button("Copy text").clicked() {
                                        action = Some(Action::Copy)
                                    }
                                    if search && ui.button("Jump to message").clicked() {
                                        action = Some(Action::Jump)
                                    }
                                    if self.can_post() {
                                        if ui.button("Reply").clicked() {
                                            action = Some(Action::Reply)
                                        }
                                        if own && ui.button("Edit").clicked() {
                                            action = Some(Action::Edit)
                                        }
                                        if ui
                                            .button(if flag(m, "pinned") {
                                                "Unpin"
                                            } else {
                                                "Pin message"
                                            })
                                            .clicked()
                                        {
                                            action = Some(Action::Pin)
                                        }
                                        if self.active["reactions_enabled"] != 0 {
                                            ui.horizontal(|ui| {
                                                for emoji in ["👍", "❤️", "😂", "🎉", "👀", "🔥"]
                                                {
                                                    if ui.small_button(emoji).clicked() {
                                                        action = Some(Action::React(emoji.into()))
                                                    }
                                                }
                                            });
                                        }
                                        if own
                                            && ui
                                                .button(
                                                    eg::RichText::new("Delete…").color(p.danger),
                                                )
                                                .clicked()
                                        {
                                            action = Some(Action::Delete)
                                        }
                                    }
                                    if action.is_some() {
                                        ui.close_menu();
                                    }
                                });
                            });
                        });
                        if let Some(reply) = m.get("replyContext").filter(|v| v.is_object()) {
                            ui.add(
                                eg::Label::new(
                                    eg::RichText::new(format!(
                                        "↳  {}   {}",
                                        s(reply, "username"),
                                        preview(s(reply, "content"), 78)
                                    ))
                                    .color(p.muted)
                                    .size(13.),
                                )
                                .truncate(),
                            );
                        }
                        for file in text.lines().filter_map(crate::files::parse).take(10) {
                            ui.horizontal_wrapped(|ui| {
                                if file.image && ui.button("Preview").clicked() {
                                    action = Some(Action::File(file.clone(), true));
                                }
                                if ui
                                    .button(format!("Save  ·  {}", preview(&file.name, 44)))
                                    .clicked()
                                {
                                    action = Some(Action::File(file.clone(), false));
                                }
                            });
                        }
                        let plain = text
                            .lines()
                            .filter(|line| crate::files::parse(line).is_none())
                            .collect::<Vec<_>>()
                            .join("\n");
                        if !plain.is_empty() {
                            let response = ui.add(
                                eg::Label::new(
                                    eg::RichText::new(&plain)
                                        .color(p.secondary)
                                        .size(if compact { 14. } else { 15.5 }),
                                )
                                .wrap()
                                .selectable(true),
                            );
                            response.context_menu(|ui| {
                                if ui.button("Copy text").clicked() {
                                    action = Some(Action::Copy);
                                    ui.close_menu();
                                }
                                if self.can_post() && ui.button("Reply").clicked() {
                                    action = Some(Action::Reply);
                                    ui.close_menu();
                                }
                            });
                        }
                        if let Some(rows) =
                            m["reactions"].as_array().filter(|rows| !rows.is_empty())
                        {
                            let mut groups = BTreeMap::<&str, Vec<&str>>::new();
                            for r in rows {
                                groups
                                    .entry(s(r, "emoji"))
                                    .or_default()
                                    .push(s(r, "username"));
                            }
                            ui.horizontal_wrapped(|ui| {
                                for (emoji, names) in groups {
                                    if ui
                                        .small_button(format!("{}  {}", emoji, names.len()))
                                        .on_hover_text(names.join(", "))
                                        .clicked()
                                        && self.can_post()
                                    {
                                        action = Some(Action::React(emoji.into()));
                                    }
                                }
                            });
                        }
                    });
                });
            })
            .response;
        if anchor {
            rect.scroll_to_me(Some(eg::Align::Center))
        }
        action
    }
    pub fn message_area(&mut self, ctx: &eg::Context, p: Palette, layout: Layout) {
        if self.nav.loading
            && self
                .nav
                .history
                .is_some_and(|t| t.elapsed() > Duration::from_secs(15))
        {
            self.nav.loading = false;
            self.status = "History request timed out. Refresh the channel to try again.".into();
        }
        eg::TopBottomPanel::bottom("composer")
            .frame(eg::Frame::new().fill(p.bg).inner_margin(15))
            .show(ctx, |ui| self.compose(ui, p));
        eg::CentralPanel::default().frame(eg::Frame::new().fill(p.bg).inner_margin(eg::Margin::symmetric(16,12))).show(ctx,|ui|{
            if self.active.is_null(){ui.heading("No channels yet");ui.label("Join with an invitation code or create a new channel using + in the sidebar.");return}
            if flag(&self.active,"is_nsfw")&&!self.nav.nsfw{
                ui.heading("Age-restricted channel");ui.label("This channel may contain sensitive material.");
                if ui.button("Show messages").clicked(){self.nav.nsfw=true;self.history(None,None)}
                return
            }
            let searching=!self.filter.is_empty();let filter=self.filter.to_lowercase();
            if searching{
                ui.horizontal(|ui|{
                    let count=self.nav.lookup.as_ref().map_or_else(||"Filtering loaded messages".to_owned(),|r|format!("{} of {} results",r.len(),self.nav.total));
                    ui.colored_label(p.muted,count);if ui.button("Clear search").clicked(){self.filter.clear();self.nav.lookup=None;}
                });
            }
            if self.nav.current_slice&&ui.button("Return to latest messages").clicked(){self.history(None,None)}
            let mut action=None;let mut older=None;let mut was_visible=false;
            let rows=if searching{self.nav.lookup.as_ref().unwrap_or(&self.messages)}else{&self.messages};
            let result=eg::ScrollArea::vertical().id_salt(("thread",s(&self.active,"code"),searching,self.nav.current_slice)).auto_shrink([false,false]).stick_to_bottom(!searching&&!self.nav.current_slice).show(ui,|ui|{
                if self.nav.loading{ui.spinner();}
                if self.nav.older&&!searching&&!self.nav.loading&&ui.button("Load older messages").clicked(){older=self.messages.first().and_then(|v|v["id"].as_i64());}
                if rows.is_empty()&&!self.nav.loading{
                    ui.add_space(18.);
                    ui.label(bold(if searching{"No results".into()}else{title(&self.active)},21.).color(p.text));
                    ui.colored_label(p.muted,if searching{"Try another search."}else{"No messages yet."});
                }
                let mut date=String::new();
                for m in rows {
                    if searching&&self.nav.lookup.is_none()&&!s(m,"content").to_lowercase().contains(&filter){continue}
                    let current=s(m,"created_at").get(..10).unwrap_or_default();
                    if !date.is_empty()&&current!=date{ui.separator();ui.colored_label(p.muted,current);}
                    date=current.into();
                    if let Some(a)=ui.push_id(m["id"].as_i64(),|ui|self.row(ui,p,layout,m,searching)).inner{action=Some((m.clone(),a));}
                    if self.nav.anchor.is_some()&&m["id"].as_i64()==self.nav.anchor{was_visible=true;}
                    ui.add_space(if layout==Layout::Compact{1.}else{p.gap*0.7});
                }
            });
            if was_visible{self.nav.anchor=None}
            if let Some((m,a))=action{self.action(ctx,m,a)}
            if let Some(id)=older{self.history(Some(id),None)}
            let at_end=result.state.offset.y+result.inner_rect.height()+5.>=result.content_size.y;
            if !searching&&!self.nav.current_slice&&at_end&&ctx.input(|i|i.focused)&&!self.addons.open&&!self.board.open{
                if let Some(id)=self.messages.last().and_then(|m|m["id"].as_i64()).filter(|id|*id>self.nav.last_read){
                    self.nav.last_read=id;
                    self.emit("mark-read",json!({"code":self.active["code"],"messageId":id}));
                    if let Some(c)=self.channels.iter_mut().find(|c|c["code"]==self.active["code"]){c["unreadCount"]=json!(0);}
                }
            }
        });
    }
    pub fn dialogs(&mut self, ctx: &eg::Context, p: Palette) {
        if let Some(create) = self.nav.add {
            let response = eg::Modal::new("join".into()).show(ctx, |ui| {
                ui.set_width(325.);
                ui.label(bold(
                    if create {
                        "Create a channel"
                    } else {
                        "Join a channel"
                    },
                    20.,
                ));
                let e = ui.add(
                    eg::TextEdit::singleline(&mut self.nav.extra)
                        .desired_width(310.)
                        .margin(10)
                        .hint_text(if create {
                            "Channel name"
                        } else {
                            "Invitation code"
                        }),
                );
                ui.horizontal(|ui| {
                    let ready = !self.nav.extra.trim().is_empty();
                    if ui
                        .add_enabled(
                            ready,
                            eg::Button::new(if create { "Create" } else { "Join" }),
                        )
                        .clicked()
                        || ready && e.lost_focus() && ui.input(|i| i.key_pressed(eg::Key::Enter))
                    {
                        if create {
                            self.emit("create-channel", json!({"name":self.nav.extra.trim()}))
                        } else {
                            self.emit("join-channel", json!({"code":self.nav.extra.trim()}))
                        }
                        self.nav.add = None;
                        self.nav.extra.clear();
                    }
                    if ui.button("Cancel").clicked() {
                        self.nav.add = None;
                    }
                });
            });
            if response.should_close() {
                self.nav.add = None;
            }
        }
        if let Some((msg, text)) = &mut self.nav.edit {
            let mut finish = false;
            let mut payload = None;
            let response=eg::Modal::new("edit".into()).show(ctx,|ui|{
                ui.set_width(395.);ui.label(bold("Edit message",20.));
                ui.add(eg::TextEdit::multiline(text).desired_rows(4).desired_width(366.).margin(9));
                ui.horizontal(|ui|{
                    if ui.add_enabled(!text.trim().is_empty(),eg::Button::new("Save changes")).clicked(){
                        payload=Some(json!({"channelCode":self.active["code"],"messageId":msg["id"],"content":text.trim()}));finish=true;
                    }
                    if ui.button("Cancel").clicked(){finish=true;}
                });
            });
            if let Some(data) = payload {
                self.emit("edit-message", data);
            }
            if finish || response.should_close() {
                self.nav.edit = None;
            }
        }
        if let Some(msg) = self.nav.delete.clone() {
            let response = eg::Modal::new("delete".into()).show(ctx, |ui| {
                ui.set_width(350.);
                ui.label(bold("Delete this message?", 20.));
                ui.label(preview(s(&msg, "content"), 160));
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        self.nav.delete = None;
                    }
                    if ui
                        .button(bold("Delete message", 14.).color(p.danger))
                        .clicked()
                    {
                        self.emit(
                            "delete-message",
                            json!({"channelCode":self.active["code"],"messageId":msg["id"]}),
                        );
                        self.nav.delete = None;
                    }
                });
            });
            if response.should_close() {
                self.nav.delete = None;
            }
        }
    }
}
