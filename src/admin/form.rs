mod relay;
use super::{
    fields::{self, Field, Kind, FIELDS},
    *,
};
use crate::widgets::EditMenu as _;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::mpsc,
};

struct Change {
    original: String,
    raw: String,
}
#[derive(Default)]
pub(super) struct Form {
    relay: relay::Relay,
    values: BTreeMap<&'static str, String>,
    ready: bool,
    edits: BTreeMap<&'static str, Change>,
    pending: BTreeSet<&'static str>,
    saving: Option<Instant>,
    notice: String,
    confirm: bool,
    problem: bool,
    upload: Option<(&'static str, PathBuf)>,
    image: Option<(&'static str, mpsc::Receiver<Result<String, String>>)>,
}
impl Form {
    pub fn waiting(&self) -> bool {
        self.saving.is_some() || self.image.is_some()
    }
    pub fn dirty(&self) -> bool {
        !self.edits.is_empty() || self.upload.is_some()
    }
    pub fn has_message(&self) -> bool {
        self.dirty() || self.saving.is_some() || self.image.is_some() || !self.notice.is_empty()
    }
    pub fn discard(&mut self) {
        self.edits.clear();
        self.relay = Default::default();
        self.pending.clear();
        self.saving = None;
        self.notice.clear();
        self.confirm = false;
        self.upload = None;
    }
    fn fail(&mut self, text: impl Into<String>) {
        self.problem = true;
        self.notice = text.into();
        self.confirm = false;
    }
    fn set(&mut self, field: &'static Field, raw: String) {
        self.notice.clear();
        self.confirm = false;
        let current = self
            .values
            .get(field.key)
            .map(String::as_str)
            .unwrap_or(field.default);
        if raw == current {
            self.edits.remove(field.key);
            return;
        }
        self.edits
            .entry(field.key)
            .or_insert_with(|| Change {
                original: current.to_owned(),
                raw: String::new(),
            })
            .raw = raw;
    }
    fn finish_save(&mut self) {
        if !self.pending.is_empty() || self.relay.pending.is_some() {
            return;
        }
        if self.saving.take().is_some() && !self.problem {
            self.notice = "Changes saved".into();
        }
    }
    fn receive(&mut self, field: &'static Field, value: &str) {
        self.values.insert(field.key, value.into());
        if self.edits.get(field.key).is_some_and(|d| d.raw == value) {
            self.edits.remove(field.key);
            self.pending.remove(field.key);
            self.finish_save();
        }
    }
    pub fn packet(&mut self, access: &Access, event: &str, v: &Value) {
        match event {
            "voice-relay-status" if access.owner => self.relay.received(v),
            "server-settings" if v.is_object() => {
                for f in FIELDS.iter().filter(|f| f.allowed(access)) {
                    let current = v[f.key].as_str().unwrap_or(f.default);
                    self.receive(f, current);
                }
                self.ready = true;
            }
            "server-setting-changed" => {
                if let (Some(f), Some(value)) = (
                    fields::get(s(v, "key")).filter(|f| f.allowed(access)),
                    v["value"].as_str(),
                ) {
                    self.receive(f, value);
                }
            }
            "error-msg"
                if self.saving.is_some()
                    && !v.as_str().is_some_and(|s| s.starts_with("Whitelist ")) =>
            {
                self.fail(preview(
                    v.as_str().unwrap_or("Haven refused a change."),
                    150,
                ));
            }
            _ => {}
        }
    }
    fn prepare(&self, app: &App) -> Result<Vec<(&'static str, String)>, String> {
        if !self.ready || !app.can_admin() || app.prefs.streamer {
            return Err("Reconnect and reload server settings.".into());
        }
        let mut changes = vec![];
        for (key, draft) in &self.edits {
            let f = fields::get(key).ok_or("Unknown setting.")?;
            if self.values.get(key) != Some(&draft.original) {
                return Err(format!(
                    "{} changed on the server. Review it before saving.",
                    f.label
                ));
            }
            let value = f.validate(&draft.raw, &app.access_rights)?;
            if f.key == "audit_events_channel"
                && !value.is_empty()
                && !app
                    .channels
                    .iter()
                    .any(|c| c["code"] == value && flag(c, "is_private") && !flag(c, "is_dm"))
            {
                return Err("Choose a private staff channel that you can access.".into());
            }
            if value != draft.original {
                changes.push((f.key, value));
            }
        }
        // Publish prerequisites first and avoid turning on cleanup, guest
        // accounts or SSO while the related fields still have their old values.
        changes.sort_by_key(|(key, value)| match (*key, value.as_str()) {
            ("voice_force_relay", "false")
            | ("cleanup_enabled" | "guests_enabled" | "oidc_enabled", "false" | "0") => 0,
            (
                "voice_force_relay"
                | "registration_captcha_enabled"
                | "cleanup_enabled"
                | "guests_enabled"
                | "oidc_enabled"
                | "voice_relay_mode"
                | "auto_backup_enabled",
                _,
            ) => 2,
            _ => 1,
        });
        Ok(changes)
    }
    fn save(&mut self, app: &App) {
        if self.saving.is_some() {
            return;
        }
        let changes = match self.prepare(app) {
            Ok(values) => values,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        let relay = match self.relay_command(app, &changes) {
            Ok(command) => command,
            Err(error) => {
                self.fail(error);
                return;
            }
        };
        self.edits
            .retain(|k, _| changes.iter().any(|(key, _)| key == k));
        self.confirm = false;
        self.notice.clear();
        if changes.is_empty() {
            return;
        }
        self.saving = Some(Instant::now());
        self.problem = false;
        if let Some(body) = relay {
            let enabled = body["mode"] == "builtin";
            self.relay.pending = Some((app.request("voice-relay-save", body), enabled));
        }
        for (key, value) in changes {
            self.edits.get_mut(key).unwrap().raw = value.clone();
            self.pending.insert(key);
            if key.starts_with("voice_relay_") {
                continue;
            }
            if key == "whitelist_enabled" {
                app.emit("whitelist-toggle", json!({"enabled":value=="true"}));
            } else {
                app.emit("update-server-setting", json!({"key":key,"value":value}));
            }
        }
        app.emit("get-server-settings", json!({}));
    }
    pub fn footer(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        if let Some((key, rx)) = &self.image {
            let outcome = match rx.try_recv() {
                Ok(v) => Some(v),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Image upload was interrupted.".into()))
                }
                _ => None,
            };
            if let Some(outcome) = outcome {
                if let Ok(url) = outcome {
                    if app.access_rights.owner
                        && fields::get(key).is_some_and(|f| f.allowed(&app.access_rights))
                    {
                        // The HTTP endpoint has already stored the image. Ask
                        // Haven to broadcast the new path to other clients.
                        app.emit("update-server-setting", json!({"key":key,"value":url}));
                        app.emit("get-server-settings", json!({}));
                        self.problem = false;
                        self.notice = "Server image updated".into();
                    }
                } else if let Err(error) = outcome {
                    self.fail(error);
                }
                self.image = None;
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }
        if self
            .saving
            .is_some_and(|at| at.elapsed() > Duration::from_secs(7))
        {
            self.pending.clear();
            self.relay.pending = None;
            self.saving = None;
            if self.notice.is_empty() {
                self.fail("Haven didn’t confirm every change. Check the remaining fields.");
            }
        }
        if self.saving.is_some() || self.image.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Waiting for Haven…");
            });
            ui.ctx().request_repaint_after(Duration::from_millis(150));
            return;
        }
        if !self.notice.is_empty() {
            ui.horizontal(|ui| {
                ui.label(w::glyph(
                    if self.problem {
                        i::CIRCLE_ALERT
                    } else {
                        i::CIRCLE_CHECK
                    },
                    16.,
                    if self.problem { p.danger } else { p.success },
                ));
                ui.add(
                    eg::Label::new(R::new(&self.notice).size(13.).color(if self.problem {
                        p.danger
                    } else {
                        p.success
                    }))
                    .truncate(),
                )
                .on_hover_text(&self.notice);
            });
            if !self.problem {
                return;
            }
        }
        if let Some((key, path)) = self.upload.clone() {
            ui.horizontal(|ui| {
                if w::labeled(ui, p, i::UPLOAD, "Upload and apply", true, 171., 34.).clicked()
                    && app.access_rights.owner
                {
                    let (tx, rx) = mpsc::channel();
                    let (host, token) = (app.host.clone(), app.token.clone());
                    let path = path.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(library::branding(&host, &token, key, &path));
                    });
                    self.image = Some((key, rx));
                    self.upload = None;
                }
                if w::hand(ui.button("Cancel")).clicked() {
                    self.upload = None;
                }
                ui.add(
                    eg::Label::new(path.file_name().unwrap_or_default().to_string_lossy())
                        .truncate(),
                );
            });
            return;
        }
        if self.edits.is_empty() {
            return;
        }
        if self.confirm && self.edits.keys().any(|key| key.starts_with("voice_relay_")) {
            ui.label(
                R::new("Relay restart may interrupt calls.")
                    .size(12.5)
                    .color(p.danger),
            );
        }
        ui.horizontal(|ui| {
            if self.confirm {
                if w::labeled(ui, p, i::CHECK, "Apply to server", true, 155., 34.).clicked() {
                    self.save(app);
                }
                if w::hand(ui.button("Cancel")).clicked() {
                    self.confirm = false;
                }
                if ui.available_width() > 120. {
                    ui.label(R::new("Affects everyone").size(12.).color(p.muted));
                }
            } else {
                if w::labeled(ui, p, i::CHECK, "Save changes", true, 145., 34.).clicked() {
                    match self.prepare(app) {
                        Err(e) => self.fail(e),
                        Ok(entries)
                            if entries.len() > 1
                                || entries.iter().any(|(key, _)| {
                                    fields::get(key).is_some_and(|f| {
                                        matches!(
                                            f.page,
                                            Section::Network
                                                | Section::Storage
                                                | Section::Registration
                                                | Section::Logging
                                                | Section::Allowlist
                                        )
                                    })
                                }) =>
                        {
                            self.confirm = true
                        }
                        _ => self.save(app),
                    }
                }
                if w::hand(ui.button("Discard")).clicked() {
                    self.discard();
                }
                let n = self.edits.len();
                if n > 0 && ui.available_width() > 112. {
                    ui.label(R::new(format!("{n} unsaved")).size(12.).color(p.muted));
                }
            }
        });
    }
}

