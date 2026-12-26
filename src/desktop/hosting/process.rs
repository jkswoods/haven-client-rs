//! Explicit local hosting. No shell, package installation, process discovery
//! or port-based termination. The client owns one child and its stdin pipe.
use super::*;
use std::{
    env, fs,
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

#[derive(Clone, PartialEq)]
pub(super) struct Installation {
    pub dir: PathBuf,
    pub version: String,
    pub node: PathBuf,
    entry: String,
    manifest: String,
}

fn program() -> Option<PathBuf> {
    let name = if cfg!(windows) { "node.exe" } else { "node" };
    let path = env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<_> = env::split_paths(&path).collect();
    dirs.retain(|p| p.is_absolute());
    #[cfg(target_os = "macos")]
    dirs.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    #[cfg(windows)]
    if let Some(base) = env::var_os("ProgramFiles") {
        dirs.push(PathBuf::from(base).join("nodejs"));
    }
    dirs.iter()
        .map(|p| p.join(name))
        .find(|file| file.is_file())
        .and_then(|file| file.canonicalize().ok())
}
fn regular(path: &Path, max: u64) -> Result<Vec<u8>, &'static str> {
    use std::io::Read;
    let meta = fs::symlink_metadata(path)
        .map_err(|_| "Select the folder containing package.json and server.js.")?;
    if !meta.is_file() || meta.len() > max {
        return Err("Check the Haven server files in this folder.");
    }
    let mut bytes = Vec::new();
    let n = fs::File::open(path)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(|_| "Cannot read this installation.")?;
    if n as u64 > max {
        return Err("Unexpectedly large server files.");
    }
    Ok(bytes)
}

fn inspect(dir: &Path, node: &Path) -> Result<Installation, &'static str> {
    let dir = dir
        .canonicalize()
        .map_err(|_| "Cannot open the server folder.")?;
    if !dir.is_dir() || !node.is_absolute() || !node.is_file() || node.starts_with(&dir) {
        return Err("Choose a Haven server and use an independent system installation of Node.js.");
    }
    let manifest = regular(&dir.join("package.json"), 256 * 1024)?;
    let raw = manifest
        .strip_prefix(&[0xef, 0xbb, 0xbf])
        .unwrap_or(&manifest);
    let data: serde_json::Value =
        serde_json::from_slice(raw).map_err(|_| "Cannot read the Haven server manifest.")?;
    let version = s(&data, "version");
    if data["name"] != "haven"
        || data["main"] != "server.js"
        || semver::Version::parse(version).is_err()
    {
        return Err("This folder does not identify a Haven server.");
    }
    let entry = regular(&dir.join("server.js"), 16 * 1024 * 1024)?;
    if !String::from_utf8_lossy(&entry).contains("process.env.HOST") {
        return Err("Choose a Haven version with a configurable listen address.");
    }
    if !dir.join("node_modules").is_dir() {
        return Err("Finish installing the server dependencies before starting it here.");
    }
    Ok(Installation {
        dir,
        version: version.into(),
        node: node.to_owned(),
        entry: crate::dm::digest(&entry),
        manifest: crate::dm::digest(&manifest),
    })
}

pub(super) fn find(folder: Option<PathBuf>) -> Result<Installation, &'static str> {
    let node = program()
        .ok_or("Install the Node.js version required by your Haven server, then try again.")?;
    if let Some(dir) = folder {
        return inspect(&dir, &node);
    }
    let mut places = vec![];
    if let Some(home) = env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        for sub in ["Haven", "Documents/Haven", "Desktop/Haven"] {
            places.push(home.join(sub));
        }
    }
    #[cfg(windows)]
    for (key, sub) in [
        ("APPDATA", "HavenServer"),
        ("APPDATA", "Haven"),
        ("LOCALAPPDATA", "Programs/HavenServer"),
        ("LOCALAPPDATA", "Programs/haven-server"),
    ] {
        if let Some(base) = env::var_os(key) {
            places.push(PathBuf::from(base).join(sub));
        }
    }
    places
        .iter()
        .find_map(|dir| inspect(dir, &node).ok())
        .ok_or("No installed server found in the usual folders. Choose your Haven folder.")
}

