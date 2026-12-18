use crate::{
    client::{Client, MANAGER},
    session,
};
use tauri::{
    menu::{MenuBuilder, MenuItem, SubmenuBuilder},
    tray::{MouseButton, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

pub fn reveal(window: &WebviewWindow) {
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

pub fn manager(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MANAGER) {
        reveal(&window);
    }
}

pub fn command(app: &AppHandle, id: &str) {
    match id {
        "manager" => manager(app),
        "settings" => {
            manager(app);
            if let Some(window) = app.get_webview_window(MANAGER) {
                let _ = window.eval("window.dispatchEvent(new Event('open-settings'))");
            }
        }
        "active" => {
            if let Some(window) = session::active(app) {
                reveal(&window);
            } else {
                manager(app);
            }
        }
        "reload" => {
            if let Some(window) = app
                .webview_windows()
                .values()
                .find(|v| v.is_focused().unwrap_or_default())
            {
                let _ = window.reload();
            }
        }
        "mute" | "deafen" => {
            if let Some(window) = session::active(app) {
                let key = if id == "mute" {
                    "voice-mute-btn"
                } else {
                    "voice-deafen-btn"
                };
                let _ = window.eval(format!(
                    "if(window.app?.voice?.inVoice) document.getElementById('{key}')?.click()"
                ));
            }
        }
        "quit" => app.exit(0),
        _ => {}
    }
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let items = MenuBuilder::new(app)
        .text("manager", "Manage servers")
        .text("active", "Show last server")
        .separator()
        .text("mute", "Toggle microphone")
        .text("deafen", "Toggle deafen")
        .separator()
        .text("settings", "Settings")
        .text("quit", "Quit Haven Client")
        .build()?;
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?;
    TrayIconBuilder::with_id("haven-client")
        .tooltip("Haven Client")
        .icon(icon)
        .menu(&items)
        .show_menu_on_left_click(true)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } = event
            {
                manager(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn menus(app: &AppHandle) -> tauri::Result<()> {
    let entry =
        |id: &str, title: &str, key: &str| MenuItem::with_id(app, id, title, true, Some(key));
    let client = SubmenuBuilder::new(app, "Haven Client")
        .about(None)
        .separator()
        .item(&entry("settings", "Settings…", "CmdOrCtrl+,")?)
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;
    let edit = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let view = SubmenuBuilder::new(app, "Window")
        .item(&entry("manager", "Manage servers", "CmdOrCtrl+Shift+H")?)
        .item(&entry("active", "Show last server", "CmdOrCtrl+Shift+L")?)
        .separator()
        .item(&entry("reload", "Reload window", "CmdOrCtrl+R")?)
        .minimize()
        .fullscreen()
        .close_window()
        .build()?;
    let voice = SubmenuBuilder::new(app, "Voice")
        .text("mute", "Toggle microphone")
        .text("deafen", "Toggle deafen")
        .build()?;
    app.set_menu(
        MenuBuilder::new(app)
            .items(&[&client, &edit, &view, &voice])
            .build()?,
    )?;
    app.on_menu_event(|app, event| command(app, event.id().as_ref()));
    Ok(())
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let client = app.state::<Client>();
    let prefs = client.state().store.data.preferences.clone();
    menus(app)?;
    let tray_ready = tray(app).is_ok();
    let keys_ready = prefs.shortcuts && crate::shortcuts::apply(app, &prefs).is_ok();
    {
        let mut state = client.state();
        state.tray_ready = tray_ready;
        state.keys_ready = keys_ready;
    }
    let manager = WebviewWindowBuilder::new(app, MANAGER, WebviewUrl::App("index.html".into()))
        .title("Haven Client")
        .inner_size(1080., 720.)
        .min_inner_size(680., 490.)
        .background_color(tauri::window::Color(19, 28, 41, 255))
        .center()
        .visible(false)
        .disable_drag_drop_handler()
        .on_navigation(|url| {
            matches!(
                (url.scheme(), url.host_str()),
                ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
            ) && matches!(url.path(), "/" | "/index.html")
        })
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .build()?;
    reveal(&manager);
    Ok(())
}

pub fn on_event(window: &tauri::Window, event: &WindowEvent) {
    let app = window.app_handle();
    let Some(client) = app.try_state::<Client>() else {
        return;
    };
    if window.label() == MANAGER {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let hide = {
                let s = client.state();
                (s.tray_ready && s.store.data.preferences.tray) || !s.open.is_empty()
            };
            if hide || crate::host::status(&client).is_some() && client.state().tray_ready {
                let _ = window.hide();
            } else {
                app.exit(0);
            }
        }
    } else {
        session::handle_window(app, window.label(), event);
    }
}
