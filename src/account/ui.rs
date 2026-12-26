use super::*;

pub(super) fn secret(ui: &mut eg::Ui, text: &mut Secret, hint: &str) {
    ui.secret(
        eg::TextEdit::singleline(&mut **text)
            .password(true)
            .hint_text(hint)
            .char_limit(256)
            .margin(8)
            .desired_width(ui.available_width() - 18.),
    );
}
pub(super) fn step(ui: &mut eg::Ui, allowed: bool, label: &str) -> bool {
    w::hand(ui.add_enabled(allowed, eg::Button::new(label))).clicked()
}
fn confirm(ui: &mut eg::Ui, f: &mut Fields, label: &str) {
    w::hand(ui.checkbox(&mut f.checked, label));
}
fn warning(ui: &mut eg::Ui, fields: &mut Fields) {
    confirm(
        ui,
        fields,
        "Sign out my other sessions, end any call and reconnect here",
    );
}
impl Security {
    fn home(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        let width = ui.available_width();
        let mut choice = |icon, label: &str, help: &str| {
            let (rect, response) = w::dialog::choice_frame(ui, p, eg::vec2(width, 55.), label);
            w::icon(
                ui.painter(),
                rect.left_center() + eg::vec2(23., 0.),
                icon,
                21.,
                p.accent,
            );
            let painter = ui.painter_at(eg::Rect::from_min_max(
                rect.min + eg::vec2(43., 0.),
                rect.max - eg::vec2(37., 0.),
            ));
            painter.text(
                rect.min + eg::vec2(44., 10.),
                eg::Align2::LEFT_TOP,
                label,
                eg::FontId::new(14., eg::FontFamily::Name("Semibold".into())),
                p.text,
            );
            painter.text(
                rect.min + eg::vec2(44., 29.),
                eg::Align2::LEFT_TOP,
                help,
                eg::FontId::proportional(12.),
                p.secondary,
            );
            response.on_hover_text(help).clicked()
        };
        if choice(
            i::MONITOR,
            "Signed-in devices",
            "Review live connections or sign out other sessions",
        ) {
            self.go(View::Sessions(None));
            app.emit("get-sessions", json!({}));
        }
        if choice(
            i::SHIELD_CHECK,
            "Two-factor authentication",
            "Use an authenticator app and manage backup codes",
        ) {
            self.start(app, Action::AuthStatus);
        }
        if choice(
            i::KEY_ROUND,
            "Account recovery",
            "Check or replace password recovery codes",
        ) {
            self.start(app, Action::RecoveryStatus);
        }
        if choice(
            i::LOCK_KEYHOLE,
            "DM passphrase",
            "Protect your existing encrypted key backup",
        ) {
            self.go(View::DM);
        }
        if choice(
            i::USER_ROUND,
            "Login password",
            "Change your Haven password",
        ) {
            self.go(View::Confirm(Action::Password));
        }
        if choice(
            i::GLOBE,
            "Linked accounts",
            "Steam, Spotify and Last.fm activity",
        ) {
            self.manage_connections(app);
        }
        if self.may_remove(app)
            && choice(
                i::TRASH_2,
                "Delete my account",
                "Permanently remove this account on this server",
            )
        {
            self.go(View::Delete(false));
        }
    }
    fn credentials(&mut self, ui: &mut eg::Ui, app: &App, action: Action) {
        ui.label(bold(action.label(), 17.));
        if action == Action::Password && !app.dm.password_independent(&app.identity) {
            ui.label("Set a separate DM passphrase first so changing the login password keeps your messages accessible. If the backup is still loading, wait for Haven to confirm its status.");
            if w::hand(ui.button("DM passphrase")).clicked() {
                self.go(View::DM);
            }
            return;
        }
        let f = &mut self.fields;
        secret(ui, &mut f.password, "Current password");
        match action {
            Action::Password => {
                secret(ui, &mut f.new, "New password");
                secret(ui, &mut f.confirm, "Repeat new password");
                ui.weak(
                    "Use 8–128 characters without your username. Keep your existing DM passphrase.",
                );
                warning(ui, f);
            }
            Action::Revoke => warning(ui, f),
            Action::ReplaceBackup => {
                confirm(ui, f, "Replace all previous authenticator backup codes")
            }
            Action::ReplaceRecovery => {
                confirm(ui, f, "Replace all previous account recovery codes")
            }
            Action::Disable => confirm(ui, f, "Stop requiring an authenticator at sign-in"),
            _ => return,
        }
        if step(ui, self.can(app, action), action.label()) {
            self.start(app, action);
        }
    }
    fn dm(&mut self, ui: &mut eg::Ui, app: &App) {
        ui.label(bold("DM passphrase", 17.));
        if !app.dm.has_local_key() {
            ui.label(
                "Unlock or set up encrypted messages first in My account → Encrypted messages.",
            );
            return;
        }
        ui.label("Use the password or passphrase that currently unlocks your DMs. These fields stay on this device. Haven receives an encrypted copy of the same key.");
        let f = &mut self.fields;
        secret(
            ui,
            &mut f.password,
            "Current DM passphrase or login password",
        );
        secret(ui, &mut f.new, "New DM passphrase · 8 or more characters");
        secret(ui, &mut f.confirm, "Repeat new passphrase");
        confirm(
            ui,
            f,
            "I’ve saved the new passphrase. I’ll need it on other devices.",
        );
        let ready = !f.password.is_empty()
            && f.new.chars().count() >= 8
            && f.new != f.password
            && f.new == f.confirm
            && f.checked;
        if step(ui, ready, "Change DM passphrase") {
            let form = std::mem::take(f);
            match dm::Rewrap::begin(app, form.password, form.new) {
                Ok(job) => {
                    self.note.clear();
                    self.backup = Some(job);
                }
                Err(reason) => self.note = reason.into(),
            }
        }
    }
    fn contents(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        if !self.note.is_empty() {
            ui.colored_label(p.danger, &self.note);
        }
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Waiting for confirmation…");
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            return;
        }
        match &self.view {
            View::Menu => self.home(ui, p, app),
            View::Sessions(records) => {
                ui.spacing_mut().item_spacing.y = 6.;
                ui.weak(
                    "Live devices only. Signing out other sessions also revokes offline sign-ins.",
                );
                let revoke = ui
                    .horizontal_wrapped(|ui| {
                        if w::hand(ui.button("Refresh")).clicked() {
                            app.emit("get-sessions", json!({}));
                        }
                        w::hand(ui.button("Sign out other sessions…")).clicked()
                    })
                    .inner;
                if let Some(rows) = records {
                    w::dialog::switch(ui, p, &mut self.reveal, "Show network addresses");
                    for row in rows {
                        w::dialog::group(ui, p, |ui| {
                            ui.label(bold(
                                if row.current {
                                    "This connection"
                                } else {
                                    &row.device
                                },
                                14.,
                            ));
                            ui.horizontal_wrapped(|ui| {
                                if let Some(since) = &row.since {
                                    ui.weak(since);
                                }
                                if self.reveal {
                                    ui.monospace(row.address.as_str());
                                }
                            });
                        });
                    }
                } else {
                    ui.weak("Loading connections…");
                }
                if revoke {
                    self.go(View::Confirm(Action::Revoke));
                }
            }
            View::Authenticator(enabled, count) => {
                if *enabled {
                    ui.label("Two-factor authentication is enabled.");
                    ui.label(format!("Unused backup codes · {count}"));
                    if w::hand(ui.button("Replace backup codes…")).clicked() {
                        self.go(View::Confirm(Action::ReplaceBackup));
                    }
                    if w::hand(ui.button("Disable two-factor authentication…")).clicked() {
                        self.go(View::Confirm(Action::Disable));
                    }
                } else {
                    ui.label("Add an authenticator app to your sign-in. Set up a time-based account in the app, then enter its six-digit code here.");
                    if w::hand(ui.button("Begin setup")).clicked() {
                        self.start(app, Action::Setup);
                    }
                }
            }
            View::Pair(seed) => {
                ui.label("In your authenticator app, add a time-based key for this Haven account. Keep the setup key private.");
                w::dialog::switch(ui, p, &mut self.reveal, "Show setup key");
                if self.reveal {
                    ui.monospace(seed.as_str());
                }
                secret(ui, &mut self.fields.new, "Six-digit code");
                secret(ui, &mut self.fields.password, "Current password");
                warning(ui, &mut self.fields);
                if step(
                    ui,
                    self.can(app, Action::Enable),
                    "Enable two-factor authentication",
                ) {
                    self.start(app, Action::Enable);
                }
            }
            View::Recovery(count) => {
                ui.label(format!("Unused recovery codes · {count}"));
                ui.weak("These reset a forgotten account password. They do not unlock encrypted messages or replace authenticator backup codes.");
                if w::hand(ui.button("Generate recovery codes…")).clicked() {
                    self.go(View::Confirm(Action::ReplaceRecovery));
                }
            }
            View::Codes { recovery, codes } => {
                ui.label(bold(
                    if *recovery {
                        "Account recovery codes"
                    } else {
                        "Authenticator backup codes"
                    },
                    17.,
                ));
                ui.label("Save these single-use codes somewhere private now. They disappear when you leave this screen or after five minutes.");
                w::dialog::switch(ui, p, &mut self.reveal, "Show codes");
                if self.reveal {
                    eg::Grid::new("one-time-codes")
                        .spacing([36., 6.])
                        .show(ui, |ui| {
                            for (index, code) in codes.iter().enumerate() {
                                ui.monospace(code.as_str());
                                if index % 2 == 1 {
                                    ui.end_row();
                                }
                            }
                        });
                }
                if w::hand(ui.button("I’ve saved my codes")).clicked() {
                    self.go(View::Menu);
                }
            }
            View::DM => self.dm(ui, app),
            View::Connections => self.links.ui(ui, p, app),
            View::Delete(review) => self.removal(ui, p, app, *review),
            View::Confirm(action) => self.credentials(ui, app, *action),
            View::Done(message) => {
                ui.colored_label(p.success, *message);
            }
        }
    }
}