// On Windows a child has no portable SIGTERM API. Closing our pipe also
// works on app exit. Invoke Haven's own graceful shutdown handler in Node.
const RUN: &str = r#"
process.argv[1] = require('node:path').resolve('server.js');
const stop = () => {
    if (process.listenerCount('SIGTERM')) process.emit('SIGTERM', 'SIGTERM');
    else process.exit(0);
};
process.stdin.once('end', stop);
process.stdin.resume();
require('./server.js');
"#;

fn command(install: &Installation, port: u16) -> Command {
    let mut cmd = Command::new(&install.node);
    cmd.current_dir(&install.dir)
        .arg("-e")
        .arg(RUN)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env_clear();
    for key in [
        "PATH",
        "HOME",
        "USERPROFILE",
        "SystemRoot",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
        "TMPDIR",
        "LANG",
    ] {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd.env("HOST", "127.0.0.1").env("PORT", port.to_string());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

pub(super) fn run(
    install: Installation,
    port: u16,
    stop: Receiver<()>,
    state: impl FnMut(Status),
) -> Result<(), &'static str> {
    supervise(&install, port, stop, state, command(&install, port))
}

// A listening port alone might be an HTTPS-only service or another program.
// Never pass credentials, follow redirects or send this probe through a proxy.
fn healthy(addr: SocketAddr) -> bool {
    let client = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_millis(800)))
        .build()
        .new_agent();
    let Ok(mut reply) = client.get(format!("http://{addr}/api/health")).call() else {
        return false;
    };
    if !reply.status().is_success() {
        return false;
    }
    let result = reply
        .body_mut()
        .with_config()
        .limit(16 * 1024)
        .read_json::<serde_json::Value>();
    result.is_ok_and(|v| v["status"] == "online" && v["name"].is_string())
}

