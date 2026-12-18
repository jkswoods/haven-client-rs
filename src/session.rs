//! Server UI runs under its original web origin. Never grant it the manager's API.
use crate::navigation::{ask_external, policy};
use crate::{
    address::{clean, web_address, Destination},
    client::{self, Client, Reply},
    desktop,
    store::Profile,
};
use std::time::{Duration, Instant};
use tauri::{
    ipc::CapabilityBuilder,
    webview::{NewWindowResponse, PermissionKind, PermissionResponse},
    AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};
use tauri_plugin_notification::NotificationExt;
use uuid::Uuid;

pub fn label_for(app: &AppHandle, id: Uuid) -> Option<String> {
    app.state::<Client>()
        .state()
        .open
        .get(&id)
        .map(|s| s.label.clone())
}

pub fn active(app: &AppHandle) -> Option<WebviewWindow> {
    let id = app.state::<Client>().state().active?;
    app.get_webview_window(&label_for(app, id)?)
}

pub fn create(
    app: &AppHandle,
    dest: &Destination,
    server: &Profile,
    label: &str,
    persistent: bool,
    safe: bool,
) -> Reply<WebviewWindow> {
    let id = server.id;
    let origin = dest.origin.clone();
    let notices = app
        .state::<Client>()
        .state()
        .store
        .data
        .preferences
        .notifications;
    let handle = app.clone();
    let source_label = label.to_owned();

    let current = origin.clone();
    let address = origin.clone();
    let settings_origin = origin.clone();
    let download_origin = origin.clone();
    let page = dest.page(safe);
    let platform = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        os => os,
    };
    let mode = serde_json::to_string(&crate::shortcuts::mode(app)).expect("static enum");
    let setup = format!("(()=>{{ if (window.top !== window || location.origin !== {}) return; const platformName = '{platform}', clientVersion = '{}'; let enabled = {}, holdMode = {mode}; {} }})();",
        serde_json::to_string(&origin).unwrap(), env!("CARGO_PKG_VERSION"), notices, include_str!("session.js"));
    // A per-window, exact-origin grant. The native side checks the current URL again.
    app.add_capability(
        CapabilityBuilder::new(label)
            .local(false)
            .webview(label)
            .remote(format!("{origin}/*"))
            .permission("server-notice")
            .permission("server-badge")
            .permission("server-switch"),
    )
    .map_err(|_| "Couldn’t initialize server permissions.")?;
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::External(page))
        .title(format!("{origin} — Haven Client"))
        .inner_size(1240.0, 810.0)
        .min_inner_size(640.0, 460.0)
        .background_color(tauri::window::Color(19, 28, 41, 255))
        .center()
        .visible(false)
        .devtools(false)
        .disable_drag_drop_handler()
        .initialization_script(setup)
        .on_download(move |view, event| crate::downloads::handle(view, event, &download_origin))
        .on_page_load(move |view, payload| {
            if payload.url().origin().ascii_serialization() != settings_origin { return; }
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                let enabled = view.state::<Client>().state().store.data.preferences.notifications;
                let mode = serde_json::to_string(&crate::shortcuts::mode(view.app_handle())).expect("static enum");
                let _ = view.eval(format!("window.dispatchEvent(new CustomEvent('haven-client-notices',{{detail:{enabled}}}));window.dispatchEvent(new CustomEvent('haven-client-hold-mode',{{detail:{mode}}}))"));
            }
        })
        .on_navigation(policy(app.clone(), current, label.to_owned()))
        .on_new_window(move |url, _| {
            if web_address(&url)
                && url.origin().ascii_serialization() == address
                && matches!(url.path(), "/app" | "/app.html" | "/")
                && Destination::parse(url.as_str()).is_ok()
            {
                if let Some(view) =
                    label_for(&handle, id).and_then(|l| handle.get_webview_window(&l))
                {
                    tauri::async_runtime::spawn(async move {
                        let _ = view.navigate(url);
                    });
                }
            } else {
                ask_external(&handle, &source_label, url);
            }
            NewWindowResponse::Deny
        })
        .on_permission_request(move |_view, kind| match kind {
            PermissionKind::Camera | PermissionKind::Microphone | PermissionKind::DisplayCapture => {
                #[cfg(target_os = "linux")]
                {
                    linux_media_prompt(kind, &origin)
                }
                #[cfg(not(target_os = "linux"))]
                {
                    PermissionResponse::Default
                }
            }
            PermissionKind::Geolocation
            | PermissionKind::Notifications
            | PermissionKind::AutomaticDownloads => PermissionResponse::Deny,
            _ => PermissionResponse::Default,
        });
    if persistent {
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            builder = builder.profile_identifier(*id.as_bytes());
        }
        #[cfg(target_os = "linux")]
        {
            builder = builder.data_directory(profile_dir(app, id)?);
        }
    } else {
        builder = builder.incognito(true);
    }
    let view = builder.build().map_err(|e| {
        #[cfg(debug_assertions)]
        eprintln!("Session window creation failed: {e}");
        #[cfg(not(debug_assertions))]
        let _ = e;
        "Couldn’t open a server window. Check your system webview installation."
    })?;
    Ok(view)
}

