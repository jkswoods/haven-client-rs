//! A bookmark alone is never enough to log in. Each successful sign-in gets
//! an independent vault entry scoped to the canonical origin and installation.
//! Removing the local pointer disables resume even when the OS vault is locked.
use crate::{configuration, dm::digest, flag, protocol, s, App, Event};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

const LOCKED: &str = "Couldn’t access the system credential store. Unlock it or sign in manually.";
const EXPIRED: &str = "This session has expired. Sign in again.";
const UNSAVED:&str="Couldn’t save this sign-in in the system credential store. You’ll need to sign in again next time.";

#[derive(Serialize, Deserialize)]
struct Session {
    origin: String,
    token: String,
    id: i64,
    username: String,
    separate_dm_key: bool,
    admin: bool,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.token.zeroize()
    }
}
impl Session {
    fn from_login(app: &App) -> Option<Self> {
        if app.guest() {
            return None;
        }
        let user = &app.identity;
        let saved = Self {
            origin: digest(app.host.as_bytes()),
            token: app.token.clone(),
            id: user["id"].as_i64()?,
            username: s(user, "username").to_string(),
            separate_dm_key: flag(user, "e2ePassphrase"),
            admin: flag(user, "isAdmin"),
        };
        saved.valid(&app.host).then_some(saved)
    }
    fn valid(&self, host: &str) -> bool {
        protocol::origin(host).as_deref() == Ok(host)
            && digest(host.as_bytes()) == self.origin
            && self.id > 0
            && !self.username.trim().is_empty()
            && !self.token.is_empty()
            && self.token.bytes().all(|b| b.is_ascii_graphic())
    }
}

#[derive(Clone)]
struct Slot {
    marker: PathBuf,
    tag: String,
}
fn marker(host: &str) -> PathBuf {
    configuration()
        .join("sessions")
        .join(digest(host.as_bytes()))
}
impl Slot {
    fn read(host: &str) -> Option<Self> {
        let marker = marker(host);
        let tag = fs::read_to_string(&marker).ok()?;
        if tag.len() != 32 || !tag.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self { marker, tag })
    }
    fn key(&self) -> String {
        format!(
            "{}-{}",
            self.marker.file_name().unwrap().to_string_lossy(),
            self.tag
        )
    }
    fn current(&self) -> bool {
        fs::read_to_string(&self.marker).is_ok_and(|tag| tag == self.tag)
    }
    fn create(host: &str) -> Result<Self, &'static str> {
        let mut nonce = [0u8; 16];
        SystemRandom::new().fill(&mut nonce).map_err(|_| UNSAVED)?;
        let tag = nonce.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let marker = marker(host);
        fs::create_dir_all(marker.parent().unwrap()).map_err(|_| UNSAVED)?;
        let old = Slot::read(host);
        fs::write(&marker, &tag).map_err(|_| UNSAVED)?;
        if let Some(old) = old {
            old.erase_secret();
        }
        Ok(Self { marker, tag })
    }
    fn erase_secret(self) {
        std::thread::spawn(move || {
            vault::delete(&self.key());
        });
    }
    fn remove(self) -> Result<(), &'static str> {
        if self.current() {
            fs::remove_file(&self.marker)
                .map_err(|_| "Couldn’t forget this session. Check the app’s folder permissions.")?;
        }
        self.erase_secret();
        Ok(())
    }
    fn store(&self, session: &Session) -> Result<(), &'static str> {
        let bytes = Zeroizing::new(serde_json::to_vec(session).map_err(|_| UNSAVED)?);
        if !self.current() {
            return Ok(());
        }
        if bytes.len() > 2500 || vault::put(&self.key(), &bytes).is_err() {
            let _ = self.clone().remove();
            return Err(UNSAVED);
        }
        // A sign-out can race a slow unlock prompt.
        if !self.current() {
            vault::delete(&self.key());
        }
        Ok(())
    }
    fn load(&self, host: &str) -> Result<Session, &'static str> {
        let raw = Zeroizing::new(vault::get(&self.key()).map_err(|_| LOCKED)?);
        serde_json::from_slice::<Session>(&raw)
            .ok()
            .filter(|v| v.valid(host) && self.current())
            .ok_or(EXPIRED)
    }
}
pub fn forget(host: &str) -> Result<(), &'static str> {
    if let Some(slot) = Slot::read(host) {
        slot.remove()?;
    }
    Ok(())
}
#[cfg(not(test))]
use device_vault as vault;
#[cfg(any(not(test), target_os = "linux"))]
mod device_vault {
    #[cfg(target_os = "linux")]
    use keyring_core as keyring;

