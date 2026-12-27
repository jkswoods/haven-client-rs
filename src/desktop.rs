//! Each server has its own App, including socket, encryption state, media,
//! extension processes and drafts. The OS credential store handles saved sign-ins.
use crate::widgets::EditMenu as _;
mod backdrop;
pub(crate) use backdrop::Backdrop;
mod direct;
mod game_mode;
#[cfg(feature = "preview-examples")]
pub(crate) use game_mode::example as example_game_mode;
pub(crate) use game_mode::GameMode;
mod history;
use history::History;
mod hosting;
mod news;
mod settings;
mod startup;
use crate::{
    chat::preview,
    configuration, eg, icons as i, protocol,
    rooms::counter,
    s,
    theme::{bold, Palette},
    title,
    updates::Updater,
    widgets as w, App, C, R,
};
#[cfg(feature = "preview-examples")]
pub(crate) use news::Guide;
use serde::{Deserialize, Serialize};
#[cfg(feature = "preview-examples")]
pub(crate) use startup::example as example_startup;
use std::{
    collections::{HashMap, HashSet},
    fs,
};

#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
struct Server {
    origin: String,
    label: String,
}
#[derive(Default, Serialize, Deserialize)]
struct Bookmarks {
    servers: Vec<Server>,
    current: String,
}
impl Bookmarks {
    fn clean(&mut self) {
        let mut seen = HashSet::new();
        self.servers.retain_mut(|server| {
            let Ok(origin) = protocol::origin(&server.origin) else {
                return false;
            };
            server.origin = origin.clone();
            server.label = clean_label(&server.label);
            seen.insert(origin)
        });
        if !seen.contains(&self.current) {
            self.current = self
                .servers
                .first()
                .map(|s| s.origin.clone())
                .unwrap_or_default()
        }
    }
    fn load() -> Self {
        let root = configuration();
        let mut saved: Self = fs::read(root.join("servers.json"))
            .ok()
            .filter(|b| b.len() < 1_000_000)
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if saved.servers.is_empty() {
            if let Ok(origin) = fs::read_to_string(root.join("server")) {
                saved.servers.push(Server {
                    origin,
                    label: String::new(),
                });
            }
        }
        saved.clean();
        saved
    }
    fn put(&mut self, origin: &str, label: &str) -> bool {
        // Connected sessions report their canonical address on every frame.
        // A match against an already cleaned bookmark needs no URL parsing.
        if self.current == origin
            && self
                .servers
                .iter()
                .any(|s| s.origin == origin && (label.is_empty() || s.label == label))
        {
            return false;
        }
        let Ok(origin) = protocol::origin(origin) else {
            return false;
        };
        let name = clean_label(label);
        let mut changed = self.current != origin;
        self.current = origin.clone();
        if let Some(server) = self.servers.iter_mut().find(|s| s.origin == origin) {
            if !name.is_empty() && server.label != name {
                server.label = name;
                changed = true;
            }
        } else {
            self.servers.push(Server {
                origin,
                label: name,
            });
            changed = true;
        }
        changed
    }
    fn save(&self) -> std::io::Result<()> {
        let root = configuration();
        fs::create_dir_all(&root)?;
        let path = root.join("servers.json");
        let temp = root.join("servers.json.tmp");
        fs::write(&temp, serde_json::to_vec(self)?)?;
        fs::rename(temp, path)?;
        // Keep the previous client's single-server preference in sync.
        fs::write(root.join("server"), &self.current)
    }
}
fn clean_label(v: &str) -> String {
    v.trim()
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(55)
        .collect()
}
impl Server {
    fn name(&self) -> &str {
        if self.label.is_empty() {
            self.origin
                .split_once("://")
                .map_or(&self.origin, |(_, v)| v)
        } else {
            &self.label
        }
    }
}
#[derive(Default)]
struct Jump {
    open: bool,
    query: String,
    selected: usize,
    focus: bool,
}
#[derive(Default)]
struct Join {
    open: bool,
    origin: String,
    error: String,
    focus: bool,
}
#[derive(Clone, PartialEq, Default)]
struct Location {
    host: String,
    room: String,
}
pub struct Desktop {
    prefs: crate::preferences::Preferences,
    prefs_error: bool,
    preview_cache: crate::media::CacheControls,
    pub active: App,
    parked: HashMap<String, App>,
    current: String,
    saved: Bookmarks,
    images: HashMap<String, eg::TextureHandle>,
    badge: eg::TextureHandle,
    direct: Option<direct::Directory>,
    game_since: Option<std::time::Instant>,
    history: History,
    jump: Jump,
    join: Join,
    settings: bool,
    options: settings::Dialog,
    notifications: crate::notifications::Notifications,
    forget: Option<String>,
    updates: Updater,
    news: news::Guide,
    overlay: crate::sounds::Overlay,
    tray: crate::tray::Tray,
    game: crate::game::Overlay,
    hosting: hosting::Host,
}
impl Desktop {
    /// Start only the selected server while the native window and graphics
    /// context are being created. The first frame drains any early events.
    pub fn prepare() -> impl FnOnce(eg::TextureHandle) -> Self {
        let saved = Bookmarks::load();
        let active = Self::open_selected(&saved);
        move |badge| {
            Self::build(
                badge,
                saved,
                active,
                news::Guide::on_launch(&configuration()),
            )
        }
    }
    fn open_selected(saved: &Bookmarks) -> App {
        let mut active = App {
            host: saved.current.clone(),
            host_fixed: !saved.current.is_empty(),
            ..Default::default()
        };
        active.resume();
        active
    }
    #[cfg(test)]
    fn new(badge: eg::TextureHandle) -> Self {
        Self::prepare()(badge)
    }
    #[cfg(any(test, feature = "preview-examples"))]
    fn with_bookmarks(badge: eg::TextureHandle, saved: Bookmarks, news: news::Guide) -> Self {
        let active = Self::open_selected(&saved);
        Self::build(badge, saved, active, news)
    }
    fn build(badge: eg::TextureHandle, saved: Bookmarks, active: App, news: news::Guide) -> Self {
        Self {
            prefs: crate::preferences::Preferences::load(),
            prefs_error: false,
            preview_cache: Default::default(),
            active,
            current: saved.current.clone(),
            saved,
            badge,
            images: Default::default(),
            parked: Default::default(),
            direct: None,
            game_since: None,
            history: Default::default(),
            jump: Default::default(),
            join: Default::default(),
            settings: false,
            options: Default::default(),
            notifications: Default::default(),
            forget: None,
            updates: Default::default(),
            news,
            overlay: Default::default(),
            tray: Default::default(),
            game: Default::default(),
            hosting: Default::default(),
        }
    }
    fn save(&mut self) {
        if self.saved.save().is_err() {
            self.active.status = "Couldn’t save the server list locally.".into()
        }
    }
    fn session(&self, host: &str) -> Option<&App> {
        if self.current == host {
            Some(&self.active)
        } else {
            self.parked.get(host)
        }
    }
    fn switch(&mut self, host: String) {
        self.direct = None;
        self.switch_session(host);
        self.active.open_server_rooms();
    }
    fn switch_session(&mut self, host: String) {
        if host == self.current {
            return;
        }
        self.close_options();
        let next = self.parked.remove(&host).unwrap_or_else(|| App {
            host: host.clone(),
            host_fixed: !host.is_empty(),
            ..App::default()
        });
        let mut previous = std::mem::replace(&mut self.active, next);
        self.active.art = std::mem::take(&mut previous.art);
        previous.applied = None;
        previous.outbox.pause_sends();
        previous.inbox.close();
        previous.floating_dm = None;
        previous.nav.motion = Default::default();
        previous.media.background(true);
        self.active.media.background(false);
        self.active.set_preferences(self.prefs);
        previous.password.clear();
        previous.security.hide();
        previous.admin.reset();
        previous.devices.close();
        previous.player.stop();
        previous.note = None;
        previous.files.leave_draft();
        previous.board.open = false;
        previous.board.cancel_recording();
        if let Some(c) = &mut previous.call {
            c.screen.stop();
            c.screen.stop_camera();
            c.screen.unwatch();
            c.audio.hold(false)
        }
        if !self.current.is_empty() && (previous.connected || previous.rx.is_some()) {
            self.parked.insert(self.current.clone(), previous);
        }
        self.current = host;
        self.active.applied = None;
        self.active.nav.narrow = false;
        self.active.resume();
        if self.active.call.is_none() {
            self.active.devices = Default::default()
        }
        if !self.current.is_empty() && self.saved.current != self.current {
            self.saved.current = self.current.clone();
            self.save();
        }
    }
    fn go(&mut self, place: Location) {
        self.switch(place.host);
        if let Some(ch) = self
            .active
            .channels
            .iter()
            .find(|c| c["code"] == place.room && c["code"] != self.active.active["code"])
        {
            self.active.select(ch.clone());
        }
    }
    fn remove(&mut self, host: &str) {
        self.direct = None;
        self.saved.servers.retain(|s| s.origin != host);
        self.saved.clean();
        self.parked.remove(host);
        self.images.remove(host);
        if self.current == host {
            self.active.disconnect();
            self.switch(self.saved.current.clone());
        }
        self.history = Default::default();
        self.save();
    }
    fn apply_preferences(&mut self, ctx: &eg::Context) {
        if self.prefs.streamer && !self.active.prefs.streamer {
            // The settings panel can turn this on after chat was already
            // drawn in the current pass. Don't present that frame.
            ctx.request_discard("Enable Streamer Mode");
            self.jump = Default::default();
            self.direct = None;
            self.join = Default::default();
            self.forget = None;
            self.options.private();
            eg::Popup::close_all(ctx);
        }
        self.active.set_preferences(self.prefs);
        for app in self.parked.values_mut() {
            app.set_preferences(self.prefs);
        }
    }
    fn poll(&mut self, ctx: &eg::Context) {
        // Allow a user reading a DM, profile or inbox dialog to hide it
        // immediately. Leave the shortcut recorder and settings in control.
        if !self.settings && !self.active.board.open && w::command_shift(ctx, eg::Key::Y) {
            self.prefs.streamer = !self.prefs.streamer;
            self.prefs_error = self.prefs.save().is_err();
        }
        self.apply_preferences(ctx);
        self.sync_game_mode(ctx);
        if self.direct.is_none() {
            self.parked.retain(|_, a| !a.nav.defer_room || a.connected);
        }
        self.active.feedback.focused = ctx.input(|i| i.focused)
            && !self.active.game_mode.active()
            && !self.browsing_directs()
            && ctx.memory(|m| m.top_modal_layer().is_none())
            && (!self.prefs.streamer || self.active.public_chat());
        self.active.pump(ctx);
        self.active.voice_keys(ctx, true);
        let in_voice =
            self.active.call.is_some() || self.parked.values().any(|app| app.call.is_some());
        for app in self.parked.values_mut() {
            app.feedback.focused = false;
            app.nav.other_voice = in_voice && app.call.is_none();
            app.pump(ctx);
            app.voice_keys(ctx, false);
        }
        self.active.nav.other_voice = self.parked.values().any(|a| a.call.is_some());
        if self.active.connected {
            if self.current != self.active.host {
                self.current.clone_from(&self.active.host);
            }
            self.active.host_fixed = true;
            if self.saved.put(&self.current, &self.active.nav.server) {
                self.save();
            }
            self.history.record(&self.active);
        }
        for app in std::iter::once(&self.active).chain(self.parked.values()) {
            if app.connected && !app.nav.server.is_empty() && app.nav.icon.is_empty() {
                self.images.remove(&app.host);
            }
        }
        self.updates.poll(ctx);
    }
    fn open_join(&mut self) {
        self.join = Join {
            open: true,
            focus: true,
            ..Default::default()
        }
    }
    fn toggle_jump(&mut self) {
        self.jump = Jump {
            open: !self.jump.open,
            focus: true,
            ..Default::default()
        }
    }
    fn add(&mut self) {
        match crate::joining::target(&self.join.origin) {
            Ok((host, invite)) => {
                self.join = Default::default();
                if self.saved.put(&host, "") {
                    self.save()
                }
                self.switch(host);
                self.active.prepare_invite(invite);
            }
            Err(e) => self.join.error = e,
        }
    }
    fn rail(&mut self, root: &mut eg::Ui, p: Palette) {
        let lang = self.prefs.language;
        let mut pick = None;
        let mut forget = None;
        eg::Panel::left("servers")
            .exact_size(68.)
            .resizable(false)
            .show_separator_line(false)
            .frame(eg::Frame::new().fill(p.rail))
            .show_inside(root, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                let (rect, r) = ui.allocate_exact_size(eg::vec2(68., 55.), eg::Sense::click());
                let home = eg::Rect::from_center_size(rect.center(), eg::Vec2::splat(43.));
                w::picture(
                    ui.painter(),
                    home,
                    &self.badge,
                    if r.hovered() { 12 } else { 19 },
                );
                if w::hand(r)
                    .on_hover_text("Switch servers and channels")
                    .clicked()
                {
                    self.toggle_jump()
                }
                self.direct_button(ui, p);
                let (line, _) = ui.allocate_exact_size(eg::vec2(68., 6.), eg::Sense::hover());
                ui.painter().hline(
                    (line.center().x - 15.)..=(line.center().x + 15.),
                    line.center().y,
                    w::stroke(p),
                );
                eg::ScrollArea::vertical()
                    .id_salt("server-list")
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(eg::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        for server in &self.saved.servers {
                            let (rect, r) =
                                ui.allocate_exact_size(eg::vec2(68., 51.), eg::Sense::click());
                            if !ui.is_rect_visible(rect) {
                                continue;
                            }
                            let current = self.direct.is_none() && self.current == server.origin;
                            let session = self.session(&server.origin);
                            let voice = session.is_some_and(|s| s.call.is_some());
                            let connected = session.is_some_and(|s| s.connected);
                            let unread = session.map_or(0, App::unread_total);
                            if let Some(texture) = session
                                .and_then(|app| app.profile_picture(ui.ctx(), &app.nav.icon, 128))
                            {
                                if let Some(icon) = self.images.get_mut(&server.origin) {
                                    *icon = texture;
                                } else {
                                    self.images.insert(server.origin.clone(), texture);
                                }
                            }
                            let icon =
                                eg::Rect::from_center_size(rect.center(), eg::Vec2::splat(45.));
                            let active = r.hovered() || current || r.has_focus();
                            let radius = if active { 14 } else { 23 };
                            if current || unread > 0 || r.hovered() {
                                let marker = eg::Rect::from_center_size(
                                    rect.left_center(),
                                    eg::vec2(
                                        7.,
                                        if current {
                                            34.
                                        } else if r.hovered() {
                                            20.
                                        } else {
                                            8.
                                        },
                                    ),
                                );
                                ui.painter().rect_filled(
                                    marker,
                                    4,
                                    if current { p.accent } else { p.text },
                                );
                            }
                            if let Some(tex) = self.images.get(&server.origin) {
                                w::picture(ui.painter(), icon, tex, radius);
                            } else {
                                let name = server.name();
                                let initials = name
                                    .split_whitespace()
                                    .filter_map(|w| w.chars().next())
                                    .take(2)
                                    .collect::<String>()
                                    .to_uppercase();
                                ui.painter().rect_filled(
                                    icon,
                                    radius,
                                    if active { p.accent } else { p.input },
                                );
                                ui.painter().text(
                                    icon.center(),
                                    eg::Align2::CENTER_CENTER,
                                    initials,
                                    eg::FontId::new(17., eg::FontFamily::Name("Semibold".into())),
                                    if active { p.on_accent } else { p.text },
                                );
                            }
                            if unread > 0 {
                                counter(
                                    ui,
                                    icon.right_bottom() - eg::vec2(-3., 5.),
                                    unread,
                                    C::from_rgb(36, 15, 20),
                                    p.danger,
                                );
                            }
                            if voice {
                                let at = icon.right_top() + eg::vec2(-3., 5.);
                                ui.painter().circle_filled(at, 10., p.success);
                                w::icon(ui.painter(), at, i::VOLUME_2, 13., p.on_accent);
                            }
                            let r = w::hand(r).on_hover_ui(|ui| {
                                ui.label(format!(
                                    "{}\n{}\n{}",
                                    server.name(),
                                    server.origin,
                                    if connected {
                                        lang.tr("Connected")
                                    } else {
                                        lang.tr("Sign in")
                                    }
                                ));
                            });
                            if r.clicked() {
                                pick = Some(server.origin.clone())
                            }
                            r.context_menu(|ui| {
                                ui.label(bold(server.name(), 14.));
                                ui.separator();
                                if ui.button(lang.tr("Copy address")).clicked() {
                                    ui.ctx().copy_text(server.origin.clone());
                                    ui.close();
                                }
                                if ui
                                    .button(R::new(lang.tr("Remove server…")).color(p.danger))
                                    .clicked()
                                {
                                    forget = Some(server.origin.clone());
                                    ui.close();
                                }
                            });
                        }
                        let (area, r) =
                            ui.allocate_exact_size(eg::vec2(68., 52.), eg::Sense::click());
                        let button =
                            eg::Rect::from_center_size(area.center(), eg::Vec2::splat(44.));
                        ui.painter().rect_filled(
                            button,
                            if r.hovered() { 14 } else { 23 },
                            if r.hovered() { p.accent } else { p.input },
                        );
                        w::icon(
                            ui.painter(),
                            button.center(),
                            i::PLUS,
                            24.,
                            if r.hovered() { p.on_accent } else { p.accent },
                        );
                        r.widget_info(|| {
                            eg::WidgetInfo::labeled(
                                eg::WidgetType::Button,
                                true,
                                lang.tr("Add a server"),
                            )
                        });
                        if w::hand(r).on_hover_text(lang.tr("Add a server")).clicked() {
                            self.open_join()
                        }
                    });
            });
        if let Some(host) = pick {
            self.switch(host)
        }
        if let Some(host) = forget {
            self.forget = Some(host)
        }
    }

    fn bar(&mut self, root: &mut eg::Ui, p: Palette) {
        let lang = self.prefs.language;
        let ctx = &root.ctx().clone();
        use eg::ViewportCommand as V;
        let maximized = ctx.input(|s| s.viewport().maximized.unwrap_or(false));
        let mut delta = 0;
        let mac = cfg!(target_os = "macos");
        let hot = !self.prefs.streamer && ctx.memory(|m| m.top_modal_layer().is_none());
        if hot
            && self.active.connected
            && !self.jump.open
            && !self.join.open
            && !self.active.picker.visible()
            && (!ctx.egui_wants_keyboard_input()
                || self.active.draft.is_empty()
                    && self.active.search.is_empty()
                    && !self.active.nav.find)
        {
            let cycle = ctx.input_mut(|input| {
                let unread = input.modifiers.shift;
                let modifiers = if unread {
                    eg::Modifiers::ALT | eg::Modifiers::SHIFT
                } else {
                    eg::Modifiers::ALT
                };
                if input.consume_key(modifiers, eg::Key::ArrowDown) {
                    Some((true, unread))
                } else if input.consume_key(modifiers, eg::Key::ArrowUp) {
                    Some((false, unread))
                } else {
                    None
                }
            });
            if let Some((forward, unread)) = cycle {
                self.direct = None;
                self.active.cycle_room(forward, unread);
            }
        }
        if hot && ctx.input_mut(|s| s.consume_key(eg::Modifiers::COMMAND, eg::Key::K)) {
            self.toggle_jump()
        }
        if hot && ctx.input_mut(|s| s.consume_key(eg::Modifiers::COMMAND, eg::Key::Comma)) {
            self.settings = true;
        }
        let navigate = hot
            && !self.active.board.open
            && !self.active.devices.open
            && !self.settings
            && !self.jump.open
            && !self.join.open
            && !self.active.picker.visible();
        if navigate {
            let keyboard = !ctx.egui_wants_keyboard_input();
            for (step, button, label, key) in [
                (-1, eg::PointerButton::Extra1, "Mouse 4", eg::Key::ArrowLeft),
                (1, eg::PointerButton::Extra2, "Mouse 5", eg::Key::ArrowRight),
            ] {
                let mouse = ctx
                    .input(|s| s.pointer.button_pressed(button) && s.modifiers.is_none())
                    && !self.history_button_reserved(label);
                if mouse || keyboard && ctx.input_mut(|s| s.consume_key(eg::Modifiers::ALT, key)) {
                    delta = step;
                    break;
                }
            }
        }
        eg::Panel::top("title")
            .exact_size(39.)
            .show_separator_line(false)
            .frame(eg::Frame::new().fill(p.rail))
            .show_inside(root, |ui| {
                let rect = ui.max_rect();
                let drag = ui.interact(rect, ui.id().with("drag"), eg::Sense::click_and_drag());
                if drag.drag_started_by(eg::PointerButton::Primary) {
                    ctx.send_viewport_cmd(V::StartDrag);
                }
                if drag.double_clicked() {
                    ctx.send_viewport_cmd(V::Maximized(!maximized));
                }
                let small = rect.width() < 690.;
                let start = if mac { 80. } else { 13. };
                let mut header = ui.new_child(
                    eg::UiBuilder::new()
                        .max_rect(rect.shrink2(eg::vec2(start, 0.)))
                        .layout(eg::Layout::left_to_right(eg::Align::Center)),
                );
                header.spacing_mut().item_spacing.x = 1.;
                for (step, g, name) in [
                    (-1, i::ARROW_LEFT, lang.tr("Back")),
                    (1, i::ARROW_RIGHT, lang.tr("Forward")),
                ] {
                    if !self.prefs.streamer
                        && header
                            .add_enabled_ui(self.history.can(step), |ui| {
                                w::tool_at(ui, p, g, name, false, 27., 16., p.muted)
                            })
                            .inner
                            .clicked()
                    {
                        delta = step
                    }
                }
                let mut controls = ui.new_child(
                    eg::UiBuilder::new()
                        .id_salt("top-controls")
                        .max_rect(rect.shrink2(eg::vec2(7., 0.)))
                        .layout(eg::Layout::right_to_left(eg::Align::Center)),
                );
                controls.spacing_mut().item_spacing.x = 2.;
                if !mac {
                    for (g, label, command) in [
                        (i::X, lang.tr("Close"), V::Close),
                        (
                            if maximized {
                                i::SQUARE_STACK
                            } else {
                                i::SQUARE
                            },
                            if maximized {
                                lang.tr("Restore")
                            } else {
                                lang.tr("Maximise")
                            },
                            V::Maximized(!maximized),
                        ),
                        (i::MINUS, lang.tr("Minimise"), V::Minimized(true)),
                    ] {
                        if w::tool_at(&mut controls, p, g, label, false, 32., 15., p.secondary)
                            .clicked()
                        {
                            if matches!(command, V::Close)
                                && (self.updates.installing()
                                    || self.tray.hide_on_close(
                                        ctx,
                                        self.prefs.close_to_tray,
                                        self.updates.installing(),
                                        self.updates.restarting,
                                    ))
                            {
                                continue;
                            }
                            ctx.send_viewport_cmd(command)
                        }
                    }
                    controls.add_space(9.);
                }
                if w::tool_at(
                    &mut controls,
                    p,
                    i::SETTINGS,
                    lang.tr("Settings"),
                    self.settings,
                    29.,
                    16.,
                    p.muted,
                )
                .clicked()
                {
                    self.settings = true
                }
                if self.active.connected
                    && !self.prefs.streamer
                    && !small
                    && w::tool_at(
                        &mut controls,
                        p,
                        i::PALETTE,
                        lang.tr("Themes and plugins"),
                        self.active.addons.open,
                        29.,
                        16.,
                        p.muted,
                    )
                    .clicked()
                {
                    self.active.addons.open = true;
                }
                let pending = self.updates.pending();
                if w::tool_at(
                    &mut controls,
                    p,
                    i::DOWNLOAD,
                    if pending {
                        lang.tr("Update available")
                    } else {
                        lang.tr("Check for updates")
                    },
                    pending,
                    29.,
                    16.,
                    if pending { p.success } else { p.muted },
                )
                .clicked()
                {
                    self.updates.open = true;
                }
                let center = rect.center() - eg::vec2(if !mac && small { 26. } else { 0. }, 0.);
                let width = if small {
                    150.
                } else {
                    (rect.width() * 0.34).min(416.)
                };
                let search = eg::Rect::from_center_size(center, eg::vec2(width, 26.));
                if self.prefs.streamer {
                    let button = ui.interact(search, ui.id().with("streamer"), eg::Sense::click());
                    ui.painter().rect_filled(search, 7, p.active);
                    w::icon(
                        ui.painter(),
                        search.center() - eg::vec2(56., 0.),
                        i::EYE_OFF,
                        16.,
                        p.accent,
                    );
                    ui.painter().text(
                        search.center() + eg::vec2(9., 0.),
                        eg::Align2::CENTER_CENTER,
                        lang.tr("Streamer Mode"),
                        eg::FontId::proportional(13.),
                        p.text,
                    );
                    if w::hand(button)
                        .on_hover_text(lang.tr("Chat & privacy settings"))
                        .clicked()
                    {
                        self.active.nav.settings = true;
                    }
                    return;
                }
                let r = ui.interact(search, ui.id().with("quick"), eg::Sense::click());
                ui.painter()
                    .rect_filled(search, 7, if r.hovered() { p.hover } else { p.nav });
                ui.painter()
                    .rect_stroke(search, 7, w::stroke(p), eg::StrokeKind::Inside);
                w::icon(
                    ui.painter(),
                    search.left_center() + eg::vec2(16., 0.),
                    i::SEARCH,
                    14.,
                    p.muted,
                );
                ui.painter().text(
                    search.left_center() + eg::vec2(31., 0.),
                    eg::Align2::LEFT_CENTER,
                    if small {
                        lang.tr("Jump to…")
                    } else {
                        lang.tr("Jump to a channel or server")
                    },
                    eg::FontId::proportional(12.5),
                    p.muted,
                );
                if width > 252. {
                    ui.painter().text(
                        search.right_center() - eg::vec2(11., 0.),
                        eg::Align2::RIGHT_CENTER,
                        w::shortcut("K"),
                        eg::FontId::proportional(11.),
                        p.muted,
                    );
                }
                if w::hand(r)
                    .on_hover_text(format!("Quick switch   {}", w::shortcut("K")))
                    .clicked()
                {
                    self.toggle_jump()
                }
            });
        self.travel(delta);
        let other = self
            .parked
            .iter()
            .find(|(_, app)| app.call.is_some())
            .map(|(host, _)| host.clone());
        if let Some(host) = other {
            let mut jump = false;
            eg::Panel::top("other-voice")
                .frame(
                    eg::Frame::new()
                        .fill(p.active)
                        .inner_margin(eg::Margin::symmetric(12, 3)),
                )
                .show_inside(root, |ui| {
                    ui.horizontal(|ui| {
                        let app = self.parked.get_mut(&host).unwrap();
                        let call = app.call.as_ref().unwrap();
                        let muted = call.audio.mute.load(std::sync::atomic::Ordering::Relaxed);
                        if w::tool(
                            ui,
                            p,
                            if muted { i::MIC_OFF } else { i::MIC },
                            "Toggle mute",
                            false,
                        )
                        .clicked()
                        {
                            call.mute(!muted);
                        }
                        let end = w::tool_at(
                            ui,
                            p,
                            i::PHONE_OFF,
                            "Leave voice",
                            false,
                            29.,
                            16.,
                            p.danger,
                        )
                        .clicked();
                        jump = w::hand(ui.link(if self.prefs.streamer {
                            "Return to voice".into()
                        } else {
                            format!(
                                "Return to voice  ·  {}  /  {}",
                                preview(&app.nav.server, 16),
                                preview(&call.name, 22)
                            )
                        }))
                        .clicked();
                        if end {
                            app.call = None
                        }
                    });
                });
            if jump {
                self.switch(host)
            }
        }
    }
    fn server_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        if !self.join.open {
            return;
        }
        let mut submit = false;
        let mut close = false;
        let modal=eg::Modal::new("new-server".into()).frame(w::panel(p)).show(ctx,|ui|{
            let width=(ctx.content_rect().width()-68.).min(392.);
            ui.set_width(width);
            ui.horizontal(|ui|{
                ui.label(bold("Add a server",21.));
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|close=w::tool(ui,p,i::X,"Cancel",false).clicked());
            });
            ui.colored_label(p.secondary,"Enter a Haven address or invite link. You’ll sign in to that server separately.");
            ui.add_space(8.);w::caption(ui,p,"Server address");
            let r=ui.edit(eg::TextEdit::singleline(&mut self.join.origin).hint_text("https://").margin(10).desired_width(width-20.));
            if std::mem::take(&mut self.join.focus){r.request_focus()}
            if r.changed(){self.join.error.clear()}
            if !self.join.error.is_empty(){ui.colored_label(p.danger,&self.join.error);}
            ui.add_space(6.);
            let known=crate::joining::target(&self.join.origin).is_ok_and(|(v,_)|self.saved.servers.iter().any(|s|s.origin==v));
            submit=(r.lost_focus()&&ui.input(|s|s.key_pressed(eg::Key::Enter)))||w::labeled(ui,p,i::ARROW_RIGHT,if known{"Switch server"}else{"Add server"},true,width,41.).clicked();
            ui.label(R::new("Only the server address is saved. Review the invitation before joining.").size(12.).color(p.muted));
        });
        if close || modal.should_close() {
            self.join = Default::default()
        } else if submit {
            self.add()
        }
    }
    fn quick_switch(&mut self, ctx: &eg::Context, p: Palette) {
        if !self.jump.open {
            return;
        }
        let mut goto = None;
        let mut add = false;
        let modal = eg::Modal::new("quick-switch".into())
            .frame(w::panel(p))
            .show(ctx, |ui| {
                let w = (ctx.content_rect().width() - 65.).min(500.);
                ui.set_width(w);
                let r = ui.edit(
                    eg::TextEdit::singleline(&mut self.jump.query)
                        .hint_text("Find a server, channel or direct message")
                        .desired_width(w - 22.)
                        .margin(11),
                );
                if std::mem::take(&mut self.jump.focus) {
                    r.request_focus()
                }
                if r.changed() {
                    self.jump.selected = 0;
                }
                let q = self.jump.query.to_lowercase();
                let mut items = vec![];
                for server in &self.saved.servers {
                    let host = &server.origin;
                    let info = server.name();
                    if let Some(app) = self.session(host) {
                        for c in &app.channels {
                            let room = title(c);
                            if !room.to_lowercase().contains(&q) {
                                continue;
                            }
                            items.push((
                                if *host == self.current { 0 } else { 2 },
                                room,
                                info.to_string(),
                                Location {
                                    host: host.clone(),
                                    room: s(c, "code").into(),
                                },
                            ))
                        }
                    }
                    if info.to_lowercase().contains(&q) || host.to_lowercase().contains(&q) {
                        items.push((
                            1,
                            info.to_string(),
                            host.clone(),
                            Location {
                                host: host.clone(),
                                room: String::new(),
                            },
                        ))
                    }
                }
                items.sort_by_key(|e| e.0);
                let n = items.len().min(60);
                let mut moved = false;
                if n > 0 {
                    self.jump.selected = self.jump.selected.min(n - 1);
                    if ui.input_mut(|s| s.consume_key(eg::Modifiers::NONE, eg::Key::ArrowDown)) {
                        self.jump.selected = (self.jump.selected + 1) % n;
                        moved = true
                    }
                    if ui.input_mut(|s| s.consume_key(eg::Modifiers::NONE, eg::Key::ArrowUp)) {
                        self.jump.selected = (self.jump.selected + n - 1) % n;
                        moved = true
                    }
                }
                let enter = ui.input(|s| s.key_pressed(eg::Key::Enter));
                eg::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 236.).clamp(134., 346.))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.;
                        for (index, (_, label, detail, place)) in items.iter().take(n).enumerate() {
                            let (rect, r) = ui.allocate_exact_size(
                                eg::vec2(ui.available_width(), 38.),
                                eg::Sense::click(),
                            );
                            if r.hovered() && ui.input(|s| s.pointer.delta() != eg::Vec2::ZERO) {
                                self.jump.selected = index;
                            }
                            let on = index == self.jump.selected;
                            if on {
                                ui.painter().rect_filled(rect, 8, p.active);
                                if moved {
                                    r.scroll_to_me(None)
                                }
                            }
                            let max = (rect.width() / 17.) as usize;
                            let painter = ui.painter_at(rect);
                            painter.text(
                                rect.left_center() + eg::vec2(10., 0.),
                                eg::Align2::LEFT_CENTER,
                                preview(label, max),
                                eg::FontId::proportional(14.),
                                if on { p.accent } else { p.text },
                            );
                            painter.text(
                                rect.right_center() - eg::vec2(10., 0.),
                                eg::Align2::RIGHT_CENTER,
                                preview(detail, max.saturating_sub(5)),
                                eg::FontId::proportional(12.),
                                p.muted,
                            );
                            if w::hand(r).clicked() || on && enter {
                                goto = Some(place.clone())
                            }
                        }
                    });
                if n == 0 {
                    ui.colored_label(p.muted, "No matching channels or servers.");
                }
                add = w::labeled(ui, p, i::PLUS, "Add a server", false, w, 36.).clicked();
            });
        if modal.should_close() || goto.is_some() || add {
            self.jump.open = false
        }
        if let Some(place) = goto {
            self.go(place)
        }
        if add {
            self.open_join()
        }
    }

    fn reminder_notice(&mut self, root: &mut eg::Ui, p: Palette) {
        if self.prefs.streamer || self.active.inbox.open() {
            return;
        }
        let Some(owner) = std::iter::once(&mut self.active)
            .chain(self.parked.values_mut())
            .find(|a| {
                a.connected && a.retry.is_none() && a.identity["status"] != "dnd" && a.inbox.due()
            })
        else {
            return;
        };
        let mut view = false;
        eg::Panel::top("reminder-due")
            .frame(
                eg::Frame::new()
                    .fill(p.active)
                    .inner_margin(eg::Margin::symmetric(10, 4)),
            )
            .show_inside(root, |ui| {
                ui.horizontal(|ui| {
                    ui.label(w::glyph(i::BELL, 17., p.accent));
                    ui.label(bold("Message reminder", 13.).color(p.text));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if w::tool(ui, p, i::CHECK, "Mark reminder done", false).clicked() {
                            owner.inbox.complete(false);
                        }
                        if w::tool(ui, p, i::CLOCK_3, "Snooze for 10 minutes", false).clicked() {
                            owner.inbox.complete(true);
                        }
                        view = w::hand(ui.button("View")).clicked();
                    });
                });
            });
        if view {
            let host = owner.host.clone();
            self.switch(host);
            self.active.open_inbox(true);
        }
    }
    fn muted_speech_notice(&mut self, ctx: &eg::Context, p: Palette) {
        let Some((app, call)) = std::iter::once(&self.active)
            .chain(self.parked.values())
            .find_map(|app| {
                let call = app.call.as_ref()?;
                call.audio.muted_speech().then_some((app, call))
            })
        else {
            return;
        };
        if self.prefs.streamer
            || call.screen.live()
            || ctx.memory(|m| m.top_modal_layer().is_some())
        {
            return;
        }
        // Float over the conversation. A short warning should not move the
        // message list, take keyboard focus, or open another window.
        let mut back = false;
        eg::Area::new("talking-while-muted".into())
            .anchor(eg::Align2::CENTER_TOP, eg::vec2(0., 50.))
            .order(eg::Order::Foreground)
            .movable(false)
            .show(ctx, |ui| {
                w::panel(p)
                    .inner_margin(eg::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(w::glyph(i::MIC_OFF, 17., p.danger));
                            ui.label(bold("You’re muted", 14.).color(p.text));
                            // If the user has switched servers, show them
                            // which call is active before offering Unmute.
                            if app.host != self.active.host {
                                back = w::hand(ui.button("Back to call")).clicked();
                            } else if w::hand(ui.button("Unmute")).clicked()
                                && call.audio.muted_speech()
                            {
                                call.mute(false);
                            }
                            if w::tool(ui, p, i::X, "Dismiss warning", false).clicked() {
                                call.audio.dismiss_muted_speech();
                            }
                        });
                    });
            });
        if back {
            self.go(Location {
                host: app.host.clone(),
                room: call.code.clone(),
            });
        }
    }
    fn audio_notice(&mut self, root: &mut eg::Ui, p: Palette) {
        let Some((app, audio, reason)) = std::iter::once(&self.active)
            .chain(self.parked.values())
            .find_map(|app| {
                let audio = &app.call.as_ref()?.audio;
                Some((app, audio, audio.device_notice()?))
            })
        else {
            return;
        };
        let fault = audio.unavailable();
        let tint = if fault { p.danger } else { p.success };
        let deaf = audio.deaf.load(std::sync::atomic::Ordering::Relaxed);
        let mut open = false;
        eg::Panel::top("audio-notice")
            .frame(
                eg::Frame::new()
                    .fill(p.active)
                    .inner_margin(eg::Margin::symmetric(10, 4)),
            )
            .show_inside(root, |ui| {
                ui.horizontal(|ui| {
                    ui.label(w::glyph(i::MIC_OFF, 17., tint));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if !fault && w::tool(ui, p, i::X, "Dismiss", false).clicked() {
                            audio.dismiss_device_notice();
                        }
                        open = w::hand(ui.button("Devices")).clicked();
                        let state = if deaf {
                            "Mic muted · Deafened"
                        } else {
                            "Mic muted"
                        };
                        let text = if ui.available_width() < 330. {
                            format!("{reason}\n{state}")
                        } else {
                            format!("{reason}  ·  {state}")
                        };
                        ui.with_layout(eg::Layout::left_to_right(eg::Align::Center), |ui| {
                            ui.add(eg::Label::new(bold(text, 13.).color(tint)).wrap());
                        });
                    });
                });
            });
        if open {
            self.switch(app.host.clone());
            self.active.open_audio_devices();
        }
    }
    fn incoming_call(&mut self, root: &mut eg::Ui, p: Palette) {
        let mut apps = std::iter::once(&self.active).chain(self.parked.values());
        let Some((app, ring)) = apps.find_map(|a| a.feedback.incoming().map(|r| (a, r))) else {
            return;
        };
        let Some(channel) = app
            .channels
            .iter()
            .find(|c| c["code"] == ring.code && crate::flag(c, "is_dm"))
        else {
            return;
        };
        if !app.connected {
            return;
        }
        let busy = self.active.call.is_some() || self.parked.values().any(|s| s.call.is_some());
        let host = app.host.clone();
        let code = ring.code.clone();
        let mut answer = false;
        let mut decline = false;
        let mut dismiss = false;
        eg::Panel::top("incoming-dm-call")
            .frame(
                eg::Frame::new()
                    .fill(p.active)
                    .inner_margin(eg::Margin::symmetric(12, 7)),
            )
            .show_inside(root, |ui| {
                ui.horizontal(|ui| {
                    ui.label(w::glyph(i::PHONE_INCOMING, 19., p.success));
                    let label = if crate::flag(channel, "is_group") {
                        format!("{} • {}", ring.caller, s(channel, "name"))
                    } else {
                        ring.caller.clone()
                    };
                    let desc = format!("{} is calling", clean_label(&label));
                    let room = if busy {
                        "Leave your call to answer".into()
                    } else {
                        app.nav.server.clone()
                    };
                    let width = (ui.available_width() - 240.).max(80.);
                    ui.allocate_ui_with_layout(
                        eg::vec2(width, 38.),
                        eg::Layout::top_down(eg::Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 0.;
                            ui.add(eg::Label::new(bold(&desc, 15.)).truncate())
                                .on_hover_text(desc);
                            ui.add(
                                eg::Label::new(R::new(room).color(p.secondary).size(12.))
                                    .truncate(),
                            );
                        },
                    );
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        dismiss = w::tool(ui, p, i::X, "Dismiss on this device", false).clicked();
                        decline =
                            w::labeled(ui, p, i::PHONE_OFF, "Decline", false, 89., 32.).clicked();
                        if !busy
                            && channel["voice_enabled"] != false
                            && channel["voice_enabled"] != 0
                        {
                            answer = w::labeled(ui, p, i::PHONE, "Answer", true, 92., 32.)
                                .on_hover_text("Join with your voice settings")
                                .clicked();
                        }
                    });
                });
            });
        if answer {
            let channel = channel.clone();
            self.switch(host);
            if self.active.active["code"] != code {
                self.active.select(channel);
            }
            self.active.feedback.finish(&code);
            self.active.join_voice();
        } else if dismiss || decline {
            let app = if self.active.host == host {
                Some(&mut self.active)
            } else {
                self.parked.get_mut(&host)
            };
            if let Some(app) = app {
                app.feedback.finish(&code);
                if decline {
                    app.emit("dm-call-decline", serde_json::json!({"code":code}));
                }
            }
        }
    }

    fn settings(&mut self, ctx: &eg::Context, p: Palette) {
        self.show_options(ctx, p);
        if self.forget.is_some() || self.active.nav.signout {
            let mut finish = false;
            let mut close = false;
            let removing = self.forget.is_some();
            let guest = self.active.guest() && !removing;
            let host = self.forget.clone().unwrap_or_else(|| self.current.clone());
            let modal=eg::Modal::new("leave-server".into()).frame(w::panel(p)).show(ctx,|ui|{
                ui.set_width(350.);
                ui.label(bold(if removing{"Remove server?"}else{"Sign out?"},20.));
                ui.colored_label(p.secondary,&host);
                ui.label(if removing{"This signs you out and removes this shortcut on this device. Your account and messages remain on the server."}else if guest{"End this guest session. Your saved member sign-in stays on this device."}else{"This clears the saved sign-in for this server on this device. Your other sessions will stay open."});
                if self.session(&host).is_some_and(busy){ui.colored_label(p.danger,"Any open voice call, pending transfers and unsent drafts here will be lost.");}
                ui.horizontal(|ui|{
                    if ui.button("Cancel").clicked(){close=true}
                    finish=ui.button(bold(if removing{"Remove server"}else{"Sign out"},14.).color(p.danger)).clicked();
                });
            });
            if finish || close || modal.should_close() {
                self.active.nav.signout = false;
                self.forget = None
            }
            if finish {
                if !guest {
                    if let Err(reason) = crate::access::forget(&host) {
                        self.active.status = reason.into();
                        return;
                    }
                }
                if removing {
                    self.remove(&host)
                } else {
                    self.active.disconnect()
                }
            }
        }
    }
}
fn busy(app: &App) -> bool {
    app.call.is_some()
        || !app.draft.is_empty()
        || !app.nav.drafts.is_empty()
        || app.outbox.has_work()
        || app.note.is_some()
        || app.files.pending.is_some()
        || !app.files.attachments.is_empty()
        || app.files.busy()
        || app.board.busy()
        || app.board.recording()
        || app.nav.edit.is_some()
}
pub(crate) fn resize(ctx: &eg::Context) {
    use eg::{CursorIcon as Icon, ResizeDirection as D};
    if cfg!(target_os = "macos")
        || ctx.input(|s| {
            s.viewport().maximized == Some(true) || s.viewport().fullscreen == Some(true)
        })
        || ctx.memory(|m| m.top_modal_layer().is_some())
    {
        return;
    }
    let Some(pointer) = ctx.pointer_hover_pos() else {
        return;
    };
    let rect = ctx.content_rect();
    let (left, right, top, bottom) = (
        pointer.x < rect.left() + 5.,
        pointer.x > rect.right() - 5.,
        pointer.y < rect.top() + 5.,
        pointer.y > rect.bottom() - 5.,
    );
    let (dir, cursor) = match (left, right, top, bottom) {
        (true, _, true, _) => (D::NorthWest, Icon::ResizeNwSe),
        (_, true, _, true) => (D::SouthEast, Icon::ResizeNwSe),
        (true, _, _, true) => (D::SouthWest, Icon::ResizeNeSw),
        (_, true, true, _) => (D::NorthEast, Icon::ResizeNeSw),
        (true, _, _, _) => (D::West, Icon::ResizeHorizontal),
        (_, true, _, _) => (D::East, Icon::ResizeHorizontal),
        (_, _, true, _) => (D::North, Icon::ResizeVertical),
        (_, _, _, true) => (D::South, Icon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|s| s.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(eg::ViewportCommand::BeginResize(dir));
    }
}
impl eframe::App for Desktop {
    fn raw_input_hook(&mut self, ctx: &eg::Context, input: &mut eg::RawInput) {
        if input.viewport_id == eg::ViewportId::ROOT {
            self.overlay.toggles.input(input);
            self.active.devices.capture_mute(input);
            self.active.board.capture_binding(input);
            w::edit_input(ctx, input);
        }
    }
    fn clear_color(&self, _: &eg::Visuals) -> [f32; 4] {
        [0.; 4]
    }
    fn ui(&mut self, root: &mut eg::Ui, frame: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        crate::motion::configure(ctx, self.prefs.reduce_motion);
        self.poll(ctx);
        let unread = if self.prefs.tray_badge && !self.prefs.streamer {
            std::iter::once(&self.active)
                .chain(self.parked.values())
                .filter(|a| a.connected)
                .map(App::unread_total)
                .fold(0u64, u64::saturating_add)
                .min(100) as u8
        } else {
            0
        };
        let call_owner = if self.active.call.is_some() {
            &mut self.active
        } else {
            self.parked
                .values_mut()
                .find(|a| a.call.is_some())
                .unwrap_or(&mut self.active)
        };
        self.tray
            .update(ctx, call_owner, self.updates.installing(), unread);
        let p = self.active.colors();
        self.active.apply_colors(ctx, p);
        // A tray action or socket event can end the call during this frame.
        let gaming = self.sync_game_mode(ctx);
        if gaming {
            self.game_mode_window(root, p);
        } else {
            self.bar(root, p);
            self.audio_notice(root, p);
            self.reminder_notice(root, p);
            if !self.prefs.streamer {
                self.incoming_call(root, p);
                self.rail(root, p);
            }
        }
        self.active.nav.other_voice = self.parked.values().any(|app| app.call.is_some());
        self.active.window_handle = crate::voice::screen::ui::parent(frame);
        let owner = if self.active.call.is_some() || self.active.board.practice() {
            &self.active
        } else {
            self.parked
                .values()
                .find(|a| a.call.is_some())
                .unwrap_or(&self.active)
        };
        if self.overlay.screenshot(ctx, &self.active, owner)
            && !self.settings
            && !self.jump.open
            && !self.join.open
        {
            self.active.begin_screenshot(ctx);
        }
        if !gaming {
            self.workspace(root, p);
            if !self.prefs.streamer {
                self.quick_switch(ctx, p);
                self.server_dialog(ctx, p);
            }
            self.settings(ctx, p);
            self.show_release_guide(ctx, p);
        }
        self.active.art.end_frame();
        self.muted_speech_notice(ctx, p);
        if self.prefs != self.active.prefs {
            self.apply_preferences(ctx);
            ctx.request_repaint();
        }
        if ctx.input(|s| s.viewport().close_requested())
            && (self.updates.installing()
                || self.tray.hide_on_close(
                    ctx,
                    self.prefs.close_to_tray,
                    self.updates.installing(),
                    self.updates.restarting,
                ))
        {
            ctx.send_viewport_cmd(eg::ViewportCommand::CancelClose)
        }
        resize(ctx);
        let current_call = self.active.call.is_some();
        let owner = if self.active.board.practice() || self.active.call.is_some() {
            &mut self.active
        } else {
            self.parked
                .values_mut()
                .find(|a| a.call.is_some())
                .unwrap_or(&mut self.active)
        };
        self.overlay.update(ctx, owner, current_call);
        let caller = std::iter::once(&mut self.active)
            .chain(self.parked.values_mut())
            .find(|a| a.call.is_some());
        let host = caller.as_ref().map(|a| a.host.clone());
        if let Some(action) = self.game.update(ctx, caller) {
            if let Some(host) = host {
                self.switch(host);
            }
            self.tray.show(ctx);
            if let Some(call) = &mut self.active.call {
                match action {
                    crate::game::Return::Share
                        if call.screen.has_streams && !self.prefs.streamer =>
                    {
                        call.screen
                            .choose(ctx, crate::voice::screen::ui::parent(frame));
                    }
                    crate::game::Return::Sounds
                        if self.active.addons.wheel() && !self.prefs.streamer =>
                    {
                        self.active.board.open_list()
                    }
                    crate::game::Return::Clip if !self.prefs.streamer => self.active.call_clip(),
                    crate::game::Return::Health if !self.prefs.streamer => {
                        self.active.open_call_health()
                    }
                    crate::game::Return::Devices => self.active.open_audio_devices(),
                    _ => {}
                }
            }
        }
        self.active.follow_haven_links(ctx);
        self.notifications.read_speech(ctx, &mut self.active);
        self.notifications
            .update(std::iter::once(&mut self.active).chain(self.parked.values_mut()));
        if self.notifications.desktop_alerts(
            ctx,
            std::iter::once(&mut self.active).chain(self.parked.values_mut()),
        ) {
            self.tray.show(ctx);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn translated_controls_leave_room_names_and_message_text_alone() {
        use crate::language::Language;
        use serde_json::json;
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        Palette::default().apply(&ctx);
        let badge = ctx.load_texture(
            "test",
            eg::ColorImage::filled([2, 2], C::WHITE),
            Default::default(),
        );
        let mut saved = Bookmarks::default();
        saved.put("https://example.org", "Settings");
        let mut desktop = Desktop::with_bookmarks(badge, saved, Default::default());
        let app = &mut desktop.active;
        app.identity = json!({"id":1,"username":"Test"});
        app.connected = true;
        app.channels = vec![
            json!({"id":5, "code":"general", "name":"Reading"}),
            json!({"id":6, "code":"chat", "category":"Channels", "name":"Chat"}),
        ];
        app.active = app.channels[0].clone();
        app.messages = vec![
            json!({"id":1,"username":"Alex","user_id":2,"content":"Share screen","created_at":"2026-01-20T16:45:00Z"}),
        ];
        for language in [Language::German, Language::French, Language::Spanish] {
            desktop.prefs.language = language;
            desktop.apply_preferences(&ctx);
            for size in [eg::vec2(520., 480.), eg::vec2(1180., 820.)] {
                let mut labels = Vec::new();
                for _ in 0..3 {
                    let out = ctx.run_ui(
                        eg::RawInput {
                            screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, size)),
                            ..Default::default()
                        },
                        |root| {
                            desktop.rail(root, Palette::default());
                            desktop.active.chat(root);
                        },
                    );
                    labels = out
                        .shapes
                        .into_iter()
                        .filter_map(|s| match s.shape {
                            eg::Shape::Text(t)
                                if s.clip_rect.contains(t.pos + eg::vec2(1., 4.)) =>
                            {
                                Some(t.galley.text().to_owned())
                            }
                            _ => None,
                        })
                        .collect();
                }
                let has = |want: &str| labels.iter().any(|v: &String| v == want);
                assert!(
                    has("Reading") && has("Share screen"),
                    "{size:?} {language:?} {labels:?}"
                );
                if size.x > 900. {
                    assert!(
                        has("CHANNELS") && has(language.tr("CHANNELS")),
                        "{labels:?}"
                    );
                }
            }
        }
    }
    #[test]
    fn no_credentials_or_duplicates_in_bookmarks() {
        let mut saved = Bookmarks::default();
        assert!(!saved.put("https://name:password@example.org", "invalid"));
        assert!(!saved.put("https://example.org/private", "invalid"));
        assert!(saved.put("EXAMPLE.org/", "One"));
        assert!(!saved.put("https://example.org:443", ""));
        assert!(saved.put("two.example.org", "Two"));
        assert_eq!(saved.servers.len(), 2);
        let encoded = serde_json::to_string(&saved).unwrap();
        assert!(!encoded.contains("password"));
        assert!(!encoded.contains("private"));
        assert_eq!(saved.servers[0].label, "One");
    }
    #[test]
    fn each_server_keeps_its_own_state() {
        let ctx = eg::Context::default();
        let image = ctx.load_texture(
            "test",
            eg::ColorImage::filled([2, 2], C::WHITE),
            Default::default(),
        );
        let mut ui = Desktop::new(image);
        ui.current = "https://one.example".into();
        ui.active.connected = true;
        ui.active.host = ui.current.clone();
        ui.active.draft = "draft".into();
        ui.active.token = "local-memory-only".into();
        ui.saved.current = "https://two.example".into();
        ui.switch(ui.saved.current.clone());
        assert!(ui.active.token.is_empty());
        assert!(ui.active.draft.is_empty());
        ui.saved.current = "https://one.example".into();
        ui.switch(ui.saved.current.clone());
        assert_eq!(ui.active.draft, "draft");
    }
}
