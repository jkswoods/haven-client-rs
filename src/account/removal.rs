//! Deletion is an acknowledged, one-shot socket action. Losing the connection
//! after dispatch signs out locally, without assuming the result or retrying.
use super::*;

impl Security {
    pub(super) fn may_remove(&self, app: &App) -> bool {
        self.open
            && self.valid(app)
            && !self.busy()
            && app.tx.is_some()
            && app.access_rights.id == self.account
            && !app.access_rights.owner
            && !["isAdmin", "is_admin", "isSso", "is_sso", "isBot", "is_bot"]
                .iter()
                .any(|k| flag(&app.identity, k))
            && !app.user.trim().is_empty()
            && app.identity["username"] == app.user
    }
    fn removal_ready(&self, app: &App) -> bool {
        self.may_remove(app)
            && app.call.is_none()
            && !app.files.busy()
            && !app.outbox.has_work()
            && !self.fields.password.is_empty()
            && self.fields.checked
            && self.fields.confirm.as_str() == app.user
    }
    pub(super) fn send_removal(&mut self, app: &App) {
        if !matches!(self.view, View::Delete(true)) || !self.removal_ready(app) {
            return;
        }
        let mut f = std::mem::take(&mut self.fields);
        let payload = json!({"password":std::mem::take(&mut *f.password),"scrubMessages":f.scrub});
        let id = app.request("self-delete-account", payload);
        self.deletion = Some((id, Instant::now()));
        self.note.clear();
    }
    pub(super) fn removal(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, review: bool) {
        if !self.may_remove(app) {
            self.go(View::Menu);
            return;
        }
        if app.call.is_some() || app.files.busy() || app.outbox.has_work() {
            ui.label("Leave the call and resolve pending messages and uploads before deleting your account.");
            return;
        }
        if review {
            ui.label(bold("Delete this account permanently?", 18.).color(p.danger));
            ui.label(format!("Account  @{}\nServer  {}", app.user, app.host));
            ui.label(if self.fields.scrub {
                "Haven will also try to remove eligible messages, including DMs. Archived posts, protected threads and moderator records may remain."
            } else {
                "Existing messages may remain on the server without your account."
            });
            ui.label("You’ll lose access to this account and its encrypted conversations. This cannot be undone.");
            ui.add_space(8.);
            ui.horizontal_wrapped(|ui| {
                if w::hand(ui.button("Cancel")).clicked() {
                    self.go(View::Menu);
                }
                if w::hand(ui.add_enabled(
                    self.removal_ready(app),
                    eg::Button::new(crate::R::new("Delete permanently").color(p.danger)),
                ))
                .clicked()
                {
                    self.send_removal(app);
                }
            });
            return;
        }
        ui.label(bold("Delete my account", 17.).color(p.danger));
        ui.label("You’ll permanently lose this account, its memberships and access to its DMs. Your other servers are unaffected.");
        w::hand(ui.checkbox(
            &mut self.fields.scrub,
            "Also remove my eligible messages and DMs",
        ));
        ui.weak("Protected messages, files and moderation logs may remain.");
        ui.label(format!("Type {} to continue", app.user));
        ui.edit(
            eg::TextEdit::singleline(&mut *self.fields.confirm)
                .hint_text("Username")
                .char_limit(64)
                .margin(8)
                .desired_width((ui.available_width() - 18.).max(40.)),
        );
        ui::secret(ui, &mut self.fields.password, "Current password");
        w::hand(ui.checkbox(
            &mut self.fields.checked,
            "I understand this cannot be undone",
        ));
        if ui::step(ui, self.removal_ready(app), "Review deletion") {
            self.view = View::Delete(true);
            self.note.clear();
        }
    }
}
impl App {
    fn finish_deletion(&mut self, confirmed: bool) {
        let result = self.access.revoke();
        self.disconnect();
        self.status=if confirmed {"Account deleted on this server."} else {"Deletion wasn’t confirmed. You’ve been signed out. Check the account before trying again."}.into();
        if let Err(e) = result {
            self.status.push(' ');
            self.status.push_str(e);
        }
    }
    pub(crate) fn deletion_interrupted(&mut self) -> bool {
        if self.security.deletion.is_none() {
            return false;
        }
        self.finish_deletion(false);
        true
    }
    pub(crate) fn deletion_reply(&mut self, id: u64, data: &Value) -> bool {
        if self
            .security
            .deletion
            .is_none_or(|(pending, _)| pending != id)
        {
            return false;
        }
        self.security.deletion = None;
        if data["error"].is_string() || data["success"] == false {
            self.security.go(View::Delete(false));
            self.security.note =
                "Haven declined the deletion. Check your password and account settings.".into();
        } else {
            self.finish_deletion(data["success"] == true);
        }
        true
    }
}