    const SERVICE: &str = "org.havenclient.HavenNative.session";

    #[cfg(target_os = "linux")]
    fn entry(key: &str) -> keyring::Result<keyring::Entry> {
        use std::{collections::HashMap, sync::Arc};
        // Keep the same attributes and encrypted Secret Service transport as
        // the old keyring v3 backend. Never fall back to a plaintext file.
        let store: Arc<keyring::CredentialStore> =
            dbus_secret_service_keyring_store::Store::new_with_configuration(&HashMap::from([(
                "connect-timeout",
                "5",
            )]))?;
        keyring::Entry::new_in_store_with_modifiers(
            &store,
            SERVICE,
            key,
            &HashMap::from([("target", "default")]),
        )
    }
    #[cfg(not(target_os = "linux"))]
    fn entry(key: &str) -> keyring::Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, key)
    }
    pub fn put(key: &str, data: &[u8]) -> keyring::Result<()> {
        entry(key)?.set_secret(data)
    }
    pub fn get(key: &str) -> keyring::Result<Vec<u8>> {
        entry(key)?.get_secret()
    }
    pub fn delete(key: &str) {
        if let Ok(e) = entry(key) {
            let _ = e.delete_credential();
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    #[test]
    #[ignore = "runs in a disposable D-Bus session"]
    fn linux_credential_round_trip() {
        let key = std::env::var("HAVEN_TEST_VAULT_KEY").unwrap();
        assert!(key.starts_with("fixture-"));
        assert_eq!(get(&key).unwrap(), b"old session");
        put(&key, b"updated session\0\xff").unwrap();
        assert_eq!(get(&key).unwrap(), b"updated session\0\xff");
        delete(&key);
        assert!(matches!(get(&key), Err(keyring::Error::NoEntry)));
        put(&key, b"new session").unwrap();
        assert_eq!(get(&key).unwrap(), b"new session");
        delete(&key);
    }
}

pub(crate) enum VerificationError {
    Expired,
    Unavailable(&'static str),
}

/// A missing or invalid user ends the session. A network error or maintenance
/// response must never discard a valid device credential.
pub(crate) fn verify(host: &str, token: &str, username: &str) -> Result<Value, VerificationError> {
    use VerificationError::{Expired, Unavailable};
    let mut res = protocol::http()
        .get(format!("{host}/api/auth/validate"))
        .header("Authorization", format!("Bearer {token}"))
        .call()
        .map_err(|_| Unavailable("Can’t reach this server. Try reconnecting."))?;
    if matches!(res.status().as_u16(), 401 | 403 | 404) {
        return Err(Expired);
    }
    if !res.status().is_success() {
        return Err(Unavailable(
            "The server couldn’t check this sign-in. Try again later.",
        ));
    }
    let info: Value = res
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_json()
        .map_err(|_| Unavailable("This server couldn’t verify the saved session."))?;
    if username.is_empty() || s(&info, "username") != username {
        return Err(Expired);
    }
    Ok(info)
}

// A server may omit a field on an older version, but a field it supplies must
// always refer to the same member. Guest logins are never persisted.
fn conflicts(info: &Value, id: i64, username: &str) -> bool {
    info.get("id").is_some_and(|v| v != id)
        || info.get("username").is_some_and(|v| v != username)
        || flag(info, "isGuest")
        || flag(info, "is_guest")
}

/// The socket authenticates the token and normally sends session-info before
/// anything else. Match that live identity against the vault before releasing
/// any packets to the app. Older servers can send the channel list first.
pub(crate) struct Restore<'a> {
    host: &'a str,
    slot: &'a Slot,
    saved: &'a Session,
}

impl Restore<'_> {
    pub(crate) fn current(&self) -> Result<(), &'static str> {
        self.slot.current().then_some(()).ok_or(EXPIRED)
    }

    pub(crate) fn confirm(&self, token: &mut String, first: &Value) -> Result<Value, &'static str> {
        self.current()?;
        let saved = self.saved;
        let live = (first[0] == "session-info").then(|| &first[1]);
        if live.is_some_and(|info| conflicts(info, saved.id, &saved.username)) {
            self.slot.clone().remove()?;
            return Err(EXPIRED);
        }
        let fallback;
        let info = match live {
            Some(info) if info.get("id").is_some() && info.get("username").is_some() => info,
            _ => {
                fallback = match verify(self.host, token, &saved.username) {
                    Ok(value) if !conflicts(&value, saved.id, &saved.username) => value,
                    Err(VerificationError::Unavailable(message)) => return Err(message),
                    _ => {
                        self.slot.clone().remove()?;
                        return Err(EXPIRED);
                    }
                };
                self.current()?;
                &fallback
            }
        };
        // Only a live session-info packet can grant privileges.
        let mut auth = json!({"user":{"id":saved.id,"username":saved.username,
            "displayName":info["displayName"],"avatar":info["avatar"],
            "avatarShape":info.get("avatarShape").filter(|v|v.is_string()).unwrap_or(&info["avatar_shape"]),
            "status":info["status"],"statusText":info["statusText"],
            "e2ePassphrase":saved.separate_dm_key}});
        auth["token"] = Value::String(std::mem::take(token));
        Ok(auth)
    }
}

