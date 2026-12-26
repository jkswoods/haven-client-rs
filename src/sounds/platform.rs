//! OS shortcuts and the display under the pointer. A mouse binding checks
//! only the chosen trigger and modifiers. No global input hook or game access.
//! Selection shortcuts exist only for the lifetime of a held wheel.
use super::*;
use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{
    AtomicBool,
    Ordering::{Acquire, Release},
};

pub(super) fn screenshot_key() -> HotKey {
    let command = if cfg!(target_os = "macos") {
        Modifiers::META
    } else {
        Modifiers::CONTROL
    };
    HotKey::new(Some(command | Modifiers::SHIFT), Code::KeyP)
}

mod binding;
use binding::Passive;
pub(super) use binding::{Binding, Modifier, Recorder};

pub(super) enum Gesture {
    Begin,
    Release,
    Choose(usize),
    Cancel,
    Stop,
}

// Mouse buttons and modifier-only bindings don't have a portable hotkey
// event. Poll just that binding while a wheel is available. The worker
// never reads pointer coordinates or asks the room to render an idle frame.
const INPUT_INTERVAL: Duration = Duration::from_millis(10);
struct Watch {
    mods: Modifiers,
    events: Receiver<(Instant, Gesture)>,
    _lifetime: mpsc::Sender<()>,
}
impl Watch {
    fn start(key: &Binding, ctx: &eg::Context) -> Result<Self, String> {
        let pointer = Pointer::connect()?;
        let mut binding = Passive::new(key, &pointer)?;
        let mods = binding.mods();
        let ctx = ctx.clone();
        let (tx, events) = mpsc::sync_channel(8);
        let (lifetime, stop) = mpsc::channel();
        std::thread::Builder::new()
            .name("Haven wheel button".into())
            .spawn(move || {
                while matches!(
                    stop.recv_timeout(INPUT_INTERVAL),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    #[cfg(target_os = "macos")]
                    let gesture = objc2::rc::autoreleasepool(|_| binding.poll(&pointer));
                    #[cfg(not(target_os = "macos"))]
                    let gesture = binding.poll(&pointer);
                    if let Some(event) = gesture {
                        if tx.send((Instant::now(), event)).is_err() {
                            break;
                        }
                        ctx.request_repaint_of(eg::ViewportId::ROOT);
                    }
                }
            })
            .map_err(|_| "Couldn’t watch the soundboard shortcut.")?;
        Ok(Self {
            mods,
            events,
            _lifetime: lifetime,
        })
    }
    fn next(&self) -> Option<Gesture> {
        let (when, event) = self.events.try_recv().ok()?;
        // Don't play a stale selection after sleep or a blocked desktop.
        if when.elapsed() > Duration::from_millis(400) {
            while self.events.try_recv().is_ok() {}
            Some(Gesture::Cancel)
        } else {
            Some(event)
        }
    }
}