// WebKitGTK otherwise denies every media request. Use the native, modal GTK prompt on
// the GTK thread. Only a positive answer grants this individual request.
#[cfg(target_os = "linux")]
fn linux_media_prompt(kind: PermissionKind, origin: &str) -> PermissionResponse {
    use gtk::{prelude::*, ButtonsType, DialogFlags, MessageDialog, MessageType, ResponseType};
    if !gtk::is_initialized_main_thread() {
        return PermissionResponse::Deny;
    }
    let device = match kind {
        PermissionKind::Camera => "camera",
        PermissionKind::Microphone => "microphone",
        PermissionKind::DisplayCapture => "screen for sharing",
        _ => return PermissionResponse::Deny,
    };
    let dialog = MessageDialog::new(
        None::<&gtk::Window>,
        DialogFlags::MODAL,
        MessageType::Question,
        ButtonsType::YesNo,
        &format!("Allow the Haven window for {origin} to use your {device}?"),
    );
    dialog.set_default_response(ResponseType::No);
    let result = dialog.run();
    dialog.close();
    if result == ResponseType::Yes {
        PermissionResponse::Allow
    } else {
        PermissionResponse::Deny
    }
}

#[cfg(target_os = "linux")]
fn profile_dir(app: &AppHandle, id: Uuid) -> Reply<std::path::PathBuf> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(|_| "Local storage is unavailable.")?
        .join("profiles")
        .join(id.to_string()))
}

pub async fn clear_profile(app: &AppHandle, id: Uuid) -> Reply<()> {
    let failed = "Couldn’t clear this server’s local data. Close its window, then try again.";
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let bytes = *id.as_bytes();
        let profiles = app.fetch_profile_identifiers().await.map_err(|_| failed)?;
        if profiles.contains(&bytes) {
            app.remove_profile(bytes).await.map_err(|_| failed)?;
        }
    }
    #[cfg(target_os = "linux")]
    {
        let dir = profile_dir(app, id)?;
        if dir.try_exists().map_err(|_| failed)? {
            std::fs::remove_dir_all(dir).map_err(|_| failed)?;
        }
    }
    Ok(())
}

pub fn notify_setting(app: &AppHandle, enabled: bool) {
    for (label, view) in app.webview_windows() {
        if label.starts_with("session-") {
            let _ = view.eval(format!("window.dispatchEvent(new CustomEvent('haven-client-notices',{{detail:{enabled}}}))"));
        }
    }
}

// Every remote command checks both the native label and current top-level origin.
// The remote permission list contains no file, shell or manager operations.
fn source(window: &WebviewWindow) -> Reply<(Uuid, String)> {
    let origin = window
        .url()
        .map_err(|_| "No session.")?
        .origin()
        .ascii_serialization();
    let client = window.state::<Client>();
    let state = client.state();
    let conn = state
        .open
        .values()
        .find(|s| s.label == window.label() && s.server.origin == origin)
        .ok_or("No matching server.")?;
    Ok((conn.server.id, origin))
}