enum Phase {
    Unlocking(protocol::CommandSender),
    Connecting(Instant, protocol::CommandSender),
    Channels(Instant),
}

pub struct Access {
    pub remember: bool,
    pub saved: bool,
    resuming: Option<Phase>,
    bound: Option<Slot>,
    writing: Option<Receiver<Result<(), &'static str>>>,
}
impl Default for Access {
    fn default() -> Self {
        Self {
            remember: true,
            saved: false,
            resuming: None,
            bound: None,
            writing: None,
        }
    }
}
impl Access {
    #[cfg(feature = "preview-examples")]
    pub(crate) fn example_connecting() -> Self {
        // An offline progress screen. No keyring, account or socket required.
        Self {
            resuming: Some(Phase::Connecting(Instant::now(), protocol::commands().0)),
            ..Default::default()
        }
    }

    pub(crate) fn progress(&self) -> Option<(&'static str, usize)> {
        Some(match self.resuming.as_ref()? {
            Phase::Unlocking(_) => ("Reading saved sign-in…", 1),
            Phase::Connecting(..) => ("Connecting to Haven…", 2),
            Phase::Channels(_) => ("Loading channels…", 3),
        })
    }
    pub(crate) fn connecting(&mut self) {
        if let Some(Phase::Unlocking(tx)) = &self.resuming {
            self.resuming = Some(Phase::Connecting(Instant::now(), tx.clone()));
        }
    }
    pub(crate) fn resume_commands(&mut self) -> Option<protocol::CommandSender> {
        let Some(Phase::Connecting(_, tx)) = self.resuming.take() else {
            return None;
        };
        self.resuming = Some(Phase::Channels(Instant::now()));
        Some(tx)
    }
    pub fn revoke(&mut self) -> Result<(), &'static str> {
        if let Some(slot) = self.bound.take() {
            slot.remove()?;
        }
        Ok(())
    }
    pub fn with_remember(remember: bool) -> Self {
        Self {
            remember,
            ..Default::default()
        }
    }
}
impl App {
    /// A saved entry can be replaced while a response waits for the first
    /// frame. A server that sent channels first can also send its identity late.
    pub(crate) fn check_restore(&mut self, event: &Event) -> bool {
        let Some(slot) = &self.access.bound else {
            return true;
        };
        if self.access.resuming.is_some() {
            let channels = match event {
                Event::Packet(v) if v[0] == "channels-list" => Some(&v[1]),
                _ => None,
            };
            if (matches!(event, Event::Login(_)) || channels.is_some()) && !slot.current() {
                self.failed(EXPIRED.into());
                return false;
            }
            if channels.is_some_and(|data| !data.is_array()) {
                self.failed("Haven couldn’t load your channels. Try reconnecting.".into());
                return false;
            }
        }
        if let Event::Packet(v) = event {
            if v[0] == "session-info"
                && self.identity["id"]
                    .as_i64()
                    .is_some_and(|id| conflicts(&v[1], id, &self.user))
            {
                self.auth_ended();
                return false;
            }
        }
        true
    }
    pub fn resume(&mut self) {
        if self.connected || self.rx.is_some() || !self.host_fixed || self.host.is_empty() {
            return;
        }
        let Some(slot) = Slot::read(&self.host) else {
            self.access.saved = false;
            return;
        };
        self.access.saved = true;
        self.access.bound = Some(slot.clone());
        let wake = self.wake.clone();
        let host = self.host.clone();
        let (send, rx) = mpsc::channel();
        let (tx, recv) = protocol::commands();
        // No command may leave the UI until live identity has been confirmed.
        self.access.resuming = Some(Phase::Unlocking(tx));
        self.rx = Some(rx);
        self.status.clear();
        std::thread::spawn(move || {
            let result = slot
                .load(&host)
                .map_err(String::from)
                .and_then(|mut saved| {
                    if recv.is_closed() || send.send(Event::Connecting).is_err() {
                        return Ok(());
                    }
                    wake.request();
                    let token = std::mem::take(&mut saved.token);
                    let restore = Restore {
                        host: &host,
                        slot: &slot,
                        saved: &saved,
                    };
                    protocol::session_with(&host, token, send.clone(), recv, &wake, Some(restore))
                });
            if let Err(e) = result {
                let _ = send.send(Event::Failure(e));
                wake.request();
            }
        });
    }
    pub fn signed_in(&mut self) {
        if self.guest() {
            return;
        }
        if self.access.resuming.take().is_some() {
            return;
        }
        if !self.access.remember {
            if let Err(e) = forget(&self.host) {
                self.status = e.into();
            }
            self.access.saved = false;
            return;
        }
        let Some(saved) = Session::from_login(self) else {
            return;
        };
        let Ok(slot) = Slot::create(&self.host) else {
            self.status = UNSAVED.into();
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.access.bound = Some(slot.clone());
        self.access.writing = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(slot.store(&saved));
        });
    }
    pub fn poll_session(&mut self, ctx: &crate::eg::Context) {
        // An OS unlock prompt may legitimately take time. Bound each network
        // stage separately, even if a stalled server keeps sending pings.
        if let Some(Phase::Connecting(start, _) | Phase::Channels(start)) = &self.access.resuming {
            if start.elapsed() >= Duration::from_secs(30) {
                self.failed("This server is taking too long. Try reconnecting.".into());
                return;
            }
        }
        if let Some(rx) = &self.access.writing {
            match rx.try_recv() {
                Ok(Ok(())) => self.access.saved = true,
                Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.access.saved = false;
                    self.status = UNSAVED.into();
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(80));
                    return;
                }
            }
            self.access.writing = None;
        }
    }
    pub fn refresh_saved(&mut self) {
        self.access.saved = self.host_fixed && Slot::read(&self.host).is_some();
    }
}

