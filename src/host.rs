//! Explicit, local-only launch of a separately installed Haven server.
//! No remote webview can supply a path, program, arguments or environment.
use crate::{
    address::{self, Destination},
    client::{manager_only, Client, Reply},
};
use std::{
    fs,
    net::{Ipv4Addr, TcpListener},
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};
use tauri::{Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

pub struct LocalHost {
    child: Child,
    origin: String,
}

impl Drop for LocalHost {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        #[cfg(unix)]
        {
            // The child is still owned and has not been reaped. Give Haven time to close its database.
            unsafe {
                libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM);
            }
            for _ in 0..30 {
                if self.child.try_wait().ok().flatten().is_some() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn status(client: &Client) -> Option<String> {
    let mut guard = client.host.lock().ok()?;
    if let Some(host) = guard.as_mut() {
        if host.child.try_wait().ok()?.is_none() {
            return Some(host.origin.clone());
        }
        *guard = None;
    }
    None
}

pub fn stop(client: &Client) {
    if let Ok(mut handle) = client.host.lock() {
        drop(handle.take());
    }
}

fn validate(dir: &Path) -> Reply<()> {
    let missing =
        "Select a trusted Haven installation with server.js and installed Node dependencies.";
    let pkg = dir.join("package.json");
    if !dir.join("server.js").is_file()
        || !dir.join("node_modules").is_dir()
        || !dir.join("src/paths.js").is_file()
        || !dir.join("public/app.html").is_file()
        || fs::metadata(&pkg).map_err(|_| missing)?.len() > 512 * 1024
    {
        return Err(missing.into());
    }
    let metadata = fs::read_to_string(pkg).map_err(|_| missing)?;
    let value: serde_json::Value =
        serde_json::from_str(metadata.trim_start_matches('\u{feff}')).map_err(|_| missing)?;
    if value["name"] != "haven" {
        return Err(missing.into());
    }
    // Require a release that understands the data directory and network
    // overrides before offering to run it. This is not a code trust check.
    let paths = fs::read_to_string(dir.join("src/paths.js")).map_err(|_| missing)?;
    let main = fs::read_to_string(dir.join("server.js")).map_err(|_| missing)?;
    if !paths.contains("process.env.HAVEN_DATA_DIR")
        || ![
            "process.env.HOST",
            "process.env.PORT",
            "process.env.FORCE_HTTP",
        ]
        .iter()
        .all(|s| main.contains(s))
    {
        return Err("This installation doesn’t support isolated local hosting. Start it separately and connect to its address.".into());
    }
    // Some server versions move legacy data out of the installation at startup.
    for entry in [
        ".env",
        "haven.db",
        "haven.db-shm",
        "haven.db-wal",
        "certs",
        "uploads",
        "deleted-attachments",
    ] {
        let target = dir.join(entry);
        if target.is_file()
            || target.is_symlink()
            || (target.is_dir()
                && fs::read_dir(target)
                    .map_err(|_| missing)?
                    .any(|f| f.map(|f| f.file_name() != ".gitkeep").unwrap_or(true)))
        {
            return Err("This folder contains existing server data. Choose a clean installation or start your server separately and connect to it.".into());
        }
    }
    Ok(())
}

fn launch(dir: &Path, data: &Path, port: u16) -> Reply<LocalHost> {
    validate(dir)?;
    if port < 1024 {
        return Err("Choose a port between 1024 and 65535.".into());
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .map_err(|_| "That port is already in use.")?;
    let origin = format!("http://127.0.0.1:{port}");
    let destination = Destination::parse(&origin)?;
    // Use absolute paths only. Never search the selected server directory for Node.
    let path = std::env::var_os("PATH").unwrap_or_default();
    let candidates = std::env::split_paths(&path).filter(|p| p.is_absolute());
    #[cfg(target_os = "macos")]
    let candidates = candidates.chain(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    let executable = if cfg!(windows) { "node.exe" } else { "node" };
    let mut executables = candidates
        .map(|p| p.join(executable))
        .filter(|p| p.is_file());
    drop(listener);
    let child = executables
        .find_map(|node| {
            let mut cmd = Command::new(node);
            cmd.current_dir(dir)
                .arg("server.js")
                .env_clear()
                .env("HOST", "127.0.0.1")
                .env("PORT", port.to_string())
                .env("FORCE_HTTP", "true")
                .env("HAVEN_DATA_DIR", data)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            for key in [
                "PATH",
                "HOME",
                "TEMP",
                "TMP",
                "TMPDIR",
                "USERPROFILE",
                "APPDATA",
                "LOCALAPPDATA",
                "SystemRoot",
                "WINDIR",
                "LANG",
            ] {
                if let Some(value) = std::env::var_os(key) {
                    cmd.env(key, value);
                }
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            cmd.spawn().ok()
        })
        .ok_or("Couldn’t start Node.js. Install a Node version supported by your server.")?;
    let mut host = LocalHost { child, origin };
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(250));
        if host
            .child
            .try_wait()
            .map_err(|_| "Couldn’t check the server process.")?
            .is_some()
        {
            return Err("The server stopped during startup. Check its Node version and installed dependencies.".into());
        }
        if address::probe(&destination).is_ok() {
            return Ok(host);
        }
    }
    Err("The local Haven server didn’t become ready.".into())
}

#[tauri::command]
pub async fn start_host(window: WebviewWindow, port: u16) -> Reply<Option<String>> {
    manager_only(&window)?;
    let client = window.state::<Client>();
    let _guard = client.change()?;
    if let Some(origin) = status(&client) {
        return Ok(Some(origin));
    }
    let app = window.app_handle().clone();
    let data = app
        .path()
        .app_local_data_dir()
        .map_err(|_| "Local storage is unavailable.")?
        .join("local-server");
    let parent = window.clone();
    let host = tauri::async_runtime::spawn_blocking(move || {
        let Some(selected) = app.dialog().file().set_parent(&parent).set_title("Choose an installed Haven server").blocking_pick_folder()
            else { return Ok(None); };
        let dir = selected.into_path().map_err(|_|"A local folder is required.")?;
        validate(&dir)?;
        let prompt = format!("Run server.js from this folder?\n\n{}\n\nOnly choose code you trust. It runs with your user permissions. Haven Client requests a loopback listener on port {port} with separate local data.",dir.display());
        if !app.dialog().message(prompt).parent(&parent).title("Start local Haven").buttons(
            MessageDialogButtons::OkCancelCustom("Run server".into(),"Cancel".into())).blocking_show() {
            return Ok(None);
        }
        launch(&dir,&data,port).map(Some)
    }).await.map_err(|_|"Couldn’t launch the local server.")??;
    let origin = host.as_ref().map(|h| h.origin.clone());
    *client.host.lock().map_err(|_| "Local host is busy.")? = host;
    Ok(origin)
}

#[tauri::command]
pub async fn stop_host(window: WebviewWindow) -> Reply<()> {
    manager_only(&window)?;
    let client = window.state::<Client>();
    let _guard = client.change()?;
    let child = client
        .host
        .lock()
        .map_err(|_| "Local host is busy.")?
        .take();
    tauri::async_runtime::spawn_blocking(move || drop(child))
        .await
        .map_err(|_| "Couldn’t stop the local server.")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn host_requires_isolation_support_and_rejects_old_data() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        for folder in ["public", "src", "node_modules"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        fs::write(root.join("package.json"), br#"{"name":"haven"}"#).unwrap();
        fs::write(root.join("src/paths.js"), "process.env.HAVEN_DATA_DIR").unwrap();
        fs::write(root.join("public/app.html"), "").unwrap();
        fs::write(root.join("server.js"), "").unwrap();
        assert!(validate(&root).is_err());
        fs::write(
            root.join("server.js"),
            "process.env.HOST; process.env.PORT; process.env.FORCE_HTTP",
        )
        .unwrap();
        assert!(validate(&root).is_ok());
        assert!(launch(&root, &root.join("data"), 80).is_err());
        fs::write(root.join(".env"), "").unwrap();
        assert!(validate(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "Requires HAVEN_TEST_INSTALL pointing at a trusted clean Haven installation with Node dependencies"]
    fn launch_and_stop_local_haven() {
        let path = std::env::var_os("HAVEN_TEST_INSTALL").expect("Set HAVEN_TEST_INSTALL");
        let data = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let addr = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap();
        let server = launch(Path::new(&path), &data, addr.port()).unwrap();
        assert!(data.join("haven.db").is_file());
        assert_eq!(server.origin, format!("http://{addr}"));
        drop(server);
        assert!(std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_err());
        fs::remove_dir_all(data).unwrap();
    }
}