fn choice(key: &str, value: &str) -> String {
    let label = match (key, value) {
        ("default_locale", "en") => "English",
        ("default_locale", "fr") => "Français",
        ("default_locale", "de") => "Deutsch",
        ("default_locale", "es") => "Español",
        ("default_locale", "pl") => "Polish",
        ("default_locale", "ru") => "Russian",
        ("default_locale", "uk") => "Ukrainian",
        ("default_locale", "zh") => "Chinese",
        ("default_locale", "pt") => "Português",
        ("default_locale", "fa") => "Persian",
        ("default_locale", "ja") => "Japanese",
        ("default_locale", "ko") => "Korean",
        ("auto_backup_interval_hours", "24") => "Daily",
        ("auto_backup_interval_hours", "168") => "Weekly",
        ("auto_backup_interval_hours", "720") => "Every 30 days",
        ("auto_backup_interval_hours", v) => return format!("{v} hours"),
        (_, "") => "Server default",
        (_, "online") => "Online only",
        (_, "az") => "A to Z",
        (_, "za") => "Z to A",
        (_, "alpha") => "Alphabetical",
        (_, "builtin") => "Built in",
        (_, "created") => "Newest first",
        (_, "oldest") => "Oldest first",
        _ => {
            return value.chars().next().map_or_else(String::new, |ch| {
                format!("{}{}", ch.to_uppercase(), &value[ch.len_utf8()..])
            })
        }
    };
    label.into()
}

