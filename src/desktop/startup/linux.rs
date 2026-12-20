//! Per-user XDG autostart, for installed and standalone builds.
use super::{State, Status, ARG, FOREIGN};
use std::{
    fs,
    io::{ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

const MARKER: &str = "X-Haven-Native-Autostart=true";
const ACCESS: &str = "Can’t access your autostart folder. Check its permissions and try again.";
const LOCATION: &str = "Move Haven to a permanent folder with a supported name and try again.";

fn command(exe: &Path) -> Result<String, &'static str> {
    let path = exe
        .to_str()
        .filter(|s| exe.is_absolute() && !s.contains('='))
        .ok_or(LOCATION)?;
    // Exec uses desktop string escaping followed by argument quoting. No shell.
    // GIO checks argv[0] for existence before converting %% to %. Only for
    // that case, let env exec the absolute path as an argument after expansion.
    let mut line = String::from(if path.contains('%') {
        "Exec=/usr/bin/env -- \""
    } else {
        "Exec=\""
    });
    for ch in path.chars() {
        match ch {
            '\\' => line.push_str(r"\\\\"),
            '"' | '$' | '\u{60}' => {
                line.push_str(r"\\");
                line.push(ch);
            }
            '%' => line.push_str("%%"),
            c if c.is_control() => return Err(LOCATION),
            c => line.push(c),
        }
    }
    Ok(format!("{line}\" {ARG}"))
}

struct Entry {
    file: PathBuf,
    exec: String,
}
impl Entry {
    fn current() -> Result<Self, &'static str> {
        let dirs = directories::BaseDirs::new().ok_or(ACCESS)?;
        Ok(Self {
            file: dirs
                .config_dir()
                .join("autostart/org.havenclient.native.desktop"),
            exec: command(&std::env::current_exe().map_err(|_| LOCATION)?)?,
        })
    }

    fn contents(&self) -> Result<Option<String>, &'static str> {
        match fs::symlink_metadata(&self.file) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(ACCESS),
            Ok(m) if !m.is_file() || m.len() > 65536 => return Err(FOREIGN),
            Ok(_) => {}
        }
        let data = fs::read_to_string(&self.file).map_err(|_| ACCESS)?;
        let mut lines = data.lines();
        if lines.next() != Some("[Desktop Entry]") {
            return Err(FOREIGN);
        }
        let mut header = lines.take_while(|s| !s.starts_with('['));
        let mut commands = header.clone().filter(|s| s.starts_with("Exec="));
        let Some(exec) = commands.next() else {
            return Err(FOREIGN);
        };
        if !header.any(|s| s == MARKER)
            || commands.next().is_some()
            || !(exec.starts_with("Exec=\"/") || exec.starts_with("Exec=/usr/bin/env -- \"/"))
            || !exec.ends_with(&format!("\" {ARG}"))
        {
            return Err(FOREIGN);
        }
        Ok(Some(data))
    }

    fn status(&self) -> State {
        let Some(data) = self.contents()? else {
            return Ok(Status::Off);
        };
        let mut header = data.lines().skip(1).take_while(|s| !s.starts_with('['));
        if header
            .clone()
            .any(|s| matches!(s.trim(), "Hidden=true" | "X-GNOME-Autostart-enabled=false"))
        {
            Ok(Status::Off)
        } else if header.any(|s| s == self.exec) {
            Ok(Status::On)
        } else {
            Ok(Status::OtherCopy)
        }
    }

    fn set(&self, enable: bool) -> Result<(), &'static str> {
        let previous = self.contents()?;
        if !enable {
            return if previous.is_some() {
                fs::remove_file(&self.file).map_err(|_| ACCESS)
            } else {
                Ok(())
            };
        }

        let data = format!(
            "[Desktop Entry]\nType=Application\nName=Haven Native\n{}\nTerminal=false\nIcon=haven-native\n{MARKER}\n",
            self.exec
        );
        if previous.as_ref() == Some(&data) {
            return Ok(());
        }
        fs::create_dir_all(self.file.parent().ok_or(ACCESS)?).map_err(|_| ACCESS)?;
        // Only publish a complete entry. A temporary file lacks .desktop so a
        // concurrent login cannot launch it too.
        let temp = self
            .file
            .with_extension(format!("{}.tmp", std::process::id()));
        let mut staged = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)
            .map_err(|_| ACCESS)?;
        let result = (|| {
            staged.write_all(data.as_bytes()).map_err(|_| ACCESS)?;
            staged.sync_all().map_err(|_| ACCESS)?;
            if self.contents()? != previous {
                return Err("Your startup settings changed. Check them and try again.");
            }
            fs::rename(&temp, &self.file).map_err(|_| ACCESS)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

pub(super) fn read() -> State {
    Entry::current()?.status()
}
pub(super) fn set(enable: bool) -> Result<(), &'static str> {
    Entry::current()?.set(enable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let name = format!(
                "haven-login-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            );
            let dir = std::env::temp_dir().join(name);
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
        fn entry(&self, exe: &str) -> Entry {
            Entry {
                file: self.0.join("autostart/org.havenclient.native.desktop"),
                exec: command(&self.0.join(exe)).unwrap(),
            }
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn login_round_trip_respects_desktop_overrides_and_moves() {
        let dir = Scratch::new();
        let item = dir.entry("Haven Native");
        assert_eq!(item.status(), Ok(Status::Off));
        item.set(false).unwrap();
        assert!(!item.file.parent().unwrap().exists());
        item.set(true).unwrap();
        item.set(true).unwrap();
        assert_eq!(item.status(), Ok(Status::On));
        assert_eq!(
            fs::metadata(&item.file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        for disabled in ["Hidden=true", "X-GNOME-Autostart-enabled=false"] {
            let mut data = item.contents().unwrap().unwrap();
            data.push_str(disabled);
            fs::write(&item.file, data).unwrap();
            assert_eq!(item.status(), Ok(Status::Off));
            item.set(true).unwrap();
            assert_eq!(item.status(), Ok(Status::On));
        }
        let moved = dir.entry("new home/haven-native");
        assert_eq!(moved.status(), Ok(Status::OtherCopy));
        moved.set(true).unwrap();
        assert_eq!(moved.status(), Ok(Status::On));
        assert_eq!(item.status(), Ok(Status::OtherCopy));
        moved.set(false).unwrap();
        assert!(!moved.file.exists());
    }

    #[test]
    fn leave_unrelated_files_and_symlinks_untouched() {
        let dir = Scratch::new();
        let item = dir.entry("haven-native");
        item.set(true).unwrap();
        let target = dir.0.join("not-ours");
        fs::rename(&item.file, &target).unwrap();
        symlink(&target, &item.file).unwrap();
        assert_eq!(item.set(false), Err(FOREIGN));
        assert_eq!(item.set(true), Err(FOREIGN));
        assert!(item.file.is_symlink());
        fs::remove_file(&item.file).unwrap();
        for other in [
            "[Desktop Entry]\nExec=other\n",
            "[Desktop Entry]\nExec=other\nX-Haven-Native-Autostart=true\n",
        ] {
            fs::write(&item.file, other).unwrap();
            assert_eq!(item.set(true), Err(FOREIGN));
            assert_eq!(item.set(false), Err(FOREIGN));
            assert_eq!(fs::read_to_string(&item.file).unwrap(), other);
        }
    }

    #[test]
    fn desktop_exec_escaping() {
        for bad in ["relative", "/bad\nExec=x", "/bad\tname", "/a=b"] {
            assert_eq!(command(Path::new(bad)), Err(LOCATION));
        }
        assert_eq!(
            command(Path::new("/Häven 100% $\"a\\b\u{60}")).unwrap(),
            "Exec=/usr/bin/env -- \"/Häven 100%% \\\\$\\\\\"a\\\\\\\\b\\\\\u{60}\" --start-at-login"
        );
    }

    #[test]
    #[ignore = "requires desktop-file-utils and gio"]
    fn desktop_entry_launches_only_the_expected_local_program() {
        use std::{process::Command, thread, time::Duration};
        let dir = Scratch::new();
        'paths: for exe in ["Häven Native", "Häven 100% $HOME ' \u{60} \" \\ test"] {
            let path = dir.0.join(exe);
            let result = dir.0.join(format!("{exe}.result"));
            fs::write(
                &path,
                "#!/bin/sh\nprintf '%s %s' \"$#\" \"$1\" > \"$0.result\"\n",
            )
            .unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            let item = dir.entry(exe);
            item.set(true).unwrap();
            assert!(Command::new("desktop-file-validate")
                .arg(&item.file)
                .status()
                .unwrap()
                .success());
            assert!(Command::new("gio")
                .arg("launch")
                .arg(&item.file)
                .status()
                .unwrap()
                .success());
            for _ in 0..100 {
                if fs::read_to_string(&result).is_ok_and(|v| v == format!("1 {ARG}")) {
                    item.set(false).unwrap();
                    continue 'paths;
                }
                thread::sleep(Duration::from_millis(25));
            }
            panic!("The desktop did not launch {exe} with the expected single argument");
        }
    }
}
