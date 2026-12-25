//! Calendar channels use correlated Socket.IO replies. Calendar records never
//! enter chat history, the composer, plugin snapshots or public previews.
mod dates;
#[cfg(test)]
mod tests;
mod ui;
use crate::{
    chat::preview,
    eg, flag, icons as i, s,
    theme::{bold, Palette},
    time_ui,
    widgets::{self as w, EditMenu as _},
    App, Value, R,
};
use dates::{first, today, Editor, Event};
use serde_json::json;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use time::{Date, Duration as Span, OffsetDateTime as Stamp};

const TIMEOUT: Duration = Duration::from_secs(14);
#[derive(Default)]
pub(crate) struct Calendar {
    month: Option<Month>,
    drafts: BTreeMap<String, Editor>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    List,
    Details(i64),
    Save(Option<i64>),
    Delete(i64),
    Rsvp(i64),
}
impl Request {
    fn write(self) -> bool {
        !matches!(self, Self::List | Self::Details(_))
    }
}
struct Month {
    code: String,
    date: Date,
    events: Vec<Event>,
    counts: [usize; 42],
    selected: Option<i64>,
    people: Vec<Value>,
    pending: Option<(u64, Instant, Request)>,
    can_post: bool,
    moderate: bool,
    loaded: bool,
    editor: Option<Editor>,
    paused: Option<Editor>,
    deleting: bool,
    error: String,
}
fn eligible(ch: &Value) -> bool {
    flag(ch, "is_calendar")
        && !s(ch, "code").is_empty()
        && !["is_dm", "is_group", "encrypted", "e2e_enabled"]
            .iter()
            .any(|key| flag(ch, key))
}
impl Calendar {
    pub fn leave(&mut self) {
        let Some(mut m) = self.month.take() else {
            return;
        };
        if let Some(mut e) = m.editor.take().or(m.paused) {
            e.uncertain |= m.pending.is_some_and(|p| matches!(p.2, Request::Save(_)));
            self.drafts.insert(m.code, e);
        }
    }
    pub(crate) fn rotate_draft(&mut self, old: &str, new: &str) {
        if self.month.as_ref().is_some_and(|m| m.code == old) {
            self.leave();
        }
        if let Some(editor) = self.drafts.remove(old) {
            self.drafts.insert(new.into(), editor);
        }
    }
    pub fn sync(&mut self, channels: &[Value]) {
        self.leave();
        self.drafts.retain(|code, _| {
            channels
                .iter()
                .any(|ch| ch["code"] == *code && eligible(ch))
        });
    }
    pub(crate) fn event(&mut self, event: &str, data: &Value) {
        let Some(m) = self
            .month
            .as_mut()
            .filter(|m| m.code == data["channelCode"])
        else {
            return;
        };
        match event {
            "calendar-removed" => {
                if let Some(id) = data["id"].as_i64() {
                    m.remove(id);
                }
            }
            "calendar-changed" => {
                if let Some(e) = Event::parse(&data["event"]) {
                    if m.selected == Some(e.id) {
                        m.people.clear();
                    }
                    m.put(e);
                }
            }
            _ => {}
        }
    }
    pub fn response(&mut self, id: u64, data: &Value) -> bool {
        let Some(m) = self.month.as_mut() else {
            return false;
        };
        let Some((_, _, kind)) = m.pending.filter(|p| p.0 == id) else {
            return false;
        };
        m.pending = None;
        if !flag(data, "ok") {
            m.error = if flag(data, "blocked") {
                "The server blocked that event.".into()
            } else {
                preview(s(data, "error"), 160)
            };
            if m.error.is_empty() {
                m.error = "Calendar request failed.".into();
            }
            return true;
        }
        m.error.clear();
        match kind {
            Request::List => {
                m.events = data["events"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(500)
                    .filter_map(Event::parse)
                    .collect();
                m.loaded = true;
                m.can_post = flag(data, "canPost");
                m.moderate = flag(data, "canModerate");
                m.index();
            }
            Request::Delete(id) => m.remove(id),
            _ => {
                let Some(e) = Event::parse(&data["event"]) else {
                    m.error = "Haven returned an incomplete event.".into();
                    if let Some(editor) = &mut m.editor {
                        editor.uncertain = true;
                    }
                    return true;
                };
                let expected = match kind {
                    Request::Details(n) | Request::Rsvp(n) => Some(n),
                    Request::Save(id) => id,
                    _ => None,
                };
                if expected.is_some_and(|id| id != e.id) {
                    m.error = "The event could not be verified.".into();
                    return true;
                }
                if let Request::Save(_) = kind {
                    m.editor = None;
                    m.paused = None;
                    m.selected = None;
                    if first(m.date) != first(e.begin.date()) {
                        m.events.clear();
                        m.loaded = false;
                    }
                    m.date = e.begin.date();
                }
                if matches!(kind, Request::Details(_)) && m.selected == Some(e.id) {
                    m.people = data["attendees"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(500)
                        .cloned()
                        .collect();
                }
                m.put(e);
            }
        }
        true
    }
}
impl Month {
    fn new(code: String, paused: Option<Editor>) -> Self {
        Self {
            code,
            date: today(),
            events: vec![],
            counts: [0; 42],
            selected: None,
            people: vec![],
            pending: None,
            can_post: false,
            moderate: false,
            loaded: false,
            editor: None,
            paused,
            deleting: false,
            error: String::new(),
        }
    }
    fn event(&self, id: i64) -> Option<&Event> {
        self.events.iter().find(|e| e.id == id)
    }
    fn in_range(&self, e: &Event) -> bool {
        let start = dates::start(self.date);
        e.end.date() >= start && e.begin.date() < start + Span::days(42)
    }
    fn index(&mut self) {
        let start = dates::start(self.date);
        self.counts = [0; 42];
        self.events.sort_by_key(|v| (v.begin, v.id));
        for event in &self.events {
            for (n, count) in self.counts.iter_mut().enumerate() {
                if event.covers(start + Span::days(n as i64)) {
                    *count += 1;
                }
            }
        }
    }
    fn put(&mut self, mut event: Event) {
        // A room broadcast contains public totals but no personal answer.
        if let Some(old) = self.event(event.id) {
            if event.raw.get("mine").is_none() {
                event.raw["mine"] = old.raw["mine"].clone();
            }
        }
        self.events.retain(|e| e.id != event.id);
        if self.in_range(&event) || self.selected == Some(event.id) {
            self.events.push(event);
        }
        if self.events.len() > 500 {
            self.events.remove(0);
        }
        self.index();
    }
    fn remove(&mut self, id: i64) {
        self.events.retain(|e| e.id != id);
        if self.selected == Some(id) {
            self.selected = None;
            self.deleting = false;
            self.people.clear();
        }
        if self.editor.as_ref().is_some_and(|e| e.id == Some(id)) {
            self.editor = None;
            self.error = "That event was removed.".into();
        }
        if self.paused.as_ref().is_some_and(|e| e.id == Some(id)) {
            self.paused = None;
        }
        if self.pending.is_some_and(|p|matches!(p.2,Request::Details(n)|Request::Rsvp(n)|Request::Delete(n)|Request::Save(Some(n)) if n==id)){self.pending=None;}
        self.index();
    }
    fn own(&self, app: &App, id: i64) -> bool {
        app.identity["id"].is_number()
            && self
                .event(id)
                .is_some_and(|e| e.raw["createdBy"] == app.identity["id"])
    }
    fn can_edit(&self, app: &App, id: Option<i64>) -> bool {
        self.loaded
            && id.map_or(self.can_post, |id| {
                self.event(id).is_some() && (self.moderate || self.can_post && self.own(app, id))
            })
    }
    fn ask(&mut self, app: &App, req: Request, answer: Option<&str>) {
        if self.pending.is_some() || !app.calendar_access() || app.active["code"] != self.code {
            return;
        }
        let (event, payload) = match req {
            Request::List => ("calendar-events", dates::range(self.date, &self.code)),
            Request::Details(id) if self.event(id).is_some() => {
                ("calendar-event", json!({"id":id}))
            }
            Request::Rsvp(id)
                if self.event(id).is_some()
                    && answer.is_none_or(|s| matches!(s, "going" | "maybe" | "declined")) =>
            {
                ("calendar-rsvp", json!({"id":id,"status":answer}))
            }
            Request::Delete(id)
                if self.deleting
                    && self.selected == Some(id)
                    && (self.own(app, id) || self.moderate) =>
            {
                ("calendar-delete", json!({"id":id}))
            }
            Request::Save(id) if self.can_edit(app, id) => {
                let Some(form) = self.editor.as_ref().filter(|e| e.id == id && !e.uncertain) else {
                    return;
                };
                let payload = match form.payload(&self.code) {
                    Ok(v) => v,
                    Err(msg) => {
                        self.error = msg.into();
                        return;
                    }
                };
                (
                    if id.is_some() {
                        "calendar-update"
                    } else {
                        "calendar-create"
                    },
                    payload,
                )
            }
            _ => return,
        };
        self.error.clear();
        self.pending = Some((app.request(event, payload), Instant::now(), req));
    }
    fn expire(&mut self, ctx: &eg::Context) {
        let Some((_, at, req)) = self.pending else {
            return;
        };
        let wait = TIMEOUT.saturating_sub(at.elapsed());
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        self.pending = None;
        if req.write() {
            self.error = "No confirmation. Check the calendar before trying again.".into();
            if let Some(e) = &mut self.editor {
                e.uncertain = true;
            }
        } else {
            self.error = "Calendar timed out. Refresh to try again.".into();
        }
    }
}
impl App {
    fn calendar_access(&self) -> bool {
        self.connected
            && self.retry.is_none()
            && !self.prefs.streamer
            && eligible(&self.active)
            && (!flag(&self.active, "is_nsfw") || self.nav.nsfw)
            && self.channels.iter().any(|ch| {
                ch["code"] == self.active["code"]
                    && ch["id"] == self.active["id"]
                    && eligible(ch)
                    && (!flag(ch, "is_nsfw") || self.nav.nsfw)
            })
    }
    pub(crate) fn calendar_area(&mut self, root: &mut eg::Ui, p: Palette) {
        if !self.calendar_access() {
            eg::CentralPanel::default().show_inside(root, |ui| {
                if flag(&self.active, "is_nsfw") && !self.nav.nsfw {
                    ui.label("This calendar may contain sensitive content.");
                    if w::hand(ui.button("Show calendar")).clicked() {
                        self.nav.nsfw = true;
                    }
                } else {
                    ui.label("Calendar unavailable.");
                }
            });
            return;
        }
        let code = s(&self.active, "code").to_string();
        if self.calendar.month.as_ref().is_some_and(|m| m.code != code) {
            self.calendar.leave();
        }
        let mut month = self
            .calendar
            .month
            .take()
            .unwrap_or_else(|| Month::new(code.clone(), self.calendar.drafts.remove(&code)));
        month.expire(root.ctx());
        if !month.loaded && month.error.is_empty() && month.pending.is_none() {
            month.ask(self, Request::List, None);
        }
        eg::CentralPanel::default()
            .frame(eg::Frame::new().fill(p.bg).inner_margin(14))
            .show_inside(root, |ui| month.show(ui, p, self));
        self.calendar.month = Some(month);
    }
}

#[cfg(feature = "preview-examples")]
impl App {
    pub(crate) fn example_calendar(&mut self) {
        let mut m = Month::new(s(&self.active, "code").into(), None);
        m.date = time::macros::date!(2027 - 01 - 15);
        m.loaded = true;
        m.can_post = true;
        for (i, (day, title, going)) in [
            (5, "Community night", 8),
            (9, "Map vote", 16),
            (15, "Co-op night", 6),
            (15, "Workshop tour", 3),
            (20, "Book club", 5),
            (28, "Games swap", 9),
        ]
        .into_iter()
        .enumerate()
        {
            let example = json!({"id":i+10,"title":title,"createdBy":3,"allDay":true,"going":going,
                "mine":if i==2 {json!("going")}else{Value::Null},
                "startsAt":format!("2027-01-{day:02}T00:00:00.000Z"),
                "endsAt":format!("2027-01-{day:02}T23:59:59.999Z")});
            m.put(Event::parse(&example).unwrap());
        }
        m.index();
        self.calendar.month = Some(m);
    }
}
