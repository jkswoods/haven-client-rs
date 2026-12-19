//! OS-registered shortcuts and the display under the pointer. No game
//! process, frame buffer or input stream is opened. Selection shortcuts
//! exist only for the lifetime of a held wheel.
use super::*;
use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Modifier {
    #[default]
    Alt,
    Ctrl,
    AltShift,
    Function,
}
impl Modifier {
    pub fn label(self) -> &'static str {
        match self {
            Self::Alt => {
                if cfg!(target_os = "macos") {
                    "Option"
                } else {
                    "Alt"
                }
            }
            Self::AltShift => {
                if cfg!(target_os = "macos") {
                    "Option + Shift"
                } else {
                    "Alt + Shift"
                }
            }
            Self::Ctrl => "Ctrl",
            Self::Function => "Function key",
        }
    }
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Binding {
    pub modifier: Modifier,
    pub key: String,
}
impl Default for Binding {
    fn default() -> Self {
        Self {
            modifier: Modifier::Alt,
            key: "Q".into(),
        }
    }
}
impl Binding {
    pub fn options(&self) -> Vec<String> {
        if self.modifier == Modifier::Function {
            (1..=11).map(|v| format!("F{v}")).collect()
        } else {
            ('A'..='Z').map(|c| c.to_string()).collect()
        }
    }
    pub fn validate(&mut self) {
        if !self.options().contains(&self.key) {
            self.key = if self.modifier == Modifier::Function {
                "F9"
            } else {
                "Q"
            }
            .into();
        }
    }
    pub fn label(&self) -> String {
        if self.modifier == Modifier::Function {
            self.key.clone()
        } else {
            format!("{} + {}", self.modifier.label(), self.key)
        }
    }
    pub fn hotkey(&self) -> Option<HotKey> {
        let mods = match self.modifier {
            Modifier::Alt => Modifiers::ALT,
            Modifier::AltShift => Modifiers::ALT | Modifiers::SHIFT,
            Modifier::Ctrl => Modifiers::CONTROL,
            Modifier::Function => Modifiers::empty(),
        };
        let raw = if self.modifier == Modifier::Function {
            self.key.clone()
        } else {
            format!("Key{}", self.key)
        };
        let key = raw.parse::<Code>().ok()?;
        Some(HotKey::new(Some(mods), key))
    }
}
pub(super) enum Gesture {
    Begin,
    Release,
    Choose(usize),
    Cancel,
    Stop,
}