pub(super) struct Shortcuts {
    manager: GlobalHotKeyManager,
    rx: Receiver<GlobalHotKeyEvent>,
    screenshot: Arc<AtomicBool>,
    captures: Receiver<Instant>,
    primary: Option<HotKey>,
    passive: Option<Watch>,
    push: Option<HotKey>,
    commands: [Option<HotKey>; 2],
    pub(super) toggles: toggles::Input,
    media: toggles::Input,
    media_scope: Option<(u64, Instant, Instant)>,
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
        let screenshot = Arc::new(AtomicBool::new(false));
        let enabled = screenshot.clone();
        let (shots, captures) = mpsc::sync_channel(1);
        let key = screenshot_key().id();
        let ctx = ctx.clone();
        let gate = Arc::new(std::sync::Mutex::new(talk::Gate::default()));
        let input = gate.clone();
        let toggles = toggles::Input::default();
        let actions = toggles.clone();
        let media = toggles::Input::default();
        let player = media.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.id == key && enabled.load(Acquire) {
                if e.state == HotKeyState::Pressed && shots.try_send(Instant::now()).is_ok() {
                    ctx.request_repaint_of(eg::ViewportId::ROOT);
                }
                return;
            }
            if actions
                .lock()
                .is_ok_and(|mut g| g.event(&e, Instant::now()))
                || player.lock().is_ok_and(|mut g| g.event(&e, Instant::now()))
            {
                ctx.request_repaint_of(eg::ViewportId::ROOT);
                return;
            }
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
            screenshot,
            captures,
            primary: None,
            passive: None,
            push: None,
            commands: Default::default(),
            toggles,
            media,
            media_scope: None,
            gate,
            extra: Vec::new(),
            pointer,
        })
    }
    fn media_keys() -> [HotKey; 2] {
        // X11 names the physical Play/Pause button XF86AudioPlay.
        let play = if cfg!(target_os = "linux") {
            Code::MediaPlay
        } else {
            Code::MediaPlayPause
        };
        [
            HotKey::new(None, play),
            HotKey::new(None, Code::MediaTrackNext),
        ]
    }
    fn register_media(
        mut register: impl FnMut(HotKey) -> bool,
        mut undo: impl FnMut(HotKey),
    ) -> bool {
        let commands = Self::media_keys();
        for (index, &command) in commands.iter().enumerate() {
            if !register(command) {
                // macOS remembers a media binding before the OS grants
                // or denies the system-defined event listener.
                #[cfg(target_os = "macos")]
                undo(command);
                for &previous in &commands[..index] {
                    undo(previous);
                }
                return false;
            }
        }
        true
    }
    fn clear_media(&mut self) {
        if self.media_scope.take().is_none() {
            return;
        }
        if let Ok(mut gate) = self.media.lock() {
            gate.bind([None; 2]);
        }
        for key in Self::media_keys() {
            let _ = self.manager.unregister(key);
        }
    }
    pub(super) fn update_media(
        ctx: &eg::Context,
        app: &mut App,
        keys: &mut Option<Self>,
        enabled: bool,
    ) {
        let target = if enabled { app.listen_keys() } else { None };
        if keys.as_ref().and_then(|m| m.media_scope) != target {
            if let Some(manager) = keys.as_mut() {
                manager.clear_media();
            }
            let Some(scope) = target else {
                return;
            };
            if keys.is_none() {
                *keys = Self::new(ctx).ok();
            }
            let Some(manager) = keys else {
                app.listen_keys_failed();
                return;
            };
            let commands = Self::media_keys();
            if !Self::register_media(
                |k| manager.manager.register(k).is_ok(),
                |k| {
                    let _ = manager.manager.unregister(k);
                },
            ) {
                app.listen_keys_failed();
                return;
            }
            manager.media_scope = Some(scope);
            if let Ok(mut gate) = manager.media.lock() {
                gate.bind(commands.map(Some));
            }
        }
        if let (Some(manager), Some(scope)) = (keys, target) {
            let now = Instant::now();
            let next = || {
                manager
                    .media
                    .lock()
                    .ok()
                    .and_then(|mut gate| gate.next(now))
            };
            while let Some(index) = next() {
                app.listen_key(scope, index == 1);
            }
        }
    }
    pub(super) fn clear_toggles(&mut self) {
        if let Ok(mut gate) = self.toggles.lock() {
            gate.bind([None; 2]);
        }
        for key in std::mem::take(&mut self.commands).into_iter().flatten() {
            let _ = self.manager.unregister(key);
        }
    }
    pub(super) fn bind_toggles(&mut self, commands: [Option<HotKey>; 2]) -> Result<(), usize> {
        let mut result = Ok(());
        for (n, key) in commands.into_iter().enumerate() {
            if let Some(key) = key {
                if self.manager.register(key).is_ok() {
                    self.commands[n] = Some(key);
                } else {
                    result = Err(n);
                }
            }
        }
        if let Ok(mut gate) = self.toggles.lock() {
            gate.bind(self.commands);
        }
        result
    }
    pub fn bind_screenshot(&mut self, yes: bool) -> Result<(), String> {
        if self.screenshot.load(Acquire) == yes {
            return Ok(());
        }
        let key = screenshot_key();
        if yes {
            if self.primary == Some(key) {
                return Err("The soundboard uses this shortcut.".into());
            }
            self.manager.register(key).map_err(|_| {
                "The screenshot shortcut is already in use. The + menu still works."
            })?;
            self.screenshot.store(true, Release);
        } else {
            self.screenshot.store(false, Release);
            let _ = self.manager.unregister(key);
        }
        while self.captures.try_recv().is_ok() {}
        Ok(())
    }
    pub fn take_screenshot(&self) -> bool {
        self.captures
            .try_recv()
            .is_ok_and(|at| at.elapsed() < Duration::from_millis(800))
            && self.screenshot.load(Acquire)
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
        self.passive = None;
        if let Some(key) = self.primary.take() {
            let _ = self.manager.unregister(key);
        }
        while self.rx.try_recv().is_ok() {}
    }
    pub fn register(&mut self, key: &Binding, ctx: &eg::Context) -> Result<(), String> {
        self.clear();
        if key.passive() {
            self.passive = Some(Watch::start(key, ctx)?);
            return Ok(());
        }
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
    pub fn next(&mut self) -> Option<Gesture> {
        if let Some(passive) = &self.passive {
            if let Some(event) = passive.next() {
                return Some(event);
            }
        }
        while let Ok(e) = self.rx.try_recv() {
            if self.primary.is_some_and(|primary| e.id == primary.id()) {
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
        let Some(mods) = self
            .primary
            .map(|h| h.mods)
            .or_else(|| self.passive.as_ref().map(|p| p.mods))
        else {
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
        let all = codes.map(|code| HotKey::new(Some(mods), code));
        // Number bindings must never unregister the wheel's own trigger.
        if self.primary.is_some_and(|h| all.contains(&h)) {
            return false;
        }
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
            if cfg!(target_os = "windows") && i == 9 && !mods.is_empty() {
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
        let _ = self.bind_screenshot(false);
        self.release_talk();
        self.clear_toggles();
        self.clear_media();
        self.clear()
    }
}

/// Coordinates within a desktop are queried only on press and while aiming.
/// macOS uses logical points, the other targets use desktop pixels.
pub(crate) struct Screen {
    pub pointer: eg::Pos2,
    pub bounds: eg::Rect,
    pub scale: f32,
}
pub(crate) struct Pointer {
    #[cfg(target_os = "macos")]
    desktop_height: std::cell::Cell<f32>,
    #[cfg(target_os = "linux")]
    pub(crate) conn: x11rb::rust_connection::RustConnection,
    #[cfg(target_os = "linux")]
    pub(crate) root: u32,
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
    pub fn screen(&self, full: bool) -> Option<Screen> {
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
                    bounds: area(if full {
                        screen.frame()
                    } else {
                        screen.visibleFrame()
                    }),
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
    pub fn screen(&self, full: bool) -> Option<Screen> {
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
            let r = if full { info.rcMonitor } else { info.rcWork };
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
    pub fn screen(&self, _full: bool) -> Option<Screen> {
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
    pub fn screen(&self, _full: bool) -> Option<Screen> {
        None
    }
}

#[test]
fn passive_gestures_are_ordered_and_stale_releases_cancel() {
    let (sender, events) = mpsc::sync_channel(8);
    let (lifetime, _) = mpsc::channel();
    let watch = Watch {
        events,
        mods: Modifiers::empty(),
        _lifetime: lifetime,
    };
    assert!(watch.next().is_none());
    sender.send((Instant::now(), Gesture::Begin)).unwrap();
    sender.send((Instant::now(), Gesture::Release)).unwrap();
    assert!(matches!(watch.next(), Some(Gesture::Begin)));
    assert!(matches!(watch.next(), Some(Gesture::Release)));
    sender
        .send((Instant::now() - Duration::from_secs(1), Gesture::Release))
        .unwrap();
    assert!(matches!(watch.next(), Some(Gesture::Cancel)));
    assert!(watch.next().is_none());
}

#[test]
fn media_keys_roll_back_as_a_pair_without_touching_call_shortcuts() {
    let commands = Shortcuts::media_keys();
    for blocked in [Some(commands[0]), Some(commands[1]), None] {
        let mut registered = Vec::new();
        let mut released = Vec::new();
        let ok = Shortcuts::register_media(
            |key| {
                if blocked == Some(key) {
                    return false;
                }
                registered.push(key);
                true
            },
            |key| released.push(key),
        );
        assert_eq!(ok, blocked.is_none());
        if ok {
            assert_eq!(registered, commands);
            assert!(released.is_empty());
        } else {
            assert!(registered.iter().all(|k| released.contains(k)));
        }
    }
}
