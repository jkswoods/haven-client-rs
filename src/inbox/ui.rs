use super::*;
use crate::widgets::EditMenu as _;

#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
pub(super) enum Tab {
    #[default]
    Unread,
    Saved,
    Reminders,
}
#[derive(Default)]
pub(super) struct Dialog {
    pub open: bool,
    pub tab: Tab,
    filter: String,
    query: String,
    edit: Option<Edit>,
    back: bool,
}
struct Edit {
    target: Target,
    remind: bool,
    existing: bool,
    label: String,
    note: String,
    minutes: i64,
    custom: bool,
}
enum Request {
    Close,
    Back,
    Jump(Target),
    Edit(Target, bool),
    Save(Target, String, String),
    Remove(Target),
    Remind(Target, i64),
    Done(Target),
    Dismiss(Target),
    Clear,
}
fn when(due: i64) -> String {
    let Ok(date) = OffsetDateTime::from_unix_timestamp(due) else {
        return "Unavailable".into();
    };
    let offset = time::UtcOffset::local_offset_at(date).unwrap_or(time::UtcOffset::UTC);
    let t = date.to_offset(offset);
    let today = OffsetDateTime::now_utc().to_offset(offset).date();
    let day = if t.date() == today {
        "Today".into()
    } else if today.next_day() == Some(t.date()) {
        "Tomorrow".into()
    } else {
        format!("{} {}", t.day(), &t.month().to_string()[..3])
    };
    format!("{day} · {:02}:{:02}", t.hour(), t.minute())
}
impl Dialog {
    pub fn target(&self) -> Option<&Target> {
        self.edit.as_ref().map(|e| &e.target)
    }
    fn edit(&mut self, store: &Store, target: Target, remind: bool) {
        let saved = store.saved.iter().find(|s| s.item == target);
        let minutes = store
            .reminders
            .iter()
            .find(|r| r.item == target)
            .map(|r| ((r.due - now() + 59) / 60).clamp(1, 43200))
            .unwrap_or(15);
        self.edit = Some(Edit {
            target,
            remind,
            existing: saved.is_some(),
            label: saved.map(|v| v.collection.clone()).unwrap_or_default(),
            note: saved.map(|v| v.note.clone()).unwrap_or_default(),
            minutes,
            custom: ![15, 60, 180, 1440].contains(&minutes),
        });
        self.open = true;
    }
    fn title(&self) -> (&'static str, char) {
        match &self.edit {
            Some(e) if e.remind => ("Remind me", i::CLOCK_3),
            Some(e) if e.existing => ("Saved message", i::FOLDER_OPEN),
            Some(_) => ("Save message", i::FOLDER_OPEN),
            None => ("Inbox", i::INBOX),
        }
    }
    fn collections(app: &App) -> Vec<&str> {
        let mut names = app
            .inbox
            .store
            .saved
            .iter()
            .filter(|s| app.inbox.channel(&s.item, &app.channels).is_some())
            .map(|s| s.collection.as_str())
            .collect::<Vec<_>>();
        names.sort_unstable();
        names.dedup();
        names
    }
    fn editor(&mut self, ui: &mut eg::Ui, app: &App, p: Palette) -> Option<Request> {
        let e = self.edit.as_mut()?;
        let library = &app.inbox;
        let ch = library.channel(&e.target, &app.channels)?;
        let mut to = None;
        w::dim(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(eg::Label::new(bold(crate::title(ch), 13.).color(p.accent)).truncate());
            let body = library
                .snippets
                .get(&e.target)
                .map_or("Open the original to read it", |s| s.text.as_str());
            ui.add(eg::Label::new(R::new(body).color(p.secondary)).truncate());
        });
        ui.add_space(7.);
        let primary;
        let existing;
        let mut enter = false;
        if e.remind {
            existing = library.store.reminders.iter().any(|r| r.item == e.target);
            primary = if existing {
                "Update reminder"
            } else {
                "Set reminder"
            };
            w::caption(ui, p, "Remind me in");
            ui.horizontal_wrapped(|ui| {
                for (minutes, label) in [
                    (15, "15 min"),
                    (60, "1 hour"),
                    (180, "3 hours"),
                    (1440, "1 day"),
                ] {
                    if w::hand(ui.selectable_label(!e.custom && e.minutes == minutes, label))
                        .clicked()
                    {
                        e.minutes = minutes;
                        e.custom = false;
                    }
                }
                if w::hand(ui.selectable_label(e.custom, "Custom")).clicked() {
                    e.custom = true;
                }
            });
            if e.custom {
                ui.horizontal(|ui| {
                    ui.add(
                        eg::DragValue::new(&mut e.minutes)
                            .range(1..=43200)
                            .suffix(" min"),
                    );
                    ui.label(R::new("Up to 30 days").size(12.).color(p.muted));
                });
            }
            ui.label(bold(when(now() + e.minutes * 60), 14.).color(p.accent));
            ui.label(R::new("Appears in Haven on this device. If you’re away, it’ll be waiting when you return.").size(12.).color(p.muted));
        } else {
            existing = e.existing;
            primary = if existing { "Save changes" } else { "Save" };
            w::caption(ui, p, "Collection");
            let name = ui.edit(
                eg::TextEdit::singleline(&mut e.label)
                    .hint_text("Unsorted or type a new collection")
                    .char_limit(42)
                    .desired_width(f32::INFINITY),
            );
            enter = name.lost_focus() && ui.input(|s| s.key_pressed(eg::Key::Enter));
            let names = Self::collections(app);
            if !names.is_empty() {
                eg::ComboBox::from_id_salt("pick-collection")
                    .selected_text("Choose an existing collection")
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for label in names {
                            w::hand(ui.selectable_value(&mut e.label, label.to_owned(), label));
                        }
                    });
            }
            ui.add_space(3.);
            let note = ui.edit(
                eg::TextEdit::singleline(&mut e.note)
                    .hint_text("Optional note for yourself")
                    .char_limit(90)
                    .desired_width(f32::INFINITY),
            );
            enter |= note.lost_focus() && ui.input(|s| s.key_pressed(eg::Key::Enter));
            ui.label(
                R::new("Haven saves the link, collection and your note on this device. Message text stays out of the saved file.")
                    .size(12.)
                    .color(p.muted),
            );
        }
        let full = !existing
            && if e.remind {
                library.store.reminders.len() >= MAX_REMINDERS
            } else {
                library.store.saved.len() >= MAX_SAVED
            };
        if full {
            ui.colored_label(p.danger, "Remove an older item to make room.");
        }
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            if existing && w::hand(ui.button(R::new("Remove").color(p.danger))).clicked() {
                to = Some(if e.remind {
                    Request::Done(e.target.clone())
                } else {
                    Request::Remove(e.target.clone())
                });
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                let confirm = ui
                    .add_enabled_ui(!full, |ui| {
                        w::labeled(ui, p, i::CHECK, primary, true, 156., 34.)
                    })
                    .inner;
                if (confirm.clicked() || enter) && !full {
                    to = Some(if e.remind {
                        Request::Remind(e.target.clone(), now() + 60 * e.minutes)
                    } else {
                        Request::Save(e.target.clone(), e.label.clone(), e.note.clone())
                    });
                }
            });
        });
        to
    }
}