pub(super) struct Shortcuts {
    manager: GlobalHotKeyManager,
    rx: Receiver<GlobalHotKeyEvent>,
    primary: Option<HotKey>,
    push: Option<HotKey>,
    gate: Arc<std::sync::Mutex<talk::Gate>>,
    extra: Vec<(HotKey, usize)>,
    pub pointer: Pointer,
}
impl Shortcuts {
    pub fn new(ctx: &eg::Context) -> Result<Self, String> {
        let pointer = Pointer::connect()?;
        let manager = GlobalHotKeyManager::new()
            .map_err(|_| "Global shortcuts are unavailable on this desktop.")?;
        let (tx, rx) = mpsc::sync_channel(32);
        let ctx = ctx.clone();
        let gate = Arc::new(std::sync::Mutex::new(talk::Gate::default()));
        let input = gate.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |e| {
            let voice = input
                .lock()
                .is_ok_and(|mut gate| gate.event(&e, Instant::now()));
            if voice || tx.try_send(e).is_ok() {
                ctx.request_repaint_of(eg::ViewportId::ROOT)
            }
        }));
        Ok(Self {
            manager,
            rx,
            primary: None,
            push: None,
            gate,
            extra: Vec::new(),
            pointer,
        })
    }
    pub fn release_talk(&mut self) {
        self.gate.lock().unwrap().clear();
        if let Some(key) = self.push.take() {
            let _ = self.manager.unregister(key);
        }
    }
    pub fn bind_talk(&mut self, key: &Binding, controls: &Arc<Controls>) -> Result<(), String> {
        self.release_talk();
        let hotkey = key
            .hotkey()
            .ok_or("Choose a function key for push to talk.")?;
        if self.primary == Some(hotkey) {
            return Err("The soundboard uses that key. Choose another function key.".into());
        }
        self.manager.register(hotkey).map_err(|_| {
            format!(
                "{} is unavailable. Choose another key for push to talk.",
                key.label()
            )
        })?;
        self.gate.lock().unwrap().bind(hotkey.id(), controls);
        self.push = Some(hotkey);
        Ok(())
    }
    pub fn refresh_talk(&self, allowed: bool) -> bool {
        self.gate.lock().unwrap().refresh(allowed, Instant::now())
    }
    pub fn clear(&mut self) {
        self.release_numbers();
        if let Some(key) = self.primary.take() {
            let _ = self.manager.unregister(key);
        }
        while self.rx.try_recv().is_ok() {}
    }
    pub fn register(&mut self, key: &Binding) -> Result<(), String> {
        self.clear();
        let hotkey = key.hotkey().ok_or("Choose a different shortcut.")?;
        self.manager.register(hotkey).map_err(|_| {
            format!(
                "{} is unavailable. Choose a different shortcut.",
                key.label()
            )
        })?;
        self.primary = Some(hotkey);
        Ok(())
    }
    pub fn next(&self) -> Option<Gesture> {
        let primary = self.primary?;
        while let Ok(e) = self.rx.try_recv() {
            if e.id == primary.id() {
                return Some(if e.state == HotKeyState::Pressed {
                    Gesture::Begin
                } else {
                    Gesture::Release
                });
            }
            if e.state == HotKeyState::Pressed {
                if let Some((_, i)) = self.extra.iter().find(|(key, _)| key.id() == e.id) {
                    return Some(match *i {
                        8 => Gesture::Stop,
                        9 => Gesture::Cancel,
                        n => Gesture::Choose(n),
                    });
                }
            }
        }
        None
    }
    pub fn numbers(&mut self) -> bool {
        let Some(primary) = self.primary else {
            return false;
        };
        let codes = [
            Code::Digit1,
            Code::Digit2,
            Code::Digit3,
            Code::Digit4,
            Code::Digit5,
            Code::Digit6,
            Code::Digit7,
            Code::Digit8,
            Code::Digit0,
            Code::Escape,
        ];
        let all = codes.map(|code| HotKey::new(Some(primary.mods), code));
        #[cfg(target_os = "linux")]
        {
            // Register the set in one X11 event-loop round trip.
            if self.manager.register_all(&all[..9]).is_err() {
                let _ = self.manager.unregister_all(&all[..9]);
                return false;
            }
            self.extra
                .extend(all.into_iter().take(9).enumerate().map(|(i, key)| (key, i)));
        }
        #[cfg(not(target_os = "linux"))]
        for (i, key) in all.into_iter().enumerate() {
            // Alt+Esc and Ctrl+Esc are system shortcuts on Windows.
            if cfg!(target_os = "windows") && i == 9 && !primary.mods.is_empty() {
                continue;
            }
            if self.manager.register(key).is_ok() {
                self.extra.push((key, i))
            }
        }
        if self.extra.iter().filter(|(_, i)| *i < 9).count() != 9 {
            // Never reserve an invisible subset when another app owns one key.
            self.release_numbers();
            return false;
        }
        true
    }
    pub fn escape(&self) -> bool {
        self.extra.iter().any(|(_, i)| *i == 9)
    }
    pub fn release_numbers(&mut self) {
        if !self.extra.is_empty() {
            let keys: Vec<_> = self.extra.drain(..).map(|(k, _)| k).collect();
            let _ = self.manager.unregister_all(&keys);
        }
    }
}
impl Drop for Shortcuts {
    fn drop(&mut self) {
        self.release_talk();
        self.clear()
    }
}

