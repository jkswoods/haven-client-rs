//! Scheduled posts use Haven's queue. Never keep a local timer that could
//! resend after reconnect, or expose a private conversation to this endpoint.
use super::*;
use crate::{chat::preview, files, flag, theme::bold, time_ui, Value, R};
use std::sync::mpsc::{self, Receiver};
use time::{format_description::well_known::Rfc3339, OffsetDateTime as Stamp};

#[derive(Default)]
pub(crate) struct Schedule {
    request: Option<(u64, Instant, Operation)>,
    upload: Option<Receiver<Result<String, String>>>,
    uploaded: Option<String>,
    owner: Option<std::sync::Arc<()>>,
    original: String,
    attachment: Option<Pending>,
    code: String,
    text: String,
    editing: Option<i64>,
    confirm: Option<i64>,
    silent: bool,
    clock: timestamps::Clock,
    show_list: bool,
    items: Vec<Value>,
    problem: String,
}
#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Create,
    Edit,
    Cancel,
    Read,
}
impl Schedule {
    pub fn accepts(&self, id: u64) -> bool {
        self.request.is_some_and(|r| r.0 == id)
    }
    pub fn switched(&mut self) {
        *self = Self::default();
    }
    pub fn busy(&self) -> bool {
        self.upload.is_some() || self.request.is_some_and(|r| r.2 != Operation::Read)
    }
    fn fresh(app: &App) -> Self {
        Self {
            code: s(&app.active, "code").into(),
            text: app.draft.clone(),
            original: app.draft.clone(),
            attachment: app.files.pending.clone(),
            silent: app.options.delivery.silent,
            ..Default::default()
        }
    }
    fn still_matches(&self, app: &App) -> bool {
        app.active["code"] == self.code
            && app.draft == self.original
            && match (&self.attachment, &app.files.pending) {
                (Some(a), Some(b)) => a.same_source(b),
                (None, None) => true,
                _ => false,
            }
    }
    fn valid(&self, app: &App, now: Stamp) -> Result<Stamp, &'static str> {
        if !app.can_schedule() || app.active["code"] != self.code || app.retry.is_some() {
            return Err("Scheduling is unavailable in this conversation.");
        }
        if self.editing.is_none() {
            if !self.still_matches(app) {
                return Err("The draft changed. Close and reopen the scheduler.");
            }
            if app.options.delivery.disappear > 0
                || app.options.delivery.highlight
                || app.options.delivery.burn > 0
                || app.nav.reply.is_some()
            {
                return Err("Remove the timer, official status or reply before scheduling.");
            }
            if let Some(file) = &self.attachment {
                if file.has_tags() {
                    return Err(
                        "Haven can’t schedule tags. Send now or remove the attachment tags.",
                    );
                }
                if app.files.limits.check(file, false).is_err() {
                    return Err("Review the attachments before scheduling.");
                }
            }
            if self.attachment.is_some() && (!app.can_upload() || app.files.busy()) {
                return Err("File uploads are unavailable right now.");
            }
        }
        if self.text.trim().is_empty() && self.attachment.is_none() {
            return Err("Add a message or attach a file to your draft.");
        }
        if self.text.trim_start().starts_with('/')
            && !self.text.trim_start().starts_with("/uploads/")
        {
            return Err("Schedule a message without slash commands.");
        }
        let t = self.clock.value().ok_or("Choose a date and time.")?;
        if !(15..=30 * 86400).contains(&(t - now).whole_seconds()) {
            return Err("Pick a time at least 15 seconds and up to 30 days ahead.");
        }
        Ok(t)
    }
    fn issue(&mut self, app: &App, op: Operation, body: Value) {
        if self.request.is_some() || app.retry.is_some() || !app.can_schedule() {
            return;
        }
        let event = match op {
            Operation::Read => "get-scheduled-messages",
            Operation::Create => "schedule-message",
            Operation::Edit => "update-scheduled-message",
            Operation::Cancel => "cancel-scheduled-message",
        };
        self.problem.clear();
        self.request = Some((app.request(event, body), Instant::now(), op));
    }
    fn submit(&mut self, app: &App, ctx: &eg::Context) {
        let Ok(at) = self.valid(app, Stamp::now_utc()) else {
            self.problem = "The message or time changed. Review it before scheduling.".into();
            return;
        };
        if let Some(file) = self.attachment.clone().filter(|_| self.uploaded.is_none()) {
            let (host, token, ctx) = (app.host.clone(), app.token.clone(), ctx.clone());
            let (tx, rx) = mpsc::channel();
            self.upload = Some(rx);
            let owner = std::sync::Arc::downgrade(self.owner.insert(std::sync::Arc::new(())));
            let limits = app.files.limits;
            std::thread::spawn(move || {
                let _ = tx.send(
                    files::transfer(&host, &token, &file, None, limits, owner).map(|u| u.lines),
                );
                ctx.request_repaint();
            });
            return;
        }
        let mut text = self.text.trim().to_owned();
        if let Some(line) = &self.uploaded {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(line);
        }
        if self.silent && !text.starts_with("@silent ") {
            text.insert_str(0, "@silent ");
        }
        let mut payload = json!({"code":self.code,"content":text,"sendAt":at.to_offset(time::UtcOffset::UTC).format(&Rfc3339).unwrap_or_default()});
        let op = if let Some(id) = self.editing {
            payload["id"] = json!(id);
            Operation::Edit
        } else {
            Operation::Create
        };
        self.issue(app, op, payload);
    }
    fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        if let Some(rx) = self.upload.as_ref() {
            match rx.try_recv() {
                Ok(Ok(line)) => {
                    self.upload = None;
                    self.uploaded = Some(line);
                    self.submit(app, ui.ctx());
                }
                Ok(Err(e)) => {
                    self.upload = None;
                    self.problem = e;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                    ui.label("Uploading attachment…");
                    return;
                }
                Err(_) => {
                    self.upload = None;
                    self.problem = "File upload interrupted.".into();
                }
            }
        }
        if self.request.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Waiting for Haven…");
            });
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if self.editing.is_some() {
                if w::hand(ui.button("Back to queue")).clicked() {
                    *self = Self::fresh(app);
                    self.show_list = true;
                    self.issue(app, Operation::Read, json!({}));
                }
            } else {
                if w::hand(ui.selectable_label(!self.show_list, "New message")).clicked() {
                    self.show_list = false;
                    self.problem.clear();
                }
                if w::hand(ui.selectable_label(self.show_list, "Queue")).clicked() {
                    self.show_list = true;
                    self.issue(app, Operation::Read, json!({}));
                }
            }
            ui.colored_label(p.secondary, preview(&title(&app.active), 26));
        });
        if !self.problem.is_empty() {
            ui.colored_label(p.danger, &self.problem);
        }
        if self.show_list {
            if self.items.is_empty() {
                ui.colored_label(p.muted, "No scheduled messages in this channel.");
            }
            let mut cancel = None;
            for v in &self.items {
                let Some(id) = v["id"].as_i64() else { continue };
                ui.push_id(id, |ui| {
                    w::dim(p).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(bold(time_ui::local(s(v, "sendAt")), 14.));
                        ui.label(preview(s(v, "content"), 168));
                        ui.horizontal_wrapped(|ui| {
                            if self.confirm == Some(id) {
                                ui.label("Cancel this send?");
                                if w::hand(ui.button("Keep")).clicked() {
                                    self.confirm = None;
                                }
                                if w::hand(ui.button(R::new("Cancel send").color(p.danger)))
                                    .clicked()
                                {
                                    cancel = Some(id);
                                }
                            } else {
                                if w::hand(ui.button("Edit")).clicked() {
                                    self.editing = Some(id);
                                    self.text = s(v, "content").to_owned();
                                    self.silent = self.text.starts_with("@silent ");
                                    if self.silent {
                                        self.text = self.text[8..].into();
                                    }
                                    self.clock = time_ui::date(s(v, "sendAt"))
                                        .map(timestamps::Clock::from)
                                        .unwrap_or_default();
                                    self.show_list = false;
                                    self.attachment = None;
                                    self.uploaded = None;
                                }
                                if w::hand(ui.button("Cancel send")).clicked() {
                                    self.confirm = Some(id);
                                }
                            }
                        });
                    });
                });
            }
            if let Some(id) = cancel {
                self.issue(app, Operation::Cancel, json!({"id":id}));
                self.confirm = None;
            }
            return;
        }
        ui.add_space(6.);
        ui.edit(
            eg::TextEdit::multiline(&mut self.text)
                .hint_text("Message")
                .margin(9)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        if let Some(file) = &self.attachment {
            ui.label(format!("Attached   ·   {}", preview(&file.name(), 42)));
        }
        self.clock.fields(ui, p);
        w::hand(ui.checkbox(&mut self.silent, "Send silently"));
        let valid = self.valid(app, Stamp::now_utc());
        if let Err(e) = &valid {
            ui.label(R::new(*e).size(13.).color(p.muted));
        }
        ui.label(
            R::new(
                "Haven stores this message on the server and sends it even when you’re offline.",
            )
            .color(p.secondary)
            .size(13.),
        );
        if ui
            .add_enabled_ui(valid.is_ok(), |ui| {
                w::labeled(
                    ui,
                    p,
                    i::CALENDAR_CLOCK,
                    if self.editing.is_some() {
                        "Save changes"
                    } else {
                        "Schedule"
                    },
                    true,
                    159.,
                    37.,
                )
            })
            .inner
            .clicked()
        {
            self.submit(app, ui.ctx());
        }
    }
}
impl App {
    pub(super) fn can_schedule(&self) -> bool {
        !flag(&self.active, "is_dm") && self.can_post()
    }
    pub(super) fn start_schedule(&mut self) {
        if self.can_schedule() && !self.options.schedule.busy() {
            self.options.schedule = Schedule::fresh(self);
        }
    }
    pub(crate) fn schedule_reply(&mut self, data: Value) {
        let queue = &mut self.options.schedule;
        let Some((_, _, op)) = queue.request.take() else {
            return;
        };
        if self.active["code"] != queue.code || flag(&self.active, "is_dm") {
            return;
        }
        if !data["error"].is_null() || (op != Operation::Read && !flag(&data, "success")) {
            queue.problem = preview(
                data["error"]
                    .as_str()
                    .unwrap_or("Haven did not confirm that change."),
                200,
            );
            return;
        }
        if op == Operation::Create {
            if self.options.schedule.still_matches(self) {
                self.draft.clear();
                self.files.pending = None;
                self.options.delivery = Default::default();
                self.files.picture = Default::default();
                self.player.stop_key(&crate::notes::Key::Draft);
            }
            self.options.schedule = Default::default();
            self.options.sheet = None;
            self.inform(format!(
                "Scheduled for {}",
                time_ui::local(s(&data, "sendAt"))
            ));
        } else {
            let mut queue = if op == Operation::Edit {
                Schedule::fresh(self)
            } else {
                std::mem::take(&mut self.options.schedule)
            };
            queue.show_list = true;
            queue.items = data["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| v["channelCode"] == queue.code)
                .take(25)
                .cloned()
                .collect();
            self.options.schedule = queue;
        }
    }
    pub(super) fn check_schedule(&mut self) {
        let queue = &mut self.options.schedule;
        if queue.request.is_some_and(|(_, at, _)| {
            at.elapsed() > Duration::from_secs(12) || self.retry.is_some()
        }) {
            queue.request = None;
            queue.problem = "No reply. Check the queue before trying again.".into();
        }
    }
    pub(super) fn schedule_editor(&mut self, ui: &mut eg::Ui, p: Palette) -> bool {
        if !self.can_schedule() {
            return true;
        }
        let mut queue = std::mem::take(&mut self.options.schedule);
        queue.ui(ui, p, self);
        self.options.schedule = queue;
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::loopback::{desktop_fixture, reserve_sockets, until};
    #[test]
    fn never_submit_a_queue_edit_on_other_channels_or_overwrite_a_changed_draft() {
        let mut app = App {
            active: json!({"code":"abc","id":3}),
            draft: "hello".into(),
            ..Default::default()
        };
        let q = Schedule::fresh(&app);
        assert!(q.valid(&app, Stamp::now_utc()).is_ok());
        app.draft.push('!');
        assert!(q.valid(&app, Stamp::now_utc()).is_err());
        app.draft = "hello".into();
        app.options.delivery.disappear = 30;
        assert!(q.valid(&app, Stamp::now_utc()).is_err());
        app.active["is_dm"] = json!(true);
        assert!(!app.can_schedule());
    }
    #[test]
    #[ignore = "requires a disposable loopback Haven channel with attachments"]
    fn alpha5_schedule_attachment_edit_and_cancel() {
        reserve_sockets(1);
        let mut app = desktop_fixture("HAVEN_TEST_LOGIN");
        until(&mut app, "channel", |app| {
            app.connected && app.can_post() && !flag(&app.active, "is_dm") && !app.nav.loading
        });
        let name = format!("Native scheduled example {}", std::process::id());
        app.draft = name.clone();
        app.files.pending = Some(Pending::Disk("assets/icon.png".into()));
        app.options.delivery.silent = true;
        app.start_schedule();
        let mut schedule = std::mem::take(&mut app.options.schedule);
        let ctx = eg::Context::default();
        schedule.submit(&app, &ctx);
        let uploaded = schedule
            .upload
            .take()
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert!(uploaded.contains("/uploads/"));
        schedule.uploaded = Some(uploaded);
        schedule.submit(&app, &ctx);
        assert!(schedule.request.is_some());
        app.options.schedule = schedule;
        until(&mut app, "scheduled send", |a| !a.options.schedule.busy());
        assert!(
            app.draft.is_empty() && app.files.pending.is_none() && app.options.delivery.plain()
        );
        let mut q = Schedule::fresh(&app);
        q.issue(&app, Operation::Read, json!({}));
        app.options.schedule = q;
        until(&mut app, "read queue", |a| {
            a.options.schedule.request.is_none()
        });
        let mut q = std::mem::take(&mut app.options.schedule);
        let row = q
            .items
            .iter()
            .find(|r| s(r, "content").starts_with(&format!("@silent {name}")))
            .expect("queued content");
        let id = row["id"].as_i64().unwrap();
        q.editing = Some(id);
        q.text = format!("{name} changed");
        q.submit(&app, &ctx);
        app.options.schedule = q;
        until(&mut app, "edit queue", |a| {
            a.options.schedule.request.is_none()
        });
        let mut q = std::mem::take(&mut app.options.schedule);
        assert!(q
            .items
            .iter()
            .any(|r| r["id"] == id && r["content"] == q_text(&name)));
        q.issue(&app, Operation::Cancel, json!({"id":id}));
        app.options.schedule = q;
        until(&mut app, "cancel queue", |a| {
            a.options.schedule.request.is_none()
        });
        assert!(!app.options.schedule.items.iter().any(|r| r["id"] == id));
    }
    fn q_text(name: &str) -> String {
        format!("{name} changed")
    }
}
