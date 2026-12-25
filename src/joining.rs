//! Invite URLs are input, never bookmarks. Only an exact server origin goes
//! to the credential store. Keep any code in memory until its one use.
use crate::{
    eg, flag, json, protocol, s,
    theme::Palette,
    widgets::{self as w, EditMenu as _},
    App, Value,
};
use std::{sync::mpsc, time::Duration};
use zeroize::Zeroize;
#[cfg(test)]
mod fixture;
mod help;
#[cfg(test)]
pub(crate) use help::recover_fixture;
pub(crate) use help::Help;

fn valid(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 128
        && code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}
pub(crate) fn target(input: &str) -> Result<(String, Option<String>), String> {
    if let Ok(host) = protocol::origin(input) {
        return Ok((host, None));
    }
    let bad = "Use a Haven address or an invitation link for that server.".to_string();
    let mut url = url::Url::parse(input.trim()).map_err(|_| bad.clone())?;
    let pairs: Vec<_> = url.query_pairs().collect();
    let [(key, code)] = pairs.as_slice() else {
        return Err(bad);
    };
    if key != "invite" || !valid(code) || url.path() != "/" || url.fragment().is_some() {
        return Err(bad);
    }
    let invite = code.to_string();
    url.set_query(None);
    Ok((protocol::origin(url.as_str())?, Some(invite)))
}
fn invitation(host: &str, input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() || valid(input) {
        return Some(input.to_string());
    }
    let (origin, code) = target(input).ok()?;
    if origin == host {
        code
    } else {
        None
    }
}

