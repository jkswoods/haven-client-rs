//! A single native status item for the whole desktop. The menu belongs to
//! one particular call, including when that call is on a background server.
use crate::{eg, voice::Voice, App};
use std::{
    sync::{atomic::Ordering::Relaxed, mpsc, Arc},
    time::Instant,
};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux::TrayIcon;

#[cfg(not(target_os = "linux"))]
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Call {
    started: Instant,
    muted: bool,
    deaf: bool,
    private: bool,
    sharing: bool,
    camera: bool,
}
impl From<&Voice> for Call {
    fn from(call: &Voice) -> Self {
        Self {
            started: call.start,
            muted: call.audio.mute.load(Relaxed),
            deaf: call.audio.deaf.load(Relaxed),
            private: call.audio.private(),
            sharing: call.screen.live() || call.screen.requesting(),
            camera: call.screen.has_camera(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Open,
    Quit,
    Mute(bool),
    Deafen(bool),
    Leave,
    StopSharing,
    StopCamera,
}

impl Call {
    fn action(self, name: &str) -> Option<Action> {
        match name {
            "mute" if !self.private && !self.deaf => Some(Action::Mute(!self.muted)),
            "deaf" => Some(Action::Deafen(!self.deaf)),
            "leave" => Some(Action::Leave),
            "camera" if self.camera => Some(Action::StopCamera),
            "stop" if self.sharing => Some(Action::StopSharing),
            _ => None,
        }
    }

    fn status(self) -> &'static str {
        if self.deaf {
            "Deafened"
        } else if self.muted || self.private {
            "Mic muted"
        } else {
            "In a call"
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct State {
    call: Option<Call>,
    installing: bool,
    unread: u8,
}
impl State {
    fn rows(self) -> Vec<(&'static str, &'static str, bool)> {
        let mut rows = Vec::with_capacity(8);
        let mut item = |id, name, enabled| rows.push((id, name, enabled));
        item("open", "Show Haven Native", true);
        if let Some(c) = self.call {
            item("", "", false);
            item(
                "mute",
                if c.private {
                    "Private mic test"
                } else if c.muted {
                    "Unmute microphone"
                } else {
                    "Mute microphone"
                },
                c.action("mute").is_some(),
            );
            item("deaf", if c.deaf { "Undeafen" } else { "Deafen" }, true);
            if c.camera {
                item("camera", "Stop camera", true);
            }
            if c.sharing {
                item("stop", "Stop sharing", true);
            }
            item("leave", "Leave call", true);
        }
        item("", "", false);
        item("quit", "Quit Haven Native", !self.installing);
        rows
    }

    fn label(self) -> String {
        let mut label = self.call.map_or_else(
            || "Haven Native".into(),
            |c| {
                format!(
                    "Haven Native · {}{}{}",
                    c.status(),
                    if c.camera { " · Camera on" } else { "" },
                    if c.sharing { " · Sharing screen" } else { "" }
                )
            },
        );
        if self.unread > 0 {
            let count = if self.unread > 99 {
                "99+".to_string()
            } else {
                self.unread.to_string()
            };
            label.push_str(&format!(" · {count} unread"));
        }
        label
    }
    #[cfg(not(target_os = "linux"))]
    fn menu(self, generation: u64) -> tray_icon::menu::Result<Menu> {
        let menu = Menu::new();
        for (id, name, enabled) in self.rows() {
            if id.is_empty() {
                menu.append(&PredefinedMenuItem::separator())?;
            } else {
                menu.append(&MenuItem::with_id(
                    format!("{generation}/{id}"),
                    name,
                    enabled,
                    None,
                ))?;
            }
        }
        Ok(menu)
    }

    fn action(self, id: &str, generation: u64) -> Option<Action> {
        let (n, name) = id.split_once('/')?;
        if name == "open" {
            return Some(Action::Open);
        }
        if n.parse::<u64>().ok()? != generation {
            return None;
        }
        if name == "quit" && !self.installing {
            return Some(Action::Quit);
        }
        self.call?.action(name)
    }
}

fn artwork() -> Option<image::RgbaImage> {
    let mut rgba = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .ok()?
        .into_rgba8();
    // A template adapts to the colour of the macOS menu bar. Use the
    // silhouette of the mint harbour mark on the launcher icon.
    if cfg!(target_os = "macos") {
        for pixel in rgba.pixels_mut() {
            let coverage = (u32::from(pixel[1].saturating_sub(32)) * 255 / 195).min(255);
            pixel.0 = [0, 0, 0, (u32::from(pixel[3]) * coverage / 255) as u8];
        }
    }
    let size = if cfg!(target_os = "macos") { 44 } else { 32 };
    Some(image::imageops::resize(
        &rgba,
        size,
        size,
        image::imageops::FilterType::Lanczos3,
    ))
}

fn marked(mut icon: image::RgbaImage) -> image::RgbaImage {
    let width = icon.width() as f32;
    let radius = width * 0.16;
    for (x, y, pixel) in icon.enumerate_pixels_mut() {
        let d = (x as f32 + 0.5 - width + radius).hypot(y as f32 + 0.5 - radius);
        if d < radius {
            pixel.0 = if cfg!(target_os = "macos") {
                [0, 0, 0, 255]
            } else {
                [253, 86, 101, 255]
            };
        } else if d < radius + width * 0.055 {
            pixel.0 = [0; 4];
        }
    }
    icon
}
fn should_hide(enabled: bool, available: bool, installing: bool, exiting: bool) -> bool {
    enabled && available && !installing && !exiting
}
#[derive(Default)]
pub struct Tray {
    icon: Option<TrayIcon>,
    events: Option<mpsc::Receiver<String>>,
    state: State,
    generation: u64,
    attempted: bool,
    hidden: bool,
    exiting: bool,
    #[cfg(not(target_os = "linux"))]
    images: Option<[Icon; 2]>,
}
impl Tray {
    /// Create once, on the running event loop. Neither the update check nor
    /// QuickJS worker processes reach this code.
    #[cfg(target_os = "linux")]
    fn create(&mut self, ctx: &eg::Context) -> Option<TrayIcon> {
        self.attempted = true;
        let (tx, rx) = mpsc::channel();
        let icon = TrayIcon::new(ctx.clone(), tx, artwork()?)?;
        self.events = Some(rx);
        Some(icon)
    }
    #[cfg(not(target_os = "linux"))]
    fn create(&mut self, ctx: &eg::Context) -> Option<TrayIcon> {
        self.attempted = true;
        let menu = State::default().menu(0).ok()?;
        let pixels = artwork()?;
        let (w, h) = pixels.dimensions();
        let badged = Icon::from_rgba(marked(pixels.clone()).into_raw(), w, h).ok()?;
        let art = Icon::from_rgba(pixels.into_raw(), w, h).ok()?;
        self.images = Some([art.clone(), badged]);
        let builder = TrayIconBuilder::new().with_id("org.HavenClient.Haven-Native");
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(art);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(art);
        let icon = builder
            .with_tooltip("Haven Native")
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .with_menu(Box::new(menu))
            .build()
            .ok()?;
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        let send = move |id| {
            if tx.send(id).is_ok() {
                wake.request_repaint_of(eg::ViewportId::ROOT);
            }
        };
        let dispatch = send.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event| dispatch(event.id.0))));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if !cfg!(target_os = "macos")
                && matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                )
            {
                send("0/open".into());
            }
        }));
        self.events = Some(rx);
        Some(icon)
    }

    pub fn available(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.icon.as_ref().is_some_and(TrayIcon::available)
        }
        #[cfg(not(target_os = "linux"))]
        {
            self.icon.is_some()
        }
    }

    pub(crate) fn hidden(&self) -> bool {
        self.hidden
    }
    pub fn show(&mut self, ctx: &eg::Context) {
        self.hidden = false;
        ctx.send_viewport_cmd(eg::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(eg::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(eg::ViewportCommand::Focus);
    }
    pub fn hide_on_close(
        &mut self,
        ctx: &eg::Context,
        enabled: bool,
        installing: bool,
        updating: bool,
    ) -> bool {
        if !should_hide(
            enabled,
            self.available(),
            installing,
            self.exiting || updating,
        ) {
            return false;
        }
        self.hidden = true;
        ctx.send_viewport_cmd(eg::ViewportCommand::Visible(false));
        true
    }
    pub fn update(&mut self, ctx: &eg::Context, app: &mut App, installing: bool, unread: u8) {
        if !self.attempted {
            self.icon = self.create(ctx);
        }
        if self.hidden && !self.available() {
            self.show(ctx);
        }
        let Some(icon) = self.icon.as_ref() else {
            return;
        };
        let current = State {
            call: app.call.as_ref().map(Call::from),
            installing,
            unread,
        };
        #[cfg(not(target_os = "linux"))]
        if (current.unread > 0) != (self.state.unread > 0) {
            if let Some(images) = &self.images {
                let image = Some(images[usize::from(current.unread > 0)].clone());
                #[cfg(target_os = "macos")]
                let _ = icon.set_icon_templated(image);
                #[cfg(not(target_os = "macos"))]
                let _ = icon.set_icon(image);
            }
        }
        if current != self.state {
            if current.call != self.state.call || current.installing != self.state.installing {
                self.generation += 1;
            }
            #[cfg(target_os = "linux")]
            {
                icon.update(current, self.generation);
                self.state = current;
            }
            #[cfg(not(target_os = "linux"))]
            {
                if current.call != self.state.call || current.installing != self.state.installing {
                    if let Ok(menu) = current.menu(self.generation) {
                        icon.set_menu(Some(Box::new(menu)));
                    }
                }
                let _ = icon.set_tooltip(Some(current.label()));
                self.state = current;
            }
        }
        let Some(events) = &self.events else { return };
        for id in events.try_iter() {
            use eg::ViewportCommand as V;
            match current.action(&id, self.generation) {
                Some(Action::Open) => {
                    self.hidden = false;
                    ctx.send_viewport_cmd(V::Visible(true));
                    ctx.send_viewport_cmd(V::Minimized(false));
                    ctx.send_viewport_cmd(V::Focus);
                }
                Some(Action::Quit) => {
                    self.exiting = true;
                    ctx.send_viewport_cmd(V::Close)
                }
                Some(Action::Leave) => app.call = None,
                Some(action) => {
                    if let Some(c) = &mut app.call {
                        match action {
                            Action::Mute(muted) => c.mute(muted),
                            Action::Deafen(deaf) => c.deafen(deaf),
                            Action::StopSharing => c.screen.stop(),
                            Action::StopCamera => c.screen.stop_camera(),
                            _ => {}
                        }
                    }
                }
                None => continue,
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_commands_cannot_migrate_between_calls_or_bypass_private_audio() {
        let mut state = State::default();
        assert_eq!(state.action("2/leave", 2), None);
        assert_eq!(state.action("0/open", 2), Some(Action::Open));
        state.call = Some(Call {
            started: Instant::now(),
            muted: true,
            deaf: false,
            private: false,
            sharing: false,
            camera: false,
        });
        assert_eq!(state.action("2/mute", 2), Some(Action::Mute(false)));
        assert_eq!(state.action("2/leave", 3), None);
        assert_eq!(state.action("3/stop", 3), None);
        state.call.as_mut().unwrap().private = true;
        assert_eq!(state.action("3/mute", 3), None);
        state.call.as_mut().unwrap().private = false;
        state.call.as_mut().unwrap().deaf = true;
        assert_eq!(state.action("3/mute", 3), None);
        assert_eq!(state.action("3/deaf", 3), Some(Action::Deafen(false)));
        state.call.as_mut().unwrap().sharing = true;
        assert_eq!(state.action("3/stop", 3), Some(Action::StopSharing));
        assert!(state.action("3/camera", 3).is_none());
        state.call.as_mut().unwrap().camera = true;
        assert_eq!(state.action("3/camera", 3), Some(Action::StopCamera));
        state.installing = true;
        assert_eq!(state.action("4/quit", 4), None);
    }
    #[test]
    fn closing_needs_a_way_back_and_quit_always_exits() {
        assert!(should_hide(true, true, false, false));
        for (on, ready, busy, exit) in [
            (false, true, false, false),
            (true, false, false, false),
            (true, true, true, false),
            (true, true, false, true),
        ] {
            assert!(!should_hide(on, ready, busy, exit));
        }
        let default = State::default();
        assert_eq!(default.label(), "Haven Native");
        assert!(State {
            unread: 100,
            ..default
        }
        .label()
        .contains("99+ unread"));
        let icon = artwork().unwrap();
        let changed = marked(icon.clone());
        assert_eq!(changed.dimensions(), icon.dimensions());
        assert_ne!(changed, icon);
    }
    #[test]
    fn desktop_icon_decodes() {
        assert!(artwork().is_some());
    }
}
