use crate::address::{self, Destination};
use crate::store::{Preferences, Profile, Store};
use crate::{desktop, host, session, shortcuts, updates};
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, MutexGuard,
    },
    time::Instant,
};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_autostart::ManagerExt;
use uuid::Uuid;

pub const MANAGER: &str = "manager";
pub type Reply<T> = Result<T, String>;

pub struct Connection {
    pub server: Profile,
    pub label: String,
    pub persistent: bool,
    pub last_notice: Option<Instant>,
    pub last_switch: Option<Instant>,
    pub last_badge: Option<Instant>,
    pub unread: bool,
    pub safe: bool,
}

pub struct State {
    pub store: Store,
    pub open: HashMap<Uuid, Connection>,
    pub active: Option<Uuid>,
    pub tray_ready: bool,
    pub keys_ready: bool,
    pub autostart: bool,
}

pub struct Client {
    state: Mutex<State>,
    changes: AtomicBool,
    pub prompt: AtomicBool,
    pub review: Mutex<Option<crate::navigation::Pending>>,
    pub held: Mutex<Option<String>>,
    pub host: Mutex<Option<host::LocalHost>>,
    pub updating: AtomicBool,
}

impl Client {
    pub fn new(app: &AppHandle) -> Reply<Self> {
        let dir = app
            .path()
            .app_config_dir()
            .map_err(|_| "Local settings are unavailable.")?;
        let store = Store::load(&dir)?;
        Ok(Self {
            state: Mutex::new(State {
                store,
                open: HashMap::new(),
                active: None,
                tray_ready: false,
                keys_ready: false,
                autostart: app.autolaunch().is_enabled().unwrap_or_default(),
            }),
            changes: AtomicBool::new(false),
            prompt: AtomicBool::new(false),
            review: Mutex::new(None),
            held: Mutex::new(None),
            host: Mutex::new(None),
            updating: AtomicBool::new(false),
        })
    }
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
    // Serialize mutations without holding a Rust mutex across a native UI call or network wait.
    pub fn change(&self) -> Reply<Guard<'_>> {
        if self.changes.swap(true, Ordering::AcqRel) {
            return Err("Another change is in progress. Try again in a moment.".into());
        }
        Ok(Guard(&self.changes))
    }
}

pub struct Guard<'a>(pub &'a AtomicBool);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    #[serde(flatten)]
    profile: Profile,
    remembered: bool,
    open: bool,
    unread: bool,
    safe: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    servers: Vec<Item>,
    preferences: Preferences,
    version: &'static str,
    tray_ready: bool,
    keys_ready: bool,
    autostart: bool,
    updater: bool,
    hosting: Option<String>,
}

pub fn manager_only(window: &WebviewWindow) -> Reply<()> {
    if window.label() == MANAGER {
        Ok(())
    } else {
        Err("Only the connection manager can do that.".into())
    }
}

#[tauri::command]
pub fn client_state(window: WebviewWindow, client: tauri::State<'_, Client>) -> Reply<Snapshot> {
    manager_only(&window)?;
    let hosting = host::status(&client);
    let state = client.state();
    let config = &state.store.data;
    let mut servers: Vec<_> = config
        .servers
        .iter()
        .map(|profile| Item {
            profile: profile.clone(),
            remembered: true,
            open: state.open.contains_key(&profile.id),
            unread: state.open.get(&profile.id).is_some_and(|c| c.unread),
            safe: state.open.get(&profile.id).is_some_and(|s| s.safe),
        })
        .collect();
    for conn in state.open.values() {
        if !servers.iter().any(|p| p.profile.id == conn.server.id) {
            servers.push(Item {
                profile: conn.server.clone(),
                remembered: false,
                open: true,
                unread: conn.unread,
                safe: conn.safe,
            });
        }
    }
    Ok(Snapshot {
        servers,
        preferences: config.preferences.clone(),
        version: env!("CARGO_PKG_VERSION"),
        tray_ready: state.tray_ready,
        keys_ready: state.keys_ready,
        autostart: state.autostart,
        updater: updates::configured(),
        hosting,
    })
}