/// Coordinates within a desktop are queried only on press and while aiming.
/// macOS uses logical points, the other targets use desktop pixels.
pub(super) struct Screen {
    pub pointer: eg::Pos2,
    pub bounds: eg::Rect,
    pub scale: f32,
}
pub(super) struct Pointer {
    #[cfg(target_os = "macos")]
    desktop_height: std::cell::Cell<f32>,
    #[cfg(target_os = "linux")]
    conn: x11rb::rust_connection::RustConnection,
    #[cfg(target_os = "linux")]
    root: u32,
}
#[cfg(not(target_os = "linux"))]
impl Pointer {
    pub fn connect() -> Result<Self, String> {
        Ok(Self {
            #[cfg(target_os = "macos")]
            desktop_height: std::cell::Cell::default(),
        })
    }
}
#[cfg(target_os = "macos")]
impl Pointer {
    pub fn location(&self) -> Option<eg::Pos2> {
        let p = objc2_app_kit::NSEvent::mouseLocation();
        Some(eg::pos2(p.x as f32, self.desktop_height.get() - p.y as f32))
    }
    pub fn screen(&self) -> Option<Screen> {
        use objc2_app_kit::NSScreen;
        use objc2_foundation::MainThreadMarker;
        let screens = NSScreen::screens(MainThreadMarker::new()?);
        let height = screens.firstObject()?.frame().size.height as f32;
        self.desktop_height.set(height);
        let pointer = self.location()?;
        for n in 0..screens.count() {
            let screen = screens.objectAtIndex(n);
            let area = |f: objc2_foundation::NSRect| {
                let left = f.origin.x as f32;
                let top = height - (f.origin.y + f.size.height) as f32;
                eg::Rect::from_min_size(
                    eg::pos2(left, top),
                    eg::vec2(f.size.width as f32, f.size.height as f32),
                )
            };
            if area(screen.frame()).contains(pointer) {
                return Some(Screen {
                    pointer,
                    bounds: area(screen.visibleFrame()),
                    scale: 1.,
                });
            }
        }
        None
    }
}
#[cfg(target_os = "windows")]
impl Pointer {
    pub fn location(&self) -> Option<eg::Pos2> {
        use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
        let mut point = POINT { x: 0, y: 0 };
        // SAFETY: GetCursorPos writes to this live POINT for the duration of the call.
        (unsafe { GetCursorPos(&mut point) } != 0).then(|| eg::pos2(point.x as f32, point.y as f32))
    }
    pub fn screen(&self) -> Option<Screen> {
        use windows_sys::Win32::{
            Foundation::POINT,
            Graphics::Gdi::{
                GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
            },
            UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        };
        let pointer = self.location()?;
        // SAFETY: the OS owns the returned monitor handle. All output buffers
        // are local, correctly sized, and read only after a successful call.
        unsafe {
            let monitor = MonitorFromPoint(
                POINT {
                    x: pointer.x as i32,
                    y: pointer.y as i32,
                },
                MONITOR_DEFAULTTONEAREST,
            );
            if monitor.is_null() {
                return None;
            }
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            let r = info.rcWork;
            let mut x = 96;
            let mut y = 96;
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) < 0 {
                x = 96;
            }
            Some(Screen {
                pointer,
                bounds: eg::Rect::from_min_max(
                    eg::pos2(r.left as f32, r.top as f32),
                    eg::pos2(r.right as f32, r.bottom as f32),
                ),
                scale: x as f32 / 96.,
            })
        }
    }
}
#[cfg(target_os = "linux")]
impl Pointer {
    pub fn connect() -> Result<Self, String> {
        use x11rb::connection::Connection;
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s == "wayland")
        {
            return Err("Global shortcuts require X11. Use in-app shortcuts on Wayland.".into());
        }
        let (conn, id) = x11rb::connect(None).map_err(|_| "No X11 display for the overlay.")?;
        let root = conn.setup().roots[id].root;
        Ok(Self { conn, root })
    }
    pub fn location(&self) -> Option<eg::Pos2> {
        use x11rb::protocol::xproto::ConnectionExt;
        let r = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        Some(eg::pos2(r.root_x as f32, r.root_y as f32))
    }
    pub fn screen(&self) -> Option<Screen> {
        use x11rb::protocol::{randr::ConnectionExt as _, xproto::ConnectionExt as _};
        let pointer = self.location()?;
        let mut bounds = None;
        if let Some(r) = self
            .conn
            .randr_get_monitors(self.root, true)
            .ok()
            .and_then(|c| c.reply().ok())
        {
            for m in r.monitors {
                let rect = eg::Rect::from_min_size(
                    eg::pos2(m.x as f32, m.y as f32),
                    eg::vec2(m.width as f32, m.height as f32),
                );
                if rect.contains(pointer) {
                    bounds = Some(rect);
                    break;
                }
            }
        }
        let bounds = bounds.or_else(|| {
            let r = self.conn.get_geometry(self.root).ok()?.reply().ok()?;
            Some(eg::Rect::from_min_size(
                eg::Pos2::ZERO,
                eg::vec2(r.width as f32, r.height as f32),
            ))
        })?;
        Some(Screen {
            pointer,
            bounds,
            scale: 1.,
        })
    }
}
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
impl Pointer {
    pub fn location(&self) -> Option<eg::Pos2> {
        None
    }
    pub fn screen(&self) -> Option<Screen> {
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valid_bindings_only() {
        let mut binding = Binding::default();
        for modifier in [
            Modifier::Alt,
            Modifier::Ctrl,
            Modifier::AltShift,
            Modifier::Function,
        ] {
            binding.modifier = modifier;
            for key in binding.options() {
                binding.key = key;
                assert!(binding.hotkey().is_some())
            }
        }
        binding.key = "not a key".into();
        binding.validate();
        assert_eq!(binding.key, "F9");
    }
}