fn supervise(
    install: &Installation,
    port: u16,
    stop: Receiver<()>,
    mut state: impl FnMut(Status),
    mut command: Command,
) -> Result<(), &'static str> {
    if port < 1024 {
        return Err("Choose a port between 1024 and 65535.");
    }
    if &inspect(&install.dir, &install.node)? != install {
        return Err("The installation changed. Select the folder again before starting.");
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let probe = TcpListener::bind(addr).map_err(|_| {
        "This port is unavailable. Choose a different port. Other processes were left alone."
    })?;
    drop(probe);
    let mut child = command
        .spawn()
        .map_err(|_| "Node.js could not start the server.")?;
    let started = Instant::now();
    let mut stopping = None;
    let mut ready = false;
    let mut slow = false;
    let mut attempts = 0;
    loop {
        match child.try_wait() {
            Ok(Some(_)) if stopping.is_some() => return Ok(()),
            Ok(Some(_)) => {
                return Err(
                    "The server exited. Check your server configuration and Node.js version.",
                )
            }
            Err(_) => return Err("Cannot read the status of this server process."),
            _ => {}
        }
        if let Some(at) = stopping {
            if Instant::now().duration_since(at) > Duration::from_secs(15) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The server did not finish shutting down within 15 seconds. Its process was stopped.");
            }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        if !ready {
            if TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_ok() {
                attempts += 1;
                if healthy(addr) {
                    ready = true;
                    state(Status::Ready);
                } else if attempts >= 3 {
                    ready = true;
                    state(Status::Unverified);
                }
            } else if !slow && started.elapsed() > Duration::from_secs(60) {
                slow = true;
                state(Status::Slow);
            }
        }
        if !matches!(
            stop.recv_timeout(Duration::from_millis(if ready || slow { 750 } else { 200 })),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            child.stdin.take();
            stopping = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn fixture() -> Scratch {
        let path = env::temp_dir().join(format!(
            "haven-host-{}-{}",
            std::process::id(),
            crate::SessionId::default().0
        ));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join("node_modules")).unwrap();
        fs::write(
            path.join("package.json"),
            "\u{feff}{\"version\":\"4.33.0\",\"name\":\"haven\",\"main\":\"server.js\"}",
        )
        .unwrap();
        fs::write(path.join("server.js"),"const server=require('node:net').createServer(s=>s.end());server.listen(+process.env.PORT,process.env.HOST);process.on('SIGTERM',()=>server.close(()=>process.exit(0)));").unwrap();
        Scratch(path)
    }
    #[test]
    fn bom_manifest_and_changed_entry_are_checked_before_launch() {
        let dir = fixture();
        let node = env::current_exe().unwrap();
        let item = inspect(&dir.0, &node).unwrap();
        assert_eq!(item.version, "4.33.0");
        let cmd = command(&item, 3010);
        assert_eq!(cmd.get_program(), node);
        assert_eq!(cmd.get_current_dir(), Some(item.dir.as_path()));
        assert!(cmd
            .get_envs()
            .any(|(key, value)| key == "HOST" && value == Some("127.0.0.1".as_ref())));
        assert!(cmd
            .get_envs()
            .all(|(key, _)| key != "NODE_OPTIONS" && key != "NODE_PATH"));
        fs::write(dir.0.join("server.js"), "// changed process.env.HOST").unwrap();
        let (_, rx) = mpsc::channel();
        assert!(run(item, 3010, rx, |_| {}).unwrap_err().contains("changed"));
        fs::write(
            dir.0.join("package.json"),
            r#"{"name":"another","main":"server.js","version":"1.0.0"}"#,
        )
        .unwrap();
        assert!(inspect(&dir.0, &node).is_err());
    }
    #[test]
    #[ignore = "needs a trusted system Node.js and disposable loopback listener"]
    fn local_server_lifecycle_owns_only_its_own_child() {
        let dir = fixture();
        let install = find(Some(dir.0.clone())).unwrap();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        let (tx, rx) = mpsc::channel();
        let (events, ready) = mpsc::channel();
        let second = install.clone();
        let worker = std::thread::spawn(move || {
            run(install, port, rx, |status| events.send(status).unwrap())
        });
        assert!(matches!(
            ready.recv_timeout(Duration::from_secs(10)),
            Ok(Status::Unverified)
        ));
        let (_, other) = mpsc::channel();
        assert!(run(second, port, other, |_| {})
            .unwrap_err()
            .contains("port"));
        assert!(TcpStream::connect_timeout(&address, Duration::from_secs(2)).is_ok());
        tx.send(()).unwrap();
        worker.join().unwrap().unwrap();
        assert!(TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_err());
    }

    #[test]
    #[ignore = "requires dev.py fixture hosting and a clean disposable Haven installation"]
    fn installed_haven_lifecycle() {
        assert_eq!(env::var("HAVEN_TEST_EPHEMERAL_SERVER").as_deref(), Ok("1"));
        let root = PathBuf::from(env::var_os("HAVEN_TEST_HOSTING").expect("test server folder"));
        assert!(root.is_absolute() && !root.join(".env").exists());
        let install = find(Some(root)).unwrap();
        assert_eq!(install.version, "4.33.0");
        let data = fixture();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let mut cmd = command(&install, port);
        cmd.arg("--require")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/fixtures/local-only.cjs"))
            .env("NODE_ENV", "test")
            .env("HAVEN_DATA_DIR", data.0.join("server"))
            .env("FORCE_HTTP", "true")
            .env("STUN_URLS", ",")
            .env("UNICODE_EMOJI_AUTO_UPDATE", "false")
            .env("HAVEN_EXTERNAL_STORAGE", "false")
            .env("HAVEN_DISK_RESERVE_MB", "0");
        let (tx, rx) = mpsc::channel();
        let (events, ready) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            supervise(
                &install,
                port,
                rx,
                |status| {
                    let _ = events.send(status);
                },
                cmd,
            )
        });
        let online = matches!(
            ready.recv_timeout(Duration::from_secs(35)),
            Ok(Status::Ready)
        ) && healthy(addr);
        let db = data.0.join("server/haven.db").is_file();
        let _ = tx.send(());
        worker.join().unwrap().unwrap();
        assert!(online && db);
        assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_err());
    }
}