pub fn refresh(app: &AppHandle) {
    if let Some(manager) = app.get_webview_window(MANAGER) {
        let _ = manager.eval("window.dispatchEvent(new Event('client-changed'))");
    }
}

#[tauri::command]
pub async fn connect_server(
    window: WebviewWindow,
    address: String,
    remember: bool,
    safe: bool,
    allow_http: bool,
) -> Reply<Uuid> {
    manager_only(&window)?;
    connect(window.app_handle(), &address, remember, safe, allow_http).await
}

pub async fn connect(
    app: &AppHandle,
    address: &str,
    remember: bool,
    safe: bool,
    allow_http: bool,
) -> Reply<Uuid> {
    let client = app.state::<Client>();
    let _change = client.change()?;
    let dest = Destination::parse(address)?;
    if dest.insecure && !allow_http {
        return Err("confirm-http".into());
    }
    let (saved, running) = {
        let state = client.state();
        // Temporary sessions must never adopt an existing saved login, or vice versa.
        let saved = state
            .store
            .data
            .servers
            .iter()
            .find(|s| remember && s.origin == dest.origin)
            .cloned();
        let running = state
            .open
            .values()
            .find(|s| s.server.origin == dest.origin && s.persistent == remember)
            .map(|s| (s.server.id, s.label.clone(), s.safe));
        (saved, running)
    };
    if let Some((id, label, was_safe)) = running {
        let view = app
            .get_webview_window(&label)
            .ok_or("The session is closing. Try again.")?;
        if dest.has_link() || was_safe != safe {
            let mut url = dest.page(safe);
            if !safe && was_safe {
                url.query_pairs_mut().append_pair("haven-safe-mode", "0");
            }
            view.navigate(url).map_err(|_| "Couldn’t open this link.")?;
            if let Some(conn) = client.state().open.get_mut(&id) {
                conn.safe = safe;
            }
        }
        desktop::reveal(&view);
        return Ok(id);
    }
    let target = dest.clone();
    let name = tauri::async_runtime::spawn_blocking(move || address::probe(&target))
        .await
        .map_err(|_| "Couldn’t check this server.")??;
    let existing = saved.is_some();
    let server = saved.unwrap_or_else(|| Profile {
        id: Uuid::new_v4(),
        name,
        origin: dest.origin.clone(),
    });
    let id = server.id;
    let persistent = remember;
    let label = format!("session-{}", Uuid::new_v4().simple());
    if persistent {
        client
            .state()
            .store
            .edit(|cfg| cfg.remember(server.clone()))?;
    }
    client.state().open.insert(
        id,
        Connection {
            server: server.clone(),
            label: label.clone(),
            safe,
            persistent,
            last_notice: None,
            last_switch: None,
            last_badge: None,
            unread: false,
        },
    );
    match session::create(app, &dest, &server, &label, persistent, safe) {
        Ok(view) => {
            client.state().active = Some(id);
            desktop::reveal(&view);
            refresh(app);
            Ok(id)
        }
        Err(e) => {
            client.state().open.remove(&id);
            if persistent && !existing {
                let _ = client
                    .state()
                    .store
                    .edit(|cfg| cfg.servers.retain(|p| p.id != id));
            }
            refresh(app);
            Err(e)
        }
    }
}

#[tauri::command]
pub fn rename_server(
    window: WebviewWindow,
    client: tauri::State<'_, Client>,
    id: Uuid,
    name: String,
) -> Reply<()> {
    manager_only(&window)?;
    let _change = client.change()?;
    let name = address::clean(&name, 60);
    if name.is_empty() {
        return Err("Choose a name for this server.".into());
    }
    let mut state = client.state();
    if !state.store.data.servers.iter().any(|p| p.id == id) {
        return Err("Server not saved.".into());
    }
    state.store.edit(|cfg| {
        if let Some(server) = cfg.servers.iter_mut().find(|p| p.id == id) {
            server.name.clone_from(&name);
        }
    })?;
    if let Some(c) = state.open.get_mut(&id) {
        c.server.name = name;
    }
    Ok(())
}

