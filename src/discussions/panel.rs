use super::*;
impl App {
    // Keep the same identity, avatar shape and role colour as the chat feed.
    // Reserve room for the time and actions before truncating a long name.
    pub(super) fn discussion_author(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        m: &Value,
        max: f32,
        face: f32,
    ) -> Option<(i64, eg::Rect)> {
        let uid = m["user_id"].as_i64().filter(|&v| v > 0);
        let sense = if uid.is_some() {
            eg::Sense::click()
        } else {
            eg::Sense::hover()
        };
        let name = preview(s(m, "username"), 28);
        let (rect, avatar) = ui.allocate_exact_size(eg::Vec2::splat(face), sense);
        self.avatar_at(ui, p, self.message_person(m), rect, p.nav, false);
        let width = w::text_width(
            ui,
            &name,
            eg::FontId::new(13.5, eg::FontFamily::Name("Semibold".into())),
        ) + 1.;
        let width = width.min((max - face - ui.spacing().item_spacing.x).max(30.));
        let text = ui.add_sized(
            eg::vec2(width, face),
            eg::Label::new(bold(&name, 13.5).color(self.name_color(&m["user_id"], p)))
                .truncate()
                .selectable(false)
                .sense(sense),
        );
        let id = uid?;
        let hint = if ui.ctx().viewport_id() != eg::ViewportId::ROOT {
            "View profile in Haven"
        } else if m["persona_id"].is_i64() {
            "View the account behind this persona"
        } else {
            self.prefs.language.tr("View profile")
        };
        let zone = rect.union(text.rect);
        let avatar = w::hand(avatar).on_hover_text(hint);
        let text = w::hand(text).on_hover_text(hint);
        (avatar.clicked() || text.clicked()).then_some((id, zone))
    }

    fn reply_menu(&mut self, ui: &mut eg::Ui, parent: i64, m: &Value) {
        if w::hand(ui.button("Copy text")).clicked() {
            ui.ctx().copy_text(dm::readable(m).to_owned());
            ui.close();
        }
        if let Some(link) = self.post_link(m) {
            if w::hand(ui.button("Copy link")).clicked() {
                ui.ctx().copy_text(link);
                ui.close();
            }
        }
        if self.can_unthread(m) && w::hand(ui.button("Move to channel…")).clicked() {
            self.choose_reply(parent, m);
            ui.close();
        }
    }

    /// Reserve the member column on a wide window. In compact mode the same
    /// content can be read without shrinking the main timeline to a sliver.
    pub(crate) fn thread_panel(&mut self, root: &mut eg::Ui, p: Palette) -> bool {
        let Some(mut r) = self.discussions.current.take() else {
            return false;
        };
        if !self.discussion_access()
            || !self.can_discuss(&r.parent)
            || self.active["code"] != r.key.0
        {
            return false;
        }
        let ctx = root.ctx().clone();
        let compact = root.available_width() < 676.;
        let docked = !compact && r.view == View::Dock;
        let mut close = false;
        let id = eg::Id::new(("thread-reader", self.session_id, &r.key));
        if r.view == View::Window {
            close = self.thread_window(&ctx, p, &mut r);
        } else if r.view == View::Floating {
            let mut open = true;
            let max = (ctx.content_rect().size() - eg::vec2(44., 88.)).max(eg::vec2(220., 200.));
            eg::Window::new(if flag(&self.active, "is_forum") {
                "Topic"
            } else {
                "Thread"
            })
            .id(id)
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(max.min(eg::vec2(390., 520.)))
            .min_size(max.min(eg::vec2(298., 288.)))
            .max_size(max)
            .show(&ctx, |ui| {
                close = self.reader(ui, p, &mut r);
            });
            close |= !open;
        } else if compact {
            let result = w::dialog::modal(&ctx, id, p)
                .frame(w::panel(p).inner_margin(14))
                .show(&ctx, |ui| {
                    let size =
                        (ctx.content_rect().size() - eg::vec2(62., 78.)).max(eg::vec2(210., 202.));
                    ui.set_width(size.x.min(500.));
                    ui.set_height(size.y.min(700.));
                    close = self.reader(ui, p, &mut r);
                });
            close |= result.should_close();
        } else {
            eg::Panel::right(id)
                .resizable(true)
                .default_size(360.)
                .size_range(300. ..=(root.available_width() * 0.57).min(610.))
                .frame(eg::Frame::new().fill(p.nav).inner_margin(12))
                .show_inside(root, |ui| {
                    close = self.reader(ui, p, &mut r);
                });
        }
        if !close {
            self.discussions.current = Some(r);
        }
        docked
    }

