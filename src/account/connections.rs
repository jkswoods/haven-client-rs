//! An explicit, account-bound handoff. Only the server's short-lived link
//! token may go to its own /connect endpoint. Never put a login in a URL.
use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};

#[derive(Clone, Copy, PartialEq)]
enum Provider {
    Steam,
    Spotify,
    Lastfm,
}
impl Provider {
    const LIST: [Self; 3] = [Self::Steam, Self::Spotify, Self::Lastfm];
    fn key(self) -> &'static str {
        match self {
            Self::Steam => "steam",
            Self::Spotify => "spotify",
            Self::Lastfm => "lastfm",
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::Spotify => "Spotify",
            Self::Lastfm => "Last.fm",
        }
    }
    fn about(self) -> &'static str {
        match self{
        Self::Steam=>"Haven can show which game you’re playing from your public Steam activity.",
        Self::Spotify=>"Haven can read your listening activity and keep a Spotify connection on this server.",
        Self::Lastfm=>"Haven can look up this public Last.fm profile and show its current track.",
    }
    }
}
struct Service {
    provider: Provider,
    available: bool,
    name: Option<String>,
}
#[derive(Default)]
pub(super) struct Links {
    services: Vec<Service>,
    waiting: Option<(Instant, Option<Provider>)>,
    review: Option<Provider>,
    handle: String,
    handoff: Option<(Instant, Provider, Secret)>,
    note: String,
}