impl App {
    pub(crate) fn security_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        if !self.security.open {
            return;
        }
        let mut q = std::mem::take(&mut self.security);
        let returning =
            self.retry.is_some() && matches!(q.view, View::Done(_) | View::Codes { .. });
        if !q.valid(self) && !returning || self.prefs.streamer || self.sharing_display() {
            q.hide();
            self.security = q;
            return;
        }
        let mut close = false;
        let width = (ctx.content_rect().width() - 72.).clamp(250., 452.);
        let height = (ctx.content_rect().height() - 154.).clamp(150., 480.);
        let modal = w::dialog::modal(ctx, eg::Id::new(("account", self.session_id)), p)
            .frame(w::panel(p).inner_margin(17))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    if !matches!(q.view, View::Menu | View::Codes { .. })
                        && !q.busy()
                        && w::tool(ui, p, i::ARROW_LEFT, "Back to security", false).clicked()
                    {
                        q.go(View::Menu);
                    }
                    ui.label(bold("Account security", 19.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::dialog::done(ui, p);
                    });
                });
                ui.add(eg::Label::new(format!("@{} · {}", self.user, self.host)).truncate());
                ui.separator();
                eg::ScrollArea::vertical()
                    .max_height(height)
                    .auto_shrink([false, true])
                    .id_salt(std::mem::discriminant(&q.view))
                    .show(ui, |ui| {
                        ui.set_width((width - 12.).max(1.));
                        q.contents(ui, p, self);
                    });
            });
        if close || modal.should_close() {
            q.hide();
        }
        self.security = q;
    }
}
