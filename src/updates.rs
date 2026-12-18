//! Nothing polls a remote service in a normal source build. A distributor must supply
//! both a public key and their own release repository at compile time.
use crate::client::{manager_only, Client, Guard, Reply};
use std::{sync::atomic::Ordering, time::Duration};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tauri_plugin_updater::UpdaterExt;
use url::Url;

fn channel(repo: &str, key: &str) -> Option<Url> {
    let (owner, project) = repo.split_once('/')?;
    if key.trim().is_empty()
        || [owner, project].iter().any(|p| {
            p.is_empty()
                || *p == "."
                || *p == ".."
                || !p
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        })
    {
        return None;
    }
    Url::parse(&format!(
        "https://github.com/{owner}/{project}/releases/latest/download/latest.json"
    ))
    .ok()
}

const KEY: Option<&str> = option_env!("HAVEN_UPDATER_PUBLIC_KEY");
fn endpoint() -> Option<Url> {
    channel(option_env!("HAVEN_RELEASE_REPOSITORY")?, KEY?)
}
pub fn configured() -> bool {
    endpoint().is_some()
}

pub async fn check(app: AppHandle) -> Reply<String> {
    let client = app.state::<Client>();
    if client.updating.swap(true, Ordering::AcqRel) {
        return Err("An update check is in progress.".into());
    }
    let _guard = Guard(&client.updating);
    let url = endpoint().ok_or("This build has no signed update channel.")?;
    let updater = app
        .updater_builder()
        .pubkey(KEY.unwrap_or_default().trim())
        .endpoints(vec![url])
        .map_err(|_| "Invalid update channel.")?
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "Couldn’t load the update channel.")?;
    let Some(update) = updater
        .check()
        .await
        .map_err(|_| "Couldn’t check for updates. Try again later.")?
    else {
        return Ok("Haven Client is up to date.".into());
    };
    let message = format!("Haven Client {} is available. Install the update and restart? Calls and active server sessions will close.",update.version);
    let handle = app.clone();
    let approved = tauri::async_runtime::spawn_blocking(move || {
        handle
            .dialog()
            .message(message)
            .title("Update Haven Client")
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Update and restart".into(),
                "Later".into(),
            ))
            .blocking_show()
    })
    .await
    .map_err(|_| "Couldn’t open the update prompt.")?;
    if !approved {
        return Ok("Update postponed.".into());
    }
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|_| "Update download, signature verification or installation failed.")?;
    app.restart()
}

#[tauri::command]
pub async fn check_update(window: WebviewWindow) -> Reply<String> {
    manager_only(&window)?;
    check(window.app_handle().clone()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn update_channel_requires_key_and_valid_path() {
        for path in [
            "user",
            "user/../repo",
            "user/repo?q",
            "/repo",
            "user/..",
            "user/repo/path",
        ] {
            assert!(channel(path, "public").is_none());
        }
        assert!(channel("owner/repo", "").is_none());
        let url = channel("owner/repo", "public").unwrap();
        assert_eq!(url.host_str(), Some("github.com"));
        assert_eq!(url.scheme(), "https");
    }
}
