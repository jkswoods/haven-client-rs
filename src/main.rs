#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod address;
mod client;
mod desktop;
mod downloads;
mod host;
mod navigation;
mod session;
mod shortcuts;
mod store;
mod updates;

use client::Client;
use tauri::{Manager, RunEvent};
use tauri_plugin_dialog::DialogExt;

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            desktop::manager(app)
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name("Haven Client")
                .build(),
        )
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            client::client_state,
            client::connect_server,
            client::rename_server,
            client::close_server,
            client::forget_server,
            client::save_preferences,
            client::quit_client,
            navigation::answer_navigation,
            session::server_notice,
            session::server_badge,
            session::server_switch,
            updates::check_update,
            host::start_host,
            host::stop_host,
        ])
        .on_window_event(desktop::on_event)
        .setup(|app| {
            let client = match Client::new(app.handle()) {
                Ok(client) => client,
                Err(message) => {
                    let handle = app.handle().clone();
                    app.dialog()
                        .message(message)
                        .title("Haven Client")
                        .show(move |_| handle.exit(1));
                    return Ok(());
                }
            };
            let config = client.state().store.data.clone();
            app.manage(client);
            desktop::setup(app.handle())?;
            if config.preferences.restore {
                if let Some(server) = config.servers.first() {
                    let origin = server.origin.clone();
                    let handle = app.handle().clone();
                    tauri::async_runtime::spawn(async move {
                        if client::connect(&handle, &origin, true, false, false)
                            .await
                            .is_err()
                        {
                            if let Some(w) = handle.get_webview_window(client::MANAGER) {
                                let _ = w.eval("window.dispatchEvent(new Event('restore-failed'))");
                            }
                        }
                    });
                }
            }
            if config.preferences.auto_update && updates::configured() {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = updates::check(handle).await;
                });
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Couldn’t initialize Haven Client");
    app.run(|app, event| match event {
        RunEvent::Exit => {
            if let Some(client) = app.try_state::<Client>() {
                host::stop(&client);
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => desktop::manager(app),
        _ => {}
    });
}
