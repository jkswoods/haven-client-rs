//! On-demand, account-scoped gallery from Haven's channel index. The index
//! omits spoiler, expiry and NSFW flags, so it is never a source of previews,
//! playback or downloads. Open the original message through normal history.
use super::*;
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
const KINDS: [(&str, &str, char); 5] = [
    ("photos", "Photos", i::IMAGES),
    ("videos", "Videos", i::CLAPPERBOARD),
    ("audios", "Audio", i::VOLUME_2),
    ("files", "Files", i::FILE_TEXT),
    ("links", "Links", i::LINK),
];
const WAIT: Duration = Duration::from_secs(15);
const LIMIT: usize = 10_000;
struct Row {
    id: i64,
    kind: usize,
    url: String,
    label: String,
    who: String,
    when: String,
    tags: Vec<String>,
    search: String,
}
impl Row {
    fn read(entry: &Value, kind: usize) -> Option<Self> {
        let id = entry["message_id"].as_i64().filter(|v| *v > 0)?;
        let url = s(entry, "url");
        let label = if kind == 4 {
            // Never display a signed query or copy the raw URL to the OS.
            let parsed = media::external(url)?;
            parsed.host_str()?.to_owned()
        } else {
            if !files::valid(url) || files::sticker(url) || url.ends_with(".enc") {
                return None;
            }
            let name = s(entry, "name");
            preview(
                if name.is_empty() {
                    url.rsplit('/').next()?
                } else {
                    name
                },
                130,
            )
        };
        let tags = if kind == 4 {
            vec![]
        } else {
            read_tags(&entry["tags"])
        };
        let who = preview(s(entry, "username"), 64);
        let when = preview(s(entry, "created_at"), 40);
        let search = format!("{who} {label}").to_lowercase();
        Some(Self {
            id,
            kind,
            url: url.into(),
            label,
            who,
            when,
            tags,
            search,
        })
    }
}
fn read_tags(tags: &Value) -> Vec<String> {
    tags.as_array()
        .into_iter()
        .flatten()
        .take(20)
        .filter_map(Value::as_str)
        .map(|v| preview(v, 50))
        .collect()
}
fn decode(data: Value) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    for (n, (key, _, _)) in KINDS.iter().enumerate() {
        for e in data[*key].as_array().into_iter().flatten().take(LIMIT) {
            if let Some(row) = Row::read(e, n) {
                if seen.insert((row.id, row.url.clone())) {
                    rows.push(row);
                }
            }
        }
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.id));
    rows.truncate(LIMIT);
    rows
}

#[derive(Default)]
pub(super) struct Catalog {
    waiting: Option<Instant>,
    decoding: Option<Receiver<Vec<Row>>>,
    rows: Vec<Row>,
    query: String,
    kind: usize,
    visible: Vec<usize>,
    selecting: bool,
    choices: HashSet<usize>,
    tags: String,
    replace: bool,
    confirm: bool,
    saving: Option<(u64, Instant)>,
    notice: String,
    invalid: HashSet<i64>,
}

