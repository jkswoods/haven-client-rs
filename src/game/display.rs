//! Detect games by geometry. No game hooks, capture, title matching or
//! process history. The window must cover its monitor, including
//! the taskbar, for full-screen mode. A maximised editor doesn't qualify.
use crate::{
    eg,
    sounds::platform::{Pointer, Screen},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Display {
    pub bounds: eg::Rect,
    pub scale: f32,
}

fn covers(window: eg::Rect, display: eg::Rect) -> bool {
    window.is_finite() && display.is_positive() && window.expand(2.).contains_rect(display)
}

pub(super) fn detect(pointer: &Pointer, focused: bool) -> Option<(Display, bool)> {
    if !focused {
        if let Some(bounds) = front(pointer) {
            return Some(bounds);
        }
    }
    let screen = pointer.screen(false)?;
    Some((
        Display {
            bounds: screen.bounds,
            scale: screen.scale,
        },
        false,
    ))
}

/// Anchor the wheel to a full-screen game even if its cursor is on a
/// different monitor. For windowed use, centre on the pointer's display.
pub(crate) fn wheel_screen(
    pointer: &Pointer,
    focus_game: bool,
) -> Option<(Screen, super::WheelFocus)> {
    let mut screen = pointer.screen(true)?;
    #[cfg(target_os = "windows")]
    let foreground = front_window();
    #[cfg(target_os = "windows")]
    let full = foreground.map(|(display, full, _)| (display, full));
    #[cfg(not(target_os = "windows"))]
    let full = front(pointer);
    if let Some((display, true)) = full {
        screen.bounds = display.bounds;
        screen.scale = display.scale;
    }
    #[cfg(target_os = "windows")]
    if let Some((_, true, window)) = foreground.filter(|_| focus_game) {
        // Use the very same HWND whose geometry was checked above.
        return Some((screen, super::window::windows::game_focus(window)));
    }
    #[cfg(not(target_os = "windows"))]
    let _ = focus_game;
    Some((screen, super::WheelFocus::default()))
}

#[cfg(target_os = "windows")]
fn front(_: &Pointer) -> Option<(Display, bool)> {
    front_window().map(|(display, full, _)| (display, full))
}

#[cfg(target_os = "windows")]
fn front_window() -> Option<(Display, bool, windows_sys::Win32::Foundation::HWND)> {
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::{
            ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO,
            MONITOR_DEFAULTTONEAREST,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::*,
        },
    };
    // SAFETY: Win32 owns these handles. All output buffers are sized for
    // their API and are only read after the corresponding call succeeds.
    unsafe {
        let window = GetForegroundWindow();
        if window.is_null()
            || window == GetDesktopWindow()
            || window == GetShellWindow()
            || IsIconic(window) != 0
        {
            return None;
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(window, &mut pid) == 0 {
            return None;
        }
        // The held wheel covers a fullscreen game. Keep the caller list
        // anchored and don't pop up the floating controls over the game.
        let ours = pid == std::process::id();
        if ours && !super::window::windows::is_game_wheel(window) {
            return None;
        }
        let mut class = [0u16; 64];
        let len = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32);
        if matches!(
            String::from_utf16_lossy(&class[..len as usize]).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd"
        ) {
            return None;
        }
        let mut rect: RECT = std::mem::zeroed();
        let mut origin = POINT { x: 0, y: 0 };
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if monitor.is_null()
            || GetMonitorInfoW(monitor, &mut info) == 0
            || GetClientRect(window, &mut rect) == 0
            || ClientToScreen(window, &mut origin) == 0
        {
            return None;
        }
        let mut dpi = 96;
        let mut other = 96;
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut other) < 0 {
            dpi = 96;
        }
        let bounds = |r: RECT| {
            eg::Rect::from_min_max(
                eg::pos2(r.left as f32, r.top as f32),
                eg::pos2(r.right as f32, r.bottom as f32),
            )
        };
        let content = bounds(rect).translate(eg::vec2(origin.x as f32, origin.y as f32));
        let full = ours || covers(content, bounds(info.rcMonitor));
        Some((
            Display {
                bounds: bounds(if full { info.rcMonitor } else { info.rcWork }),
                scale: dpi as f32 / 96.,
            },
            full,
            window,
        ))
    }
}