#[derive(Default)]
struct Rules {
    members: bool,
    guests: bool,
    registration_token: bool,
    accepts_invite: bool,
    captcha: bool,
}
impl Rules {
    fn load(host: &str) -> Self {
        let info =
            protocol::get_json(host, "/api/auth/registration-info", None).unwrap_or_default();
        let guest = protocol::get_json(host, "/api/auth/guest-info", None).unwrap_or_default();
        Self {
            members: info["requiresToken"].is_boolean(),
            guests: guest["guestsEnabled"] == true,
            registration_token: info["requiresToken"] == true,
            accepts_invite: info["invitesBypassToken"] == true,
            captcha: info["captchaEnabled"] == true,
        }
    }
    fn needs_token(&self, invite: &str) -> bool {
        self.registration_token && (!self.accepts_invite || invite.is_empty())
    }
}
#[derive(Default)]
pub(crate) struct Entry {
    pub open: bool,
    pub guest: bool,
    pub invite: String,
    pub pending: Option<String>,
    pub temporary: bool,
    pub guest_voice: bool,
    address: String,
    rules: Rules,
    checking: Option<mpsc::Receiver<Rules>>,
    registration: String,
    confirm: String,
}
impl Drop for Entry {
    fn drop(&mut self) {
        self.registration.zeroize();
        self.confirm.zeroize();
        self.invite.zeroize();
        self.pending.zeroize();
    }
}
impl Entry {
    fn take_invite(&mut self, host: &str) -> Option<String> {
        if self.address != host {
            self.invite.zeroize();
            self.pending.zeroize();
            return None;
        }
        self.pending
            .take()
            .or_else(|| (!self.invite.is_empty()).then(|| std::mem::take(&mut self.invite)))
    }
    fn validate(
        &self,
        username: &str,
        password: &str,
        accepted: bool,
    ) -> Result<String, &'static str> {
        let name = username.trim();
        if !self.open || self.checking.is_some() {
            return Err("Check server settings first.");
        }
        if !(3..=20).contains(&name.len())
            || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err("Use 3–20 letters, digits or underscores for your username.");
        }
        if !accepted {
            return Err("Review the terms and confirm your age to continue.");
        }
        if self.guest {
            if !self.rules.guests {
                return Err("Guest access is disabled.");
            }
            return Ok(String::new());
        }
        if !self.rules.members || self.rules.captcha {
            return Err("Complete registration on the server website.");
        }
        if !(8..=128).contains(&password.encode_utf16().count())
            || password
                .to_ascii_lowercase()
                .contains(&name.to_ascii_lowercase())
        {
            return Err("Use 8–128 characters without your username.");
        }
        if password != self.confirm {
            return Err("The passwords must match.");
        }
        let code = invitation(&self.address, &self.invite)
            .ok_or("Enter a code or invitation for this server.")?;
        if self.rules.needs_token(&code) {
            let key = self.registration.trim();
            if key.is_empty() {
                return Err("Enter the registration token from the administrator.");
            }
        }
        Ok(code)
    }
    fn fields(&self, user: &str, password: &str, code: &str) -> Value {
        let mut body = json!({"username":user.trim(),"ageVerified":true,"eulaVersion":"2.0"});
        if !self.guest {
            if self.rules.needs_token(code) {
                body["registrationToken"] = json!(self.registration.trim());
            }
            body["password"] = json!(password);
            body["inviteCode"] = json!(code);
        }
        body
    }
}
impl App {
    pub(crate) fn guest(&self) -> bool {
        self.entry.temporary || flag(&self.identity, "isGuest") || flag(&self.identity, "is_guest")
    }
    pub(crate) fn prepare_invite(&mut self, invite: Option<String>) {
        let Some(code) = invite else {
            return;
        };
        if self.prefs.streamer {
            return;
        }
        if self.connected {
            if !self.guest() && self.retry.is_none() {
                self.nav.extra = code;
                self.nav.add = Some(false);
            }
        } else {
            self.entry.address.clone_from(&self.host);
            self.entry.invite = code;
        }
    }
    pub(crate) fn offer_invite(&mut self) {
        let code = self.entry.take_invite(&self.host);
        self.prepare_invite(code);
    }
    pub(crate) fn confirm_channel(&mut self) {
        let Some(create) = self.nav.add.take() else {
            return;
        };
        let input = zeroize::Zeroizing::new(std::mem::take(&mut self.nav.extra));
        if !self.connected || self.retry.is_some() || self.guest() || input.trim().is_empty() {
            return;
        }
        if create {
            self.emit("create-channel", json!({"name":input.trim()}));
        } else {
            self.emit("join-channel", json!({"code":input.trim()}));
        }
    }
    pub(crate) fn begin_join(&mut self) {
        match target(&self.host) {
            Ok((origin, code)) => {
                self.password.zeroize();
                self.accepted = false;
                self.host = origin.clone();
                self.status.clear();
                let invite = code
                    .or_else(|| self.entry.take_invite(&origin))
                    .unwrap_or_default();
                self.entry = Entry::default();
                self.entry.address = origin.clone();
                self.entry.invite = invite;
                self.entry.open = true;
                let (tx, rx) = mpsc::sync_channel(1);
                self.entry.checking = Some(rx);
                let wake = self.wake.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(Rules::load(&origin));
                    wake.request();
                });
            }
            Err(error) => self.status = error,
        }
    }
    fn submit_join(&mut self, body: Value) {
        if self.rx.is_some() || self.host != self.entry.address || self.connected {
            return;
        }
        let guest = self.entry.guest;
        if !guest {
            self.dm.derive(std::mem::take(&mut self.password));
            let code = s(&body, "inviteCode");
            if !code.is_empty() {
                self.entry.pending = Some(code.to_owned());
            }
        }
        self.entry.temporary = guest;
        self.entry.invite.zeroize();
        self.entry.registration.zeroize();
        self.entry.confirm.zeroize();
        self.password.zeroize();
        self.authenticate(if guest { "guest-login" } else { "register" }, body);
    }
    pub(crate) fn join_fields(&mut self, ui: &mut eg::Ui, p: Palette, width: f32) {
        if self.host != self.entry.address {
            self.entry = Default::default();
            self.password.zeroize();
            self.accepted = false;
            return;
        }
        ui.label(&self.host);
        if w::hand(ui.link("Back to sign in")).clicked() {
            self.password.zeroize();
            self.entry = Default::default();
            self.accepted = false;
            self.status.clear();
            return;
        }
        if let Some(rx) = &self.entry.checking {
            match rx.try_recv() {
                Ok(rules) => {
                    self.entry.guest = rules.guests && (!rules.members || rules.captcha);
                    self.entry.rules = rules;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking joining options…");
                    });
                    ui.ctx().request_repaint_after(Duration::from_millis(250));
                    return;
                }
                Err(_) => self.status = "Couldn’t check joining options.".into(),
            }
            self.entry.checking = None;
        }
        if self.entry.rules.guests {
            ui.horizontal(|ui| {
                let before = self.entry.guest;
                w::dialog::tab(ui, p, &mut self.entry.guest, false, "Create account");
                w::dialog::tab(ui, p, &mut self.entry.guest, true, "Join as guest");
                if before != self.entry.guest {
                    self.password.zeroize();
                    self.entry.registration.zeroize();
                    self.entry.confirm.zeroize();
                    self.accepted = false;
                }
            });
        }
        let guest = self.entry.guest;
        if !guest && (!self.entry.rules.members || self.entry.rules.captcha) {
            ui.label(if self.entry.rules.captcha{"This server requires a browser challenge. Register on its website, then return here to sign in."}else{"Registration options unavailable. Check the server or try again."});
            if w::hand(ui.button("Open server website")).clicked() {
                ui.ctx().open_url(eg::OpenUrl::new_tab(&self.host));
            }
            if w::hand(ui.button("Check again")).clicked() {
                self.begin_join();
            }
            return;
        }
        if guest {
            ui.weak(
                "Temporary access. This sign-in won’t be saved. Direct messages are unavailable.",
            );
        }
        fn field<'a>(value: &'a mut String, hint: &str, width: f32) -> eg::TextEdit<'a> {
            eg::TextEdit::singleline(value)
                .hint_text(hint.to_owned())
                .margin(8)
                .desired_width(width - 16.)
        }
        ui.edit(field(&mut self.user, "Username", width).char_limit(20));
        if !guest {
            ui.secret(
                field(&mut self.password, "Password", width)
                    .password(true)
                    .char_limit(128)
                    .id_salt(("joining", self.session_id, "password")),
            );
            ui.secret(
                field(&mut self.entry.confirm, "Confirm password", width)
                    .password(true)
                    .char_limit(128)
                    .id_salt(("joining", self.session_id, "confirm")),
            );
            ui.secret(
                field(
                    &mut self.entry.invite,
                    "Invite code or link (optional)",
                    width,
                )
                .password(true)
                .char_limit(1024),
            );
            let code = invitation(&self.host, &self.entry.invite).unwrap_or_default();
            if self.entry.rules.needs_token(&code) {
                ui.secret(
                    field(&mut self.entry.registration, "Registration token", width)
                        .password(true)
                        .char_limit(512),
                );
            }
            w::hand(ui.checkbox(
                &mut self.access.remember,
                "Keep me signed in on this device",
            ));
        }
        w::hand(ui.checkbox(&mut self.accepted, "I’m 18 or older and accept the terms."));
        self.terms_button(ui);
        let result = self
            .entry
            .validate(&self.user, &self.password, self.accepted);
        if let Err(why) = result {
            ui.weak(why);
        }
        if ui
            .add_enabled_ui(result.is_ok() && self.rx.is_none(), |ui| {
                w::labeled(
                    ui,
                    p,
                    crate::icons::ARROW_RIGHT,
                    if guest {
                        "Start guest session"
                    } else {
                        "Create my account"
                    },
                    true,
                    width,
                    40.,
                )
            })
            .inner
            .clicked()
        {
            if let Ok(code) = result {
                self.submit_join(self.entry.fields(&self.user, &self.password, &code));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::dialog::harness::Dialog;
    fn entry() -> Entry {
        let mut e = Entry::default();
        e.open = true;
        e.address = "https://team.example".into();
        e.confirm = "blue field path".into();
        e.rules = Rules {
            members: true,
            registration_token: true,
            accepts_invite: true,
            guests: true,
            captcha: false,
        };
        e
    }
    #[test]
    fn invite_is_bound_to_one_server_and_requires_confirmation() {
        let (origin, code) = target("https://TEAM.example/?invite=green-42").unwrap();
        assert_eq!(origin, "https://team.example");
        assert_eq!(code.as_deref(), Some("green-42"));
        for path in [
            "http://team.example/?invite=green",
            "https://team.example/other?invite=green",
            "https://user@team.example/?invite=green",
            "https://team.example/?invite=green&x=2",
            "https://team.example/?invite=hi%2Fthere",
        ] {
            assert!(target(path).is_err());
        }
        let (tx, mut rx) = protocol::commands();
        let mut app = App {
            host: origin,
            tx: Some(tx),
            ..Default::default()
        };
        app.prepare_invite(code);
        app.connected = true;
        app.offer_invite();
        assert_eq!(app.nav.add, Some(false));
        assert_eq!(app.nav.extra, "green-42");
        assert!(rx.try_recv().is_err());
        app.nav.add = None;
        app.offer_invite();
        assert!(app.nav.add.is_none());
    }
    #[test]
    fn changing_the_origin_forgets_both_pending_and_typed_codes() {
        let mut e = entry();
        e.pending = Some("first".into());
        e.invite = "second".into();
        assert!(e.take_invite("https://another.example").is_none());
        assert!(e.take_invite("https://team.example").is_none());
    }

    #[test]
    fn guests_observe_voice_revocations_and_cannot_send_member_requests() {
        let (tx, mut rx) = protocol::commands();
        let mut app = App {
            connected: true,
            tx: Some(tx),
            active: json!({"code":"talk","voice_enabled":1}),
            identity: json!({"id":31,"isGuest":true}),
            ..Default::default()
        };
        assert!(!app.voice_enabled());
        app.start_dm(42);
        app.nav.add = Some(false);
        app.nav.extra = "test".into();
        app.confirm_channel();
        assert!(rx.try_recv().is_err() && app.nav.extra.is_empty());
        app.packet("server-settings", &json!({"guests_allow_voice":"true"}));
        assert!(app.voice_enabled());
        app.packet(
            "server-setting-changed",
            &json!({"key":"guests_allow_voice","value":"false"}),
        );
        app.join_voice();
        assert!(!app.voice_enabled() && app.call.is_none());
        app.packet("channels-list", &json!([{"code":"hidden","is_dm":1}]));
        assert!(app.channels.is_empty());
    }

    #[test]
    fn registration_respects_server_rules_and_guest_requests_omit_secrets() {
        let mut e = entry();
        let pass = "blue field path";
        assert!(e.validate("river", pass, true).is_err());
        e.invite = "https://other.example/?invite=green".into();
        assert!(e.validate("river", pass, true).is_err());
        e.invite = "https://team.example/?invite=green".into();
        assert!(e.validate("river", pass, false).is_err());
        assert!(e.validate("river", "bad", true).is_err());
        let code = e.validate("river", pass, true).unwrap();
        assert_eq!(
            e.fields("river", pass, &code),
            json!({"username":"river","ageVerified":true,"eulaVersion":"2.0","inviteCode":"green","password":pass})
        );
        e.rules.accepts_invite = false;
        assert!(e.validate("river", pass, true).is_err());
        e.registration = "sample-key".into();
        assert!(e.validate("river", pass, true).is_ok());
        e.rules.captcha = true;
        assert!(e.validate("river", pass, true).is_err());
        e.guest = true;
        assert!(e.validate("river", pass, true).is_ok());
        assert_eq!(
            e.fields("river", pass, "green"),
            json!({"username":"river","ageVerified":true,"eulaVersion":"2.0"})
        );
        e.rules.guests = false;
        assert!(e.validate("river", pass, true).is_err());
    }
    #[test]
    fn switching_to_guest_clears_secrets_and_requires_fresh_acceptance() {
        fn form(app: &mut App, ctx: &eg::Context, p: Palette) {
            eg::Modal::new("join-test".into()).show(ctx, |ui| {
                ui.set_width(340.);
                app.join_fields(ui, p, 340.);
            });
        }
        for size in [eg::vec2(520., 480.), eg::vec2(1100., 790.)] {
            let e = entry();
            let app = App {
                host: e.address.clone(),
                entry: e,
                password: "sample".into(),
                accepted: true,
                ..Default::default()
            };
            let mut ui = Dialog::new(app, size, form);
            ui.click("Join as guest");
            assert!(ui.item.password.is_empty() && ui.item.entry.confirm.is_empty());
            assert!(!ui.item.accepted && ui.visible("Start guest session"));
            ui.item.entry.temporary = true;
            ui.item.identity = json!({"id":59,"username":"guest"});
            let (tx, mut rx) = protocol::commands();
            ui.item.tx = Some(tx);
            ui.item.crypt_packet("channels-list", &json!([]));
            assert!(rx.try_recv().is_err());
        }
    }
}