enum Detail<'a> {
    Unread(Kind),
    Saved(&'a Saved),
    Reminder(i64),
}
struct Row<'a> {
    target: &'a Target,
    channel: &'a Value,
    detail: Detail<'a>,
    snippet: Option<&'a Snippet>,
}
impl Row<'_> {
    fn show(&self, ui: &mut eg::Ui, app: &App, p: Palette) -> Option<Request> {
        let due = matches!(self.detail,Detail::Reminder(d) if d<=now());
        let (glyph, caption) = match self.detail {
            Detail::Unread(Kind::Reply) => (i::REPLY, "Reply".to_owned()),
            Detail::Unread(Kind::Mention) => (i::AT_SIGN, "Mention".to_owned()),
            Detail::Unread(Kind::Both) => (i::AT_SIGN, "Mention & reply".to_owned()),
            Detail::Unread(Kind::Unknown) => (i::AT_SIGN, "Mention or reply".to_owned()),
            Detail::Saved(s) => (i::FOLDER_OPEN, s.collection.clone()),
            Detail::Reminder(t) => (
                i::CLOCK_3,
                if due {
                    format!("Due · {}", when(t))
                } else {
                    when(t)
                },
            ),
        };
        let mut result = None;
        let target = || self.target.clone();
        let (rect, _) =
            ui.allocate_exact_size(eg::vec2(ui.available_width(), 76.), eg::Sense::hover());
        let mut open = rect;
        let unread = matches!(self.detail, Detail::Unread(_));
        open.max.x -= if unread { 40. } else { 72. };
        let response = ui.interact(
            open,
            ui.make_persistent_id(("open", self.target)),
            eg::Sense::click(),
        );
        let available = app.retry.is_none()
            && (!flag(self.channel, "is_nsfw")
                || self.channel["code"] == app.active["code"] && app.nav.nsfw);
        let tint = if due { p.success } else { p.accent };
        ui.painter().rect_filled(
            rect,
            9,
            if response.hovered() && available {
                p.hover
            } else {
                p.input
            },
        );
        w::icon(
            ui.painter(),
            open.min + eg::vec2(19., 18.),
            glyph,
            16.,
            tint,
        );
        let mut text = ui.new_child(
            eg::UiBuilder::new()
                .max_rect(eg::Rect::from_min_max(
                    open.min + eg::vec2(36., 8.),
                    open.max - eg::vec2(3., 3.),
                ))
                .layout(eg::Layout::top_down(eg::Align::Min)),
        );
        text.spacing_mut().item_spacing.y = 2.;
        let label = crate::title(self.channel);
        let summary = self.snippet;
        let header = if let Some(sn) = summary {
            if !sn.author.is_empty() {
                format!("{}   ·   {label}", sn.author)
            } else {
                label
            }
        } else {
            label
        };
        let info = if let Some(sn) =
            summary.filter(|s| !s.created.is_empty() && !matches!(self.detail, Detail::Reminder(_)))
        {
            format!("{caption}   ·   {}", crate::time_ui::local(&sn.created))
        } else {
            match self.detail {
                Detail::Saved(s) if s.saved_at > 0 => {
                    format!("{caption}   ·   Saved {}", when(s.saved_at))
                }
                _ => caption,
            }
        };
        let body = if !available {
            "Open this channel first"
        } else if let Detail::Saved(s) = self.detail {
            if !s.note.is_empty() {
                &s.note
            } else {
                summary.map_or("Jump to the original message", |sn| sn.text.as_str())
            }
        } else if let Some(sn) = summary {
            sn.text.as_str()
        } else if restricted(self.channel) {
            "Open the conversation to read"
        } else {
            "Jump to the original message"
        };
        text.add(
            eg::Label::new(bold(info, 11.5).color(tint))
                .selectable(false)
                .truncate(),
        );
        text.add(
            eg::Label::new(bold(header, 14.).color(p.text))
                .selectable(false)
                .truncate(),
        );
        text.add(
            eg::Label::new(R::new(body).size(13.).color(p.secondary))
                .selectable(false)
                .truncate(),
        );
        if available && w::hand(response).on_hover_text("Jump to message").clicked() {
            result = Some(Request::Jump(target()));
        }
        let mut controls = ui.new_child(
            eg::UiBuilder::new()
                .id_salt(self.target)
                .max_rect(eg::Rect::from_min_max(
                    eg::pos2(open.right(), rect.top()),
                    rect.max - eg::vec2(4., 0.),
                ))
                .layout(eg::Layout::right_to_left(eg::Align::Center)),
        );
        controls.spacing_mut().item_spacing.x = 1.;
        let mut button = |icon, label: &str| {
            w::tool_at(&mut controls, p, icon, label, false, 30., 16., p.secondary).clicked()
        };
        match self.detail {
            Detail::Unread(_) => {
                if button(i::CHECK, "Dismiss from inbox") {
                    result = Some(Request::Dismiss(target()));
                }
            }
            Detail::Saved(_) => {
                if button(i::PENCIL, "Change collection or remove") {
                    result = Some(Request::Edit(target(), false));
                }
                if button(i::CLOCK_3, "Remind me") {
                    result = Some(Request::Edit(target(), true));
                }
            }
            Detail::Reminder(_) => {
                if button(i::CHECK, "Mark done") {
                    result = Some(Request::Done(target()));
                }
                if button(i::CLOCK_3, "Reschedule") {
                    result = Some(Request::Edit(target(), true));
                }
            }
        }
        result
    }
}
impl Dialog {
    fn list(&mut self, ui: &mut eg::Ui, app: &App, p: Palette, height: f32) -> Option<Request> {
        let lib = &app.inbox;
        let mut to = None;
        let previous = eg::Id::new((&self.filter, &self.query, self.tab));
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Unread, "Unread"),
                (Tab::Saved, "Saved"),
                (Tab::Reminders, "Reminders"),
            ] {
                if w::hand(ui.selectable_value(&mut self.tab, tab, label)).changed() {
                    self.filter.clear();
                    self.query.clear();
                }
            }
        });
        ui.add_space(3.);
        if self.tab == Tab::Saved {
            let names = Self::collections(app);
            if !names.contains(&self.filter.as_str()) {
                self.filter.clear();
            }
            ui.horizontal(|ui| {
                let width = (ui.available_width() * 0.46).min(195.);
                eg::ComboBox::from_id_salt("filter-collection")
                    .width(width)
                    .truncate()
                    .selected_text(if self.filter.is_empty() {
                        "All collections"
                    } else {
                        &self.filter
                    })
                    .show_ui(ui, |ui| {
                        w::hand(ui.selectable_value(
                            &mut self.filter,
                            String::new(),
                            "All collections",
                        ));
                        for name in names {
                            w::hand(ui.selectable_value(&mut self.filter, name.into(), name));
                        }
                    });
                ui.edit(
                    eg::TextEdit::singleline(&mut self.query)
                        .hint_text("Find saved")
                        .desired_width(ui.available_width())
                        .char_limit(128),
                );
            });
        } else if self.tab == Tab::Unread {
            ui.horizontal_wrapped(|ui| {
                ui.label(R::new("Mentions and replies").size(13.).color(p.secondary));
                let hint = "Clear this inbox locally. Channel read positions stay unchanged.";
                if !lib.unread.is_empty()
                    && w::hand(ui.small_button("Dismiss all"))
                        .on_hover_text(hint)
                        .clicked()
                {
                    to = Some(Request::Clear);
                }
            });
        } else {
            ui.label(
                R::new("Upcoming and due on this device")
                    .size(13.)
                    .color(p.secondary),
            );
        }
        ui.add_space(5.);
        let mut rows = Vec::new();
        let query = self.query.trim().to_lowercase();
        let mut add = |target, detail| {
            let Some(ch) = lib.channel(target, &app.channels) else {
                return;
            };
            let snippet = lib.snippets.get(target).or_else(|| lib.search.get(target));
            if !query.is_empty()
                && !crate::title(ch).to_lowercase().contains(&query)
                && !snippet.is_some_and(|s| {
                    s.text.to_lowercase().contains(&query)
                        || s.author.to_lowercase().contains(&query)
                })
                && !matches!(detail,Detail::Saved(s) if s.collection.to_lowercase().contains(&query)||s.note.to_lowercase().contains(&query))
            {
                return;
            }
            rows.push(Row {
                target,
                detail,
                channel: ch,
                snippet,
            });
        };
        match self.tab {
            Tab::Unread => {
                for u in lib.unread.values().rev() {
                    add(&u.item, Detail::Unread(u.kind));
                }
            }
            Tab::Saved => {
                for saved in &lib.store.saved {
                    if self.filter.is_empty() || self.filter == saved.collection {
                        add(&saved.item, Detail::Saved(saved));
                    }
                }
            }
            Tab::Reminders => {
                for reminder in &lib.store.reminders {
                    add(&reminder.item, Detail::Reminder(reminder.due));
                }
            }
        }
        if rows.is_empty() {
            let (icon, label, help) = match self.tab {
                Tab::Unread => (
                    i::CHECK_CHECK,
                    "You’re caught up",
                    "New mentions and replies from this server will appear here.",
                ),
                Tab::Saved if !query.is_empty() => (
                    i::SEARCH,
                    "No matching messages",
                    "Try a channel name, collection or a shorter search.",
                ),
                Tab::Saved => (
                    i::FOLDER_OPEN,
                    "Save something for later",
                    "Right-click a message and choose Save message.",
                ),
                Tab::Reminders => (
                    i::CLOCK_3,
                    "No reminders",
                    "Right-click a message and choose Remind me.",
                ),
            };
            ui.vertical_centered(|ui| {
                ui.add_space((height * 0.22).max(8.));
                ui.label(w::glyph(icon, 32., p.accent));
                ui.label(bold(label, 16.));
                ui.label(R::new(help).size(13.).color(p.secondary));
            });
            ui.set_min_height(height.min(300.));
        } else {
            ui.spacing_mut().item_spacing.y = 6.;
            // Keep the search box still while filtering, without reserving
            // a full screen of blank rows for a short list.
            let capacity = lib
                .store
                .saved
                .len()
                .max(lib.unread.len())
                .max(lib.store.reminders.len())
                .clamp(3, 6);
            let height = height.min((76. + ui.spacing().item_spacing.y) * capacity as f32);
            let mut scroll = eg::ScrollArea::vertical()
                .id_salt(("items", self.tab))
                .auto_shrink([false, false])
                .max_height(height);
            if previous != eg::Id::new((&self.filter, &self.query, self.tab)) {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            scroll.show_rows(ui, 76., rows.len(), |ui, range| {
                for n in range {
                    if let Some(req) = rows[n].show(ui, app, p) {
                        to = Some(req);
                    }
                }
            });
        }
        to
    }
}