impl App {
    pub(super) fn can_index(&self, code: &str) -> bool {
        self.can_browse_shared_media()
            && !code.is_empty()
            && self.active["code"] == code
            && self.connected
            && self.tx.is_some()
            && self.retry.is_none()
            && self.channels.iter().any(|c| {
                c["code"] == code
                    && crate::chat::public_channel(c, &self.channels)
                    && !flag(c, "is_calendar")
                    && !flag(c, "is_forum")
            })
            && crate::chat::public_channel(&self.active, &self.channels)
    }
    fn can_tag(&self, code: &str) -> bool {
        self.can_index(code) && self.channel_permission("manage_tags")
    }
    pub(crate) fn channel_index(&mut self, data: Value) {
        let code = s(&data, "channelCode");
        if !self.can_index(code) {
            return;
        }
        let Some(catalog) = self
            .media
            .browser
            .as_mut()
            .filter(|b| b.room == code)
            .and_then(|b| b.catalog.as_mut())
        else {
            return;
        };
        if catalog.waiting.is_none() || catalog.decoding.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let wake = self.wake.clone();
        catalog.decoding = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(decode(data));
            wake.request();
        });
    }
    pub(crate) fn catalog_update(&mut self, event: &str, data: &Value) {
        if !matches!(
            event,
            "message-edited"
                | "message-deleted"
                | "message-burned"
                | "messages-cleared"
                | "messages-deleted"
                | "channel-purged"
                | "message-tags-updated"
        ) {
            return;
        }
        if data["channelCode"] != self.active["code"] {
            return;
        }
        if event == "message-tags-updated" {
            if let Some(m) = self
                .messages
                .iter_mut()
                .find(|m| m["id"] == data["messageId"])
            {
                m["attachmentTags"] = json!(read_tags(&data["tags"]));
            }
            return;
        }
        if let Some(browser) = &mut self.media.browser {
            if let Some(id) = data["messageId"].as_i64() {
                if let Some(c) = &mut browser.catalog {
                    c.invalid.insert(id);
                    c.filter();
                }
            } else {
                browser.catalog = None;
            }
        }
    }
    pub(crate) fn catalog_reply(&mut self, id: u64, data: &Value) -> bool {
        let allowed = self.can_tag(s(&self.active, "code"));
        let Some(c) = self.media.browser.as_mut().and_then(|b| b.catalog.as_mut()) else {
            return false;
        };
        if c.saving.is_none_or(|(req, _)| req != id) {
            return false;
        }
        c.saving = None;
        if allowed && flag(data, "ok") {
            let changes: HashMap<_, _> = data["results"]
                .as_array()
                .into_iter()
                .flatten()
                .take(500)
                .filter_map(|v| {
                    Some((
                        (v["messageId"].as_i64()?, s(v, "url")),
                        read_tags(&v["tags"]),
                    ))
                })
                .collect();
            let mut count = 0;
            for &n in &c.choices {
                let row = &mut c.rows[n];
                if let Some(tags) = changes.get(&(row.id, row.url.as_str())) {
                    row.tags = tags.clone();
                    count += 1;
                }
            }
            c.notice = format!(
                "Updated tags on {count} of {} attachments.",
                c.choices.len()
            );
            c.exit_edit();
            c.filter();
        } else {
            c.notice = "Tags were not saved. Check your permissions and try again.".into();
        }
        true
    }
}

