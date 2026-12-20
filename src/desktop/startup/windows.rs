//! Unpackaged Win32 applications register for the current user only.
//! Keep the command and value name in sync with packaging/windows.iss.
use super::{State, Status, ARG, FOREIGN};
use std::{path::Path, ptr};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS,
            ERROR_UNSUPPORTED_TYPE,
        },
        System::Registry::{
            RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
            RRF_NOEXPAND, RRF_RT_REG_SZ,
        },
    },
};

const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: *const u16 = w!("Haven Native");
const MAX_COMMAND: usize = 260;
const LOCATION: &str = "Move Haven to a shorter, permanent path and try again.";
const ACCESS: &str =
    "Windows couldn’t access the startup entry. Check your permissions and try again.";

fn command(exe: &Path) -> Result<String, &'static str> {
    let path = exe.to_str().ok_or(LOCATION)?;
    let path = if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
    };
    if !Path::new(&path).is_absolute() || path.contains('"') || path.chars().any(char::is_control) {
        return Err(LOCATION);
    }
    let value = format!("\"{path}\" {ARG}");
    if value.encode_utf16().count() >= MAX_COMMAND {
        return Err(LOCATION);
    }
    Ok(value)
}

struct Entry {
    // Both keys are NUL-terminated UTF-16 strings that outlive the calls.
    key: *const u16,
    value: String,
}

impl Entry {
    fn current() -> Result<Self, &'static str> {
        Ok(Self {
            key: RUN,
            value: command(&std::env::current_exe().map_err(|_| LOCATION)?)?,
        })
    }

    fn status(&self) -> State {
        let mut buf = [0u16; MAX_COMMAND + 1];
        let mut bytes = std::mem::size_of_val(&buf) as u32;
        // SAFETY: Registry reads at most the supplied size in bytes. Do not
        // expand environment variables or accept non-string values.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                self.key,
                NAME,
                RRF_RT_REG_SZ | RRF_NOEXPAND,
                ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        match code {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => return Ok(Status::Off),
            ERROR_UNSUPPORTED_TYPE | ERROR_MORE_DATA => return Err(FOREIGN),
            ERROR_SUCCESS => {}
            _ => return Err(ACCESS),
        }
        let value = String::from_utf16(&buf[..(bytes as usize / 2)]).map_err(|_| FOREIGN)?;
        let value = value.strip_suffix('\0').ok_or(FOREIGN)?;
        if value.eq_ignore_ascii_case(&self.value) {
            return Ok(Status::On);
        }
        // Another Haven build may have been moved or replaced. Only offer to
        // switch if this is a single, quoted executable with our exact flag.
        let path = value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix(&format!("\" {ARG}")))
            .ok_or(FOREIGN)?;
        if command(Path::new(path)).as_deref() == Ok(value)
            && path.to_ascii_lowercase().ends_with(".exe")
        {
            Ok(Status::OtherCopy)
        } else {
            Err(FOREIGN)
        }
    }

    fn set(&self, enable: bool) -> Result<(), &'static str> {
        let before = self.status()?;
        if (enable && before == Status::On) || (!enable && before == Status::Off) {
            return Ok(());
        }
        let code = if enable {
            let value: Vec<_> = self.value.encode_utf16().chain([0]).collect();
            // SAFETY: All names are NUL-terminated. REG_SZ includes the final
            // NUL and the value is kept alive through this synchronous call.
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    self.key,
                    NAME,
                    REG_SZ,
                    value.as_ptr().cast(),
                    std::mem::size_of_val(value.as_slice()) as u32,
                )
            }
        } else {
            // SAFETY: Delete only our named value, never the shared key.
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, self.key, NAME) }
        };
        if code == ERROR_SUCCESS || (!enable && code == ERROR_FILE_NOT_FOUND) {
            Ok(())
        } else {
            Err(ACCESS)
        }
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
    use windows_sys::Win32::System::Registry::RegDeleteKeyW;

    #[test]
    fn windows_login_command_quotes_paths_and_checks_utf16_limits() {
        assert_eq!(
            command(Path::new(r"\\?\C:\Häven Native\haven-native.exe")).unwrap(),
            r#""C:\Häven Native\haven-native.exe" --start-at-login"#
        );
        assert_eq!(
            command(Path::new(r"\\?\UNC\server\apps\haven.exe")).unwrap(),
            r#""\\server\apps\haven.exe" --start-at-login"#
        );
        for bad in ["relative.exe", "C:\\bad\"quotes.exe", "C:\\bad\n.exe"] {
            assert_eq!(command(Path::new(bad)), Err(LOCATION));
        }
        assert_eq!(
            command(Path::new(&format!(r"C:\{}.exe", "🌻".repeat(120)))),
            Err(LOCATION)
        );
    }

    #[test]
    fn round_trip_in_a_disposable_non_startup_registry_key() {
        let key: Vec<_> = format!(r"Software\HavenNativeLoginTest-{}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        let entry = |path: &str| Entry {
            key: key.as_ptr(),
            value: command(Path::new(path)).unwrap(),
        };
        let a = entry(r"C:\Häven Native\haven-native.exe");
        let b = entry(r"C:\Portable\Haven-Native-Windows-x64.exe");
        assert_eq!(a.status(), Ok(Status::Off));
        a.set(true).unwrap();
        assert_eq!(a.status(), Ok(Status::On));
        assert_eq!(b.status(), Ok(Status::OtherCopy));
        b.set(true).unwrap();
        assert_eq!(b.status(), Ok(Status::On));
        b.set(false).unwrap();
        assert_eq!(a.status(), Ok(Status::Off));

        let other = Entry {
            key: key.as_ptr(),
            value: r#""C:\Other\app.exe" --unrelated"#.to_owned(),
        };
        other.set(true).unwrap();
        assert_eq!(a.set(false), Err(FOREIGN));
        assert_eq!(b.set(true), Err(FOREIGN));
        assert_eq!(other.status(), Ok(Status::On));
        other.set(false).unwrap();
        // SAFETY: Only remove this isolated test key. No Run key is used.
        assert_eq!(
            unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, key.as_ptr()) },
            ERROR_SUCCESS
        );
    }
}