impl App {
    pub(crate) fn organize(&mut self, m: &Value, remind: bool) {
        if !self.can_organize(m) {
            return;
        }
        let Some(target) = self.inbox.target(
            s(&self.active, "code"),
            m["id"].as_i64().unwrap_or_default(),
        ) else {
            return;
        };
        self.inbox.close();
        self.inbox.remember(&target, &self.active, m);
        self.inbox.dialog.edit(&self.inbox.store, target, remind);
    }
    fn inbox_request(&mut self, request: Request) {
        let lib = &mut self.inbox;
        match request {
            Request::Close => {
                lib.close();
                return;
            }
            Request::Jump(t) => {
                self.jump_to_item(&t);
                return;
            }
            Request::Edit(t, r) => {
                lib.dialog.back = true;
                lib.dialog.edit(&lib.store, t, r);
                return;
            }
            Request::Back => {}
            Request::Save(t, name, note) => {
                lib.save(t, &name, &note);
                lib.dialog.filter.clear();
                lib.dialog.query.clear();
            }
            Request::Remove(t) => {
                lib.store.saved.retain(|s| s.item != t);
                lib.persist();
            }
            Request::Remind(t, due) => lib.remind(t, due),
            Request::Done(t) => {
                lib.store.reminders.retain(|r| r.item != t);
                lib.persist();
            }
            Request::Dismiss(t) => lib.dismiss(&t),
            Request::Clear => {
                let n = lib.unread.len();
                let skip = lib
                    .store
                    .dismissed
                    .len()
                    .saturating_add(n)
                    .saturating_sub(MAX_UNREAD);
                lib.store.dismissed.drain(..skip);
                lib.store.dismissed.extend(
                    std::mem::take(&mut lib.unread)
                        .into_values()
                        .map(|u| u.item),
                );
                lib.persist();
            }
        }
        if lib.dialog.edit.take().is_some() && !lib.dialog.back {
            lib.close();
        }
        if lib.error {
            self.status = "Couldn’t save inbox changes on this device.".into();
        }
    }
    pub(crate) fn inbox_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        if !self.inbox.open() {
            return;
        }
        if self.prefs.streamer {
            self.inbox.close();
            return;
        }
        let mut d = std::mem::take(&mut self.inbox.dialog);
        let mut request = None;
        let (label, icon) = d.title();
        let editing = d.edit.is_some();
        let modal = eg::Modal::new(eg::Id::new(("inbox", self.session_id, editing)))
            .frame(w::panel(p))
            .show(ctx, |ui| {
                let width = (ctx.content_rect().width() - 76.)
                    .clamp(260., if editing { 390. } else { 530. });
                let height = (ctx.content_rect().height() - 208.).clamp(100., 440.);
                ui.set_width(width);
                // The previous modal's measured size can be smaller than this
                // editor. Give the scroll area the actual viewport budget.
                ui.set_max_height((ctx.content_rect().height() - 86.).max(170.));
                ui.spacing_mut().scroll = eg::style::ScrollStyle::thin();
                ui.horizontal(|ui| {
                    if editing && d.back {
                        if w::tool(ui, p, i::ARROW_LEFT, "Back", false).clicked() {
                            request = Some(Request::Back);
                        }
                    } else {
                        ui.label(w::glyph(icon, 20., p.accent));
                    }
                    ui.label(bold(label, 19.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if w::tool(ui, p, i::X, "Close", false).clicked() {
                            request = Some(Request::Close);
                        }
                    });
                });
                if self.inbox.error {
                    ui.colored_label(p.danger, "Inbox changes can’t be saved on this device.");
                }
                ui.add_space(5.);
                if editing {
                    eg::ScrollArea::vertical()
                        .max_height(height + 66.)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if let Some(r) = d.editor(ui, self, p) {
                                request = Some(r);
                            }
                        });
                } else if let Some(r) = d.list(ui, self, p, height) {
                    request = Some(r);
                }
            });
        self.inbox.dialog = d;
        if modal.should_close() {
            request = Some(Request::Close);
        }
        if let Some(action) = request {
            self.inbox_request(action);
            ctx.request_repaint();
        }
    }
}
