//! Use the main bundle's system-managed Login Item. There is no helper
//! process, launch agent or separate file to keep in sync with app updates.
use super::{State, Status};
use objc2::{
    msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
};
use std::{path::Path, ptr};

#[link(name = "ServiceManagement", kind = "framework")]
extern "C" {}

const INSTALL: &str =
    "Move Haven Native.app to Applications and open it there to use Start at login.";
const UNAVAILABLE: &str = "Start at login requires macOS 13 or later.";
const ACCESS: &str = "macOS couldn’t update this login item. Check Login Items in System Settings.";

fn installed(exe: &Path) -> bool {
    let Some(app) = exe.ancestors().nth(3) else {
        return false;
    };
    app.extension().is_some_and(|ext| ext == "app")
        && exe.ends_with("Contents/MacOS/haven-native")
        && !app.starts_with("/Volumes/Haven Native")
        && !app
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation")
}

fn service() -> Result<Retained<AnyObject>, &'static str> {
    if !installed(&std::env::current_exe().map_err(|_| INSTALL)?) {
        return Err(INSTALL);
    }
    // Runtime lookup keeps the rest of the client usable before macOS 13.
    let class = AnyClass::get(c"SMAppService").ok_or(UNAVAILABLE)?;
    // SAFETY: +mainAppService is a class property returning an SMAppService.
    let service: Option<Retained<AnyObject>> = unsafe { msg_send![class, mainAppService] };
    service.ok_or(INSTALL)
}
fn status(code: isize) -> State {
    match code {
        0 => Ok(Status::Off),
        1 => Ok(Status::On),
        2 => Ok(Status::NeedsApproval),
        // A signed .app may return NotFound before its first registration.
        // The bundle check above is separate. Offer registration, but never
        // claim it is enabled until the OS reports Enabled.
        3 => Ok(Status::Unlisted),
        _ => Err(ACCESS),
    }
}
pub(super) fn read() -> State {
    let service = service()?;
    // SAFETY: SMAppService.status is an NSInteger (SMAppServiceStatus).
    status(unsafe { msg_send![&*service, status] })
}
pub(super) fn set(enable: bool) -> Result<(), &'static str> {
    let service = service()?;
    let mut cause: *mut AnyObject = ptr::null_mut();
    let error = &raw mut cause;
    // SAFETY: Both selectors return BOOL and take an autoreleasing NSError **.
    // The pointer is used only for the duration of this call.
    let success: bool = unsafe {
        if enable {
            msg_send![&*service, registerAndReturnError: error]
        } else {
            msg_send![&*service, unregisterAndReturnError: error]
        }
    };
    if success || (enable && matches!(read(), Ok(Status::On | Status::NeedsApproval))) {
        Ok(())
    } else {
        #[cfg(test)]
        if !cause.is_null() {
            // SAFETY: The returned NSError is valid in this autorelease pool.
            // Log only a numeric code, never user paths or system reports.
            let code: isize = unsafe { msg_send![cause, code] };
            eprintln!("Login item registration change failed (code {code}, enable={enable})");
        }
        Err(ACCESS)
    }
}
pub(super) fn open_settings() {
    if let Some(class) = AnyClass::get(c"SMAppService") {
        // SAFETY: +openSystemSettingsLoginItems is a void class method.
        unsafe {
            let _: () = msg_send![class, openSystemSettingsLoginItems];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_an_installed_bundle_and_respect_system_approval() {
        assert!(installed(Path::new(
            "/Applications/Haven Native.app/Contents/MacOS/haven-native"
        )));
        for path in [
            "/Users/example/target/release/haven-native",
            "/Volumes/Haven Native/Haven Native.app/Contents/MacOS/haven-native",
            "/private/var/folders/x/AppTranslocation/y/d/Haven Native.app/Contents/MacOS/haven-native",
        ] {
            assert!(!installed(Path::new(path)));
        }
        assert_eq!(status(0), Ok(Status::Off));
        assert_eq!(status(1), Ok(Status::On));
        assert_eq!(status(2), Ok(Status::NeedsApproval));
        assert_eq!(status(3), Ok(Status::Unlisted));
        assert!(status(32).is_err());
    }

    #[test]
    #[ignore = "disposable signed test bundle on a GitHub-hosted macOS runner only"]
    fn isolated_macos_login_item_round_trip() {
        assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
        assert_eq!(
            std::env::var("HAVEN_CI_ENVIRONMENT").as_deref(),
            Ok("github-hosted")
        );
        assert!(std::env::current_exe()
            .unwrap()
            .ends_with("Haven Login Test.app/Contents/MacOS/haven-native"));
        objc2::rc::autoreleasepool(|_| {
            let initial = read();
            assert!(
                matches!(initial, Ok(Status::Off | Status::Unlisted)),
                "{initial:?}"
            );
            let wait = |enabled: bool| {
                let mut current = read();
                for _ in 0..30 {
                    if matches!(current, Ok(Status::On | Status::NeedsApproval)) == enabled {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    current = read();
                }
                current
            };
            set(true).unwrap();
            let after = wait(true);
            set(false).unwrap();
            let removed = wait(false);
            eprintln!("Login item {initial:?} -> {after:?} -> {removed:?}");
            assert!(
                matches!(after, Ok(Status::On | Status::NeedsApproval)),
                "{after:?}"
            );
            assert!(
                matches!(removed, Ok(Status::Off | Status::Unlisted)),
                "{removed:?}"
            );
        });
    }
}
