//! Account-only controls. Responses are scoped to the connection and kept
//! out of the chat event stream, plugin snapshots, notices and saved UI.
mod actions;
mod connections;
mod removal;
mod ui;
use crate::{
    dm, eg, flag, icons as i, json, s,
    theme::{bold, Palette},
    widgets::{self as w, EditMenu as _},
    App, Value,
};
use actions::{Action, Reply};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

type Secret = Zeroizing<String>;
#[derive(Default)]
struct Fields {
    password: Secret,
    new: Secret,
    confirm: Secret,
    checked: bool,
    scrub: bool,
}
#[derive(Default)]
enum View {
    #[default]
    Menu,
    Sessions(Option<Vec<Session>>),
    Authenticator(bool, u64),
    Recovery(u64),
    Confirm(Action),
    Pair(Secret),
    Codes {
        recovery: bool,
        codes: Vec<Secret>,
    },
    DM,
    Connections,
    Delete(bool),
    Done(&'static str),
}
struct Session {
    device: String,
    current: bool,
    since: Option<String>,
    address: Secret,
}
impl Session {
    fn parse(v: &Value) -> Self {
        let since = v["since"]
            .as_i64()
            .and_then(|value| time::OffsetDateTime::from_unix_timestamp(value / 1000).ok())
            .map(|d| {
                let t = crate::composer::timestamps::local(d);
                format!("{}  {:02}:{:02}", t.date(), t.hour(), t.minute())
            });
        Self {
            device: crate::chat::preview(s(v, "device"), 80),
            current: flag(v, "current"),
            since,
            address: Secret::new(crate::chat::preview(s(v, "ip"), 64)),
        }
    }
}
#[derive(Default)]
pub(crate) struct Security {
    account: i64,
    open: bool,
    view: View,
    fields: Fields,
    links: connections::Links,
    deletion: Option<(u64, Instant)>,
    request: Option<(Action, mpsc::Receiver<Result<Reply, String>>)>,
    backup: Option<dm::Rewrap>,
    since: Option<Instant>,
    note: String,
    reveal: bool,
}
impl Security {
    pub fn hide(&mut self) {
        self.open = false;
        self.view = View::Menu;
        self.fields = Fields::default();
        self.links = Default::default();
        self.note.clear();
        self.reveal = false;
        if self.backup.as_ref().is_some_and(|op| !op.sent()) {
            self.backup = None;
        }
    }
    fn go(&mut self, view: View) {
        self.view = view;
        self.fields = Fields::default();
        self.links = Default::default();
        self.note.clear();
        self.since = Some(Instant::now());
        self.reveal = false;
    }
    fn busy(&self) -> bool {
        self.request.is_some() || self.backup.is_some() || self.deletion.is_some()
    }
    fn valid(&self, app: &App) -> bool {
        app.security_available() && app.identity["id"] == self.account
    }
    fn can(&self, app: &App, action: Action) -> bool {
        if self.busy() || !self.open || !self.valid(app) {
            return false;
        }
        match (&self.view, action) {
            (View::Menu, Action::AuthStatus | Action::RecoveryStatus) => true,
            (View::Authenticator(false, _), Action::Setup) => true,
            (View::Pair(_), Action::Enable) => {
                !self.fields.password.is_empty()
                    && self.fields.checked
                    && self.fields.new.trim().len() == 6
                    && self.fields.new.trim().bytes().all(|b| b.is_ascii_digit())
            }
            (View::Confirm(confirm), _) if *confirm == action => {
                let f = &self.fields;
                !f.password.is_empty()
                    && f.checked
                    && match action {
                        Action::ReplaceBackup
                        | Action::ReplaceRecovery
                        | Action::Disable
                        | Action::Revoke => true,
                        Action::Password => {
                            app.dm.password_independent(&app.identity)
                                && (8..=128).contains(&f.new.encode_utf16().count())
                                && f.new == f.confirm
                                && f.password != f.new
                                && !f
                                    .new
                                    .to_ascii_lowercase()
                                    .contains(&app.user.to_ascii_lowercase())
                        }
                        _ => false,
                    }
            }
            _ => false,
        }
    }
    fn start(&mut self, app: &App, action: Action) {
        if !self.can(app, action) {
            return;
        }
        self.note.clear();
        self.reveal = false;
        let form = std::mem::take(&mut self.fields);
        let (tx, rx) = mpsc::sync_channel(1);
        let host = app.host.clone();
        let token = Secret::new(app.token.clone());
        let wake = app.wake.clone();
        self.request = Some((action, rx));
        std::thread::spawn(move || {
            let _ = tx.send(action.run(&host, &token, form));
            wake.request();
        });
    }
    fn tick(&mut self, app: &mut App, event: &str, v: &Value) {
        if self.account <= 0 || app.identity["id"] != self.account || app.guest() {
            *self = Self::default();
            return;
        }
        if self.open
            && matches!(self.view, View::Sessions(_))
            && event == "sessions-list"
            && self.valid(app)
        {
            if let Some(list) = v["sessions"].as_array() {
                self.go(View::Sessions(Some(
                    list.iter().take(100).map(Session::parse).collect(),
                )));
            }
        }
        if let Some(work) = &mut self.backup {
            match work.advance(app, event, v) {
                Ok(false) => {}
                Ok(true) => {
                    self.backup = None;
                    self.go(View::Done(
                        "DM passphrase changed. Use it to unlock messages on your other devices.",
                    ));
                }
                Err(e) => {
                    self.backup = None;
                    self.note = e.into();
                }
            }
        }
        if !event.is_empty() {
            return;
        }
        if let Some((action, rx)) = &self.request {
            let done = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("Account update interrupted. Check before retrying.".into()),
            };
            let action = *action;
            self.request = None;
            match done {
                Ok(mut reply) => {
                    if let Some(mut fresh) = reply.token.take() {
                        if action == Action::Password {
                            app.dm.clear_old_unlock();
                        }
                        app.token.zeroize();
                        app.token = std::mem::take(&mut *fresh);
                        // Haven revokes every old socket, including ours. Retire
                        // its queue and use the normal delayed, capture-free retry.
                        app.failed("Account settings changed. Reconnecting…".into());
                        app.signed_in();
                    }
                    if self.open && !app.prefs.streamer && !app.sharing_display() {
                        self.go(reply.view);
                    }
                }
                Err(e) => self.note = e,
            }
        }
        if self.open
            && !self.busy()
            && self
                .since
                .is_some_and(|at| at.elapsed() > Duration::from_secs(300))
        {
            self.hide();
        }
    }
}
impl App {
    pub(crate) fn security_available(&self) -> bool {
        self.connected
            && self.retry.is_none()
            && !self.guest()
            && !self.prefs.streamer
            && !self.sharing_display()
            && self.identity["id"].as_i64().is_some_and(|id| id > 0)
            && !self.token.is_empty()
    }
    pub(crate) fn open_security(&mut self) {
        if !self.security_available() || self.security.busy() {
            return;
        }
        self.security = Security {
            account: self.identity["id"].as_i64().unwrap(),
            open: true,
            since: Some(Instant::now()),
            ..Default::default()
        };
    }
    pub(crate) fn security_tick(&mut self, event: &str, v: &Value) {
        if self
            .security
            .deletion
            .is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(25))
        {
            self.deletion_interrupted();
            return;
        }
        if !self.security.open && !self.security.busy() {
            return;
        }
        let mut q = std::mem::take(&mut self.security);
        q.tick(self, event, v);
        self.security = q;
    }
}

#[cfg(test)]
mod tests;
