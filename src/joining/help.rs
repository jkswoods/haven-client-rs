//! Signed-out recovery. Haven's OIDC redirect and resulting session both
//! belong to the browser. Never ask a user to copy a session token back.
use super::*;
use std::time::Instant;
use zeroize::Zeroizing;

type Secret = Zeroizing<String>;
#[derive(Default)]
struct Reset {
    name: String,
    code: Secret,
    password: Secret,
    repeat: Secret,
    checked: bool,
}
impl Reset {
    fn code(&self) -> Option<Secret> {
        let raw = Secret::new(self.code.trim().to_ascii_uppercase());
        if raw.len() == 9
            && raw.as_bytes()[4] == b'-'
            && raw
                .bytes()
                .enumerate()
                .all(|(i, b)| i == 4 || b.is_ascii_hexdigit())
        {
            Some(raw)
        } else if raw.len() == 8 && raw.bytes().all(|b| b.is_ascii_hexdigit()) {
            Some(Secret::new(format!("{}-{}", &raw[..4], &raw[4..])))
        } else {
            None
        }
    }
    fn ready(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.trim().encode_utf16().count() <= 20
            && self.checked
            && self.code().is_some()
            && self.password == self.repeat
            && (8..=128).contains(&self.password.encode_utf16().count())
    }
    fn submit(self, host: &str) -> Result<(), &'static str> {
        if !self.ready() || protocol::origin(host).as_deref() != Ok(host) {
            return Err("Check the account and server.");
        }
        let code = self.code().ok_or("Check the recovery code.")?;
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Body<'a> {
            username: &'a str,
            code: &'a str,
            new_password: &'a str,
        }
        let unknown = "No confirmation. Try signing in before using another recovery code.";
        let mut response = protocol::http()
            .post(format!("{host}/api/auth/recover-account"))
            .send_json(Body {
                username: self.name.trim(),
                code: &code,
                new_password: &self.password,
            })
            .map_err(|_| unknown)?;
        if !response.status().is_success() {
            return Err(match response.status().as_u16() {
                400 | 401 => "Check your username and unused account recovery code.",
                429 => "Too many attempts. Wait before trying again.",
                _ => unknown,
            });
        }
        let data: serde_json::Value = response
            .body_mut()
            .with_config()
            .limit(4096)
            .read_json()
            .map_err(|_| unknown)?;
        if data["success"] == true && data["error"].is_null() {
            Ok(())
        } else {
            Err(unknown)
        }
    }
}
enum Page {
    Options,
    Form,
    Review,
    Waiting(mpsc::Receiver<Result<(), &'static str>>),
    Result(&'static str),
}
pub(crate) struct Help {
    origin: String,
    page: Page,
    checking: Option<mpsc::Receiver<bool>>,
    oidc: bool,
    fields: Reset,
    opened: Instant,
}

fn secret(ui: &mut eg::Ui, label: &str, value: &mut Secret) {
    ui.secret(
        eg::TextEdit::singleline(&mut **value)
            .hint_text(label)
            .password(true)
            .margin(8)
            .desired_width((ui.available_width() - 18.).max(80.))
            .char_limit(128),
    );
}

impl Help {
    fn render(&mut self, ui: &mut eg::Ui, p: Palette, app: &mut App) -> bool {
        if app.host != self.origin
            || app.connected
            || app.rx.is_some()
            || app.prefs.streamer
            || app.sharing_display()
        {
            return false;
        }
        if self.opened.elapsed() > Duration::from_secs(300)
            && !matches!(self.page, Page::Waiting(_))
        {
            return false;
        }
        ui.ctx().request_repaint_after(
            Duration::from_secs(300)
                .saturating_sub(self.opened.elapsed())
                .max(Duration::from_secs(1)),
        );
        if let Some(check) = &self.checking {
            match check.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                ready => {
                    self.oidc = ready.unwrap_or_default();
                    self.checking = None;
                }
            }
        }
        ui.heading("Sign-in help");
        ui.label(&self.origin);
        ui.add_space(6.);
        match &self.page {
            Page::Options => {
                if self.checking.is_some() {
                    ui.spinner();
                }
                if self.oidc {
                    ui.label("Your server offers single sign-on. Sign-in and chat will stay in your browser.");
                    if w::hand(ui.button("Use single sign-on in browser")).clicked() {
                        ui.ctx().open_url(eg::OpenUrl::new_tab(format!(
                            "{}/api/auth/oidc/start",
                            self.origin
                        )));
                    }
                    ui.separator();
                }
                ui.label("Have an account recovery code? You can set a new password. If you still know your password, use Account security instead to protect your DMs.");
                if w::hand(ui.button("Use an account recovery code")).clicked() {
                    self.page = Page::Form;
                }
                ui.label("For a two-factor challenge, use an authenticator or its backup code on the sign-in screen.");
            }
            Page::Form => {
                ui.colored_label(p.danger,"Recovery clears your encrypted DM keys and two-factor setup. You may permanently lose access to earlier messages.");
                ui.label("Use an unused account recovery code. Authenticator backup codes are different.");
                let fields = &mut self.fields;
                ui.edit(
                    eg::TextEdit::singleline(&mut fields.name)
                        .hint_text("Username")
                        .margin(8)
                        .desired_width((ui.available_width() - 18.).max(80.))
                        .char_limit(20),
                );
                secret(ui, "Recovery code · XXXX-XXXX", &mut fields.code);
                secret(ui, "New password · 8–128 characters", &mut fields.password);
                secret(ui, "Repeat password", &mut fields.repeat);
                w::hand(ui.checkbox(
                    &mut fields.checked,
                    "I understand the risk to my encrypted DMs",
                ));
                if w::hand(ui.add_enabled(fields.ready(), eg::Button::new("Review reset")))
                    .clicked()
                {
                    self.page = Page::Review;
                }
            }
            Page::Review => {
                ui.label(format!(
                    "Reset the password for @{}?",
                    self.fields.name.trim()
                ));
                ui.colored_label(p.danger,"This removes the encrypted DM key backup, two-factor setup and recovery codes. It signs out every device and cannot be undone.");
                if w::hand(ui.button("Go back")).clicked() {
                    self.page = Page::Form;
                }
                if matches!(self.page, Page::Review)
                    && self.fields.ready()
                    && w::hand(ui.button(crate::R::new("Reset password").color(p.danger))).clicked()
                {
                    let fields = std::mem::take(&mut self.fields);
                    app.user = fields.name.trim().into();
                    let host = self.origin.clone();
                    let wake = app.wake.clone();
                    let (tx, rx) = mpsc::sync_channel(1);
                    self.page = Page::Waiting(rx);
                    std::thread::spawn(move || {
                        let _ = tx.send(fields.submit(&host));
                        wake.request();
                    });
                }
            }
            Page::Waiting(rx) => {
                ui.spinner();
                ui.label("Waiting for the server to confirm…");
                let result = match rx.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => return true,
                    Err(_) => Err("No confirmation. Try signing in before using another code."),
                    Ok(result) => result,
                };
                self.page=Page::Result(match result{
                    Ok(())=>"Password reset. Sign in with your new password, then set up two-factor authentication and save fresh recovery codes.",
                    Err(note)=>note,
                });
                ui.ctx().request_repaint();
            }
            Page::Result(note) => {
                ui.label(*note);
            }
        }
        ui.add_space(10.);
        matches!(self.page, Page::Waiting(_)) || !w::hand(ui.link("Back to sign in")).clicked()
    }
}
impl App {
    pub(crate) fn begin_signin_help(&mut self) {
        if self.connected || self.rx.is_some() || !self.challenge.is_empty() || self.prefs.streamer
        {
            return;
        }
        let origin = match protocol::origin(&self.host) {
            Ok(host) => host,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        self.password.zeroize();
        self.accepted = false;
        self.status.clear();
        self.host = origin.clone();
        let wake = self.wake.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        self.signin_help = Some(Help {
            origin: origin.clone(),
            page: Page::Options,
            checking: Some(rx),
            oidc: false,
            opened: Instant::now(),
            fields: Reset {
                name: self.user.clone(),
                ..Default::default()
            },
        });
        std::thread::spawn(move || {
            let enabled = protocol::get_json(&origin, "/api/public-config", None)
                .is_ok_and(|v| v["oidc_enabled"] == true);
            let _ = tx.send(enabled);
            wake.request();
        });
    }
    pub(crate) fn show_signin_help(&mut self, ui: &mut eg::Ui, p: Palette) {
        if let Some(mut help) = self.signin_help.take() {
            if help.render(ui, p, self) {
                self.signin_help = Some(help);
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn recover_fixture(host: &str, username: &str, code: &str, password: &str) {
    Reset {
        name: username.to_owned(),
        code: Secret::new(code.into()),
        password: Secret::new(password.into()),
        repeat: Secret::new(password.into()),
        checked: true,
    }
    .submit(host)
    .unwrap();
}
#[test]
fn reset_requires_an_account_code_matching_password_and_consent() {
    let mut f = Reset {
        name: "Kai".into(),
        code: Secret::new("123456".into()),
        password: Secret::new("password!".into()),
        repeat: Secret::new("password!".into()),
        checked: true,
    };
    assert!(!f.ready());
    f.code = Secret::new("abCD6789".into());
    assert_eq!(f.code().unwrap().as_str(), "ABCD-6789");
    assert!(f.ready());
    f.checked = false;
    assert!(!f.ready());
    f.checked = true;
    f.repeat.clear();
    assert!(!f.ready());
}