// This is a format/scope check against accidentally opening a session token.
// The HTTPS server is responsible for authorisation, signature and expiration.
fn link(app: &App, p: Provider, token: &str) -> Option<Secret> {
    if p == Provider::Lastfm
        || token == app.token
        || token.len() > 4096
        || token.is_empty()
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        || crate::protocol::origin(&app.host).ok()? != app.host
    {
        return None;
    }
    let mut parts = token.split('.');
    let header = parts.next()?;
    let body = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?;
    if header.is_empty() || parts.next()?.is_empty() || parts.next().is_some() {
        return None;
    }
    let claim: Value = serde_json::from_slice(&body).ok()?;
    let lifetime = claim["exp"].as_i64()?.checked_sub(claim["iat"].as_i64()?)?;
    if claim["scope"] != "connect"
        || claim["provider"] != p.key()
        || claim["id"] != app.identity["id"]
        || !(1..=300).contains(&lifetime)
    {
        return None;
    }
    Some(Secret::new(format!(
        "{}/connect/{}?token={token}",
        app.host,
        p.key()
    )))
}
fn handle(value: &str) -> bool {
    (2..=15).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
impl Links {
    fn wait(&mut self, p: Option<Provider>) {
        self.waiting = Some((Instant::now(), p));
        self.review = None;
        self.handoff = None;
        self.handle.clear();
        self.note.clear();
    }
    fn load(&mut self, app: &App) {
        self.wait(None);
        app.emit("get-connections", json!({}));
    }
    fn receive(&mut self, app: &App, event: &str, v: &Value) {
        match event {
            "connections" => {
                let Some(rows) = v["connections"].as_array().filter(|rows| rows.len() <= 16) else {
                    return;
                };
                if !v["available"].is_object() {
                    return;
                }
                self.services = Provider::LIST
                    .into_iter()
                    .map(|p| {
                        let found = rows.iter().find(|c| c["provider"] == p.key());
                        Service {
                            provider: p,
                            available: flag(&v["available"], p.key()),
                            name: found.map(|c| crate::chat::preview(s(c, "displayName"), 60)),
                        }
                    })
                    .collect();
                self.waiting = None;
                self.handoff = None;
                self.review = None;
                self.note.clear();
                self.handle.clear();
            }
            "connect-token" => {
                let Some((at, Some(p))) = self.waiting else {
                    return;
                };
                if at.elapsed() > Duration::from_secs(12) || v["provider"] != p.key() {
                    return;
                }
                self.waiting = None;
                if let Some(url) = link(app, p, s(v, "token")) {
                    self.handoff = Some((Instant::now(), p, url));
                } else {
                    self.note = "Haven did not return a valid link for this account.".into();
                }
            }
            _ => {}
        }
    }
    fn confirm(&mut self, app: &App, p: Provider) {
        if !app.security_available() || self.waiting.is_some() || self.review != Some(p) {
            return;
        }
        let Some(service) = self.services.iter().find(|s| s.provider == p) else {
            return;
        };
        if service.name.is_some() {
            app.emit("unlink-connection", json!({"provider":p.key()}));
            self.wait(None);
        } else if service.available {
            if p == Provider::Lastfm {
                if !handle(self.handle.trim()) {
                    return;
                }
                app.emit("link-lastfm", json!({"username":self.handle.trim()}));
                self.wait(None);
            } else {
                app.emit("get-connect-token", json!({"provider":p.key()}));
                self.wait(Some(p));
            }
        }
    }
    pub(super) fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        ui.label(bold("Linked accounts", 16.));
        if self.review.is_none() && self.handoff.is_none() {
            ui.weak("Haven stores these links on this server. Set who can see your activity under Edit profile → Activity.");
        }
        if let Some((at, _)) = self.waiting {
            if at.elapsed() < Duration::from_secs(12) {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs(12).saturating_sub(at.elapsed()));
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Waiting for Haven…");
                });
                return;
            }
            self.waiting = None;
            self.note = "No confirmation. Refresh to check the connection.".into();
        }
        if !self.note.is_empty() {
            ui.colored_label(p.secondary, &self.note);
        }
        if let Some((at, provider, url)) = &self.handoff {
            if at.elapsed() >= Duration::from_secs(60) {
                self.handoff = None;
                self.note = "The link timed out. Request a fresh link.".into();
            } else {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs(60).saturating_sub(at.elapsed()));
                ui.label(format!(
                    "Connect {} on {}. The temporary link may appear in your browser history.",
                    provider.title(),
                    app.host
                ));
                let (cancel, go) = ui
                    .horizontal_wrapped(|ui| {
                        (
                            w::hand(ui.button("Cancel")).clicked(),
                            w::hand(ui.button("Continue in browser")).clicked(),
                        )
                    })
                    .inner;
                if go && !cancel {
                    ui.ctx().open_url(eg::OpenUrl::new_tab(url.as_str()));
                    self.note =
                        "Complete approval in your browser. Haven will confirm the link here."
                            .into();
                }
                if go || cancel {
                    self.handoff = None;
                }
                return;
            }
        }
        if let Some(provider) = self.review {
            let Some(service) = self.services.iter().find(|s| s.provider == provider) else {
                return;
            };
            let remove = service.name.is_some();
            let confirm = if remove {
                ui.label(format!("Unlink {} from this server? The provider may have separate app access settings.",provider.title()));
                "Unlink account"
            } else {
                ui.label(provider.about());
                if provider == Provider::Lastfm {
                    ui.edit(
                        eg::TextEdit::singleline(&mut self.handle)
                            .hint_text("Last.fm username")
                            .char_limit(15)
                            .margin(7),
                    );
                    "Link username"
                } else {
                    "Request link"
                }
            };
            ui.horizontal_wrapped(|ui| {
                if w::hand(ui.button("Cancel")).clicked() {
                    self.review = None;
                    self.handle.clear();
                }
                if ui::step(
                    ui,
                    remove || provider != Provider::Lastfm || handle(self.handle.trim()),
                    confirm,
                ) {
                    self.confirm(app, provider);
                }
            });
            return;
        }
        for service in &self.services {
            let provider = service.provider;
            ui.horizontal_wrapped(|ui| {
                ui.label(bold(provider.title(), 14.));
                let action = if let Some(name) = &service.name {
                    ui.label(if name.is_empty() {
                        "Connected"
                    } else {
                        name.as_str()
                    });
                    "Unlink…"
                } else if service.available {
                    "Connect…"
                } else {
                    ui.weak("Disabled by server");
                    return;
                };
                if w::hand(ui.button(action)).clicked() {
                    self.review = Some(provider);
                    self.note.clear();
                }
            });
        }
        if w::hand(ui.button("Refresh")).clicked() {
            self.load(app);
        }
    }
}
impl Security {
    pub(super) fn manage_connections(&mut self, app: &App) {
        if self.valid(app) && self.open && !self.busy() && app.tx.is_some() {
            self.go(View::Connections);
            self.links.load(app);
        }
    }
}
impl App {
    pub(crate) fn open_connections(&mut self) {
        self.open_security();
        let mut q = std::mem::take(&mut self.security);
        q.manage_connections(self);
        self.security = q;
    }
    pub(crate) fn connection_event(&mut self, event: &str, data: &Value) {
        if self.security.open
            && matches!(self.security.view, View::Connections)
            && self.security.valid(self)
        {
            let mut links = std::mem::take(&mut self.security.links);
            links.receive(self, event, data);
            self.security.links = links;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{protocol::commands, widgets::dialog::harness::Dialog};
    fn fixture() -> (App, crate::protocol::CommandReceiver) {
        let (tx, rx) = commands();
        let mut a = App {
            host: "https://one.example".into(),
            identity: json!({"id":7}),
            token: "session".into(),
            tx: Some(tx),
            connected: true,
            ..Default::default()
        };
        a.open_connections();
        a.packet(
            "connections",
            &json!({"available":{"steam":true,"spotify":false,"lastfm":true},"connections":[]}),
        );
        (a, rx)
    }
    fn scoped(provider: &str, id: i64, scope: &str) -> String {
        format!(
            "stub.{}.test",
            URL_SAFE_NO_PAD.encode(
                json!({"provider":provider,"scope":scope,"id":id,"iat":0,"exp":300}).to_string()
            )
        )
    }
    #[test]
    fn a_browser_link_is_never_an_unsolicited_address_or_the_session_token() {
        let (mut a, _rx) = fixture();
        let token = scoped("steam", 7, "connect");
        assert_eq!(
            link(&a, Provider::Steam, &token).unwrap().as_str(),
            format!("https://one.example/connect/steam?token={token}")
        );
        for other in [
            "session".to_string(),
            scoped("steam", 7, "session"),
            scoped("spotify", 7, "connect"),
            scoped("steam", 8, "connect"),
            format!("{token}&next=elsewhere"),
        ] {
            assert!(link(&a, Provider::Steam, &other).is_none());
        }
        let data = json!({"provider":"steam","token":token});
        a.packet("connect-token", &data);
        assert!(a.security.links.handoff.is_none());
        a.security.links.wait(Some(Provider::Steam));
        a.packet("connect-token", &data);
        assert!(a.security.links.handoff.is_some());
        a.security.hide();
        a.packet("connect-token", &data);
        assert!(a.security.links.handoff.is_none());
    }
    #[test]
    fn linking_needs_explicit_review_and_never_uses_an_unconfigured_service() {
        for size in [eg::vec2(520., 480.), eg::vec2(1260., 790.)] {
            let (a, mut rx) = fixture();
            assert_eq!(rx.try_recv().unwrap().0, "get-connections");
            let mut ui = Dialog::new(a, size, App::security_dialog);
            assert!(ui.visible("Disabled by server"));
            ui.click("Connect…");
            assert!(rx.try_recv().is_err());
            ui.click("Request link");
            assert_eq!(
                rx.try_recv().unwrap(),
                ("get-connect-token", json!({"provider":"steam"}))
            );
            ui.item.packet(
                "connect-token",
                &json!({"provider":"spotify","token":scoped("spotify",7,"connect")}),
            );
            assert!(ui.item.security.links.handoff.is_none());
            ui.item.packet(
                "connect-token",
                &json!({"provider":"steam","token":scoped("steam",7,"connect")}),
            );
            assert!(ui.visible("Continue in browser"));
            ui.click("Cancel");
            assert!(ui.item.security.links.handoff.is_none());
        }
    }
}
