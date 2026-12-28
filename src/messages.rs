use crate::widgets::EditMenu as _;
#[cfg(test)]
mod bench;
mod expiry;
pub(crate) mod links;
pub(crate) mod manage;
pub(crate) mod receipts;
pub(crate) mod role_menu;
pub(crate) mod sensitivity;
pub(crate) use sensitivity::sensitive;
mod timeline;
use crate::{
    chat::preview,
    dm, eg, emoji,
    extensions::catalog::Layout,
    flag, icons as i, s,
    theme::{bold, Palette},
    time_ui, title, widgets as w, App, C, R,
};
pub(crate) use expiry::{hidden as burn_hidden, temporary};
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Duration};
pub(crate) use timeline::{Place, Timeline};

pub(crate) enum Action {
    Bot(crate::bots::Interaction),
    SelfRole(i64, bool),
    Save,
    Remind,
    Reveal,
    ShowContent,
    HideContent,
    ContentWarning(bool),
    Vote(usize, bool),
    File(crate::files::Attachment),
    Video(crate::files::Attachment),
    Audio(crate::files::Attachment, crate::notes::Button),
    View(crate::media::Viewer),
    Photo(String, crate::media::Viewer),
    Unlock,
    Profile(i64, eg::Rect),
    Pick,
    Parent(i64),
    Reply,
    Quote,
    Thread,
    Readers,
    CopyLink,
    Select,
    Copy,
    Edit,
    Delete,
    Pin(eg::Pos2),
    React(String),
    Jump,
}
fn adjacent(a: &Value, b: &Value) -> bool {
    if !a["user_id"].is_number()
        || a["user_id"] != b["user_id"]
        || a["username"] != b["username"]
        || a["persona_id"] != b["persona_id"]
        || b["replyContext"].is_object()
        || flag(b, "pinned")
        || flag(b, "break_chain")
        || expiry::temporary(a)
        || expiry::temporary(b)
        || b["highlight"].is_object()
        || a["highlight"].is_object()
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
        if (self.covered(&m) || flag(&m, "_unchecked_preview"))
            && !matches!(a, Action::ShowContent | Action::Jump)
        {
            return;
        }
        if self.retry.is_some()
            && !matches!(
                a,
                Action::ShowContent
                    | Action::HideContent
                    | Action::Copy
                    | Action::CopyLink
                    | Action::Quote
                    | Action::Save
                    | Action::Remind
                    | Action::Reply
                    | Action::Audio(..)
                    | Action::View(_)
                    | Action::Photo(..)
                    | Action::Profile(_, _)
                    | Action::Parent(_)
            )
        {
            self.status = "Reconnect to use this action.".into();
            return;
        }
        let id = &m["id"];
        if burn_hidden(&m, &self.identity["id"])
            && !matches!(
                a,
                Action::Reveal
                    | Action::ShowContent
                    | Action::HideContent
                    | Action::Profile(..)
                    | Action::Unlock
                    | Action::Jump
            )
        {
            return;
        }
        if expiry::temporary(&m)
            && matches!(
                a,
                Action::Reply
                    | Action::Edit
                    | Action::Pin(_)
                    | Action::Copy
                    | Action::CopyLink
                    | Action::Quote
            )
        {
            return;
        }
        match a {
            Action::ContentWarning(on) => self.set_content_warning(&m, on),
            Action::ShowContent | Action::HideContent => {
                if let Some(id) = id
                    .as_i64()
                    .filter(|_| sensitive(&m) && !flag(&m, "_unchecked_preview"))
                {
                    if matches!(a, Action::ShowContent) && !self.prefs.streamer {
                        self.discussions.revealed.insert(id);
                    } else {
                        self.discussions.revealed.remove(&id);
                        self.media.close_viewers();
                    }
                    self.feed.changed();
                }
            }
            Action::Bot(tap) => self.bot_click(&m, tap),
            Action::SelfRole(id, on) => self.pick_role(&m, id, on),
            Action::Save => self.organize(&m, false),
            Action::Select => self.choose_message(&m),
            Action::Remind => self.organize(&m, true),
            Action::Reveal => {
                if flag(&self.active, "is_dm")
                    && burn_hidden(&m, &self.identity["id"])
                    && self.dm.cipher(&self.active).is_some()
                {
                    self.emit(
                        "mark-burning",
                        json!({"code":self.active["code"],"messageId":id}),
                    );
                }
            }
            Action::Vote(n, undo) => {
                if self.can_post()
                    && !flag(&self.active, "is_dm")
                    && m["poll"]["options"].as_array().is_some_and(|a| n < a.len())
                {
                    self.emit(
                        if undo { "unvote-poll" } else { "vote-poll" },
                        json!({"messageId":id,"optionIndex":n}),
                    );
                }
            }
            Action::File(file) => self.retrieve(file),
            Action::Video(file) => self.play_video(ctx, &m, file),
            Action::Audio(file, button) => self.play_audio(ctx, &m, file, button),
            Action::View(v) => self.media.viewer = Some(v),
            Action::Photo(url, fallback) => {
                if id
                    .as_i64()
                    .is_some_and(|n| self.browse_shared_media(Some((n, &url))))
                {
                    if let Some(browser) = self.media.browser.as_mut() {
                        browser.motion = fallback.motion;
                    }
                } else {
                    // Stickers, revealed spoilers and temporary photos stay
                    // confined to their original per-message viewer.
                    self.media.viewer = Some(fallback);
                }
            }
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
            Action::Quote => self.quote(&m),
            Action::Thread => self.open_thread(&m, None),
            Action::Readers => self.show_readers(&m),
            Action::CopyLink => {
                if let Some(link) = self.post_link(&m) {
                    ctx.copy_text(link);
                    self.status = "Message link copied.".into()
                }
            }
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
            Action::Pin(origin) => {
                let pinned = flag(&m, "pinned");
                if let Some(n) = id.as_i64().filter(|_| !crate::motion::reduced(ctx)) {
                    self.nav.motion.pin(n, origin, !pinned);
                }
                self.emit(
                    if pinned {
                        "unpin-message"
                    } else {
                        "pin-message"
                    },
                    json!({"messageId":id}),
                );
            }
            Action::React(emoji) => {
                self.picker.remember(&emoji);
                let mine = m["reactions"].as_array().is_some_and(|r| {
                    r.iter()
                        .any(|a| a["user_id"] == self.identity["id"] && a["emoji"] == emoji)
                });
                if let Some(n) = id.as_i64().filter(|_| !crate::motion::reduced(ctx)) {
                    self.nav.motion.react(n, &emoji, !mine);
                }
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
        if self.retry.is_some() {
            self.status = "Offline. Your draft is here to send when you reconnect.".into();
            return;
        }
        let content = self.draft.trim();
        if self.note.is_some()
            || self.files.picture.open()
            || !self.can_post()
            || (content.is_empty() && self.files.pending.is_none())
            || self.files.busy()
        {
            return;
        }
        let prepared = match self.prepare_post() {
            Ok(Some(post)) => post,
            Ok(None) => return,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let mut payload = prepared.body;
        if !prepared.command && (self.prefs.undo_seconds > 0 || self.outbox.waiting()) {
            if let Err(e) = self.delay_post(payload, self.prefs.undo_seconds) {
                self.status = e;
                return;
            }
        } else if let Some(path) = self.files.pending.take() {
            self.player.stop_key(&crate::notes::Key::Draft);
            self.files.picture = Default::default();
            self.begin_upload(path, payload)
        } else {
            if let Err(e) = self.protect(&mut payload) {
                self.status = e.into();
                return;
            }
            if prepared.command {
                if !self
                    .tx
                    .as_ref()
                    .is_some_and(|tx| tx.send(("send-message", payload)).is_ok())
                {
                    self.status = "Reconnect before running a command.".into();
                    return;
                }
            } else {
                self.dispatch_post(payload, prepared.text, None);
            }
        }
        self.options.delivery = Default::default();
        self.nav.reply = None;
        self.nav.quote = None;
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
        self.audio_controls(ui, p);
        self.composer_feedback(ui, p);
        self.selection_bar(ui, p);
        self.unconfirmed(ui, p);
        self.undo_bar(ui, p);
        if !self.status.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("×").clicked() {
                    self.status.clear();
                }
                if self.prefs.streamer {
                    ui.colored_label(
                        p.danger,
                        "Haven has a status message. Details hidden in Streamer Mode.",
                    );
                } else {
                    ui.colored_label(p.danger, &self.status);
                }
            });
        }
        if !self.prefs.streamer && !self.addons.notice.is_empty() && !self.addons.open {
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
                if !self.files.busy()
                    && ui.small_button(self.prefs.language.tr("Dismiss")).clicked()
                {
                    self.files.note.clear()
                }
            });
        }
        if !self.can_post() {
            if flag(&self.active, "is_forum") {
                self.forum_controls(ui, p);
                return;
            }
            if flag(&self.active, "is_dm") && self.dm.cipher(&self.active).is_none() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(p.muted, self.dm.reason(&self.active));
                    if ui.button(self.prefs.language.tr("Encryption")).clicked() {
                        self.dm.show(&self.active);
                    }
                });
                return;
            }
            let msg = if self.active.is_null() {
                self.prefs.language.tr("Join a channel to start chatting.")
            } else {
                self.prefs.language.tr("Read only")
            };
            ui.colored_label(p.muted, msg);
            return;
        }
        if !self.prefs.streamer
            && self.addons.same_room(&self.active)
            && !self.addons.draft.is_empty()
        {
            ui.horizontal_wrapped(|ui| {
                ui.label(self.prefs.language.tr("Plugin draft"));
                ui.colored_label(p.muted, preview(&self.addons.draft, 70));
                if w::hand(ui.small_button(self.prefs.language.tr("Insert"))).clicked() {
                    self.draft.push_str(&std::mem::take(&mut self.addons.draft));
                    self.nav.composer_focus = true;
                }
                if w::hand(ui.small_button(self.prefs.language.tr("Dismiss"))).clicked() {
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
                self.ping_option(ui, p);
                if w::hand(ui.small_button("×")).clicked() {
                    self.nav.reply = None;
                }
                ui.add(eg::Label::new(eg::RichText::new(caption).color(p.accent)).truncate());
            });
        }
        if let Some(until) = self.nav.typing.values().min() {
            let names = self
                .nav
                .typing
                .keys()
                .take(3)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let label = ui.colored_label(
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
            if ui.is_rect_visible(label.rect) {
                ui.ctx().request_repaint_after(
                    until.saturating_duration_since(std::time::Instant::now()),
                );
            }
        }
        self.attachment_bar(ui, p);
        self.input_bar(ui, p);
    }
    fn message_menu(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        m: &Value,
        search: bool,
        origin: eg::Pos2,
    ) -> Option<Action> {
        let mut chosen = None;
        let post = self.can_post();
        let own = self.identity["id"].is_number() && m["user_id"] == self.identity["id"];
        let normal = !expiry::temporary(m);
        let unlocked = !dm::protected(m) && normal;
        let organize = self.can_organize(m);
        let width = if self.prefs.language == crate::language::Language::English {
            176.
        } else {
            260.
        };
        ui.set_min_width(width);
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
                    self.prefs.language.tr("Choose reaction"),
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
            (post && normal, i::REPLY, "Reply", Action::Reply),
            (
                self.can_discuss(m),
                i::MESSAGES_SQUARE,
                if m["thread"]["count"].as_i64().unwrap_or_default() > 0 {
                    "Open thread"
                } else {
                    "Start thread"
                },
                Action::Thread,
            ),
            (self.can_quote(m), i::CORNER_UP_LEFT, "Quote", Action::Quote),
            (unlocked, i::COPY, "Copy text", Action::Copy),
            (
                self.post_link(m).is_some(),
                i::LINK,
                "Copy message link",
                Action::CopyLink,
            ),
            (
                organize,
                i::FOLDER_OPEN,
                if self.inbox.is_saved(s(&self.active, "code"), m) {
                    "Edit saved message…"
                } else {
                    "Save message…"
                },
                Action::Save,
            ),
            (organize, i::CLOCK_3, "Remind me…", Action::Remind),
            (
                self.can_show_readers(m),
                i::CHECK_CHECK,
                "Seen by…",
                Action::Readers,
            ),
            (
                post && own && unlocked && !m["poll"].is_object(),
                i::PENCIL,
                "Edit message",
                Action::Edit,
            ),
            (
                !search && self.can_mark(m),
                if sensitive(m) { i::EYE } else { i::EYE_OFF },
                if sensitive(m) {
                    "Remove warning"
                } else {
                    "Mark as sensitive"
                },
                Action::ContentWarning(!sensitive(m)),
            ),
            (
                post && normal,
                i::PIN,
                if flag(m, "pinned") {
                    "Unpin message"
                } else {
                    "Pin message"
                },
                Action::Pin(origin),
            ),
            (
                !search && self.selectable_message(m),
                i::CIRCLE_CHECK,
                if self.selected(m["id"].as_i64()) {
                    "Deselect message"
                } else {
                    "Select message"
                },
                Action::Select,
            ),
            (own && post, i::TRASH_2, "Delete message…", Action::Delete),
        ] {
            if !show {
                continue;
            }
            let (rect, r) = ui.allocate_exact_size(eg::vec2(width, 29.), eg::Sense::click());
            let label = self.prefs.language.tr(label);
            r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), label));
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
        let mut groups = BTreeMap::<&str, (usize, bool)>::new();
        for r in reactions {
            if role_menu::seeded(m, s(r, "emoji")) {
                continue;
            }
            let (count, mine) = groups.entry(s(r, "emoji")).or_default();
            *count += 1;
            *mine |= r["user_id"] == self.identity["id"];
        }
        let mut result = None;
        let post = self.can_post() && self.active["reactions_enabled"] != 0;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = eg::vec2(5., 4.);
            let font = eg::FontId::proportional(13.);
            // Reserve two digits even for 1. Proportional digits and a 9 → 10
            // change should never move neighbouring buttons under the pointer.
            let digit = w::text_width(ui, "0", font.clone()).ceil();
            for (code, (count, mine)) in groups {
                let width = digit * (count.ilog10() + 1).max(2) as f32 + 38.;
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
                if ui.is_rect_visible(rect) {
                    let fx = self.nav.motion.reaction(ui.ctx(), &m["id"], code, mine);
                    let (bounds, angle) = fx.pose(
                        ui.painter(),
                        code,
                        rect.left_center() + eg::vec2(16., 0.),
                        p,
                    );
                    emoji::paint_rotated(ui, &self.media, code, bounds, angle);
                    fx.count(
                        ui.painter(),
                        rect,
                        count,
                        font.clone(),
                        if mine { p.accent } else { p.secondary },
                    );
                }
                let r = r.on_hover_ui(|ui| {
                    let names = reactions
                        .iter()
                        .filter(|r| s(r, "emoji") == code)
                        .take(18)
                        .map(|v| s(v, "username"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    ui.label(names);
                });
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
    pub(crate) fn message_person<'a>(&'a self, m: &'a Value) -> &'a Value {
        if m["persona_id"].is_i64()
            || m["persona_avatar"].is_string()
            || m["webhook_username"].is_string()
        {
            m
        } else {
            self.person(&m["user_id"])
                .filter(|u| u["avatar"].is_string() || !m["avatar"].is_string())
                .unwrap_or(m)
        }
    }

    pub(crate) fn row(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        layout: Layout,
        m: &Value,
        search: bool,
        clock: Option<&str>,
    ) -> (Option<Action>, f32) {
        if self.covered(m) || flag(m, "_unchecked_preview") {
            return (self.cover_row(ui, p, m, search), 0.);
        }
        let grouped = clock.is_none();
        let row_start = ui.cursor().top();
        let mut content_top = row_start;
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
        let menu_open = eg::Popup::is_id_open(ui.ctx(), menu);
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
                    self.avatar_at(ui, p, self.message_person(m), rect, p.bg, false);
                    if let Some(uid) = uid {
                        if w::hand(r).on_hover_text(name).clicked() {
                            action = Some(Action::Profile(uid, rect))
                        }
                    }
                }
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = eg::vec2(8., if compact { 1. } else { 3. });
                    if let Some(id) = m["quoteOf"].as_i64().filter(|&id| id > 0) {
                        if w::hand(ui.link(R::new("View quoted message").size(12.))).clicked() {
                            action = Some(Action::Parent(id));
                        }
                    }
                    if let Some(reply) = m.get("replyContext").filter(|v| v.is_object()) {
                        ui.horizontal(|ui| {
                            ui.label(w::glyph(i::CORNER_UP_LEFT, 13., p.muted));
                            let label = format!(
                                "{}   {}",
                                s(reply, "username"),
                                if sensitivity::verified_excerpt(
                                    &self.active,
                                    &self.messages,
                                    s(&self.active, "code"),
                                    reply
                                ) {
                                    preview(&sensitivity::summary(reply), 120)
                                } else {
                                    "View original message".into()
                                }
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
                    if let Some(clock) = clock {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().interact_size.y = 18.;
                            let short = preview(name, 30);
                            let button = eg::Label::new(
                                bold(&short, if compact { 13.5 } else { 15. })
                                    .color(self.name_color(&m["user_id"], p)),
                            )
                            .truncate()
                            .selectable(false)
                            .sense(eg::Sense::click());
                            let persona = m["persona_id"].is_i64();
                            let width = (ui.available_width() - if persona { 136. } else { 84. })
                                .max(48.)
                                .min(
                                    w::text_width(
                                        ui,
                                        &short,
                                        eg::FontId::new(
                                            if compact { 13.5 } else { 15. },
                                            eg::FontFamily::Name("Semibold".into()),
                                        ),
                                    ) + 1.,
                                );
                            let r = ui.add_sized(eg::vec2(width, 18.), button);
                            let anchor = r.rect;
                            if let Some(id) = uid {
                                if w::hand(r)
                                    .on_hover_text(self.prefs.language.tr("View profile"))
                                    .clicked()
                                {
                                    action = Some(Action::Profile(id, anchor))
                                }
                            }
                            if persona {
                                ui.label(R::new("Persona").size(11.).color(p.link))
                                    .on_hover_text(
                                        "Click the name to see the account behind this persona.",
                                    );
                            }
                            ui.label(R::new(clock).size(11.5).color(p.muted))
                                .on_hover_ui(|ui| {
                                    ui.label(time_ui::local(created));
                                });
                            if !self.prefs.streamer
                                && self.addons.enabled()
                                && self.addons.same_room(&self.active)
                            {
                                let badge = self.addons.badge(&m["id"]);
                                if !badge.is_empty() {
                                    ui.label(R::new(badge).size(11.5).color(p.link));
                                }
                            }
                            if flag(m, "is_archived") {
                                ui.label(w::glyph(i::SHIELD_CHECK, 13., p.accent))
                                    .on_hover_text("Archived · protected from cleanup");
                            }
                            if flag(m, "pinned") {
                                ui.label(w::glyph(i::PIN, 13., p.accent))
                                    .on_hover_text("Pinned");
                            }
                        });
                    }
                    content_top = ui.cursor().top();
                    if sensitive(m) && w::hand(ui.small_button("Hide sensitive content")).clicked()
                    {
                        action = Some(Action::HideContent);
                    }
                    self.marker(ui, p, m);
                    let hidden = burn_hidden(m, &self.identity["id"]);
                    if hidden {
                        let keys = self.dm.cipher(&self.active).is_some();
                        if w::labeled(
                            ui,
                            p,
                            i::TIMER,
                            if keys {
                                "Reveal message"
                            } else {
                                "Unlock first"
                            },
                            false,
                            ui.available_width().min(182.),
                            34.,
                        )
                        .clicked()
                        {
                            action = Some(if keys { Action::Reveal } else { Action::Unlock });
                        }
                    } else if m["roleMenu"]["roles"]
                        .as_array()
                        .is_some_and(|v| !v.is_empty())
                        && !flag(&self.active, "is_dm")
                    {
                        if let Some(a) = self.role_buttons(ui, p, m, search) {
                            action = Some(a);
                        }
                    } else if m["poll"].is_object() && !flag(&self.active, "is_dm") {
                        if let Some(a) = self.poll_card(ui, p, m, search) {
                            action = Some(a);
                        }
                    } else if let Some(a) =
                        self.message_content(ui, p, m, if compact { 14. } else { 15. })
                    {
                        action = Some(a);
                    }
                    if let Some(label) = self.receipt_label(m) {
                        ui.label(R::new(label).size(11.5).color(p.muted));
                    }
                    if self.thread_chip(ui, p, m) {
                        action = Some(Action::Thread);
                    }
                    if m["edited_at"].is_string() {
                        ui.label(
                            R::new(self.prefs.language.tr("Edited"))
                                .size(11.)
                                .color(p.muted),
                        )
                        .on_hover_ui(|ui| {
                            ui.label(time_ui::local(s(m, "edited_at")));
                        });
                    }
                    if let Some(a) = self.reactions(ui, p, m) {
                        action = Some(a)
                    }
                });
            });
        }
        let r = frame.allocate_space(ui);
        let anchor = id.is_some()
            && (id == self.nav.anchor
                || self.nav.flash.is_some_and(|(n, t)| {
                    Some(n) == id && t.elapsed() < Duration::from_millis(1450)
                }));
        let hovered = ui.rect_contains_pointer(r.rect) || menu_open;
        frame.frame.fill = if anchor || (!search && self.selected(id)) {
            p.active
        } else if hovered {
            p.card
        } else if layout == Layout::Braid {
            p.input
        } else {
            C::TRANSPARENT
        };
        frame.paint(ui);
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
            let post = self.can_post() && !expiry::temporary(m);
            let react = post && self.active["reactions_enabled"] != 0;
            let select = self.selecting() && !search && self.selectable_message(m);
            let width = 30. * (1 + u8::from(select) + u8::from(post) + u8::from(react)) as f32 + 6.;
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
            if select {
                let selected = self.selected(id);
                if w::tool_at(
                    &mut bar,
                    p,
                    if selected { i::CIRCLE_CHECK } else { i::SQUARE },
                    if selected {
                        self.prefs.language.tr("Deselect message")
                    } else {
                        self.prefs.language.tr("Select message")
                    },
                    selected,
                    30.,
                    16.,
                    p.accent,
                )
                .clicked()
                {
                    action = Some(Action::Select);
                }
            }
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
                && w::tool_at(
                    &mut bar,
                    p,
                    i::REPLY,
                    self.prefs.language.tr("Reply"),
                    false,
                    30.,
                    16.,
                    p.secondary,
                )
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
            let point = menu.with("context-position");
            if more.clicked() {
                ui.data_mut(|d| d.remove::<eg::Pos2>(point));
                eg::Popup::toggle_id(ui.ctx(), menu)
            } else if !ui.ctx().any_popup_open()
                && ui.rect_contains_pointer(r.rect)
                && ui.input(|s| s.pointer.secondary_clicked())
            {
                if let Some(pos) = ui.ctx().pointer_interact_pos() {
                    ui.data_mut(|d| d.insert_temp(point, pos));
                    eg::Popup::open_id(ui.ctx(), menu);
                }
            }
            let mut anchor = more;
            if eg::Popup::is_id_open(ui.ctx(), menu) {
                if let Some(pos) = ui.data(|d| d.get_temp::<eg::Pos2>(point)) {
                    anchor.rect = eg::Rect::from_min_size(pos, eg::Vec2::ZERO);
                }
            }
            let side = if anchor.rect.bottom() + 226. > ui.clip_rect().bottom() {
                eg::RectAlign::TOP_START
            } else {
                eg::RectAlign::BOTTOM_START
            };
            if let Some(Some(a)) = eg::Popup::from_response(&anchor)
                .id(menu)
                .open_memory(None)
                .align(side)
                .layout(eg::Layout::top_down_justified(eg::Align::Min))
                .close_behavior(eg::PopupCloseBehavior::CloseOnClick)
                .show(|ui| {
                    let height = (ui.ctx().content_rect().height() - 62.).max(155.);
                    eg::ScrollArea::vertical()
                        .max_height(height)
                        .auto_shrink([true, true])
                        .show(ui, |ui| {
                            self.message_menu(ui, p, m, search, anchor.rect.center())
                        })
                        .inner
                })
                .map(|r| r.inner)
            {
                action = Some(a)
            }
        }
        (action, content_top - row_start)
    }
    pub fn message_area(&mut self, root: &mut eg::Ui, p: Palette, layout: Layout) {
        self.update_receipt(root.ctx());
        if self.nav.loading
            && self
                .nav
                .history
                .is_some_and(|t| t.elapsed() > Duration::from_secs(15))
        {
            self.nav.loading = false;
            self.status = "History request timed out. Refresh the channel to try again.".into();
        }
        eg::Panel::bottom("composer")
            .frame(eg::Frame::new().fill(p.bg).inner_margin(15))
            .show_inside(root, |ui| self.compose(ui, p));
        if let Some(call) = &mut self.call {
            call.screen
                .position_player(root.available_rect_before_wrap());
        }
        eg::CentralPanel::default()
            .frame(
                eg::Frame::new()
                    .fill(p.bg)
                    .inner_margin(eg::Margin::symmetric(16, 12)),
            )
            .show_inside(root, |ui| self.thread(ui, p, layout));
    }

    fn thread(&mut self, ui: &mut eg::Ui, p: Palette, layout: Layout) {
        let ctx = ui.ctx().clone();
        if self.active.is_null() {
            ui.heading("No channels yet");
            ui.label(
                "Join with an invitation code or create a new channel using + in the sidebar.",
            );
            return;
        }
        if flag(&self.active, "is_nsfw") && !self.nav.nsfw {
            ui.heading("Age-restricted channel");
            ui.label("This channel may contain sensitive material.");
            if w::hand(ui.button("Show messages")).clicked() {
                self.nav.nsfw = true;
                self.history(None, None)
            }
            return;
        }
        if !self.filter.is_empty() && self.search_header(ui, p) {
            return;
        }
        let searching = !self.filter.is_empty();
        if !searching && flag(&self.active, "is_forum") {
            self.forum_feed(ui, p);
            return;
        }
        let mut feed = std::mem::take(&mut self.feed);
        let latest = !searching && std::mem::take(&mut self.nav.scroll_latest);
        let result = feed.draw(self, ui, p, layout, latest);
        self.feed = feed;
        if let Some(id) = result.focused {
            self.nav.anchor = None;
            self.nav.flash = Some((id, std::time::Instant::now()));
            ctx.request_repaint_after(Duration::from_millis(1475));
        }
        if let Some((m, a)) = result.action {
            self.action(&ctx, m, a)
        }
        if let Some(id) = result.older {
            self.history(Some(id), None)
        }
        if searching {
            return;
        }
        if self.nav.current_slice {
            if result.more {
                self.newer();
            }
            if !self.nav.loading {
                self.latest(ui, p, result.inner);
                if result.remaining < 5. {
                    let rect = eg::Rect::from_center_size(
                        result.inner.right_bottom() - eg::vec2(199., 26.),
                        eg::vec2(146., 38.),
                    );
                    if w::hand(ui.put(rect, eg::Button::new("Load newer"))).clicked() {
                        self.newer();
                    }
                }
            }
            return;
        }
        if result.remaining > 85. || self.nav.waiting > 0 && result.remaining > 5. {
            self.latest(ui, p, result.inner);
        }
        if result.remaining < 5.
            && self.retry.is_none()
            && !self.nav.loading
            && ctx.input(|i| i.focused)
            && ctx.memory(|m| m.top_modal_layer().is_none())
            && !self.addons.open
            && !self.board.open
            && !self.inbox.open()
            && !self.files.picture.open()
        {
            self.nav.waiting = 0;
            self.nav.waiting_first = None;
            if let Some(id) = self
                .messages
                .iter()
                .rev()
                .find(|m| !flag(m, "ephemeral"))
                .and_then(|m| m["id"].as_i64())
                .filter(|id| *id > self.nav.last_read)
            {
                self.nav.last_read = id;
                self.inbox.read(s(&self.active, "code"), id);
                self.emit(
                    "mark-read",
                    json!({"code":self.active["code"],"messageId":id}),
                );
                if let Some(c) = self
                    .channels
                    .iter_mut()
                    .find(|c| c["code"] == self.active["code"])
                {
                    c["unreadCount"] = json!(0);
                    self.nav.unread_total.take();
                }
            }
        }
    }

    fn latest(&mut self, ui: &mut eg::Ui, p: Palette, rect: eg::Rect) {
        let older = self.nav.current_slice;
        let count = if older { 0 } else { self.nav.waiting };
        let width = if count > 0 || older { 108. } else { 38. };
        let center = rect.right_bottom() - eg::vec2(width * 0.5 + 10., 26.);
        let area = eg::Rect::from_center_size(center, eg::vec2(width, 38.));
        let r = ui.interact(area, ui.id().with("latest"), eg::Sense::click());
        let (bg, fg) = if count > 0 {
            (p.accent, p.on_accent)
        } else if r.hovered() {
            (p.active, p.accent)
        } else {
            (p.nav, p.accent)
        };
        ui.painter().rect_filled(area, 19, bg);
        ui.painter()
            .rect_stroke(area, 19, w::stroke(p), eg::StrokeKind::Inside);
        w::icon(
            ui.painter(),
            area.left_center() + eg::vec2(19., 0.),
            i::ARROW_DOWN,
            20.,
            fg,
        );
        if count > 0 || older {
            let label = if older {
                "Latest".into()
            } else if count > 99 {
                "99+ new".to_owned()
            } else {
                format!("{count} new")
            };
            ui.painter().text(
                area.center() + eg::vec2(11., 0.),
                eg::Align2::CENTER_CENTER,
                label,
                eg::FontId::new(14., eg::FontFamily::Name("Semibold".into())),
                fg,
            );
        }
        let first = self
            .nav
            .waiting_first
            .filter(|&id| count > 0 && self.messages.iter().any(|m| m["id"] == id));
        let tip = if first.is_some() {
            "Jump to new messages"
        } else {
            "Jump to latest"
        };
        r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, true, tip));
        if w::hand(r).on_hover_text(tip).clicked() {
            if older {
                self.nav.restore = None;
                self.nav.waiting = 0;
                self.history(None, None);
            } else if let Some(id) = first {
                self.feed.resume = Some(Place {
                    message: id,
                    delta: -78.,
                });
                self.nav.waiting = 0;
            } else {
                self.nav.scroll_latest = true
            }
            ui.ctx().request_repaint();
        }
    }
    pub fn dialogs(&mut self, ctx: &eg::Context, p: Palette) {
        self.readers_dialog(ctx, p);
        self.manage_selection(ctx, p);
        if self.nav.add.is_some() && (self.guest() || self.retry.is_some()) {
            self.nav.add = None;
            self.nav.extra.clear();
        }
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
                let e = ui.edit(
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
                    if w::hand(ui.add_enabled(
                        ready,
                        eg::Button::new(if create { "Create" } else { "Join" }),
                    ))
                    .clicked()
                        || ready && e.lost_focus() && ui.input(|i| i.key_pressed(eg::Key::Enter))
                    {
                        self.confirm_channel();
                    }
                    if w::hand(ui.button(self.prefs.language.tr("Cancel"))).clicked() {
                        self.nav.extra.clear();
                        self.nav.add = None;
                    }
                });
            });
            if response.should_close() {
                self.nav.extra.clear();
                self.nav.add = None;
            }
        }
        if let Some((msg, text)) = &mut self.nav.edit {
            let mut finish = false;
            let mut payload = None;
            let response=eg::Modal::new("edit".into()).show(ctx,|ui|{
                ui.set_width(395.);ui.label(bold(self.prefs.language.tr("Edit message"),20.));
                ui.edit(eg::TextEdit::multiline(text).desired_rows(4).desired_width(366.).margin(9));
                ui.horizontal(|ui|{
                    if ui.add_enabled(!text.trim().is_empty(),eg::Button::new(self.prefs.language.tr("Save changes"))).clicked(){
                        payload=Some(json!({"channelCode":self.active["code"],"messageId":msg["id"],"content":text.trim()}));finish=true;
                    }
                    if ui.button(self.prefs.language.tr("Cancel")).clicked(){finish=true;}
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
                ui.label(bold(self.prefs.language.tr("Delete this message?"), 20.));
                ui.label(preview(crate::dm::readable(&msg), 160));
                ui.horizontal(|ui| {
                    if ui.button(self.prefs.language.tr("Cancel")).clicked() {
                        self.nav.delete = None;
                    }
                    if ui
                        .button(bold(self.prefs.language.tr("Delete message"), 14.).color(p.danger))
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