    fn thread_window(&mut self, ctx: &eg::Context, p: Palette, r: &mut Reader) -> bool {
        // Never put channel names, server names or message text in OS chrome.
        let id = eg::ViewportId::from_hash_of(("haven-thread", self.session_id, &r.key));
        let builder = eg::ViewportBuilder::default()
            .with_title("Haven · Discussion")
            .with_inner_size([444., 610.])
            .with_min_inner_size([334., 340.])
            .with_resizable(true)
            .with_decorations(false);
        let mut close = false;
        ctx.show_viewport_immediate(id, builder, |root, class| {
            if class != eg::ViewportClass::Immediate {
                r.view = View::Floating;
                return;
            }
            if root.input(|i| i.viewport().close_requested()) {
                close = true;
                return;
            }
            if !root.ctx().egui_wants_keyboard_input()
                && root.input_mut(|i| i.consume_key(eg::Modifiers::NONE, eg::Key::Escape))
            {
                r.view = View::Dock;
                return;
            }
            crate::desktop::resize(root.ctx());
            eg::CentralPanel::default()
                .frame(eg::Frame::new().fill(p.nav).inner_margin(14))
                .show_inside(root, |ui| close = self.reader(ui, p, r));
        });
        if close || r.view != View::Window {
            ctx.request_repaint_of(eg::ViewportId::ROOT);
        }
        close
    }
    fn reader(&mut self, ui: &mut eg::Ui, p: Palette, r: &mut Reader) -> bool {
        let mut close = false;
        let forum = flag(&self.active, "is_forum");
        if r.view == View::Window {
            let rect =
                eg::Rect::from_min_size(ui.cursor().min, eg::vec2(ui.available_width(), 32.));
            if ui
                .interact(rect, ui.id().with("move-thread"), eg::Sense::drag())
                .drag_started()
            {
                ui.ctx().send_viewport_cmd(eg::ViewportCommand::StartDrag);
            }
        }
        ui.horizontal(|ui| {
            let title = if forum {
                if r.blog {
                    "Post"
                } else {
                    "Topic"
                }
            } else {
                "Thread"
            };
            ui.label(bold(title, 16.).color(p.text));
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if r.view != View::Floating {
                    close = w::tool(ui, p, i::X, "Close thread", false).clicked();
                }
                if r.view != View::Dock
                    && w::tool(ui, p, i::PANEL_RIGHT, "Dock thread", false).clicked()
                {
                    r.view = View::Dock;
                }
                if r.view != View::Window
                    && w::tool(ui, p, i::EXTERNAL_LINK, "Open in a separate window", false)
                        .clicked()
                {
                    r.view = View::Window;
                    ui.ctx().request_repaint_of(eg::ViewportId::ROOT);
                }
                if r.view == View::Dock
                    && w::tool(ui, p, i::PANELS_TOP_LEFT, "Float thread in Haven", false).clicked()
                {
                    r.view = View::Floating;
                }
                if let Some(link) = self.post_link(&r.parent) {
                    if w::tool(ui, p, i::LINK, "Copy link to the original post", false).clicked() {
                        ui.ctx().copy_text(link);
                    }
                }
            });
        });
        if close {
            return true;
        }
        ui.separator();
        if let Some(at) = r.loading {
            let wait = WAIT.saturating_sub(at.elapsed());
            if !wait.is_zero() {
                ui.ctx().request_repaint_after(wait);
            } else {
                r.loading = None;
            }
        }
        let writable = self.reply_allowed(r);
        let author = r.blog && self.identity["id"] == r.parent["user_id"];
        let height = if !r.ready || !writable {
            36.
        } else {
            let mode = self.discussions.drafts.get(&r.key);
            let extra = author || mode.is_some_and(|d| d.reply.is_some() || d.uncertain);
            if extra {
                118.
            } else {
                90.
            }
        };
        let available = ui.available_rect_before_wrap();
        let mut footer = available;
        footer.min.y = (available.max.y - height).max(available.min.y + 60.);
        let mut list = available;
        list.max.y = footer.min.y - 5.;
        let mut top = w::dialog::region(ui, list, "discussion-rows");
        let mut action = None;
        let mut reply = None;
        let mut reveal = None;
        let mut found = false;
        let area = eg::ScrollArea::vertical()
            .id_salt(("replies", r.key.1))
            .stick_to_bottom(!forum && r.jump.is_none())
            .auto_shrink([false, false])
            .show(&mut top, |ui| {
                ui.set_width(ui.available_width());
                if !s(&r.parent, "title").is_empty() {
                    ui.label(bold(s(&r.parent, "title"), 16.));
                }
                let first = r.replies.len().saturating_sub(r.expanded);
                let rows = &r.replies[first..];
                if first > 0
                    && w::hand(ui.link(format!("Show {} earlier", first.min(80)))).clicked()
                {
                    r.expanded += 80;
                }
                let mut comments = false;
                for m in std::iter::once(&r.parent)
                    .chain(rows.iter().filter(|m| r.blog && flag(m, "post_part")))
                    .chain(rows.iter().filter(|m| !r.blog || !flag(m, "post_part")))
                {
                    let Some(id) = id_of(m) else { continue };
                    let parent = id == r.key.1;
                    if r.blog && !parent && !flag(m, "post_part") && !comments {
                        comments = true;
                        ui.label(bold("Comments", 15.).color(p.secondary));
                    }
                    let row = ui
                        .push_id(id, |ui| {
                            if crate::messages::sensitive(m)
                                && !self.discussions.revealed.contains(&id)
                            {
                                if w::hand(ui.button("Sensitive content · Show")).clicked() {
                                    reveal = Some(id);
                                }
                                return;
                            }
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.;
                                let side = if ui.spacing().interact_size.y >= 32. {
                                    34.
                                } else {
                                    26.
                                };
                                let tools = if parent {
                                    0.
                                } else {
                                    (side + 6.) * if writable { 2. } else { 1. }
                                };
                                let full_time = time_ui::local(s(m, "created_at"));
                                let compact = ui.available_width() - tools < 204.;
                                let stamp = if compact {
                                    time_ui::clock(s(m, "created_at"))
                                } else {
                                    full_time.clone()
                                };
                                let reserve =
                                    w::text_width(ui, &stamp, eg::FontId::proportional(11.)) + 16.;
                                let space = ui.available_width() - tools - reserve;
                                if let Some((uid, rect)) =
                                    self.discussion_author(ui, p, m, space, 23.)
                                {
                                    if ui.ctx().viewport_id() == eg::ViewportId::ROOT {
                                        self.profile_at(uid, rect);
                                    } else {
                                        self.open_profile(uid);
                                        ui.ctx().send_viewport_cmd_to(
                                            eg::ViewportId::ROOT,
                                            eg::ViewportCommand::Focus,
                                        );
                                        ui.ctx().request_repaint_of(eg::ViewportId::ROOT);
                                    }
                                }
                                ui.add(
                                    eg::Label::new(R::new(stamp).size(11.).color(p.muted))
                                        .truncate(),
                                )
                                .on_hover_text(full_time);
                                if !parent {
                                    ui.with_layout(
                                        eg::Layout::right_to_left(eg::Align::Center),
                                        |ui| {
                                            let more = w::tool_at(
                                                ui,
                                                p,
                                                i::ELLIPSIS,
                                                "Reply options",
                                                false,
                                                side,
                                                16.,
                                                p.secondary,
                                            );
                                            eg::Popup::menu(&more)
                                                .show(|ui| self.reply_menu(ui, r.key.1, m));
                                            if writable
                                                && w::tool_at(
                                                    ui,
                                                    p,
                                                    i::REPLY,
                                                    "Reply",
                                                    false,
                                                    side,
                                                    16.,
                                                    p.secondary,
                                                )
                                                .clicked()
                                            {
                                                reply = Some((id, preview(s(m, "username"), 28)));
                                            }
                                        },
                                    );
                                }
                            });
                            if m["replyContext"].is_object() {
                                let quoted = &m["replyContext"];
                                ui.add(
                                    eg::Label::new(
                                        R::new(format!("↳ {}", preview(s(quoted, "username"), 40)))
                                            .color(p.muted)
                                            .size(12.),
                                    )
                                    .truncate(),
                                );
                            }
                            if let Some(a) = self.message_content(ui, p, m, 14.) {
                                action = Some((m.clone(), a));
                            }
                            ui.separator();
                        })
                        .response;
                    if r.jump == Some(id) {
                        row.scroll_to_me(Some(eg::Align::Center));
                        found = true;
                    }
                }
                if r.ready && r.replies.is_empty() {
                    ui.colored_label(p.muted, "No replies yet.");
                }
            });
        if found {
            r.jump = None;
        }
        if let Some(id) = reveal {
            self.discussions.revealed.insert(id);
        }
        if r.read_pending
            && r.ready
            && area.state.offset.y + area.inner_rect.height() >= area.content_size.y - 3.
            && ui.ctx().input(|i| i.focused)
        {
            self.emit("mark-thread-read", json!({"parentId":r.key.1}));
            r.read_pending = false;
            if let Some(m) = self.messages.iter_mut().find(|m| m["id"] == r.key.1) {
                set_read(m);
                self.feed.changed();
            }
        }
        if let Some((m, a)) = action {
            self.action(ui.ctx(), m, a);
        }
        let mut form = w::dialog::region(ui, footer, "thread-reply");
        let ui = &mut form;
        if !r.ready {
            if r.loading.is_some() {
                ui.label("Loading replies…");
            } else if w::hand(ui.button("Try loading replies again")).clicked() {
                r.loading = Some(Instant::now());
                self.emit("get-thread-messages", json!({"parentId":r.key.1}));
            }
        } else if !writable {
            ui.colored_label(
                p.muted,
                if flag(&r.parent, "closed") {
                    "This topic is closed."
                } else {
                    "Read only"
                },
            );
        } else {
            let focus = reply.is_some();
            let mut draft = self.discussions.drafts.remove(&r.key).unwrap_or_default();
            if let Some((_, at)) = draft.sending {
                let delay = WAIT.saturating_sub(at.elapsed());
                if delay.is_zero() {
                    draft.sending = None;
                    draft.uncertain = true;
                } else {
                    ui.ctx().request_repaint_after(delay);
                }
            }
            if draft.uncertain {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Delivery uncertain.");
                    if w::hand(ui.button("I’ve checked")).clicked() {
                        draft.uncertain = false;
                    }
                });
            } else if draft.sending.is_none() {
                if let Some(reply) = reply {
                    draft.reply = Some(reply);
                    draft.update = false;
                }
                if let Some((_, name)) = &draft.reply {
                    let text = format!("Replying to {name}  ×");
                    if w::hand(ui.link(text)).clicked() {
                        draft.reply = None;
                    }
                } else if author {
                    ui.horizontal(|ui| {
                        w::hand(ui.selectable_value(&mut draft.update, false, "Comment"));
                        w::hand(ui.selectable_value(&mut draft.update, true, "Add to post"));
                    });
                }
            }
            let mut send = false;
            let pending = draft.sending.is_some();
            ui.add_enabled_ui(!pending, |ui| {
                let edit = eg::ScrollArea::vertical()
                    .id_salt(("reply-edit", r.key.1))
                    .max_height(45.)
                    .show(ui, |ui| {
                        ui.edit(
                            eg::TextEdit::multiline(&mut draft.text)
                                .id_salt(("draft", r.key.1))
                                .desired_rows(2)
                                .desired_width(ui.available_width() - 12.)
                                .hint_text("Write a reply…")
                                .return_key(eg::KeyboardShortcut::new(
                                    eg::Modifiers::SHIFT,
                                    eg::Key::Enter,
                                )),
                        )
                    })
                    .inner;
                if focus {
                    edit.request_focus();
                }
                let enter = edit.has_focus()
                    && ui.input_mut(|i| i.consume_key(eg::Modifiers::NONE, eg::Key::Enter));
                ui.horizontal(|ui| {
                    let okay = !draft.uncertain && !draft.text.trim().is_empty();
                    let label = if pending {
                        "Sending…"
                    } else if draft.update && author {
                        "Add update"
                    } else {
                        "Send reply"
                    };
                    send = okay && enter
                        || w::hand(
                            ui.add_enabled(okay, eg::Button::new(bold(label, 13.).color(p.accent))),
                        )
                        .clicked();
                    self.ping_option(ui, p);
                });
            });
            self.discussions.drafts.insert(r.key.clone(), draft);
            if send {
                self.send_reply(r);
            }
        }
        false
    }
}
