use crate::{
    chat::preview,
    dm, eg, emoji,
    extensions::catalog::Layout,
    flag, icons as i, s,
    theme::{bold, Palette},
    time_ui, title, widgets as w, App, C, R,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Duration};

pub(crate) enum Action {
    File(crate::files::Attachment),
    View(crate::media::Viewer),
    Unlock,
    Profile(i64, eg::Rect),
    Pick,
    Parent(i64),
    Reply,
    Copy,
    Edit,
    Delete,
    Pin,
    React(String),
    Jump,
}
fn adjacent(a: &Value, b: &Value) -> bool {
    if !a["user_id"].is_number()
        || a["user_id"] != b["user_id"]
        || a["username"] != b["username"]
        || b["replyContext"].is_object()
        || flag(b, "pinned")
    {
        return false;
    }
    let (Some(a), Some(b)) = (
        time_ui::date(s(a, "created_at")),
        time_ui::date(s(b, "created_at")),
    ) else {
        return false;
    };
    (0..300).contains(&(b - a).whole_seconds())
}
impl App {
    pub fn action(&mut self, ctx: &eg::Context, m: Value, a: Action) {
        let id = &m["id"];
        match a {
            Action::File(file) => self.retrieve(file),
            Action::View(v) => self.media.viewer = Some(v),
            Action::Profile(id, rect) => self.profile_at(id, rect),
            Action::Pick => self.picker.open(emoji::Target::Reaction(m)),
            Action::Parent(id) => {
                self.filter.clear();
                self.nav.lookup = None;
                if self.messages.iter().any(|v| v["id"] == id) {
                    self.nav.anchor = Some(id)
                } else {
                    self.history(None, Some(id))
                }
            }
            Action::Unlock => self.dm.show(&self.active),
            Action::Copy => ctx.copy_text(crate::dm::readable(&m).to_owned()),
            Action::Reply => {
                self.nav.reply = Some(m);
                self.nav.composer_focus = true;
            }
            Action::Edit => {
                if !crate::dm::protected(&m) {
                    self.nav.edit = Some((m.clone(), crate::dm::readable(&m).to_owned()))
                }
            }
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
                self.picker.remember(&emoji);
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
    pub fn submit(&mut self) {
        let content = self.draft.trim();
        if !self.can_post()
            || (content.is_empty() && self.files.pending.is_none())
            || self.files.busy()
        {
            return;
        }
        let mut payload = json!({"code":self.active["code"],"content":content});
        if let Some(reply) = &self.nav.reply {
            payload["replyTo"] = reply["id"].clone();
        }
        if let Some(path) = self.files.pending.take() {
            self.begin_upload(path, payload)
        } else {
            if let Err(e) = self.protect(&mut payload) {
                self.status = e.into();
                return;
            }
            self.feedback.sending(crate::s(&payload, "code"), false);
            self.emit("send-message", payload);
        }
        self.nav.reply = None;
        self.nav.scroll_latest = true;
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
            if flag(&self.active, "is_dm") && self.dm.cipher(&self.active).is_none() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(p.muted, self.dm.reason(&self.active));
                    if ui.button("Encryption").clicked() {
                        self.dm.show(&self.active);
                    }
                });
                return;
            }
            let msg = if self.active.is_null() {
                "Join a channel to start chatting."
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
                preview(crate::dm::readable(reply), 70)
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
            let title = preview(&file.name(), 60);
            ui.horizontal(|ui| {
                ui.label(format!("Attached  ·  {title}"));
                if ui.small_button("Remove").clicked() {
                    self.files.pending = None;
                }
            });
        }
        self.input_bar(ui, p);
    }
    fn message_menu(&self, ui: &mut eg::Ui, p: Palette, m: &Value, search: bool) -> Option<Action> {
        let mut chosen = None;
        let post = self.can_post();
        let own = self.identity["id"].is_number() && m["user_id"] == self.identity["id"];
        let unlocked = !dm::protected(m);
        ui.set_min_width(176.);
        ui.spacing_mut().item_spacing.y = 1.;
        if post && self.active["reactions_enabled"] != 0 {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                for code in ["👍", "❤️", "😂", "🎉", "👀"] {
                    let (rect, r) =
                        ui.allocate_exact_size(eg::Vec2::splat(27.), eg::Sense::click());
                    if r.hovered() {
                        ui.painter().rect_filled(rect, 6, p.hover);
                    }
                    emoji::paint(ui, &self.media, code, rect.shrink(4.));
                    if w::hand(r).clicked() {
                        chosen = Some(Action::React(code.to_owned()))
                    }
                }
                if w::tool_at(
                    ui,
                    p,
                    i::SMILE_PLUS,
                    "Choose reaction",
                    false,
                    27.,
                    17.,
                    p.secondary,
                )
                .clicked()
                {
                    chosen = Some(Action::Pick)
                }
            });
            ui.separator();
        }
        for (show, g, label, a) in [
            (search, i::ARROW_RIGHT, "Jump to message", Action::Jump),
            (post, i::REPLY, "Reply", Action::Reply),
            (unlocked, i::COPY, "Copy text", Action::Copy),
            (
                post && own && unlocked,
                i::PENCIL,
                "Edit message",
                Action::Edit,
            ),
            (
                post,
                i::PIN,
                if flag(m, "pinned") {
                    "Unpin message"
                } else {
                    "Pin message"
                },
                Action::Pin,
            ),
            (own && post, i::TRASH_2, "Delete message…", Action::Delete),
        ] {
            if !show {
                continue;
            }
            let (rect, r) = ui.allocate_exact_size(eg::vec2(176., 29.), eg::Sense::click());
            let color = if g == i::TRASH_2 { p.danger } else { p.text };
            if r.hovered() {
                ui.painter().rect_filled(rect, 6, p.hover);
            }
            w::icon(
                ui.painter(),
                rect.left_center() + eg::vec2(16., 0.),
                g,
                15.,
                color,
            );
            ui.painter().text(
                rect.left_center() + eg::vec2(34., 0.),
                eg::Align2::LEFT_CENTER,
                label,
                eg::FontId::proportional(13.),
                color,
            );
            if w::hand(r).clicked() {
                chosen = Some(a)
            }
        }
        chosen
    }
    fn reactions(&self, ui: &mut eg::Ui, p: Palette, m: &Value) -> Option<Action> {
        let reactions = m["reactions"].as_array().filter(|v| !v.is_empty())?;
        let mut groups = BTreeMap::<&str, Vec<&Value>>::new();
        for r in reactions {
            groups.entry(s(r, "emoji")).or_default().push(r);
        }
        let mut result = None;
        let post = self.can_post() && self.active["reactions_enabled"] != 0;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = eg::vec2(5., 4.);
            for (code, users) in groups {
                let mine = users.iter().any(|a| a["user_id"] == self.identity["id"]);
                let label = users.len().to_string();
                let font = eg::FontId::proportional(13.);
                let width = w::text_width(ui, &label, font.clone()) + 38.;
                let (rect, r) = ui.allocate_exact_size(
                    eg::vec2(width, 27.),
                    if post {
                        eg::Sense::click()
                    } else {
                        eg::Sense::hover()
                    },
                );
                ui.painter().rect_filled(
                    rect,
                    8,
                    if mine {
                        p.active
                    } else if r.hovered() {
                        p.hover
                    } else {
                        p.input
                    },
                );
                if mine {
                    ui.painter().rect_stroke(
                        rect,
                        8,
                        eg::Stroke::new(1_f32, p.accent.gamma_multiply(0.65)),
                        eg::StrokeKind::Inside,
                    );
                }
                emoji::paint(
                    ui,
                    &self.media,
                    code,
                    eg::Rect::from_center_size(
                        rect.left_center() + eg::vec2(16., 0.),
                        eg::Vec2::splat(18.),
                    ),
                );
                ui.painter().text(
                    rect.right_center() - eg::vec2(8., 0.),
                    eg::Align2::RIGHT_CENTER,
                    label,
                    font,
                    if mine { p.accent } else { p.secondary },
                );
                let r = r.on_hover_text(
                    users
                        .iter()
                        .take(18)
                        .map(|v| s(v, "username"))
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                if post && w::hand(r).clicked() {
                    result = Some(Action::React(code.into()))
                }
            }
            if post
                && w::tool_at(
                    ui,
                    p,
                    i::SMILE_PLUS,
                    "Add a reaction",
                    false,
                    27.,
                    16.,
                    p.muted,
                )
                .clicked()
            {
                result = Some(Action::Pick)
            }
        });
        result
    }
    fn row(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        layout: Layout,
        m: &Value,
        search: bool,
        grouped: bool,
    ) -> Option<Action> {
        let name = s(m, "username");
        let compact = layout == Layout::Compact;
        let avatar_width = if compact { 28. } else { p.avatar };
        let id = m["id"].as_i64();
        let uid = m["user_id"].as_i64().filter(|&id| id > 0);
        let mut action = None;
        let mut frame = eg::Frame::new()
            .corner_radius(p.radius)
            .inner_margin(if layout == Layout::Braid { 10 } else { 3 })
            .begin(ui);
        let created = s(m, "created_at");
        let mut time = None;
        let menu = ui.id().with("actions");
        let menu_open = ui.memory(|m| m.is_popup_open(menu));
        {
            let ui = &mut frame.content_ui;
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.x = 12.;
            ui.horizontal_top(|ui| {
                if grouped {
                    let (r, _) =
                        ui.allocate_exact_size(eg::vec2(avatar_width, 21.), eg::Sense::hover());
                    time = Some(r);
                } else {
                    let (rect, r) = ui.allocate_exact_size(
                        eg::Vec2::splat(avatar_width),
                        if uid.is_some() {
                            eg::Sense::click()
                        } else {
                            eg::Sense::hover()
                        },
                    );
                    let person =
                        if m["persona_avatar"].is_string() || m["webhook_username"].is_string() {
                            m
                        } else {
                            self.person(&m["user_id"])
                                .filter(|u| u["avatar"].is_string() || !m["avatar"].is_string())
                                .unwrap_or(m)
                        };
                    self.avatar_at(ui, p, person, rect, p.bg, false);
                    if let Some(uid) = uid {
                        if w::hand(r).on_hover_text(name).clicked() {
                            action = Some(Action::Profile(uid, rect))
                        }
                    }
                }
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = eg::vec2(8., if compact { 1. } else { 3. });
                    if let Some(reply) = m.get("replyContext").filter(|v| v.is_object()) {
                        ui.horizontal(|ui| {
                            ui.label(w::glyph(i::CORNER_UP_LEFT, 13., p.muted));
                            let label = format!(
                                "{}   {}",
                                s(reply, "username"),
                                preview(dm::readable(reply), 120)
                            );
                            let r = ui.add(
                                eg::Label::new(R::new(label).color(p.muted).size(13.))
                                    .truncate()
                                    .selectable(false)
                                    .sense(eg::Sense::click()),
                            );
                            if let Some(mid) = reply["id"].as_i64().or(m["reply_to"].as_i64()) {
                                if w::hand(r).on_hover_text("Jump to original").clicked() {
                                    action = Some(Action::Parent(mid))
                                }
                            }
                        });
                    }
                    if !grouped {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().interact_size.y = 18.;
                            let button = eg::Label::new(
                                bold(preview(name, 30), if compact { 13.5 } else { 15. })
                                    .color(self.name_color(&m["user_id"], p)),
                            )
                            .truncate()
                            .selectable(false)
                            .sense(eg::Sense::click());
                            let width = (ui.available_width() - 84.).max(48.).min(
                                w::text_width(
                                    ui,
                                    &preview(name, 30),
                                    eg::FontId::new(
                                        if compact { 13.5 } else { 15. },
                                        eg::FontFamily::Name("Semibold".into()),
                                    ),
                                ) + 1.,
                            );
                            let r = ui.add_sized(eg::vec2(width, 18.), button);
                            let anchor = r.rect;
                            if let Some(id) = uid {
                                if w::hand(r).on_hover_text("View profile").clicked() {
                                    action = Some(Action::Profile(id, anchor))
                                }
                            }
                            ui.label(R::new(time_ui::clock(created)).size(11.5).color(p.muted))
                                .on_hover_text(time_ui::local(created));
                            let badge = self.addons.badge(&m["id"]);
                            if !badge.is_empty() {
                                ui.label(R::new(badge).size(11.5).color(p.link));
                            }
                            if flag(m, "pinned") {
                                ui.label(w::glyph(i::PIN, 13., p.accent))
                                    .on_hover_text("Pinned");
                            }
                        });
                    }
                    if let Some(a) = self.message_content(ui, p, m, if compact { 14. } else { 15. })
                    {
                        action = Some(a)
                    }
                    if m["edited_at"].is_string() {
                        ui.label(R::new("Edited").size(11.).color(p.muted))
                            .on_hover_text(time_ui::local(s(m, "edited_at")));
                    }
                    if let Some(a) = self.reactions(ui, p, m) {
                        action = Some(a)
                    }
                });
            });
        }
        let r = frame.allocate_space(ui);
        let anchor = id.is_some() && id == self.nav.anchor;
        let hovered = ui.rect_contains_pointer(r.rect) || menu_open;
        frame.frame.fill = if anchor {
            p.active
        } else if hovered {
            p.card
        } else if layout == Layout::Braid {
            p.input
        } else {
            C::TRANSPARENT
        };
        frame.paint(ui);
        if anchor {
            r.scroll_to_me(Some(eg::Align::Center))
        }
        if id.is_some() && id == self.nav.previous_top {
            r.scroll_to_me(Some(eg::Align::TOP))
        }
        if hovered {
            if let Some(rect) = time {
                ui.painter().text(
                    rect.center(),
                    eg::Align2::CENTER_CENTER,
                    time_ui::clock(created),
                    eg::FontId::proportional(if compact { 9. } else { 11. }),
                    p.muted,
                );
            }
            let post = self.can_post();
            let react = post && self.active["reactions_enabled"] != 0;
            let width = 30. * (1 + u8::from(post) + u8::from(react)) as f32 + 6.;
            let pos = r.rect.right_top() + eg::vec2(-width - 6., if grouped { -5. } else { -3. });
            let rect = eg::Rect::from_min_size(pos, eg::vec2(width, 32.));
            let mut bar = ui.new_child(
                eg::UiBuilder::new()
                    .id_salt("message-tools")
                    .max_rect(rect)
                    .layout(eg::Layout::left_to_right(eg::Align::Center)),
            );
            bar.spacing_mut().item_spacing.x = 0.;
            bar.painter().rect_filled(rect, 8, p.nav);
            bar.painter()
                .rect_stroke(rect, 8, w::stroke(p), eg::StrokeKind::Inside);
            bar.add_space(3.);
            if react
                && w::tool_at(
                    &mut bar,
                    p,
                    i::SMILE_PLUS,
                    "Add reaction",
                    false,
                    30.,
                    16.,
                    p.secondary,
                )
                .clicked()
            {
                action = Some(Action::Pick)
            }
            if post
                && w::tool_at(&mut bar, p, i::REPLY, "Reply", false, 30., 16., p.secondary)
                    .clicked()
            {
                action = Some(Action::Reply)
            }
            let more = w::tool_at(
                &mut bar,
                p,
                i::ELLIPSIS,
                "More",
                menu_open,
                30.,
                17.,
                p.secondary,
            );
            if more.clicked() || ui.input(|s| s.pointer.secondary_clicked()) {
                ui.memory_mut(|m| m.toggle_popup(menu))
            }
            let side = if more.rect.bottom() + 226. > ui.clip_rect().bottom() {
                eg::AboveOrBelow::Above
            } else {
                eg::AboveOrBelow::Below
            };
            if let Some(Some(a)) = eg::popup::popup_above_or_below_widget(
                ui,
                menu,
                &more,
                side,
                eg::PopupCloseBehavior::CloseOnClick,
                |ui| self.message_menu(ui, p, m, search),
            ) {
                action = Some(a)
            }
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
            let scroll_latest=std::mem::take(&mut self.nav.scroll_latest)&&!searching&&!self.nav.current_slice;
            let rows=if searching{self.nav.lookup.as_ref().unwrap_or(&self.messages)}else{&self.messages};
            let result=eg::ScrollArea::vertical().id_salt(("thread",self.session_id,s(&self.active,"code"),searching,self.nav.current_slice)).auto_shrink([false,false]).stick_to_bottom(!searching&&!self.nav.current_slice).show(ui,|ui|{
                if self.nav.loading{ui.spinner();}
                if self.nav.older&&!searching&&!self.nav.loading&&ui.button("Load older messages").clicked(){older=self.messages.first().and_then(|v|v["id"].as_i64());}
                if rows.is_empty()&&!self.nav.loading{
                    ui.add_space(18.);
                    ui.label(bold(if searching{"No results".into()}else{title(&self.active)},21.).color(p.text));
                    ui.colored_label(p.muted,if searching{"Try another search."}else{"No messages yet."});
                }
                let mut date=String::new();
                let mut last:Option<&Value>=None;
                ui.spacing_mut().item_spacing.y=0.;
                let mut matches=0;
                for m in rows {
                    if searching&&self.nav.lookup.is_none()&&!crate::dm::readable(m).to_lowercase().contains(&filter){continue}
                    matches+=1;
                    let current=time_ui::day(s(m,"created_at"));
                    let new=!searching&&self.nav.unread_start.is_some()&&m["id"].as_i64()==self.nav.unread_start;
                    let grouped=!searching&&!new&&current==date&&layout!=Layout::Braid&&last.is_some_and(|other|adjacent(other,m));
                    if new||current!=date&&!current.is_empty(){
                        let label=if new{"New messages"}else{current.as_str()};
                        let fg=if new{p.danger}else{p.muted};
                        let (rect,_)=ui.allocate_exact_size(eg::vec2(ui.available_width(),35.),eg::Sense::hover());
                        let painter=ui.painter();
                        let bounds=painter.text(rect.center(),eg::Align2::CENTER_CENTER,label,eg::FontId::new(11.5,eg::FontFamily::Name("Semibold".into())),fg).expand(12.);
                        let line=eg::Stroke::new(1_f32,if new{p.danger.gamma_multiply(0.6)}else{p.line});
                        painter.hline(rect.left()..=bounds.left(),rect.center().y,line);
                        painter.hline(bounds.right()..=rect.right(),rect.center().y,line);
                    }else if !grouped{ui.add_space(if layout==Layout::Compact{4.}else{p.gap});}
                    date=current;
                    if let Some(a)=ui.push_id((self.session_id,m["id"].as_i64(),matches),|ui|self.row(ui,p,layout,m,searching,grouped)).inner{action=Some((m.clone(),a));}
                    if self.nav.anchor.is_some()&&m["id"].as_i64()==self.nav.anchor{was_visible=true;}
                    last=Some(m);
                }
                if matches==0&&searching&&!rows.is_empty(){ui.colored_label(p.muted,"No matching messages.");}
                if scroll_latest{ui.scroll_to_cursor(Some(eg::Align::BOTTOM));}
            });
            self.nav.previous_top=None;
            if was_visible{self.nav.anchor=None}
            if let Some((m,a))=action{self.action(ctx,m,a)}
            if let Some(id)=older{self.history(Some(id),None)}
            let at_end=result.state.offset.y+result.inner_rect.height()+5.>=result.content_size.y;
            if !searching&&!self.nav.current_slice&&!at_end&&result.content_size.y-result.state.offset.y-result.inner_rect.height()>85.{
                let center=result.inner_rect.right_bottom()-eg::vec2(29.,26.);
                let r=ui.interact(eg::Rect::from_center_size(center,eg::Vec2::splat(38.)),ui.id().with("latest"),eg::Sense::click());
                ui.painter().circle_filled(center,19.,if r.hovered(){p.active}else{p.nav});
                ui.painter().circle_stroke(center,19.,w::stroke(p));
                w::icon(ui.painter(),center,i::ARROW_DOWN,20.,p.accent);
                if w::hand(r).on_hover_text("Jump to latest").clicked(){self.nav.scroll_latest=true}
            }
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
            if let Some(mut data) = payload {
                if let Err(e) = self.protect(&mut data) {
                    self.status = e.into();
                    return;
                }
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
                ui.label(preview(crate::dm::readable(&msg), 160));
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
