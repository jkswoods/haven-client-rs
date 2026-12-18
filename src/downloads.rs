//! Let the webview handle authentication and bytes. The server can suggest a
//! name, never a folder, and cannot learn what was chosen in the native panel.
use crate::address::{clean, web_address};
use crate::client::{Client, Guard};
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};
use tauri::{webview::DownloadEvent, Manager, Webview};
use tauri_plugin_dialog::DialogExt;
use url::Url;

fn allowed(url: &Url, origin: &str) -> bool {
    (web_address(url) || url.scheme() == "blob") && url.origin().ascii_serialization() == origin
}

fn suggestion(path: &Path) -> String {
    const DEFAULT: &str = "attachment";
    let base = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(DEFAULT);
    let name = clean(base.rsplit(['/', '\\']).next().unwrap_or_default(), 160)
        .replace([':', '*', '?', '"', '<', '>', '|'], "_");
    let name = name.trim_matches([' ', '.']);
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    // Avoid special device names even when the saved file will be shared with Windows.
    if name.is_empty()
        || name.len() > 200
        || matches!(
            stem.as_str(),
            "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
        )
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
    {
        return DEFAULT.to_owned();
    }
    name.to_owned()
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn choose(title: &str, name: &str) -> Option<PathBuf> {
    // Wry needs its decision before the event returns. Use a native modal
    // panel directly so we never block waiting for an async main-thread callback.
    rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(name)
        .save_file()
}

#[cfg(target_os = "linux")]
fn choose(title: &str, name: &str) -> Option<PathBuf> {
    use gtk::{prelude::*, FileChooserAction, FileChooserDialog, ResponseType};
    if !gtk::is_initialized_main_thread() {
        return None;
    }
    let dialog = FileChooserDialog::with_buttons(
        Some(title),
        None::<&gtk::Window>,
        FileChooserAction::Save,
        &[
            ("Cancel", ResponseType::Cancel),
            ("Save", ResponseType::Accept),
        ],
    );
    dialog.set_current_name(name);
    dialog.set_local_only(true);
    let path = (dialog.run() == ResponseType::Accept)
        .then(|| dialog.filename())
        .flatten();
    dialog.close();
    path
}

pub fn handle(view: Webview, event: DownloadEvent<'_>, origin: &str) -> bool {
    let DownloadEvent::Requested { url, destination } = event else {
        return true;
    };
    if !allowed(&url, origin) {
        return false;
    }
    let client = view.state::<Client>();
    if client.prompt.swap(true, Ordering::AcqRel) {
        return false;
    }
    let _dialog = Guard(&client.prompt);
    let title = format!("Save attachment from {origin}");
    let Some(path) = choose(&title, &suggestion(destination)) else {
        return false;
    };
    if !path.is_absolute() {
        return false;
    }
    // WKDownload requires a new file. Do not pre-delete anything, even after a
    // positive overwrite prompt. Reject dangling symlinks too.
    if !matches!(path.symlink_metadata(), Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
        view.dialog().message("Choose a new file name and try the download again. Existing files are never replaced.").title("Can’t save attachment").show(|_| {});
        return false;
    }
    *destination = path;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricts_files_to_the_server_and_its_blobs() {
        let origin = "https://chat.example";
        for url in [
            "blob:https://chat.example/1234",
            "https://chat.example/uploads/x",
        ] {
            assert!(allowed(&Url::parse(url).unwrap(), origin));
        }
        for url in [
            "blob:https://other.example/1234",
            "file:///tmp/test",
            "data:text/html,test",
            "https://chat.example:8100/file",
            "https://chat.example.attacker.example/",
            "http://chat.example/file",
        ] {
            assert!(!allowed(&Url::parse(url).unwrap(), origin));
        }
    }
    #[test]
    fn no_paths_hidden_names_or_device_files() {
        for (value, expected) in [
            ("../../here/image.png", "image.png"),
            ("..\\nested\\clip.wav", "clip.wav"),
            (".config", "config"),
            ("AUX.txt", "attachment"),
            ("cOM1.exe", "attachment"),
            ("data:part.jpg", "data_part.jpg"),
            ("safe\u{202e}\n.pdf", "safe.pdf"),
            ("...", "attachment"),
        ] {
            assert_eq!(suggestion(Path::new(value)), expected);
        }
    }
}