#[cfg(test)]
mod vault {
    use std::{
        collections::HashMap,
        sync::{LazyLock, Mutex},
    };
    static DATA: LazyLock<Mutex<HashMap<String, Vec<u8>>>> = LazyLock::new(Default::default);
    pub fn put(key: &str, data: &[u8]) -> Result<(), ()> {
        DATA.lock().unwrap().insert(key.to_owned(), data.to_vec());
        Ok(())
    }
    pub fn get(key: &str) -> Result<Vec<u8>, ()> {
        DATA.lock().unwrap().get(key).cloned().ok_or(())
    }
    pub fn delete(key: &str) {
        DATA.lock().unwrap().remove(key);
    }
}

#[cfg(test)]
mod restore_tests;

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn fixture(host: &str) -> Session {
        Session {
            origin: digest(host.as_bytes()),
            id: 101,
            username: "guest".into(),
            token: "temporary-session".into(),
            admin: false,
            separate_dm_key: false,
        }
    }
    #[test]
    fn saved_signin_is_bound_to_one_origin_and_signout_wins_a_race() {
        let host = "https://session.example";
        let old = Slot::create(host).unwrap();
        old.store(&fixture(host)).unwrap();
        assert!(old.load(host).is_ok());
        assert!(old.load("https://other.example").is_err());
        assert!(old.load("https://session.example:8443").is_err());
        let marker = fs::read_to_string(&old.marker).unwrap();
        assert_eq!(marker.len(), 32);
        assert!(!marker.contains("temporary-session"));
        let current = Slot::create(host).unwrap();
        current.store(&fixture(host)).unwrap();
        old.store(&fixture(host)).unwrap();
        assert!(!old.current());
        assert!(current.load(host).is_ok());
        forget(host).unwrap();
        current.store(&fixture(host)).unwrap();
        assert!(Slot::read(host).is_none());
        assert!(current.load(host).is_err());
    }
    #[test]
    fn never_remembers_a_password_or_challenge_and_respects_opt_out() {
        let mut app = App {
            host: "https://remember.example".into(),
            user: "guest".into(),
            password: "example-password".into(),
            challenge: "example-challenge".into(),
            ..Default::default()
        };
        assert!(Session::from_login(&app).is_none());
        app.token = "session".into();
        app.identity = json!({"id":1,"username":"guest","other":"unused"});
        let data = serde_json::to_string(&Session::from_login(&app).unwrap()).unwrap();
        assert!(
            !data.contains("example-password")
                && !data.contains("example-challenge")
                && !data.contains("unused")
        );
        app.access.remember = false;
        app.signed_in();
        assert!(Slot::read(&app.host).is_none());
    }
    #[test]
    fn temporary_failure_keeps_a_session_and_rejection_clears_it() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            for code in ["503 Unavailable", "401 Unauthorized"] {
                let (mut conn, _) = listener.accept().unwrap();
                let mut request = [0u8; 2048];
                let n = conn.read(&mut request).unwrap();
                assert!(request[..n].starts_with(b"GET /api/auth/validate "));
                write!(
                    conn,
                    "HTTP/1.1 {code}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
        });
        let slot = Slot::create(&host).unwrap();
        slot.store(&fixture(&host)).unwrap();
        let mut saved = slot.load(&host).unwrap();
        let mut token = std::mem::take(&mut saved.token);
        let restore = Restore {
            host: &host,
            slot: &slot,
            saved: &saved,
        };
        let legacy = json!(["channels-list", []]);
        assert!(restore.confirm(&mut token, &legacy).is_err());
        assert!(slot.current());
        assert_eq!(restore.confirm(&mut token, &legacy).unwrap_err(), EXPIRED);
        assert!(!slot.current());
        handle.join().unwrap();
    }
    #[test]
    #[ignore = "uses a disposable account and an isolated in-memory credential store"]
    fn native_resume_signin() {
        crate::loopback::reserve_sockets(1);
        let port = std::env::var("HAVEN_TEST_PORT")
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let host = format!("http://127.0.0.1:{port}");
        let auth = crate::loopback::account(&host, "HAVEN_TEST_LOGIN");
        let mut first = App {
            host: host.clone(),
            host_fixed: true,
            token: s(&auth, "token").into(),
            identity: auth["user"].clone(),
            ..Default::default()
        };
        first.signed_in();
        first
            .access
            .writing
            .take()
            .unwrap()
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap();
        drop(first);
        let mut reopened = App {
            host: host.clone(),
            host_fixed: true,
            ..Default::default()
        };
        reopened.resume();
        let deadline = std::time::Instant::now() + Duration::from_secs(12);
        while !reopened.connected {
            let event = reopened
                .rx
                .as_ref()
                .expect("lost session")
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .unwrap();
            reopened.receive(event);
        }
        assert!(reopened.password.is_empty());
        assert_eq!(reopened.identity["id"], auth["user"]["id"]);
        assert!(reopened.access.saved);
        forget(&host).unwrap();
        reopened.disconnect();
        reopened.resume();
        assert!(reopened.rx.is_none());
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "runs on a disposable Windows runner"]
    fn windows_credential_round_trip() {
        let mut bytes = [0u8; 32];
        SystemRandom::new().fill(&mut bytes).unwrap();
        let key = digest(&bytes);
        let entry = keyring::Entry::new("org.havenclient.HavenNative.test", &key).unwrap();
        entry.set_secret(&bytes).unwrap();
        let actual = keyring::Entry::new("org.havenclient.HavenNative.test", &key)
            .unwrap()
            .get_secret()
            .unwrap();
        entry.delete_credential().unwrap();
        assert_eq!(actual, bytes);
        assert!(matches!(entry.get_secret(), Err(keyring::Error::NoEntry)));
    }
}
