use crate::{
    eg,
    extensions::catalog::Layout,
    flag, s,
    theme::{bold, Palette},
    title, App,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant},
};
#[derive(Default)]
pub struct State {
    pub server: String,
    pub drafts: HashMap<String, String>,
    pub selected: u8,
    pub members: bool,
    pub pending: String,
    pub typing: BTreeMap<String, Instant>,
    pub sent_typing: Option<Instant>,
    pub last_read: i64,
    pub reply: Option<Value>,
    pub edit: Option<(Value, String)>,
    pub delete: Option<Value>,
    pub add: Option<bool>,
    pub extra: String,
    pub pins: Option<Vec<Value>>,
    pub history: Option<Instant>,
    pub loading: bool,
    pub older: bool,
    pub older_requested: bool,
    pub lookup: Option<Vec<Value>>,
    pub lookup_token: u64,
    pub composer_focus: bool,
    pub input_time: Option<Instant>,
    pub total: i64,
    pub anchor: Option<i64>,
    pub current_slice: bool,
    pub folded: bool,
    pub nsfw: bool,
}
pub fn preview(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut short = chars
        .by_ref()
        .take(limit)
        .collect::<String>()
        .replace(['\n', '\r'], " ");
    if chars.next().is_some() {
        short.push('…')
    }
    short
}
pub fn avatar(ui: &mut eg::Ui, p: Palette, name: &str, size: f32) {
    let colors = [
        p.accent,
        p.link,
        p.success,
        p.danger,
        eg::Color32::from_rgb(170, 146, 232),
        eg::Color32::from_rgb(239, 171, 116),
    ];
    let tint = colors[name
        .bytes()
        .fold(0usize, |a, c| a.wrapping_mul(31).wrapping_add(c as usize))
        % colors.len()];
    let (rect, _) = ui.allocate_exact_size(eg::vec2(size, size), eg::Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), size * 0.5, tint.gamma_multiply(0.19));
    let initial = name
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    ui.painter().text(
        rect.center(),
        eg::Align2::CENTER_CENTER,
        initial,
        eg::FontId::new(size * 0.43, eg::FontFamily::Name("Semibold".into())),
        tint,
    );
}
impl App {
    pub fn can_post(&self) -> bool {
        let ch = &self.active;
        ch["code"].is_string()
            && ![
                "is_dm",
                "is_group",
                "encrypted",
                "e2e_enabled",
                "read_only",
                "is_forum",
            ]
            .iter()
            .any(|k| flag(ch, k))
            && ch["text_enabled"] != 0
            && ch["text_enabled"] != false
            && (!flag(ch, "is_nsfw") || self.nav.nsfw)
    }
    pub fn select(&mut self, c: Value) {
        if self.active["code"].is_string() {
            let previous = s(&self.active, "code").to_owned();
            if !self.draft.is_empty() {
                self.nav
                    .drafts
                    .insert(previous, std::mem::take(&mut self.draft));
            } else {
                self.nav.drafts.remove(&previous);
            }
        }
        self.draft = self.nav.drafts.remove(s(&c, "code")).unwrap_or_default();
        self.files.pending = None;
        self.active = c;
        self.addons.dirty = true;
        self.nav.reply = None;
        self.nav.edit = None;
        self.nav.delete = None;
        self.nav.lookup = None;
        self.nav.pins = None;
        self.nav.nsfw = false;
        self.nav.typing.clear();
        self.nav.last_read = 0;
        self.nav.anchor = None;
        self.nav.current_slice = false;
        self.nav.older_requested = false;
        self.messages.clear();
        self.people.clear();
        self.filter.clear();
        self.status.clear();
        if self.active["code"].is_string() {
            let code = &self.active["code"];
            self.emit("enter-channel", json!({"code":code}));
            self.emit("request-online-users", json!({"code":code}));
            if !flag(&self.active, "is_nsfw") {
                self.history(None, None)
            }
        }
    }
    pub fn history(&mut self, before: Option<i64>, around: Option<i64>) {
        self.nav.loading = true;
        self.nav.history = Some(Instant::now());
        self.nav.older_requested = before.is_some();
        self.nav.anchor = around;
        if before.is_none() {
            self.nav.current_slice = around.is_some();
        }
        self.emit(
            "get-messages",
            json!({"code":self.active["code"],"limit":80,"before":before,"around":around}),
        );
    }
    fn joined(&mut self, data: &Value) {
        self.channels = data.as_array().cloned().unwrap_or_default();
        let current = if self.nav.pending.is_empty() {
            s(&self.active, "code")
        } else {
            &self.nav.pending
        };
        let selected = self
            .channels
            .iter()
            .find(|c| s(c, "code") == current)
            .or_else(|| {
                self.channels
                    .iter()
                    .find(|c| !flag(c, "is_dm") && !flag(c, "is_nsfw"))
            })
            .or_else(|| self.channels.first())
            .cloned()
            .unwrap_or_default();
        self.nav.pending.clear();
        if self.active["code"] != selected["code"] {
            self.select(selected)
        } else {
            if !flag(&self.active, "is_nsfw") && flag(&selected, "is_nsfw") {
                self.nav.nsfw = false;
                self.messages.clear();
            }
            self.active = selected;
        }
        if let Some(c) = &self.call {
            match self.channels.iter().find(|v| s(v, "code") == c.code) {
                None => self.call = None,
                Some(ch) if ch["voice_enabled"] == 0 => self.call = None,
                Some(ch) if ch["soundboard_enabled"] == 0 => c.stop_sound(),
                _ => {}
            }
        }
    }
    pub fn packet(&mut self, event: &str, data: &Value) {
        self.extension_event(event, data);
        self.process_voice(event, data);
        let here = data["channelCode"] == self.active["code"] && self.active["code"].is_string();
        match event {
            "channels-list" => {
                if !self.connected {
                    self.addons.start(&self.host, &self.user);
                    self.status.clear();
                    self.emit("get-server-settings", json!({}));
                }
                self.connected = true;
                self.joined(data);
            }
            "server-settings" => {
                self.nav.server = preview(
                    if s(data, "server_name").is_empty() {
                        s(data, "server_name_effective")
                    } else {
                        s(data, "server_name")
                    },
                    52,
                );
            }
            "channel-created" | "channel-joined" => {
                if event == "channel-joined" || data["created_by"] == self.identity["id"] {
                    self.nav.pending = s(data, "code").into();
                }
                self.emit("get-channels", json!({}));
            }
            "channel-deleted" | "channel-updated" | "channel-kicked" | "channel-left" => {
                self.emit("get-channels", json!({}))
            }
            "error-msg" => {
                self.status = preview(data.as_str().unwrap_or("Request refused."), 240);
                self.nav.loading = false;
            }
            "voice-users-update" => {
                if let Some(ch) = self
                    .channels
                    .iter_mut()
                    .find(|c| c["code"] == data["channelCode"])
                {
                    ch["voiceUsers"] = data["users"].clone();
                }
            }
            "message-history" if here => {
                let mut rows = data["messages"].as_array().cloned().unwrap_or_default();
                self.nav.older = rows.len() >= 80;
                self.nav.loading = false;
                if self.nav.older_requested {
                    rows.retain(|v| !self.messages.iter().any(|old| old["id"] == v["id"]));
                    rows.append(&mut self.messages);
                }
                self.nav.older_requested = false;
                self.messages = rows;
                self.addons.dirty = true;
            }
            "new-message" if here && !self.nav.current_slice => {
                let msg = &data["message"];
                if !msg["id"].is_null() && !self.messages.iter().any(|m| m["id"] == msg["id"]) {
                    self.nav.typing.remove(s(msg, "username"));
                    self.messages.push(msg.clone());
                    if self.messages.len() > 1200 {
                        self.messages.drain(..300);
                        self.nav.older = true;
                    }
                }
            }
            "new-message" => {
                if let Some(ch) = self
                    .channels
                    .iter_mut()
                    .find(|c| c["code"] == data["channelCode"])
                {
                    ch["unreadCount"] =
                        json!(ch["unreadCount"].as_u64().unwrap_or(0).saturating_add(1));
                }
            }
            "message-deleted" | "message-burned" if here => {
                self.messages.retain(|m| m["id"] != data["messageId"]);
                if let Some(pins) = self.nav.pins.as_mut() {
                    pins.retain(|m| m["id"] != data["messageId"])
                }
                if self
                    .nav
                    .reply
                    .as_ref()
                    .is_some_and(|m| m["id"] == data["messageId"])
                {
                    self.nav.reply = None
                }
                if self
                    .nav
                    .edit
                    .as_ref()
                    .is_some_and(|(m, _)| m["id"] == data["messageId"])
                {
                    self.nav.edit = None
                }
                self.addons.dirty = true;
            }
            "message-edited" | "message-pinned" | "message-unpinned" | "reactions-updated"
                if here =>
            {
                if let Some(m) = self
                    .messages
                    .iter_mut()
                    .find(|m| m["id"] == data["messageId"])
                {
                    match event {
                        "message-edited" => {
                            m["content"] = data["content"].clone();
                            m["edited_at"] = data["editedAt"].clone();
                        }
                        "reactions-updated" => m["reactions"] = data["reactions"].clone(),
                        _ => m["pinned"] = json!(event == "message-pinned"),
                    }
                }
                if self.nav.pins.is_some() {
                    self.emit("get-pinned-messages", json!({"code":self.active["code"]}));
                }
            }
            "pinned-messages" if here && self.nav.pins.is_some() => {
                self.nav.pins = Some(data["pins"].as_array().cloned().unwrap_or_default())
            }
            "online-users" if here => {
                self.people = data["users"].as_array().cloned().unwrap_or_default()
            }
            "user-typing" if here => {
                self.nav
                    .typing
                    .insert(s(data, "username").into(), Instant::now());
            }
            "search-results"
                if data["token"] == self.nav.lookup_token && !self.filter.is_empty() =>
            {
                self.nav.lookup = Some(
                    data["results"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|m| m["channel_code"] == self.active["code"])
                        .cloned()
                        .collect(),
                );
                self.nav.total = data["total"].as_i64().unwrap_or(0);
            }
            "search-throttled" => {
                self.status = "Please wait a moment before searching again.".into()
            }
            _ => {}
        }
    }
    fn nav_items(&mut self, ui: &mut eg::Ui, p: Palette, layout: Layout) {
        let split = matches!(layout, Layout::Tabs | Layout::Focus | Layout::Slate);
        if split {
            ui.horizontal(|ui| {
                for (i, label) in ["Channels", "DMs"].iter().enumerate() {
                    ui.selectable_value(&mut self.nav.selected, i as u8, *label);
                }
            });
        }
        ui.horizontal(|ui| {
            ui.add(
                eg::TextEdit::singleline(&mut self.search)
                    .hint_text("Find a channel")
                    .desired_width((ui.available_width() - 57.).max(60.))
                    .margin(8),
            );
            ui.menu_button("+", |ui| {
                if ui.button("Join by code").clicked() {
                    self.nav.add = Some(false);
                    self.nav.extra.clear();
                    ui.close_menu();
                }
                if ui.button("Create channel").clicked() {
                    self.nav.add = Some(true);
                    self.nav.extra.clear();
                    ui.close_menu();
                }
                if ui.button("Refresh channels").clicked() {
                    self.emit("get-channels", json!({}));
                    ui.close_menu();
                }
            });
        });
        ui.add_space(6.);
        let mut pick = None;
        let query = self.search.to_lowercase();
        eg::ScrollArea::vertical()
            .id_salt("channels")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.channels.is_empty() {
                    ui.label("Use + to join or create a channel.");
                }
                for dm in [false, true] {
                    if split && dm != (self.nav.selected == 1) {
                        continue;
                    }
                    let mut category = String::new();
                    for ch in self.channels.iter().filter(|c| flag(c, "is_dm") == dm) {
                        let text = title(ch);
                        if !text.to_lowercase().contains(&query) {
                            continue;
                        }
                        let group = if dm {
                            "Direct messages"
                        } else if s(ch, "category").is_empty() {
                            "Channels"
                        } else {
                            s(ch, "category")
                        };
                        if category != group {
                            category = group.to_owned();
                            ui.add_space(5.);
                            ui.label(bold(preview(group, 28).to_uppercase(), 11.).color(p.muted));
                        }
                        let selected = self.active["code"] == ch["code"];
                        let unread = ch["unreadCount"].as_u64().unwrap_or_default();
                        let voice = ch["voiceUsers"].as_array().map_or(0, Vec::len);
                        let mut label = if ch["parent_channel_id"].is_number() {
                            format!("   {text}")
                        } else {
                            text
                        };
                        if unread > 0 {
                            label.push_str(&format!("   ·  {unread}"))
                        }
                        if voice > 0 {
                            label.push_str(&format!("   ◉ {voice}"))
                        }
                        let color = if selected {
                            p.accent
                        } else if unread > 0 {
                            p.text
                        } else {
                            p.secondary
                        };
                        let height = if layout == Layout::Compact { 27. } else { 34. };
                        let button = eg::Button::new(bold(label, 14.).color(color))
                            .min_size(eg::vec2(ui.available_width(), height))
                            .truncate()
                            .stroke(eg::Stroke::NONE)
                            .fill(if selected {
                                p.active
                            } else {
                                eg::Color32::TRANSPARENT
                            });
                        if ui.add(button).on_hover_text(s(ch, "topic")).clicked() {
                            pick = Some(ch.clone())
                        }
                    }
                }
            });
        if let Some(ch) = pick {
            self.select(ch)
        }
    }
    fn nav_panel(&mut self, ctx: &eg::Context, p: Palette, layout: Layout) {
        let compact = layout == Layout::Compact || layout == Layout::Chrome;
        if layout == Layout::Focus {
            eg::SidePanel::left("focus")
                .exact_width(62.)
                .resizable(false)
                .frame(eg::Frame::new().fill(p.rail).inner_margin(7))
                .show(ctx, |ui| {
                    for (index, label, name) in [(0, "#", "Channels"), (1, "@", "Direct messages")]
                    {
                        let on = self.nav.selected == index && !self.nav.folded;
                        if ui
                            .add(
                                eg::Button::new(bold(label, 21.).color(p.accent))
                                    .min_size(eg::vec2(46., 44.))
                                    .fill(if on { p.active } else { p.card }),
                            )
                            .on_hover_text(name)
                            .clicked()
                        {
                            self.nav.selected = index;
                            self.nav.folded = on;
                        }
                    }
                    if ui.button("Edit").clicked() {
                        self.addons.open = true;
                    }
                });
            if self.nav.folded {
                return;
            }
        }
        let w = if compact {
            213.
        } else if layout == Layout::Slate {
            278.
        } else {
            249.
        };
        eg::SidePanel::left(eg::Id::new(("nav", layout as u8)))
            .default_width(w)
            .width_range(196.0..=355.)
            .frame(
                eg::Frame::new()
                    .fill(p.nav)
                    .inner_margin(if compact { 10 } else { 14 }),
            )
            .show(ctx, |ui| {
                let host = self.host.split("://").last().unwrap_or_default();
                let server = if self.nav.server.is_empty() {
                    "Haven"
                } else {
                    self.nav.server.as_str()
                };
                if let Some(tex) = self.art.as_ref() {
                    if !compact {
                        let size = eg::vec2(
                            ui.available_width(),
                            if layout == Layout::Slate { 94. } else { 70. },
                        );
                        ui.add(
                            eg::Image::new((tex.id(), size))
                                .fit_to_exact_size(size)
                                .maintain_aspect_ratio(false)
                                .corner_radius(p.radius),
                        );
                    }
                }
                ui.add(eg::Label::new(bold(server, 20.).color(p.text)).truncate())
                    .on_hover_text(host);
                ui.label(
                    eg::RichText::new(preview(host, 29))
                        .size(12.)
                        .color(p.muted),
                );
                ui.add_space(8.);
                eg::TopBottomPanel::bottom("account")
                    .frame(
                        eg::Frame::new()
                            .fill(p.nav)
                            .inner_margin(eg::Margin::symmetric(0, 5)),
                    )
                    .show_inside(ui, |ui| {
                        ui.separator();
                        ui.horizontal(|ui| {
                            avatar(ui, p, &self.user, 31.);
                            ui.add(eg::Label::new(bold(preview(&self.user, 13), 14.)).truncate());
                            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                                if ui.small_button("Sign out").clicked() {
                                    self.disconnect()
                                }
                            });
                        });
                        self.addons.controls(ui);
                    });
                if self.connected {
                    self.nav_items(ui, p, layout);
                }
            });
    }
    pub fn chat(&mut self, ctx: &eg::Context) {
        let p = self.addons.palette;
        let layout = self.addons.layout;
        self.nav_panel(ctx, p, layout);
        if !self.connected {
            return;
        }
        eg::TopBottomPanel::top("channel").frame(eg::Frame::new().fill(p.bg).inner_margin(eg::Margin::symmetric(19,13))).show(ctx,|ui|{
            ui.horizontal(|ui|{
                let name=if self.active.is_null(){"Welcome to Haven".into()}else{title(&self.active)};
                let room=ui.available_width();
                ui.allocate_ui_with_layout(eg::vec2((room-305.).max(90.),29.),eg::Layout::left_to_right(eg::Align::Center),|ui|{
                    ui.add(eg::Label::new(bold(&name,19.).color(p.text)).truncate()).on_hover_text(name);
                });
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|{
                    if ui.selectable_label(self.nav.members,format!("{} online",self.people.len())).clicked(){self.nav.members = !self.nav.members;}
                    if ui.selectable_label(self.nav.pins.is_some(),"Pins").clicked(){
                        if self.nav.pins.is_some(){self.nav.pins=None}else{
                            self.nav.pins=Some(vec![]);self.emit("get-pinned-messages",json!({"code":self.active["code"]}));
                        }
                    }
                    if !self.filter.is_empty()&&ui.small_button("×").clicked(){self.filter.clear();self.nav.lookup=None;}
                    let find=ui.add(eg::TextEdit::singleline(&mut self.filter).desired_width((ui.available_width()-20.).clamp(65.,160.)).hint_text("Search").margin(7));
                    if find.changed(){self.nav.lookup=None;self.nav.input_time=Some(Instant::now());self.nav.lookup_token+=1;}
                    if ctx.input(|i|i.modifiers.command&&i.key_pressed(eg::Key::F)){find.request_focus();}
                    if !self.filter.is_empty()&&!flag(&self.active,"is_dm")&&self.nav.input_time.is_some_and(|t|t.elapsed()>Duration::from_millis(480)){
                        self.nav.input_time=None;
                        self.emit("search-messages",json!({"query":format!("{} in:#{}",self.filter,s(&self.active,"code")),"token":self.nav.lookup_token}));
                    }
                });
            });
            if !s(&self.active,"topic").is_empty(){ui.add(eg::Label::new(eg::RichText::new(s(&self.active,"topic")).size(13.).color(p.muted)).truncate()).on_hover_text(s(&self.active,"topic"));}
        });
        if self.nav.members || self.nav.pins.is_some() {
            let mut jump = None;
            eg::SidePanel::right("context")
                .default_width(225.)
                .width_range(155.0..=340.)
                .frame(eg::Frame::new().fill(p.nav).inner_margin(13))
                .show(ctx, |ui| {
                    eg::ScrollArea::vertical().show(ui, |ui| {
                        if let Some(pins) = &self.nav.pins {
                            ui.label(bold("Pinned messages", 15.));
                            ui.separator();
                            if pins.is_empty() {
                                ui.colored_label(p.muted, "No pins in this channel.");
                            }
                            for pin in pins {
                                ui.label(bold(s(pin, "username"), 13.).color(p.accent));
                                if ui
                                    .add(
                                        eg::Label::new(preview(s(pin, "content"), 130))
                                            .wrap()
                                            .sense(eg::Sense::click()),
                                    )
                                    .clicked()
                                {
                                    jump = pin["id"].as_i64()
                                }
                                ui.separator();
                            }
                        }
                        if self.nav.members {
                            ui.label(bold("Online", 15.));
                            ui.separator();
                            for person in &self.people {
                                let name = s(person, "username");
                                ui.horizontal(|ui| {
                                    avatar(ui, p, name, 27.);
                                    ui.label(preview(name, 20));
                                    ui.colored_label(p.success, "•");
                                });
                            }
                        }
                    });
                });
            if let Some(id) = jump {
                self.history(None, Some(id));
            }
        }
        self.message_area(ctx, p, layout);
        self.dialogs(ctx, p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn room(id: u64) -> Value {
        json!({"name":"Room","id":id,"code":format!("{id:08x}"),"text_enabled":1})
    }
    #[test]
    fn drafts_follow_their_channel() {
        let mut app = App::default();
        app.select(room(1));
        app.draft = "Unsaved note".into();
        app.select(room(2));
        assert!(app.draft.is_empty());
        app.draft = "Second note".into();
        app.select(room(1));
        assert_eq!(app.draft, "Unsaved note");
        app.select(room(2));
        assert_eq!(app.draft, "Second note");
    }
    #[test]
    fn private_posts_fail_closed() {
        let mut app = App::default();
        app.select(room(1));
        assert!(app.can_post());
        for key in [
            "is_dm",
            "is_group",
            "e2e_enabled",
            "is_nsfw",
            "encrypted",
            "read_only",
        ] {
            let mut channel = room(2);
            channel[key] = json!(1);
            app.select(channel);
            assert!(!app.can_post(), "{key}");
        }
    }
    #[test]
    fn message_updates_are_scoped() {
        let mut app = App::default();
        app.select(room(1));
        let data = json!({"channelCode":room(1)["code"],"message":{"id":44,"username":"u","content":"one"}});
        app.packet("new-message", &data);
        app.packet("new-message", &data);
        assert_eq!(app.messages.len(), 1);
        app.packet(
            "message-deleted",
            &json!({"channelCode":room(2)["code"],"messageId":44}),
        );
        assert_eq!(app.messages.len(), 1);
        app.packet(
            "message-edited",
            &json!({"channelCode":room(1)["code"],"messageId":44,"content":"two"}),
        );
        assert_eq!(app.messages[0]["content"], "two");
        app.packet(
            "message-deleted",
            &json!({"channelCode":room(1)["code"],"messageId":44}),
        );
        assert!(app.messages.is_empty());
    }
}