pub fn update_badge(app: &AppHandle) {
    let count = {
        let client = app.state::<Client>();
        let state = client.state();
        if state.store.data.preferences.badges {
            state.open.values().filter(|c| c.unread).count()
        } else {
            0
        }
    };
    if let Some(manager) = app.get_webview_window(client::MANAGER) {
        #[cfg(not(target_os = "windows"))]
        let _ = manager.set_badge_count((count > 0).then_some(count as i64));
        #[cfg(target_os = "windows")]
        {
            let icon = if count > 0 {
                tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png")).ok()
            } else {
                None
            };
            let _ = manager.set_overlay_icon(icon);
        }
    }
    if let Some(tray) = app.tray_by_id("haven-client") {
        let label = match count {
            0 => "Haven Client".to_owned(),
            1 => "Haven Client · 1 server with unread messages".to_owned(),
            _ => format!("Haven Client · {count} servers with unread messages"),
        };
        let _ = tray.set_tooltip(Some(label));
    }
}

#[tauri::command]
pub async fn server_badge(window: WebviewWindow, unread: bool) -> Reply<()> {
    let (id, _) = source(&window)?;
    let client = window.state::<Client>();
    {
        let mut state = client.state();
        let conn = state.open.get_mut(&id).ok_or("No session.")?;
        if conn.unread == unread
            || conn
                .last_badge
                .is_some_and(|when| when.elapsed() < Duration::from_millis(350))
        {
            return Ok(());
        }
        conn.unread = unread;
        conn.last_badge = Some(Instant::now());
    }
    update_badge(window.app_handle());
    client::refresh(window.app_handle());
    Ok(())
}

// No lookups of other servers, network requests or new windows here. An accepted
// suggestion only pre-fills the local form. The user must still choose Connect.
#[tauri::command]
pub async fn server_switch(window: WebviewWindow, address: String) -> Reply<()> {
    let (id, source_origin) = source(&window)?;
    let dest = Destination::parse(&address)?;
    let client = window.state::<Client>();
    if !window.is_visible().unwrap_or(false) {
        return Err("Activate this server to switch.".into());
    }
    {
        let mut state = client.state();
        let conn = state.open.get_mut(&id).ok_or("No session.")?;
        if conn
            .last_switch
            .is_some_and(|when| when.elapsed() < Duration::from_secs(3))
        {
            return Ok(());
        }
        conn.last_switch = Some(Instant::now());
    }
    crate::navigation::suggest(&window, &source_origin, dest);
    Ok(())
}

#[tauri::command]
pub async fn server_notice(window: WebviewWindow, title: String, body: String) -> Reply<()> {
    if title.len() > 600 || body.len() > 2000 {
        return Err("Notification too long.".into());
    }
    let (id, _) = source(&window)?;
    let client = window.state::<Client>();
    let (name, previews) = {
        let mut state = client.state();
        let prefs = &state.store.data.preferences;
        if !prefs.notifications {
            return Ok(());
        }
        let previews = prefs.previews;
        let conn = state.open.get_mut(&id).ok_or("No matching server.")?;
        if conn
            .last_notice
            .is_some_and(|when| when.elapsed() < Duration::from_secs(2))
        {
            return Ok(());
        }
        conn.last_notice = Some(Instant::now());
        (clean(&conn.server.name, 40), previews)
    };
    let message = if previews {
        format!("{}\n{}", clean(&title, 80), clean(&body, 180))
    } else {
        "You have a new notification.".into()
    };
    window
        .notification()
        .builder()
        .title(format!("Haven · {name}"))
        .body(message)
        .show()
        .map_err(|_| "Notifications are unavailable.".into())
}

pub fn handle_window(app: &AppHandle, label: &str, event: &tauri::WindowEvent) {
    let client = app.state::<Client>();
    let id = client
        .state()
        .open
        .iter()
        .find(|(_, s)| s.label == label)
        .map(|(id, _)| *id);
    let Some(id) = id else {
        return;
    };
    match event {
        tauri::WindowEvent::Focused(true) => {
            client.state().active = Some(id);
        }
        tauri::WindowEvent::CloseRequested { api, .. } => {
            let hide = {
                let s = client.state();
                s.tray_ready && s.store.data.preferences.tray
            };
            if hide {
                api.prevent_close();
                if let Some(v) = app.get_webview_window(label) {
                    let _ = v.hide();
                }
            }
        }
        tauri::WindowEvent::Destroyed => {
            let last = {
                let mut state = client.state();
                state.open.remove(&id);
                if state.active == Some(id) {
                    state.active = state.open.keys().next().copied();
                }
                state.open.is_empty()
            };
            crate::navigation::discard(app, label);
            update_badge(app);
            client::refresh(app);
            if last {
                desktop::manager(app);
            }
        }
        _ => {}
    }
}
