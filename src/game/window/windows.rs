//! Some Windows GL drivers present the transparent clear as opaque black.
//! Keep the wheel's colour key and apply the same workaround to call windows.
use super::{
    eg,
    focus::{Desktop, Hold},
    OverlayWindow, WheelFocus,
};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    UI::WindowsAndMessaging::{
        FindWindowExW, GetClipCursor, GetForegroundWindow, GetWindowLongW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow,
        SetLayeredWindowAttributes, SetWindowLongW, SetWindowPos, GWL_EXSTYLE, LWA_COLORKEY,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_LAYERED,
    },
};

// The wheel uses navy surfaces over the GL clear. The other two windows
// can contain black avatars and custom themes, so key a separate backdrop.
fn key(window: OverlayWindow) -> eg::Color32 {
    match window {
        OverlayWindow::Wheel | OverlayWindow::GameWheel => eg::Color32::BLACK,
        OverlayWindow::Callers | OverlayWindow::Controls => eg::Color32::from_rgb(1, 0, 2),
    }
}

pub(super) fn prepare(root: &eg::Ui, window: OverlayWindow, first: bool) {
    let ctx = root.ctx();
    let id = eg::Id::new(("overlay-key", window.id()));
    let color = key(window);
    if first || !ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
        let ready = install(window.title(), color);
        ctx.data_mut(|d| d.insert_temp(id, ready));
        if !ready {
            // Retry on the next frame if winit is still creating the HWND.
            if first {
                ctx.request_repaint();
            }
            return;
        }
    }
    if color != eg::Color32::BLACK {
        // Cover the clear right up to the clip edge, including fractional DPI.
        root.painter()
            .rect_filled(root.max_rect().expand(1.), 0, color);
    }
}

fn owned_window(title: &str) -> Option<HWND> {
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut hwnd = null_mut();
    // SAFETY: the title is NUL terminated. Only accept a top-level
    // window of this process, even if another app uses our title.
    unsafe {
        loop {
            hwnd = FindWindowExW(null_mut(), hwnd, null(), title.as_ptr());
            if hwnd.is_null() {
                return None;
            }
            let mut pid = 0;
            if GetWindowThreadProcessId(hwnd, &mut pid) != 0 && pid == std::process::id() {
                return Some(hwnd);
            }
        }
    }
}

fn install(title: &str, color: eg::Color32) -> bool {
    let Some(hwnd) = owned_window(title) else {
        return false;
    };
    let key = u32::from_le_bytes([color.r(), color.g(), color.b(), 0]);
    // SAFETY: operate synchronously on our own UI thread's window only.
    unsafe {
        // winit sets WS_EX_LAYERED for mouse passthrough. The controls need
        // layering without WS_EX_TRANSPARENT so their hit targets still work.
        let original = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let add_layer = original & WS_EX_LAYERED == 0;
        if add_layer {
            SetWindowLongW(hwnd, GWL_EXSTYLE, (original | WS_EX_LAYERED) as i32);
            if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED == 0 {
                return false;
            }
        }
        let ok = SetLayeredWindowAttributes(hwnd, key, 255, LWA_COLORKEY) != 0;
        if add_layer {
            if !ok {
                // An uninitialised layered window can be invisible.
                SetWindowLongW(hwnd, GWL_EXSTYLE, original as i32);
            }
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        ok
    }
}

pub(super) struct Windows;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Window {
    id: isize,
    process: u32,
    thread: u32,
}

impl Window {
    fn identify(hwnd: HWND) -> Option<Self> {
        if hwnd.is_null() {
            return None;
        }
        let mut process = 0;
        // SAFETY: the output is a live local. Invalid handles return zero.
        let thread = unsafe { GetWindowThreadProcessId(hwnd, &mut process) };
        (thread != 0 && process != 0).then_some(Self {
            id: hwnd as isize,
            process,
            thread,
        })
    }
}

impl Desktop for Windows {
    type Window = Window;

    fn foreground(&self) -> Option<Window> {
        // SAFETY: GetForegroundWindow has no arguments or owned result.
        Window::identify(unsafe { GetForegroundWindow() })
    }

    fn wheel(&self) -> Option<Window> {
        Window::identify(owned_window(OverlayWindow::GameWheel.title())?)
    }

    fn usable(&self, window: Window) -> bool {
        let hwnd = window.id as HWND;
        // SAFETY: check the owner each time. Never unminimise a game.
        Window::identify(hwnd) == Some(window)
            && unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
    }

    fn pointer_pinned(&self) -> bool {
        // A game can leave a one-pixel clip at its crosshair during the
        // handoff. Read it without moving the cursor or changing the clip.
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: GetClipCursor writes into the supplied local rectangle.
        let valid = unsafe { GetClipCursor(&mut rect) != 0 };
        valid
            && (rect.right.saturating_sub(rect.left) <= 2
                || rect.bottom.saturating_sub(rect.top) <= 2)
    }

    fn activate(&self, window: Window) {
        // SAFETY: the UI thread has just validated this window. Ask once
        // and check the actual foreground on the next sample. Do not force
        // activation with synthetic input or change the game's cursor lock.
        unsafe {
            SetForegroundWindow(window.id as HWND);
        }
    }
}

pub(in crate::game) fn game_focus(hwnd: HWND) -> WheelFocus {
    let hold = Window::identify(hwnd)
        .filter(|w| w.process != std::process::id())
        .map(|game| Hold::new(Windows, game));
    WheelFocus { hold }
}

pub(in crate::game) fn is_game_wheel(hwnd: HWND) -> bool {
    owned_window(OverlayWindow::GameWheel.title()) == Some(hwnd)
}

#[test]
fn applies_the_key_to_a_hidden_window_and_preserves_hit_testing() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetLayeredWindowAttributes, WS_EX_TOOLWINDOW,
        WS_EX_TRANSPARENT, WS_POPUP,
    };
    for role in [
        OverlayWindow::Wheel,
        OverlayWindow::GameWheel,
        OverlayWindow::Callers,
        OverlayWindow::Controls,
    ] {
        // Reproduce winit's initial styles without activating a window, a
        // graphics driver or the user's actual game overlay.
        let title = format!("Haven overlay test {role:?} {}", std::process::id());
        let wide: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let mut style = WS_EX_TOOLWINDOW;
        if role.passive() {
            style |= WS_EX_TRANSPARENT | WS_EX_LAYERED;
        }
        let mut color = 0;
        let mut flags = 0;
        // SAFETY: use a built-in class, valid buffers and no parent. Destroy
        // the hidden test window on the same thread before checking results.
        let (ok, original, actual, read) = unsafe {
            let hwnd = CreateWindowExW(
                style,
                windows_sys::w!("STATIC"),
                wide.as_ptr(),
                WS_POPUP,
                0,
                0,
                80,
                50,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!hwnd.is_null());
            let original = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let ok = install(&title, key(role));
            let actual = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let read = GetLayeredWindowAttributes(hwnd, &mut color, null_mut(), &mut flags);
            assert_ne!(DestroyWindow(hwnd), 0);
            (ok, original, actual, read)
        };
        assert!(ok && read != 0);
        assert_eq!(actual, original | WS_EX_LAYERED);
        assert_eq!(actual & WS_EX_TRANSPARENT, style & WS_EX_TRANSPARENT);
        assert_eq!(flags, LWA_COLORKEY);
        assert_eq!(
            color,
            if matches!(role, OverlayWindow::Wheel | OverlayWindow::GameWheel) {
                0
            } else {
                0x020001
            }
        );
    }
}
