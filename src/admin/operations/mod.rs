//! Reviewed server operations. Replies belong to the initiating section in
//! one signed-in session. Never replay a change after a missing response.
use super::*;
use crate::widgets::EditMenu as _;
use std::collections::{BTreeMap, BTreeSet};
mod cases;
mod channels;
mod ferry;
mod imports;
mod integrations;
mod maintenance;
#[cfg(test)]
mod tests;

struct Pending {
    id: Option<u64>,
    page: Section,
    event: &'static str,
    until: Instant,
}

#[derive(Default)]
pub(super) struct Operations {
    pending: Option<Pending>,
    note: String,
    failed: bool,
    channels: channels::Editor,
    cases: cases::Cases,
    integrations: integrations::Integrations,
    maintenance: maintenance::Maintenance,
    imports: imports::Import,
    ferry: ferry::Ferry,
}

#[derive(PartialEq, Debug)]
struct Request {
    event: &'static str,
    body: Value,
    acknowledged: bool,
}
impl Request {
    fn new(event: &'static str, body: Value) -> Self {
        Self {
            event,
            body,
            acknowledged: true,
        }
    }
    fn broadcast(event: &'static str, body: Value) -> Self {
        Self {
            event,
            body,
            acknowledged: false,
        }
    }
}

impl Operations {
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }
    pub fn dirty(&self) -> bool {
        self.channels.dirty()
            || self.cases.dirty()
            || self.integrations.dirty()
            || self.maintenance.dirty()
            || self.imports.dirty()
            || self.ferry.dirty()
    }
    fn start(&mut self, app: &App, page: Section, job: Request) {
        if self.waiting()
            || !app.can_admin()
            || app.prefs.streamer
            || matches!(
                page,
                Section::Cases | Section::Bots | Section::Webhooks | Section::Bridge
            ) && app.sharing_display()
            || !app.access_rights.permits(page)
        {
            return;
        }
        self.note.clear();
        self.failed = false;
        let id = if job.acknowledged {
            Some(app.request(job.event, job.body))
        } else {
            app.emit(job.event, job.body);
            None
        };
        self.pending = Some(Pending {
            id,
            page,
            event: job.event,
            until: Instant::now() + Duration::from_secs(15),
        });
    }

    fn finish(&mut self, result: Result<String, String>) {
        self.pending = None;
        self.failed = result.is_err();
        self.note = result.unwrap_or_else(|e| e);
    }

    pub fn response(&mut self, access: &Access, id: u64, data: &Value) -> bool {
        let Some(req) = self.pending.as_ref().filter(|p| p.id == Some(id)) else {
            return false;
        };
        if !access.permits(req.page) {
            *self = Self::default();
            return true;
        }
        let result = if req.page == Section::Bots && !data["error"].is_null() {
            Err("Haven declined this action. Check the name and your access.".into())
        } else if !data["error"].is_null() || data["ok"] == false || data["success"] == false {
            Err(preview(
                data["error"]
                    .as_str()
                    .unwrap_or("The server declined this change."),
                200,
            ))
        } else {
            match req.page {
                Section::Layout => self.channels.response(req.event, data),
                Section::Cases => self.cases.response(access, req.event, data),
                Section::Bots => self.integrations.response(access, req.event, data),
                _ => Err(UNCONFIRMED.into()),
            }
        };
        self.finish(result);
        true
    }

    pub fn packet(&mut self, access: &Access, event: &str, data: &Value) {
        if event == "extensions-updated" {
            self.maintenance.invalidate();
        }
        if event == "bots-changed" && self.pending.is_none() {
            self.integrations.bot_update();
        }
        if access.permits(Section::Layout) {
            self.channels.packet(event, data);
        }
        let Some(req) = self
            .pending
            .as_ref()
            .filter(|p| p.id.is_none() && access.permits(p.page))
        else {
            return;
        };
        let msg = match req.page {
            Section::Layout => self.channels.confirmed(access, req.event, event, data),
            Section::Cases => self.cases.confirmed(access, req.event, event, data),
            Section::Webhooks => self.integrations.confirmed(access, req.event, event, data),
            Section::Bridge => self.ferry.confirmed(event, data),
            _ => None,
        };
        if let Some(msg) = msg {
            self.finish(Ok(msg))
        }
    }

    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, page: Section) {
        if matches!(
            page,
            Section::Cases | Section::Bots | Section::Webhooks | Section::Bridge
        ) && app.sharing_display()
        {
            self.pending = None;
            self.note.clear();
            if page == Section::Cases {
                self.cases.ui(ui, p, app);
            } else {
                self.integrations.invalidate();
                self.ferry = Default::default();
                w::dialog::hint(ui, p, "Stop sharing your screen to manage credentials.");
            }
            return;
        }
        if let Some(req) = &self.pending {
            if let Some(time) = req.until.checked_duration_since(Instant::now()) {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Waiting for Haven…");
                });
                ui.ctx().request_repaint_after(time);
                return;
            }
            self.finish(Err(UNCONFIRMED.into()));
        }
        if !self.note.is_empty() {
            ui.colored_label(if self.failed { p.danger } else { p.accent }, &self.note);
            ui.add_space(5.);
        }
        if page == Section::Import {
            self.imports.ui(ui, p, app);
            return;
        }
        if page == Section::Extensions {
            self.maintenance.ui(ui, p, app);
            return;
        }
        let job = match page {
            Section::Layout => self.channels.ui(ui, p, app),
            Section::Bridge => self.ferry.ui(ui, p, app),
            Section::Cases => self.cases.ui(ui, p, app),
            Section::Bots | Section::Webhooks => self.integrations.ui(ui, p, app, page),
            _ => None,
        };
        if let Some(job) = job {
            self.start(app, page, job);
        }
    }
}
const UNCONFIRMED: &str = "No confirmation from Haven. Check the server before trying again.";
fn input(ui: &mut eg::Ui, value: &mut String, hint: &str, max: usize) {
    ui.edit(
        eg::TextEdit::singleline(value)
            .char_limit(max)
            .hint_text(hint)
            .margin(7)
            .desired_width(f32::INFINITY),
    );
}
fn click(ui: &mut eg::Ui, text: &str, enabled: bool) -> bool {
    w::hand(ui.add_enabled(enabled, eg::Button::new(text))).clicked()
}
pub(super) fn field<'a>(list: &'a Value, key: &str) -> &'a [Value] {
    list[key].as_array().map_or(&[], Vec::as_slice)
}
fn choices(
    ui: &mut eg::Ui,
    id: &str,
    value: &mut i64,
    none: &str,
    items: impl IntoIterator<Item = (i64, String)>,
) {
    let items: Vec<_> = items.into_iter().collect();
    let label = items
        .iter()
        .find(|(n, _)| *n == *value)
        .map(|(_, label)| label.as_str())
        .unwrap_or(none);
    eg::ComboBox::from_id_salt(id)
        .width(ui.available_width().clamp(94., 360.))
        .selected_text(preview(label, 32))
        .show_ui(ui, |ui| {
            w::hand(ui.selectable_value(value, 0, none));
            for (id, label) in &items {
                w::hand(ui.selectable_value(value, *id, preview(label, 50)));
            }
        });
}
fn valid_channel(ch: &Value) -> bool {
    let code = s(ch, "code");
    !flag(ch, "is_dm")
        && !flag(ch, "is_group")
        && ch["id"].as_i64().is_some_and(|id| id > 0)
        && code.len() == 8
        && code.bytes().all(|c| c.is_ascii_hexdigit())
}
fn room(app: &App, id: i64) -> Option<&Value> {
    app.channels
        .iter()
        .find(|ch| ch["id"] == id && valid_channel(ch))
}
fn channel_option(ch: &Value) -> (i64, String) {
    (
        ch["id"].as_i64().unwrap_or_default(),
        format!("#{}  ·  {}", preview(s(ch, "name"), 28), ch["id"]),
    )
}