#[tauri::command]
pub async fn close_server(window: WebviewWindow, id: Uuid) -> Reply<()> {
    manager_only(&window)?;
    let client = window.state::<Client>();
    let _change = client.change()?;
    let label = client.state().open.get(&id).map(|c| c.label.clone());
    if let Some(view) = label.and_then(|l| window.get_webview_window(&l)) {
        view.destroy().map_err(|_| "Couldn’t close this session.")?;
    }
    Ok(())
}

#[tauri::command]
pub async fn forget_server(window: WebviewWindow, id: Uuid) -> Reply<()> {
    manager_only(&window)?;
    let client = window.state::<Client>();
    let _change = client.change()?;
    {
        let state = client.state();
        if state.open.contains_key(&id) {
            return Err("Close the session before forgetting this server.".into());
        }
        if !state.store.data.servers.iter().any(|p| p.id == id) {
            return Err("Server not saved.".into());
        }
    }
    session::clear_profile(window.app_handle(), id).await?;
    let result = client
        .state()
        .store
        .edit(|cfg| cfg.servers.retain(|s| s.id != id));
    result
}

#[tauri::command]
pub async fn save_preferences(
    window: WebviewWindow,
    preferences: Preferences,
    autostart: bool,
) -> Reply<()> {
    manager_only(&window)?;
    let client = window.state::<Client>();
    let _change = client.change()?;
    let app = window.app_handle();
    let (previous, old_launch, old_keys, tray_ready) = {
        let state = client.state();
        (
            state.store.data.preferences.clone(),
            state.autostart,
            state.keys_ready,
            state.tray_ready,
        )
    };
    if preferences.tray && !tray_ready {
        return Err("The system tray isn’t available.".into());
    }
    if preferences.auto_update && !updates::configured() {
        return Err("This build has no signed update channel.".into());
    }
    preferences.bindings.validate()?;
    let change_keys = old_keys != preferences.shortcuts
        || (preferences.shortcuts && previous.bindings != preferences.bindings);
    let restore_keys = || {
        if change_keys {
            let mut rollback = previous.clone();
            rollback.shortcuts = old_keys;
            let restored = shortcuts::apply(app, &rollback).is_ok();
            client.state().keys_ready = restored && old_keys;
            shortcuts::broadcast(app);
        }
    };
    if change_keys {
        if let Err(e) = shortcuts::apply(app, &preferences) {
            restore_keys();
            return Err(e);
        }
    }
    let set_launch = |enabled| {
        if enabled {
            app.autolaunch().enable()
        } else {
            app.autolaunch().disable()
        }
    };
    if old_launch != autostart && set_launch(autostart).is_err() {
        restore_keys();
        return Err("Couldn’t change the login item. Check your system settings.".into());
    }
    let saved = client
        .state()
        .store
        .edit(|c| c.preferences = preferences.clone());
    if let Err(e) = saved {
        if old_launch != autostart {
            let _ = set_launch(old_launch);
        }
        restore_keys();
        return Err(e);
    }
    {
        let mut state = client.state();
        state.autostart = autostart;
        state.keys_ready = preferences.shortcuts;
    }
    if change_keys {
        shortcuts::broadcast(app);
    }
    if previous.badges != preferences.badges {
        session::update_badge(app);
    }
    if previous.notifications != preferences.notifications {
        session::notify_setting(app, preferences.notifications);
    }
    Ok(())
}

#[tauri::command]
pub fn quit_client(window: WebviewWindow) -> Reply<()> {
    manager_only(&window)?;
    window.app_handle().exit(0);
    Ok(())
}