fn channels(ui: &mut eg::Ui, app: &App, f: &Field, raw: &mut String) {
    let one = matches!(f.kind, Kind::Channel);
    let guest = f.key == "guest_channels";
    let mut selected = fields::channel_ids(f.key, raw).unwrap_or_default();
    let title = if one {
        app.channels
            .iter()
            .find(|c| c["code"] == *raw)
            .map(crate::title)
            .unwrap_or_else(|| {
                if raw.is_empty() {
                    "Off".into()
                } else {
                    "Private channel".into()
                }
            })
    } else if selected.is_empty() {
        if guest {
            "No guest channels".into()
        } else if raw == "[]" {
            "None".into()
        } else {
            "All public channels".into()
        }
    } else {
        format!("{} selected", selected.len())
    };
    w::hand(
        eg::ComboBox::from_id_salt("channels")
            .selected_text(preview(&title, 35))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                if one {
                    w::hand(ui.selectable_value(raw, String::new(), "Off"));
                } else if !guest {
                    if w::hand(ui.selectable_value(raw, String::new(), "All public channels"))
                        .changed()
                    {
                        selected.clear();
                    }
                    if w::hand(ui.selectable_value(raw, "[]".into(), "None")).changed() {
                        selected.clear();
                    }
                }
                for ch in &app.channels {
                    let Some(id) = ch["id"].as_i64() else {
                        continue;
                    };
                    if flag(ch, "is_dm") || flag(ch, "is_group") {
                        continue;
                    }
                    let label = preview(&crate::title(ch), 40);
                    if one {
                        if flag(ch, "is_private") {
                            w::hand(ui.selectable_value(raw, s(ch, "code").to_owned(), label));
                        }
                        continue;
                    }
                    let mut on = selected.contains(&id);
                    if !on
                        && (flag(ch, "is_private")
                            || !ch["role_gate"].is_null()
                            || (!guest && ch["parent_id"].is_number()))
                    {
                        continue;
                    }
                    if w::hand(ui.checkbox(&mut on, label)).changed() {
                        if on {
                            selected.push(id)
                        } else {
                            selected.retain(|v| *v != id)
                        }
                        *raw = if guest {
                            selected
                                .iter()
                                .map(i64::to_string)
                                .collect::<Vec<_>>()
                                .join(",")
                        } else {
                            json!(selected).to_string()
                        };
                    }
                }
            })
            .response,
    );
}
impl Form {
    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, page: Section, query: &str) {
        if !self.ready {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Waiting for server settings…");
                if w::hand(ui.button("Reload")).clicked() {
                    app.emit("get-server-settings", json!({}));
                }
            });
            return;
        }
        let filter = FIELDS
            .iter()
            .any(|f| f.page == page && f.allowed(&app.access_rights) && f.matches(query));
        for f in FIELDS.iter().filter(|f| {
            f.page == page && f.allowed(&app.access_rights) && (!filter || f.matches(query))
        }) {
            let Some(value) = self.values.get(f.key) else {
                continue;
            };
            let pending = self.edits.get(f.key);
            let conflict = pending.is_some_and(|v| &v.original != value);
            let mut raw = pending.map_or(value, |c| &c.raw).clone();
            let prior = raw.clone();
            let mut revert = false;
            let mut use_edit = false;
            ui.push_id(f.key, |ui| {
                ui.add_enabled_ui(self.saving.is_none() && self.image.is_none(), |ui| {
                    ui.set_width(ui.available_width());
                    let label =
                        bold(f.label, 14.).color(if pending.is_some() { p.accent } else { p.text });
                    match f.kind {
                        Kind::Switch | Kind::Bit => {
                            let bit = matches!(f.kind, Kind::Bit);
                            let mut on = raw == "true" || raw == "1";
                            if w::hand(ui.checkbox(&mut on, label)).changed() {
                                raw = if bit {
                                    u8::from(on).to_string()
                                } else {
                                    on.to_string()
                                };
                            }
                        }
                        Kind::Text(max) | Kind::Paragraph(max) => {
                            ui.label(label);
                            let editor = if matches!(f.kind, Kind::Text(_)) {
                                eg::TextEdit::singleline(&mut raw)
                            } else {
                                eg::TextEdit::multiline(&mut raw).desired_rows(3)
                            };
                            ui.edit(
                                editor
                                    .id_salt(("value", app.session_id))
                                    .desired_width(f32::INFINITY)
                                    .margin(8)
                                    .char_limit(max),
                            );
                        }
                        Kind::Number(min, max, suffix) => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(label);
                                ui.with_layout(
                                    eg::Layout::right_to_left(eg::Align::Center),
                                    |ui| {
                                        if !suffix.is_empty() {
                                            ui.label(R::new(suffix).color(p.muted).size(13.));
                                        }
                                        let mut num = raw.parse::<u32>().unwrap_or(min);
                                        let max = if f.key == "automod_link_exempt_level" {
                                            max.min(app.access_rights.level as u32)
                                        } else {
                                            max
                                        };
                                        let r = ui.add(
                                            eg::DragValue::new(&mut num)
                                                .range(min..=max)
                                                .clamp_existing_to_range(false)
                                                .speed(1.),
                                        );
                                        if r.changed() {
                                            raw = num.to_string();
                                        }
                                        r.on_hover_text(format!("{min} to {max}"));
                                    },
                                );
                            });
                        }
                        Kind::Choice(opts) => {
                            ui.label(label);
                            w::hand(
                                eg::ComboBox::from_id_salt("options")
                                    .width(ui.available_width())
                                    .selected_text(preview(&choice(f.key, &raw), 48))
                                    .show_ui(ui, |ui| {
                                        for item in opts {
                                            w::hand(ui.selectable_value(
                                                &mut raw,
                                                (*item).into(),
                                                choice(f.key, item),
                                            ));
                                        }
                                    })
                                    .response,
                            );
                        }
                        Kind::Channel | Kind::Channels => {
                            ui.label(label);
                            channels(ui, app, f, &mut raw);
                        }
                        Kind::Image => {
                            ui.label(label);
                            ui.horizontal(|ui| {
                                let area = ui
                                    .allocate_exact_size(
                                        eg::vec2(
                                            if f.key == "server_icon" { 52. } else { 106. },
                                            52.,
                                        ),
                                        eg::Sense::hover(),
                                    )
                                    .0;
                                if let Some(tex) = app.profile_picture(ui.ctx(), &raw, 128) {
                                    w::picture(ui.painter(), area, &tex, 8);
                                } else {
                                    ui.painter().rect_filled(area, 8, p.nav);
                                    w::icon(ui.painter(), area.center(), i::IMAGE, 19., p.muted);
                                }
                                if w::hand(ui.button("Choose image…")).clicked() {
                                    if let Some(path) = library::pick_image() {
                                        self.upload = Some((f.key, path));
                                        self.notice.clear();
                                    }
                                }
                                if !raw.is_empty() && w::hand(ui.button("Remove")).clicked() {
                                    raw.clear();
                                }
                            });
                        }
                    }
                    if f.key == "voice_relay_mode" {
                        self.relay.ui(ui, p, app);
                    }
                    if !f.hint.is_empty() {
                        ui.label(R::new(f.hint).size(12.5).color(p.muted));
                    }
                    if conflict {
                        ui.colored_label(
                            p.danger,
                            format!("Changed on server · {}", preview(value, 56)),
                        );
                        ui.horizontal(|ui| {
                            revert = w::hand(ui.button("Use server value")).clicked();
                            use_edit = w::hand(ui.button("Keep my edit")).clicked();
                        });
                    } else if raw != *value {
                        if let Err(error) = f.validate(&raw, &app.access_rights) {
                            ui.colored_label(p.danger, error);
                        }
                    }
                });
            });
            if use_edit {
                self.edits.remove(f.key);
            }
            if revert {
                self.edits.remove(f.key);
                self.notice.clear();
            } else if raw != prior || use_edit {
                self.set(f, raw);
            }
            ui.add_space(3.);
            ui.separator();
            ui.add_space(3.);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn ready() -> (App, crate::protocol::CommandReceiver) {
        let (tx, rx) = crate::protocol::commands();
        let mut a = App {
            connected: true,
            tx: Some(tx),
            ..Default::default()
        };
        a.packet(
            "session-info",
            &json!({"id":2,"globalPermissions":["manage_server"],"effectiveLevel":40}),
        );
        a.packet("server-settings",&json!({"server_name":"Old","turn_password":"never","voice_relay_port":"45555","max_upload_mb":"2"}));
        (a, rx)
    }
    #[test]
    fn snapshots_are_allowlisted_and_concurrent_edits_never_silently_overwrite() {
        let (mut app, mut rx) = ready();
        assert!(!app.admin.form.values.contains_key("turn_password"));
        assert!(!app.admin.form.values.contains_key("voice_relay_port"));
        let f = fields::get("server_name").unwrap();
        app.admin.form.set(f, "New".into());
        app.packet(
            "server-setting-changed",
            &json!({"key":"server_name","value":"Other edit"}),
        );
        let mut form = std::mem::take(&mut app.admin.form);
        form.save(&app);
        assert!(rx.try_recv().is_err());
        assert!(form.dirty() && form.problem);
        form.discard();
        form.set(f, "New".into());
        form.save(&app);
        assert_eq!(
            rx.try_recv().unwrap(),
            (
                "update-server-setting",
                json!({"key":"server_name","value":"New"})
            )
        );
        assert!(form.dirty());
        form.packet(
            &app.access_rights,
            "server-setting-changed",
            &json!({"key":"server_name","value":"New"}),
        );
        assert!(!form.dirty());
        assert!(form.saving.is_none());
    }
    #[test]
    fn revocation_discards_edits_before_sending() {
        let (mut app, mut rx) = ready();
        app.admin
            .form
            .set(fields::get("max_upload_mb").unwrap(), "10".into());
        app.packet("roles-updated", &json!({"globalPermissions":[]}));
        assert!(!app.admin.dirty());
        assert!(app.admin.form.values.is_empty());
        assert!(!app.can_admin());
        assert!(rx.try_recv().is_err());
    }
}

#[test]
#[ignore = "temporarily changes the window title on a disposable admin-enabled loopback server"]
fn alpha5_server_setting() {
    use crate::loopback::{desktop_fixture, reserve_sockets, until};
    assert_eq!(std::env::var("HAVEN_TEST_ADMIN").as_deref(), Ok("1"));
    reserve_sockets(1);
    let mut app = desktop_fixture("HAVEN_TEST_LOGIN");
    until(&mut app, "live server settings", |a| {
        a.can_admin() && a.access_rights.owner && a.admin.form.ready
    });
    let field = fields::get("server_title").unwrap();
    let before = app.admin.form.values[field.key].clone();
    for value in [format!("Native temporary {}", std::process::id()), before] {
        let mut form = std::mem::take(&mut app.admin.form);
        form.set(field, value.clone());
        assert!(form.dirty());
        form.save(&app);
        assert!(form.saving.is_some());
        app.admin.form = form;
        until(&mut app, "server setting change", |a| {
            !a.admin.form.waiting()
        });
        assert_eq!(app.admin.form.values[field.key], value);
        assert!(!app.admin.dirty());
    }
}