#[cfg(target_os = "macos")]
fn front(_: &Pointer) -> Option<(Display, bool)> {
    use core_foundation::{
        base::{CFType, TCFType},
        dictionary::CFDictionary,
        number::CFNumber,
        string::CFString,
    };
    use core_graphics::{geometry::CGRect, window::*};
    use objc2_app_kit::{NSScreen, NSWorkspace};
    use objc2_foundation::MainThreadMarker;
    let foreground = NSWorkspace::sharedWorkspace()
        .frontmostApplication()?
        .processIdentifier();
    if foreground <= 0 || foreground as u32 == std::process::id() {
        return None;
    }
    let screens = NSScreen::screens(MainThreadMarker::new()?);
    let desktop = screens.firstObject()?.frame().size.height;
    let area = |rect: objc2_foundation::NSRect| {
        eg::Rect::from_min_size(
            eg::pos2(
                rect.origin.x as f32,
                (desktop - rect.origin.y - rect.size.height) as f32,
            ),
            eg::vec2(rect.size.width as f32, rect.size.height as f32),
        )
    };
    // Query geometry, never an image. Quartz owns the constants and returns
    // an array of window dictionaries retained for the duration of this loop.
    let windows = copy_window_info(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID,
    )?;
    // SAFETY: these CFString constants are retained by Core Graphics.
    let (pid, bounds) = unsafe {
        (
            CFString::wrap_under_get_rule(kCGWindowOwnerPID),
            CFString::wrap_under_get_rule(kCGWindowBounds),
        )
    };
    for item in windows.iter() {
        // SAFETY: CGWindowListCopyWindowInfo supplies CFDictionary objects
        // keyed by CFString. Each value is checked before use.
        let entry =
            unsafe { CFDictionary::<CFString, CFType>::wrap_under_get_rule((*item).cast()) };
        let number = |key: &CFString| entry.find(key)?.downcast::<CFNumber>()?.to_i64();
        if number(&pid) != Some(i64::from(foreground)) {
            continue;
        }
        let Some(rect) = entry
            .find(&bounds)
            .and_then(|value| value.downcast::<CFDictionary>())
            .and_then(|d| CGRect::from_dict_representation(&d))
        else {
            continue;
        };
        if rect.size.width < 80. || rect.size.height < 80. {
            continue;
        }
        let window = eg::Rect::from_min_size(
            eg::pos2(rect.origin.x as f32, rect.origin.y as f32),
            eg::vec2(rect.size.width as f32, rect.size.height as f32),
        );
        for index in 0..screens.count() {
            let screen = screens.objectAtIndex(index);
            let bounds = area(screen.frame());
            if !bounds.contains(window.center()) {
                continue;
            }
            let full = covers(window, bounds);
            return Some((
                Display {
                    bounds: if full {
                        bounds
                    } else {
                        area(screen.visibleFrame())
                    },
                    scale: 1.,
                },
                full,
            ));
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn front(pointer: &Pointer) -> Option<(Display, bool)> {
    use x11rb::protocol::{
        randr::ConnectionExt as _,
        xproto::{AtomEnum, ConnectionExt as _},
    };
    let conn = &pointer.conn;
    let root = pointer.root;
    let atom = |name: &[u8]| {
        conn.intern_atom(true, name)
            .ok()?
            .reply()
            .ok()
            .map(|a| a.atom)
            .filter(|&a| a != 0)
    };
    let read = |window: u32, key: &[u8], ty: AtomEnum| {
        let prop = conn
            .get_property(false, window, atom(key)?, ty, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        let mut values = prop.value32()?;
        values.next()
    };
    let id = read(root, b"_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)?;
    if id == 0
        || id == root
        || read(id, b"_NET_WM_PID", AtomEnum::CARDINAL) == Some(std::process::id())
    {
        return None;
    }
    let kind = read(id, b"_NET_WM_WINDOW_TYPE", AtomEnum::ATOM);
    if kind.is_some()
        && (kind == atom(b"_NET_WM_WINDOW_TYPE_DESKTOP")
            || kind == atom(b"_NET_WM_WINDOW_TYPE_DOCK"))
    {
        return None;
    }
    let r = conn.get_geometry(id).ok()?.reply().ok()?;
    let pos = conn
        .translate_coordinates(id, root, 0, 0)
        .ok()?
        .reply()
        .ok()?;
    let window = eg::Rect::from_min_size(
        eg::pos2(pos.dst_x as f32, pos.dst_y as f32),
        eg::vec2(r.width as f32, r.height as f32),
    );
    let bounds = conn
        .randr_get_monitors(root, true)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|reply| {
            reply
                .monitors
                .iter()
                .map(|m| {
                    eg::Rect::from_min_size(
                        eg::pos2(m.x as f32, m.y as f32),
                        eg::vec2(m.width as f32, m.height as f32),
                    )
                })
                .find(|r| r.contains(window.center()))
        })
        .or_else(|| pointer.screen(false).map(|s| s.bounds))?;
    Some((Display { bounds, scale: 1. }, covers(window, bounds)))
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn front(_: &Pointer) -> Option<(Display, bool)> {
    None
}

#[cfg(target_os = "macos")]
pub(super) fn prepare_window(title: &str) {
    use objc2_app_kit::{NSApplication, NSStatusWindowLevel, NSWindowCollectionBehavior as B};
    let Some(mtm) = objc2_foundation::MainThreadMarker::new() else {
        return;
    };
    let windows = NSApplication::sharedApplication(mtm).windows();
    for n in 0..windows.count() {
        let window = windows.objectAtIndex(n);
        if window.title().to_string() != title {
            continue;
        }
        window.setHasShadow(false);
        window.setIgnoresMouseEvents(true);
        window.setCollectionBehavior(
            B::CanJoinAllSpaces | B::FullScreenAuxiliary | B::Stationary | B::IgnoresCycle,
        );
        window.setLevel(NSStatusWindowLevel);
        break;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_full_screen_counts() {
        let screen = eg::Rect::from_min_size(eg::pos2(-1920., 200.), eg::vec2(1920., 1080.));
        assert!(covers(screen, screen));
        assert!(covers(screen.shrink(1.), screen));
        assert!(!covers(screen.shrink(18.), screen));
        assert!(!covers(screen.translate(eg::vec2(1600., 0.)), screen));
        assert!(!covers(eg::Rect::NOTHING, screen));
    }
}