impl Catalog {
    fn exit_edit(&mut self) {
        self.selecting = false;
        self.choices.clear();
        self.tags.clear();
        self.confirm = false;
        self.replace = false;
    }
    fn filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        let tag = query.strip_prefix('#').unwrap_or(&query);
        self.visible.clear();
        self.choices
            .retain(|&n| !self.invalid.contains(&self.rows[n].id));
        for (n, r) in self.rows.iter().enumerate() {
            if r.kind == self.kind
                && !self.invalid.contains(&r.id)
                && (query.is_empty()
                    || (!query.starts_with('#') && r.search.contains(&query))
                    || r.tags.iter().any(|t| t.to_lowercase().contains(tag)))
            {
                self.visible.push(n);
            }
        }
    }
    fn start(&mut self, app: &App, code: &str) {
        if self.waiting.is_some() || self.saving.is_some() || !app.can_index(code) {
            return;
        }
        *self = Self {
            waiting: Some(Instant::now()),
            kind: self.kind,
            query: self.query.clone(),
            ..Default::default()
        };
        app.emit("get-channel-media", json!({"code":code}));
    }
    fn poll(&mut self, ctx: &eg::Context, app: &App) {
        if let Some(rx) = &self.decoding {
            if let Ok(mut rows) = rx.try_recv() {
                let sensitive: HashSet<_> = app
                    .messages
                    .iter()
                    .filter(|m| {
                        let body = dm::readable(m);
                        messages::temporary(m)
                            || dm::protected(m)
                            || crate::messages::sensitive(m)
                            || flag(m, "_unverified")
                            || flag(m, "deleted")
                            || body.contains("spoiler-img:")
                            || body.contains("||")
                    })
                    .filter_map(|m| m["id"].as_i64())
                    .collect();
                rows.retain(|r| !sensitive.contains(&r.id));
                self.rows = rows;
                self.decoding = None;
                self.waiting = None;
                if !self.rows.iter().any(|r| r.kind == self.kind) {
                    self.kind = self.rows.first().map_or(0, |r| r.kind);
                }
                self.filter();
            }
        }
        if let Some(start) = self.waiting.or_else(|| self.saving.map(|(_, t)| t)) {
            if let Some(left) = WAIT.checked_sub(start.elapsed()) {
                ctx.request_repaint_after(left);
            } else {
                self.decoding = None;
                self.notice = if self.saving.take().is_some() {
                    "No confirmation. Refresh before trying again."
                } else {
                    "No index received. Try again or load earlier messages."
                }
                .into();
                self.waiting = None;
            }
        }
    }
    fn apply(&mut self, app: &App, code: &str) {
        if !self.selecting || self.saving.is_some() || self.choices.is_empty() || !app.can_tag(code)
        {
            return;
        }
        let Ok(tags) = app.files.limits.tags(&self.tags) else {
            return;
        };
        if tags.is_empty() && !self.replace {
            return;
        }
        if self.replace && !self.confirm {
            self.confirm = true;
            return;
        }
        let items: Vec<_> = self
            .choices
            .iter()
            .filter_map(|&n| self.rows.get(n))
            .filter(|r| r.kind != 4 && files::valid(&r.url) && !self.invalid.contains(&r.id))
            .map(|r| json!({"messageId":r.id,"url":r.url}))
            .collect();
        if items.len() != self.choices.len() || items.len() > 500 {
            return;
        }
        let mode = if self.replace { "replace" } else { "append" };
        let id = app.request(
            "bulk-tag-messages",
            json!({"code":code,"items":items,"mode":mode,"tags":tags}),
        );
        self.saving = Some((id, Instant::now()));
        self.notice.clear();
        self.confirm = false;
    }
    fn editor(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, code: &str) {
        ui.add_enabled_ui(self.saving.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} selected", self.choices.len()));
                if ui
                    .edit(
                        eg::TextEdit::singleline(&mut self.tags)
                            .hint_text("Tags, separated by commas")
                            .desired_width(165.)
                            .char_limit(1100),
                    )
                    .changed()
                    || w::hand(ui.checkbox(&mut self.replace, "Replace")).changed()
                {
                    self.confirm = false;
                }
                let label = if self.confirm {
                    if self.tags.trim().is_empty() {
                        "Clear all tags?"
                    } else {
                        "Confirm replace"
                    }
                } else if self.replace {
                    "Replace tags"
                } else {
                    "Add tags"
                };
                let valid = app.files.limits.tags(&self.tags);
                let can = !self.choices.is_empty()
                    && valid.as_ref().is_ok_and(|v| !v.is_empty() || self.replace);
                if w::hand(ui.add_enabled(can, eg::Button::new(label))).clicked() {
                    self.apply(app, code);
                }
                if w::hand(ui.button("Cancel")).clicked() {
                    self.exit_edit();
                }
                if let Err(e) = valid {
                    ui.colored_label(p.danger, e);
                }
            });
        });
    }
    fn paint(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, code: &str) -> Event {
        self.poll(ui.ctx(), app);
        let allow = app.can_tag(code);
        if !allow {
            self.exit_edit();
        }
        ui.horizontal_wrapped(|ui| {
            for (n, (_, label, _)) in KINDS.iter().enumerate() {
                if w::hand(ui.selectable_label(self.kind == n, *label)).clicked() {
                    self.kind = n;
                    self.filter();
                }
            }
            if allow
                && !self.selecting
                && self.kind != 4
                && !self.visible.is_empty()
                && w::tool(ui, p, i::TAGS, "Edit attachment tags", false).clicked()
            {
                self.selecting = true;
                self.notice.clear();
            }
        });
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 54.).max(90.);
            if ui
                .edit(
                    eg::TextEdit::singleline(&mut self.query)
                        .hint_text("Search by name, author or #tag")
                        .desired_width(width)
                        .char_limit(100)
                        .margin(7),
                )
                .changed()
            {
                self.filter();
            }
            if !self.selecting
                && self.waiting.is_none()
                && w::tool(ui, p, i::REFRESH_CW, "Refresh channel index", false).clicked()
            {
                self.start(app, code);
            }
        });
        if self.selecting {
            self.editor(ui, p, app, code);
        }
        if !self.notice.is_empty() {
            ui.colored_label(p.secondary, &self.notice);
        }
        if self.waiting.is_some() {
            ui.label("Looking up earlier media…");
            return Event::None;
        }
        if self.visible.is_empty() {
            ui.weak("No matching items in the channel index.");
            return Event::None;
        }
        ui.weak(format!(
            "{} results · Open a message to check spoilers and view its media.",
            self.visible.len()
        ));
        let mut event = Event::None;
        let mut change = None;
        eg::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("channel-index", code, self.kind, &self.query))
            .show_rows(ui, 54., self.visible.len(), |ui, range| {
                for pos in range {
                    let n = self.visible[pos];
                    let r = &self.rows[n];
                    ui.push_id(n, |ui| {
                        ui.horizontal(|ui| {
                            let edit = self.selecting && r.kind != 4;
                            let selected = self.choices.contains(&n);
                            if edit {
                                let mut pick = selected;
                                if w::hand(ui.add_enabled(
                                    self.saving.is_none() && (selected || self.choices.len() < 500),
                                    eg::Checkbox::without_text(&mut pick),
                                ))
                                .changed()
                                {
                                    change = Some((n, pick));
                                }
                            }
                            ui.label(w::glyph(KINDS[r.kind].2, 19., p.secondary));
                            let width = (ui.available_width() - 54.).max(88.);
                            ui.allocate_ui_with_layout(
                                eg::vec2(width, 54.),
                                eg::Layout::top_down(eg::Align::Min),
                                |ui| {
                                    ui.set_width(width);
                                    let title = if edit {
                                        r.label.clone()
                                    } else {
                                        format!("{} · {}", r.who, time_ui::local(&r.when))
                                    };
                                    if w::hand(
                                        ui.add(
                                            eg::Label::new(bold(title, 14.))
                                                .truncate()
                                                .sense(eg::Sense::click()),
                                        ),
                                    )
                                    .clicked()
                                    {
                                        if edit && self.saving.is_none() {
                                            change = Some((n, !selected));
                                        } else if !edit {
                                            event = Event::Jump(r.id);
                                        }
                                    }
                                    let detail = if !r.tags.is_empty() {
                                        format!("#{}", r.tags.join("  #"))
                                    } else if edit {
                                        r.who.clone()
                                    } else {
                                        format!("{} · Open in chat", KINDS[r.kind].1)
                                    };
                                    ui.add(
                                        eg::Label::new(R::new(detail).size(12.5).color(p.muted))
                                            .truncate(),
                                    );
                                },
                            );
                            if !edit
                                && w::tool(
                                    ui,
                                    p,
                                    i::MESSAGE_SQUARE,
                                    "Go to original message",
                                    false,
                                )
                                .clicked()
                            {
                                event = Event::Jump(r.id);
                            }
                        });
                    });
                }
            });
        if let Some((n, pick)) = change {
            self.confirm = false;
            if !pick {
                self.choices.remove(&n);
            } else if self.choices.len() < 500 {
                self.choices.insert(n);
            }
        }
        event
    }
}

impl Browser {
    pub(super) fn browse_catalog(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
    ) -> Option<Event> {
        if !app.can_index(&self.room) {
            self.catalog = None;
            return None;
        }
        ui.horizontal(|ui| {
            if w::hand(ui.selectable_label(self.catalog.is_none(), "Loaded messages")).clicked() {
                self.catalog = None;
            }
            if w::hand(ui.selectable_label(self.catalog.is_some(), "Whole channel")).clicked()
                && self.catalog.is_none()
            {
                let mut channel = Catalog::default();
                channel.start(app, &self.room);
                self.catalog = Some(channel);
            }
        });
        self.catalog
            .as_mut()
            .map(|c| c.paint(ui, p, app, &self.room))
    }
}

#[cfg(test)]
mod tests;
