//! One native preferences window. Only the contents of each page scroll,
//! keeping navigation, the close button and staged server edits in reach.
use super::*;
use crate::admin::Section;
use crate::preferences::Panel as ChatPanel;
use crate::widgets::dialog::{self, region};
mod navigation;
use navigation::VoicePage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Page {
    #[default]
    Account,
    Chat,
    Voice,
    Notifications,
    Game,
    Shortcuts,
    Updates,
    Hosting,
    Server(Section),
}
fn soundcheck_search(query: &str) -> bool {
    matches!(
        query,
        "soundcheck" | "sound check" | "calibrate" | "calibration" | "mic setup"
    )
}
fn mute_search(query: &str) -> bool {
    matches!(
        query,
        "mute"
            | "muted"
            | "talking while muted"
            | "speaking while muted"
            | "mute warning"
            | "push to mute"
            | "speech reminder"
            | "speak while muted"
            | "input mode"
    )
}
fn effect_search(query: &str) -> bool {
    !query.is_empty()
        && (matches!(
            query,
            "voice changer"
                | "pitch"
                | "effect"
                | "effects"
                | "neural"
                | "neural voices"
                | "neural voice"
                | "scouser neural"
                | "scouse"
                | "pronunciation"
                | "change pronunciation"
                | "8bit"
                | "8 bit"
        ) || crate::voice::effects::Preset::ALL[1..]
            .iter()
            .any(|preset| preset.label().to_ascii_lowercase().contains(query)))
}
impl Page {
    const LOCAL: [Page; 8] = [
        Self::Account,
        Self::Chat,
        Self::Notifications,
        Self::Voice,
        Self::Game,
        Self::Shortcuts,
        Self::Updates,
        Self::Hosting,
    ];
    fn info(self) -> (&'static str, char, &'static str) {
        match self {
            Self::Account => (
                "My account",
                i::USER_ROUND,
                "Profile, themes, plugins and encrypted messages",
            ),
            Self::Chat => (
                "Chat & privacy",
                i::SHIELD_CHECK,
                "Manage messages, read receipts, link previews and screenshots",
            ),
            Self::Voice => (
                "Voice & audio",
                i::HEADSET,
                "Microphone, speakers, push to talk, noise suppression and effects",
            ),
            Self::Notifications => (
                "Notifications",
                i::BELL,
                "Desktop alerts, sounds and spoken messages",
            ),
            Self::Game => (
                "Call overlays",
                i::GAMEPAD_2,
                "In-game speakers and floating call controls",
            ),
            Self::Shortcuts => (
                "Shortcuts",
                i::KEYBOARD,
                "Keyboard shortcuts for chat and calls",
            ),
            Self::Hosting => (
                "Local hosting",
                i::FOLDER_OPEN,
                "Run an installed Haven server on this computer",
            ),
            Self::Updates => (
                "Startup & updates",
                i::DOWNLOAD,
                "Choose when Haven opens and manage updates on this device",
            ),
            Self::Server(s) => s.info(),
        }
    }
    fn localized(self, lang: crate::language::Language) -> (&'static str, char, &'static str) {
        let (name, icon, hint) = self.info();
        (lang.tr(name), icon, lang.tr(hint))
    }
    fn visible(self, app: &App) -> bool {
        if app.prefs.streamer {
            return matches!(self, Self::Chat | Self::Updates)
                || self == Self::Voice && app.connected;
        }
        match self {
            Self::Server(section) => {
                app.can_admin()
                    && app.access_rights.permits(section)
                    && (section != Section::Sounds || app.addons.wheel())
            }
            Self::Account => app.connected,
            _ => true,
        }
    }
    fn matches(self, app: &App, query: &str) -> bool {
        if !self.visible(app) {
            return false;
        }
        if query.is_empty() {
            return true;
        }
        let (label, _, hint) = self.info();
        let (name, _, help) = self.localized(app.prefs.language);
        if name.to_lowercase().contains(query) || help.to_lowercase().contains(query) {
            return true;
        }
        let keywords = match self {
            Self::Account if navigation::account_result(query).is_some() => return true,
            Self::Voice if VoicePage::find(app, query).is_some() => return true,
            Self::Chat if ChatPanel::from_query(query) != ChatPanel::General => return true,
            Self::Server(section) => {
                return section.matches(query, &app.access_rights)
                    || app.nav.server.to_lowercase().contains(query);
            }
            Self::Account => {
                "add server sign out profile status account picture shape avatar appearance \
                themes light dark editor extensions security encryption keys passwords"
            }
            Self::Chat => {
                "privacy delay undo send message general streamer mode reduce motion \
                animation accessibility"
            }
            Self::Hosting=>"start local server host folder node.js port stop",
            Self::Updates => {
                "start at login login items start up startup autostart sign in launch \
                automatically boot download install releases what's new what’s new whats new \
                release notes changelog system tray menu bar close hide unread badge keep running"
            }
            Self::Voice => {
                "device echo cancellation aec krisp suppression voice changer filter volume gain mic test \
                soundcheck sound check calibrate calibration output balance soundboard ducking \
                deafen headset disconnect call health latency jitter packet loss connection ping"
            }
            Self::Notifications => "desktop notification alerts sounds mute volume cue preview elevenlabs tts speech aloud",
            Self::Game => {
                "games game mode haven game mode background pause focus memory cpu gpu performance overlay people highlight speaker mini panel transparency window"
            }
            Self::Shortcuts => {
                "keybind binding record shortcut soundboard wheel mouse key combination toggle microphone mute deafen hotkey global"
            }
        };
        keywords.contains(query)
            || label.to_lowercase().contains(query)
            || hint.to_lowercase().contains(query)
    }
    fn first(app: &App) -> Page {
        if app.prefs.streamer {
            Self::Chat
        } else if app.connected {
            Self::Account
        } else {
            Self::Updates
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Page(Page),
    Close,
    Profile,
    Add,
    Local,
    SignOut,
    Themes(&'static str),
    Keys,
    Security,
    Soundboard,
    Wheel,
    News,
}
#[derive(Default)]
pub(super) struct Dialog {
    live: bool,
    page: Page,
    chat: ChatPanel,
    search: String,
    menu: bool,
    leaving: Option<Destination>,
    reset_scroll: bool,
    startup: super::startup::Startup,
}
impl Dialog {
    pub(super) fn private(&mut self) {
        self.search.clear();
        self.leaving = None;
        self.menu = false;
        self.reset_scroll = true;
    }
}

fn account(ui: &mut eg::Ui, p: Palette, app: &App) -> Option<Destination> {
    let mut dest = None;
    let lang = app.prefs.language;
    let user = &app.identity;
    ui.spacing_mut().item_spacing.y = 10.;
    dialog::group(ui, p, |ui| {
        ui.horizontal(|ui| {
            let compact = ui.available_width() < 470.;
            let size = if compact { 46. } else { 58. };
            let (area, _) = ui.allocate_exact_size(eg::Vec2::splat(size), eg::Sense::hover());
            app.avatar_at(ui, p, user, area, p.card, true);
            let (button, width) = if compact {
                (lang.tr("Edit profile"), 118.)
            } else {
                (lang.tr("Edit profile & status"), 192.)
            };
            ui.add_space(5.);
            let space = ui.available_width() - width - ui.spacing().item_spacing.x;
            ui.allocate_ui_with_layout(
                eg::vec2(space, size),
                eg::Layout::top_down(eg::Align::Min),
                |ui| {
                    ui.set_width(space);
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.add(eg::Label::new(bold(crate::people::display(user), 19.)).truncate());
                    ui.add(
                        eg::Label::new(
                            R::new(format!("@{}  ·  {}", s(user, "username"), app.nav.server))
                                .size(13.)
                                .color(p.secondary),
                        )
                        .truncate(),
                    );
                    let text = s(user, "statusText");
                    if !compact && !text.is_empty() {
                        ui.add(
                            eg::Label::new(R::new(text).size(12.).color(p.secondary)).truncate(),
                        );
                    }
                },
            );
            if w::labeled(ui, p, i::USER_ROUND_PEN, button, true, width, 36.).clicked() {
                dest = Some(Destination::Profile);
            }
        });
    });
    if app.addons.gallery_choice(ui, p).clicked() {
        dest = Some(Destination::Themes(""));
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.;
        let guest = app.guest();
        let width = if guest {
            ui.available_width()
        } else {
            (ui.available_width() - 10.) * 0.5
        };
        if !guest
            && dialog::choice(
                ui,
                p,
                width,
                i::LOCK_KEYHOLE,
                lang.tr("Encrypted messages"),
                lang.tr("Manage keys for direct messages"),
            )
            .clicked()
        {
            dest = Some(Destination::Keys);
        }
        if dialog::choice(
            ui,
            p,
            width,
            i::CIRCLE_PLUS,
            lang.tr("Add a server"),
            lang.tr("Connect to another Haven community"),
        )
        .clicked()
        {
            dest = Some(Destination::Add);
        }
    });
    ui.spacing_mut().item_spacing.y = 5.;
    ui.separator();
    ui.add_space(3.);
    ui.horizontal_wrapped(|ui| {
        if app.security_available() && w::hand(ui.button(lang.tr("Account security"))).clicked() {
            dest = Some(Destination::Security);
        }
        if w::hand(ui.button(R::new(lang.tr("Sign out of this server")).color(p.danger))).clicked()
        {
            dest = Some(Destination::SignOut);
        }
    });
    dest
}

fn tray_status(ui: &mut eg::Ui, p: Palette, tray: bool) {
    ui.horizontal_wrapped(|ui| {
        let color = if tray { p.success } else { p.muted };
        ui.label(w::glyph(
            if tray {
                i::CIRCLE_CHECK
            } else {
                i::CIRCLE_ALERT
            },
            16.,
            color,
        ));
        let label = if !tray && cfg!(target_os = "macos") {
            "Menu bar icon unavailable"
        } else if !tray {
            "System tray unavailable"
        } else if cfg!(target_os = "macos") {
            "Haven is in the menu bar"
        } else {
            "Haven is in the system tray"
        };
        ui.label(R::new(label).color(p.secondary).size(13.));
    });
}

fn shortcuts(ui: &mut eg::Ui, p: Palette, app: &App) -> Option<Destination> {
    let sounds = app.connected && app.addons.wheel();
    let mut dest = None;
    if sounds {
        w::caption(ui, p, "In-game soundboard");
        w::dim(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                w::keycap(ui, p, &app.board.shortcut_label());
                if !app.board.enabled() {
                    ui.colored_label(p.muted, "Off");
                }
                if w::labeled(ui, p, i::KEYBOARD, "Set wheel shortcut", false, 174., 34.).clicked()
                {
                    dest = Some(Destination::Wheel);
                }
            });
        });
        ui.add_space(8.);
    }
    for (group, entries) in [
        (
            "Navigation",
            vec![
                ("Find a channel or DM", w::shortcut("K")),
                ("Open settings", w::shortcut(",")),
                ("Toggle Streamer Mode", w::shortcut("Shift + Y")),
                ("Back or forward", "Alt + Left / Right".into()),
                ("Previous or next channel", "Alt + Up / Down".into()),
                ("Jump to unread", "Alt + Shift + Up / Down".into()),
            ],
        ),
        (
            "Messages",
            vec![
                ("Emoji picker", w::shortcut("E")),
                ("Inbox and saved messages", w::shortcut("Shift + U")),
                ("Shared media", w::shortcut("Shift + G")),
                ("Paste image", w::shortcut("Shift + I")),
                ("Take a screenshot", w::shortcut("Shift + P")),
                ("New line", "Shift + Enter".into()),
                ("Schedule message", w::shortcut("Enter")),
                ("Commands", "/".into()),
            ],
        ),
        (
            "Soundboard",
            vec![("Open sounds", "Alt + Shift + S".into())],
        ),
    ] {
        if !sounds && group == "Soundboard" {
            continue;
        }
        w::caption(ui, p, group);
        w::dim(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (what, key) in entries {
                ui.horizontal_wrapped(|ui| {
                    ui.label(what);
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        ui.label(R::new(key).color(p.secondary).size(13.));
                    });
                });
            }
        });
        ui.add_space(8.);
    }
    dest
}

impl Desktop {
    pub(super) fn close_options(&mut self) {
        if self.updates.installing() {
            return;
        }
        if self.options.live {
            self.active.admin.reset();
            self.hosting.hide();
            self.active.devices.close();
            self.notifications.flush();
            self.updates.close();
        }
        self.overlay.toggles.clear();
        self.options = Default::default();
        self.settings = false;
    }
    fn navigate_local(&mut self, page: Page) {
        let query = self.options.search.trim().to_lowercase();
        if page == Page::Chat && !query.is_empty() {
            self.options.chat = ChatPanel::from_query(&query);
        }
        if page == Page::Voice {
            if let Some(spot) = VoicePage::find(&self.active, &query) {
                if self.active.devices.open {
                    self.active.devices.close();
                }
                spot.open(&mut self.active);
            } else if !self.active.devices.open {
                self.active.open_voice();
            }
        } else {
            self.active.devices.close();
        }
        if !matches!(page, Page::Server(_)) {
            self.options.search.clear();
        }
        self.options.reset_scroll = true;
    }
    fn destination(&mut self, ctx: &eg::Context, dest: Destination, confirmed: bool) {
        if self.updates.installing() || self.active.admin.waiting() {
            return;
        }
        if matches!(
            dest,
            Destination::Profile
                | Destination::Themes(_)
                | Destination::Keys
                | Destination::Security
                | Destination::Add
                | Destination::SignOut
        ) && !Page::Account.visible(&self.active)
        {
            return;
        }
        if let Destination::Page(page) = dest {
            if !page.visible(&self.active) {
                return;
            }
            self.options.menu = false;
            if page == self.options.page && self.options.live {
                if !self.options.search.is_empty() {
                    self.navigate_local(page);
                }
                ctx.request_repaint();
                return;
            }
        }
        if self.active.admin.dirty() && !confirmed {
            self.options.leaving = Some(dest);
            self.options.menu = false;
            return;
        }
        self.active.admin.reset();
        self.hosting.hide();
        if let Destination::Page(page) = dest {
            self.settings = true;
            self.options.page = page;
            self.options.live = true;
            self.options.leaving = None;
            self.options.reset_scroll = true;
            self.options.startup = Default::default();
            self.navigate_local(page);
            if page != Page::Updates {
                self.updates.close();
            }
            self.notifications.flush();
            if matches!(page, Page::Server(_)) {
                self.active
                    .emit("get-server-settings", serde_json::json!({}));
            }
        } else {
            self.close_options();
            match dest {
                Destination::Profile => {
                    if let Some(id) = self.active.identity["id"].as_i64() {
                        self.active.open_profile(id);
                        self.active.start_profile_edit();
                    }
                }
                Destination::Themes(query) => self.active.addons.open_gallery(query),
                Destination::Keys if !self.active.guest() => {
                    self.active.dm.show(&self.active.active)
                }
                Destination::Security => self.active.open_security(),
                Destination::SignOut => self.active.nav.signout = true,
                Destination::Add => self.open_join(),
                Destination::Local
                    if Page::Hosting.visible(&self.active) && !self.active.sharing_display() =>
                {
                    if let Some(address) = self.hosting.address() {
                        self.open_join();
                        self.join.origin = address;
                    }
                }
                Destination::Soundboard => self.active.board.open_list(),
                Destination::Wheel => self.active.board.open_wheel_settings(),
                Destination::News => self.news.open(),
                _ => {}
            }
        }
        ctx.request_repaint();
    }
    fn page(&mut self, ui: &mut eg::Ui, p: Palette, refresh_devices: bool) -> Option<Destination> {
        if self.options.page != Page::Shortcuts {
            self.overlay.toggles.clear();
        }
        match self.options.page {
            Page::Account => return account(ui, p, &self.active),
            Page::Chat => {
                let before = self.prefs;
                self.prefs.page(
                    ui,
                    p,
                    self.options.chat,
                    &self.overlay.screenshot_error,
                    &mut self.preview_cache,
                );
                if self.options.chat == ChatPanel::General && !self.prefs.streamer {
                    self.active.receipt_settings(ui, p);
                }
                if before != self.prefs {
                    self.prefs_error = self.prefs.save().is_err();
                    ui.ctx().request_repaint();
                }
                if self.prefs_error {
                    ui.colored_label(p.danger, "Couldn’t save chat settings on this device.");
                }
            }
            Page::Voice => self.active.voice_page(ui, p, refresh_devices),
            Page::Notifications => {
                self.notifications
                    .page(ui, p, &self.active.devices.devices.output)
            }
            Page::Game => {
                self.game_mode_setting(ui, p);
                let other_call = self.parked.values().find(|app| app.call.is_some());
                self.game.settings(ui, p, &mut self.active, other_call);
            }
            Page::Shortcuts => {
                self.overlay.toggles.page(ui, p, &self.active);
                return shortcuts(ui, p, &self.active);
            }
            Page::Hosting => {
                return self
                    .hosting
                    .page(ui, p, self.active.sharing_display())
                    .then_some(Destination::Local)
            }
            Page::Updates => {
                if w::labeled(
                    ui,
                    p,
                    i::SPARKLES,
                    "What’s new",
                    false,
                    ui.available_width(),
                    37.,
                )
                .clicked()
                {
                    return Some(Destination::News);
                }
                ui.add_space(6.);
                self.options.startup.page(ui, p);
                let available = self.tray.available();
                tray_status(ui, p, available);
                let before = self.prefs;
                ui.add_enabled_ui(available, |ui| {
                    w::dialog::switch(
                        ui,
                        p,
                        &mut self.prefs.close_to_tray,
                        if cfg!(target_os = "macos") {
                            "Keep running in the menu bar on close"
                        } else {
                            "Close to system tray"
                        },
                    );
                    w::dialog::hint(
                        ui,
                        p,
                        "Calls stay connected. Use Quit Haven Native from the icon to exit.",
                    );
                    w::dialog::switch(ui, p, &mut self.prefs.tray_badge, "Show unread indicator");
                    w::dialog::hint(
                        ui,
                        p,
                        "Combines servers without showing names. Hidden in Streamer Mode.",
                    );
                });
                if before != self.prefs {
                    self.prefs_error = self.prefs.save().is_err();
                    ui.ctx().request_repaint();
                }
                if self.prefs_error {
                    ui.colored_label(p.danger, "Couldn’t save desktop settings.");
                }
                ui.add_space(12.);
                w::caption(ui, p, "Updates");
                let work = busy(&self.active) || self.parked.values().any(busy);
                self.updates.page(ui, p, work);
            }
            Page::Server(section) => {
                self.active
                    .admin_page(ui, p, section, &self.options.search.trim().to_lowercase());
                if section == Section::Sounds && self.active.board.open {
                    return Some(Destination::Soundboard);
                }
            }
        }
        None
    }

    #[cfg(feature = "preview-examples")]
    pub(crate) fn example_settings(
        ctx: &eg::Context,
        section: &str,
        query: &str,
        p: Palette,
    ) -> Self {
        let badge = ctx.load_texture(
            "fixture",
            eg::ColorImage::filled([2, 2], C::WHITE),
            Default::default(),
        );
        let mut desktop = Self::with_bookmarks(badge, Default::default(), Default::default());
        desktop.active.connected = true;
        desktop.active.nav.server = "Haven Studio".into();
        desktop.active.example_profile(false, "");
        desktop.active.addons.example_themes(p);
        desktop.active.addons.open = false;
        desktop.active.profiles.card = None;
        desktop.settings = true;
        desktop.options.live = true;
        desktop.options.search = query.to_string();
        desktop.options.page = match section {
            "chat" => Page::Chat,
            "links" => {
                desktop.options.chat = ChatPanel::Links;
                Page::Chat
            }
            "reading" => {
                desktop.options.chat = ChatPanel::Reading;
                Page::Chat
            }
            "screenshots" => {
                desktop.options.chat = ChatPanel::Screenshots;
                Page::Chat
            }
            "call-devices" => {
                let call = crate::voice::Voice::example_video(ctx, "watch");
                call.audio
                    .db
                    .store(-28, std::sync::atomic::Ordering::Relaxed);
                call.audio
                    .threshold
                    .store(-50, std::sync::atomic::Ordering::Relaxed);
                desktop.active.call = Some(call);
                Page::Voice
            }
            "voice" | "effects" | "input" => {
                if section != "voice" {
                    desktop
                        .active
                        .devices
                        .example_voice(section == "effects", false);
                }
                Page::Voice
            }
            "notifications" => Page::Notifications,
            "overlays" => Page::Game,
            "shortcuts" => Page::Shortcuts,
            "updates" => Page::Updates,
            "menu" => {
                desktop.options.menu = true;
                Page::Chat
            }
            _ => Page::Account,
        };
        desktop
    }
    pub(crate) fn show_options(&mut self, ctx: &eg::Context, p: Palette) {
        let normal = std::mem::take(&mut self.active.nav.settings);
        let manage = std::mem::take(&mut self.active.nav.manage);
        let start = if self.updates.installing() || self.updates.open {
            self.updates.open = false;
            Some(Page::Updates)
        } else if self.active.devices.open
            && self.active.connected
            && (!self.options.live || self.options.page != Page::Voice)
        {
            Some(Page::Voice)
        } else if manage {
            Section::ALL
                .iter()
                .copied()
                .map(Page::Server)
                .find(|v| v.visible(&self.active))
        } else if normal
            || self.settings && (!self.options.live || !self.options.page.visible(&self.active))
        {
            self.options.search.clear();
            Some(Page::first(&self.active))
        } else {
            None
        };
        if let Some(page) = start {
            self.destination(ctx, Destination::Page(page), false);
        }
        if !self.settings {
            return;
        }
        let mut to = None;
        let mut confirmed = false;
        let size = (ctx.content_rect().size() - eg::vec2(32., 32.))
            .min(eg::vec2(922., 690.))
            .max(eg::vec2(310., 244.));
        let compact = size.x < 708.;
        let locked = self.updates.installing() || self.active.admin.waiting();
        let blocked = locked || self.options.leaving.is_some();
        if !compact || blocked {
            self.options.menu = false;
        } else if ctx.input(|i| i.modifiers.command && i.key_pressed(eg::Key::F)) {
            self.options.menu = true;
        }
        let expanded = compact && self.options.menu;
        let modal = dialog::modal(
            ctx,
            eg::Id::new(("desktop-options", self.active.session_id)),
            p,
        )
        .show(ctx, |ui| {
            let (full, _) = ui.allocate_exact_size(size, eg::Sense::hover());
            let side = if expanded {
                full.width()
            } else if compact {
                54.
            } else {
                226.
            };
            let rect = full.with_max_x(full.left() + side);
            let corners = if expanded {
                eg::CornerRadius::same(16)
            } else {
                eg::CornerRadius {
                    nw: 16,
                    sw: 16,
                    ne: 0,
                    se: 0,
                }
            };
            ui.painter().rect_filled(rect, corners, p.nav);
            let inset = if compact && !expanded {
                eg::vec2(8., 12.)
            } else {
                eg::vec2(14., 17.)
            };
            let mut nav = region(ui, rect.shrink2(inset), ("index", compact, expanded));
            if blocked {
                nav.disable();
            }
            to = self
                .options
                .contents(&mut nav, p, &self.active, self.updates.pending(), compact);
            if expanded {
                return;
            }
            let pad = if compact { 12. } else { 22. };
            let mut inner = full
                .with_min_x(rect.right())
                .shrink2(eg::vec2(pad, if compact { 10. } else { 16. }));
            let mut heading = region(ui, inner.with_max_y(inner.top() + 36.), "heading");
            let page = self.options.page;
            let (title, _, hint) = page.localized(self.prefs.language);
            heading.horizontal_centered(|ui| {
                ui.label(bold(title, if compact { 19. } else { 22. }));
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    if !blocked && dialog::done_in(ui, p, self.prefs.language) {
                        to = Some(Destination::Close);
                    }
                });
            });
            inner.min.y += 40.;
            let mut refresh_devices = false;
            if page == Page::Chat || page == Page::Voice && !self.active.devices.in_soundcheck() {
                let mut tabs = region(ui, inner.with_max_y(inner.top() + 34.), ("sections", page));
                if blocked {
                    tabs.disable();
                }
                tabs.horizontal_centered(|ui| {
                    if page == Page::Chat {
                        self.options.reset_scroll |=
                            self.options.chat.tabs(ui, p, self.prefs.language);
                    } else {
                        let before = self.active.voice_section();
                        refresh_devices = self.active.voice_tabs(ui, p);
                        self.options.reset_scroll |= before != self.active.voice_section();
                    }
                });
                inner.min.y += 37.;
            } else if matches!(page, Page::Server(_)) || !compact && !matches!(page, Page::Account)
            {
                let mut sub = region(ui, inner.with_max_y(inner.top() + 22.), "detail");
                let desc = if matches!(page, Page::Server(_)) {
                    format!("{}   ·   {hint}", preview(&self.active.nav.server, 24))
                } else {
                    hint.to_string()
                };
                sub.add(eg::Label::new(R::new(&desc).color(p.secondary).size(13.)).truncate())
                    .on_hover_text(desc);
                inner.min.y += 22.;
            }
            inner.min.y += if compact { 6. } else { 11. };
            if self.options.leaving.is_some() || self.active.admin_pending() {
                let mut footer = inner;
                footer.min.y = footer.max.y
                    - if self.options.leaving.is_some() {
                        79.
                    } else {
                        72.
                    };
                inner.max.y = footer.top() - 6.;
                let mut strip = region(ui, footer, "server-actions");
                strip.separator();
                if let Some(dest) = self.options.leaving {
                    strip.label("Discard unsaved changes?");
                    strip.horizontal_wrapped(|ui| {
                        if w::hand(ui.button("Keep editing")).clicked() {
                            self.options.leaving = None;
                        }
                        if w::hand(ui.button(R::new("Discard").color(p.danger))).clicked() {
                            to = Some(dest);
                            confirmed = true;
                        }
                    });
                } else {
                    self.active.admin_footer(&mut strip, p);
                }
            }
            let mut content = region(ui, inner, "detail-scroll");
            if self.options.leaving.is_some() {
                content.disable();
            }
            let mut scroll = eg::ScrollArea::vertical()
                .id_salt((
                    "settings-page",
                    page,
                    self.active.session_id,
                    self.options.chat,
                    self.active.voice_section(),
                    self.active.devices.in_soundcheck(),
                ))
                .auto_shrink([false, false]);
            if std::mem::take(&mut self.options.reset_scroll) {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            scroll.show(&mut content, |ui| {
                ui.set_width((inner.width() - 9.).max(200.));
                ui.spacing_mut().item_spacing.y = if page == Page::Chat { 12. } else { 8. };
                ui.push_id(
                    (
                        page,
                        self.options.chat,
                        self.active.voice_section(),
                        self.active.session_id,
                    ),
                    |ui| {
                        if let Some(dest) = self.page(ui, p, refresh_devices) {
                            to = Some(dest);
                        }
                    },
                );
                ui.add_space(5.);
            });
        });
        if modal.should_close() && !locked {
            if self.options.leaving.is_some() {
                self.options.leaving = None;
            } else if expanded {
                self.options.menu = false;
            } else {
                to = Some(Destination::Close);
            }
        }
        if let Some(dest) = to {
            self.destination(ctx, dest, confirmed);
        }
    }

    pub(super) fn show_release_guide(&mut self, ctx: &eg::Context, p: Palette) {
        if !self.news.is_open() {
            return;
        }
        // Overlay previews work offline. Device recovery and health are
        // meaningful only for a joined call on the current server.
        use news::Action;
        let available = !self.prefs.streamer
            && !self.active.prefs.streamer
            && !self.updates.installing()
            && !self.active.admin.waiting()
            && !self.active.admin.dirty()
            && !self.browsing_directs();
        let menu = (available && self.active.connected)
            .then(|| crate::call_ui::CallMenu::for_app(&self.active))
            .flatten();
        let health = crate::call_ui::CallAction::Health;
        let action = self.news.show(ctx, p, |action| match action {
            Action::Overlays => available && Page::Game.visible(&self.active),
            Action::Devices => menu.is_some(),
            Action::Health => menu.is_some_and(|m| m.offers(health)),
        });
        match (action, menu) {
            (Some(Action::Overlays), _) => {
                self.destination(ctx, Destination::Page(Page::Game), false)
            }
            (Some(Action::Devices), Some(_)) => self.active.open_audio_devices(),
            (Some(Action::Health), Some(current)) => self.active.call_action(ctx, current, health),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::dialog::harness::Dialog as Fixture;
    use serde_json::json;

    fn account_screen(size: eg::Vec2) -> Fixture<Desktop> {
        let ctx = eg::Context::default();
        let icon = ctx.load_texture(
            "test",
            eg::ColorImage::filled([2, 2], C::WHITE),
            Default::default(),
        );
        let mut desktop = Desktop::with_bookmarks(icon, Default::default(), Default::default());
        desktop.active.connected = true;
        desktop.active.identity = json!({"id":7, "username":"Avery"});
        desktop.settings = true;
        Fixture::new(desktop, size, Desktop::show_options)
    }

    #[test]
    fn language_search_opens_the_picker_and_keeps_a_way_back_to_english() {
        for size in [eg::vec2(520., 480.), eg::vec2(1100., 820.)] {
            for (target, language, translated) in [
                ("sprache", "Deutsch", "Anzeigesprache"),
                ("idioma", "Español", "Idioma de la interfaz"),
                ("français", "Français", "Langue de l’interface"),
            ] {
                let mut ui = account_screen(size);
                assert!(ui.visible("My account"));
                ui.key(eg::Key::F, eg::Modifiers::COMMAND);
                ui.type_text(target);
                assert_eq!(ui.item.options.search, target);
                assert!(
                    ui.visible("Reading"),
                    "no reading result for {target:?} in {size:?}"
                );
                ui.key(eg::Key::Enter, eg::Modifiers::NONE);
                assert_eq!(
                    ui.item.options.chat,
                    ChatPanel::Reading,
                    "{target:?} in {size:?}"
                );
                ui.click(language);
                assert!(ui.visible(translated));
                assert_eq!(
                    crate::preferences::Preferences::load()
                        .language
                        .tr("Interface language"),
                    translated
                );
                ui.click("English");
                assert!(ui.visible("Interface language"));
            }
        }
    }
    #[test]
    fn guest_accounts_have_no_private_key_or_security_actions() {
        for size in [eg::vec2(520., 480.), eg::vec2(1100., 820.)] {
            let mut ui = account_screen(size);
            ui.item.active.identity["isGuest"] = json!(true);
            assert!(ui.visible("Add a server"));
            assert!(!ui.visible("Encrypted messages"));
            assert!(!ui.visible("Account security"));
        }
    }

    #[test]
    fn account_choices_and_search_land_at_the_actual_control() {
        for size in [eg::vec2(520., 480.), eg::vec2(1100., 820.)] {
            let mut ui = account_screen(size);
            assert!(ui.visible("Encrypted messages") && ui.visible("Add a server"));
            assert!(ui.visible("Sign out of this server"));
            ui.click("Themes & plugins");
            assert!(
                !ui.item.settings && ui.item.active.addons.open && !ui.item.active.addons.plugins
            );
            for target in ["darcula", "plugins", "picture shape"] {
                let mut ui = account_screen(size);
                assert!(ui.visible("My account"));
                ui.key(eg::Key::F, eg::Modifiers::COMMAND);
                ui.type_text(target);
                assert!(!ui.item.active.addons.open && ui.item.active.profiles.card.is_none());
                ui.key(eg::Key::Enter, eg::Modifiers::NONE);
                assert!(!ui.item.settings);
                if target == "picture shape" {
                    let mut profile = Fixture::new(ui.item.active, size, App::profile_dialog);
                    assert!(profile.visible("Diamond"));
                } else {
                    let addons = &ui.item.active.addons;
                    assert!(addons.open);
                    assert_eq!(addons.plugins, target == "plugins");
                    assert_eq!(addons.search, if addons.plugins { "" } else { "Darcula" });
                    assert_eq!(addons.palette, Palette::default());
                }
            }
        }
    }

    #[test]
    fn search_opens_the_named_subsection_and_the_column_survives_resizing() {
        for size in [eg::vec2(520., 480.), eg::vec2(1100., 820.)] {
            let mut screen = account_screen(size);
            let compact = size.x < 700.;
            assert!(screen.visible(if compact {
                "My account"
            } else {
                "Find a setting"
            }));
            assert!(screen.visible(&i::SHIELD_CHECK.to_string()));
            screen.key(eg::Key::F, eg::Modifiers::COMMAND);
            screen.type_text("clear cache");
            assert_eq!(
                screen.item.options.page,
                Page::Account,
                "filtering must not open forms"
            );
            assert_eq!(screen.item.options.search, "clear cache");
            assert!(screen.visible("Link previews"));
            screen.key(eg::Key::Enter, eg::Modifiers::NONE);
            assert!(screen.visible("Clear cache"));
            assert_eq!(screen.item.options.chat, ChatPanel::Links);
            assert!(screen.item.options.search.is_empty());
            screen.click("Screenshots");
            assert!(screen.visible("Take a screenshot"));
            screen.click("General");
            assert!(screen.visible("Streamer Mode"));
            if compact {
                screen.click(&i::MENU.to_string());
                assert!(screen.visible("Find a setting"));
                screen.key(eg::Key::Escape, eg::Modifiers::NONE);
                assert!(screen.item.settings);
                assert!(!screen.item.options.menu);
            }
            screen.click("Done");
            assert!(!screen.item.settings);
        }
    }
    #[test]
    fn startup_is_a_local_setting_even_before_sign_in() {
        let mut app = App::default();
        assert!(Page::first(&app) == Page::Updates);
        for (connected, streamer) in [(false, false), (true, false), (true, true), (false, true)] {
            app.connected = connected;
            app.prefs.streamer = streamer;
            for search in [
                "start at login",
                "sign in",
                "startup",
                "autostart",
                "updates",
                "what's new",
                "what’s new",
                "release notes",
                "system tray",
                "menu bar",
            ] {
                assert!(Page::Updates.matches(&app, search));
            }
        }
    }
    #[test]
    fn silent_headset_search_opens_devices_without_restarting_capture() {
        let app = App::default();
        for query in ["bluetooth", "restart audio", "retry audio", "headphones"] {
            assert!(Page::Voice.matches(&app, query));
            assert!(matches!(
                VoicePage::find(&app, query),
                Some(VoicePage::Devices)
            ));
        }
        assert!(app.call.is_none());
    }
    #[test]
    fn soundcheck_search_is_available_before_sign_in() {
        let app = App::default();
        for search in ["soundcheck", "sound check", "calibration", "mic setup"] {
            assert!(Page::Voice.matches(&app, search));
            assert!(soundcheck_search(search));
        }
        assert!(!Page::Account.visible(&app));
        assert!(!app.devices.in_soundcheck());
    }
    #[test]
    fn chat_settings_open_link_controls_before_sign_in() {
        check_shortcut(
            Destination::Page(Page::Chat),
            &["Link previews"],
            Page::Chat,
            "Public preview images",
        );
    }

    #[test]
    fn release_guide_obeys_privacy_and_opens_only_available_controls() {
        for size in [eg::vec2(520., 480.), eg::vec2(1100., 820.)] {
            for (connected, streamer) in [(false, false), (true, false), (true, true)] {
                let mut desktop = account_screen(size).item;
                desktop.active.connected = connected;
                if !connected {
                    desktop.active.identity = Default::default();
                }
                desktop.active.prefs.streamer = streamer;
                desktop.prefs.streamer = streamer;
                desktop.destination(&eg::Context::default(), Destination::News, false);
                let mut ui = Fixture::new(desktop, size, Desktop::show_release_guide);
                assert!(ui.visible("See who’s speaking"));
                assert_eq!(ui.visible("Open overlays"), !streamer);
                ui.click("Next");
                assert!(ui.visible("Restart audio without leaving"));
                assert!(!ui.visible("Open devices"));
                ui.click("Next");
                assert!(ui.visible("Keep your place in voice"));
                assert!(!ui.visible("Call health"));
                ui.click("Done");
                assert!(!ui.item.news.is_open());
                assert!(!ui.item.active.board.open);
                assert!(!ui.item.browsing_directs());
                assert!(ui.item.active.call.is_none());
                if !streamer {
                    ui.item.news.open();
                    ui.click("Open overlays");
                    assert!(!ui.item.news.is_open());
                    assert!(ui.item.settings && ui.item.options.page == Page::Game);
                    assert!(!ui.item.active.devices.open && ui.item.active.call.is_none());
                }
            }
        }
    }
    #[test]
    fn guide_drops_call_shortcuts_when_the_call_ends() {
        let size = eg::vec2(520., 480.);
        let mut desktop = account_screen(size).item;
        desktop.active.call = Some(crate::voice::Voice::test_call());
        desktop.destination(&eg::Context::default(), Destination::News, false);
        let mut ui = Fixture::new(desktop, size, Desktop::show_release_guide);
        ui.click("Next");
        assert!(ui.visible("Open devices"));
        ui.click("Next");
        assert!(ui.visible("Call health"));
        ui.item.active.call = None;
        assert!(!ui.visible("Call health"));
        ui.click("Headsets");
        assert!(!ui.visible("Open devices"));
        assert!(!ui.item.active.devices.open);
    }
    #[test]
    fn soundcheck_search_opens_the_intro_and_cancel_returns_to_devices() {
        check_shortcut(
            Destination::Page(Page::Voice),
            &["Cancel"],
            Page::Voice,
            "Microphone",
        );
    }
    fn check_shortcut(start: Destination, labels: &[&str], page: Page, control: &str) {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let p = Palette::default();
        p.apply(&ctx);
        let icon = ctx.load_texture(
            "icon",
            eg::ColorImage::filled([2, 2], C::WHITE),
            Default::default(),
        );
        let mut desktop = Desktop::new(icon);
        desktop.active.connected = false;
        let before = desktop.active.devices.devices.clone();
        if matches!(start, Destination::Page(Page::Voice)) {
            desktop.options.search = "soundcheck".into();
        }
        desktop.destination(&ctx, start, false);
        let mut paint = |events| {
            ctx.run_ui(
                eg::RawInput {
                    screen_rect: Some(eg::Rect::from_min_size(
                        eg::Pos2::ZERO,
                        eg::vec2(850., 626.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |_| {
                    desktop.show_options(&ctx, p);
                    desktop.show_release_guide(&ctx, p);
                },
            )
        };
        for &label in labels {
            paint(vec![]);
            paint(vec![]);
            let output = paint(vec![]);
            let find = |s: &str| {
                output.shapes.iter().find_map(|shape| {
                    if let eg::Shape::Text(t) = &shape.shape {
                        if t.galley.text() == s {
                            return Some(t.pos + t.galley.size() * 0.5);
                        }
                    }
                    None
                })
            };
            if label == "Cancel" {
                assert!(
                    find("Start Soundcheck").is_some(),
                    "opening Soundcheck must not start a recording"
                );
            }
            let pos = find(label).unwrap_or_else(|| panic!("missing {label}"));
            for pressed in [true, false] {
                paint(vec![
                    eg::Event::PointerMoved(pos),
                    eg::Event::PointerButton {
                        pos,
                        button: eg::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]);
            }
        }
        paint(vec![]);
        paint(vec![]);
        let output = paint(vec![]);
        assert!(
            output
                .shapes
                .iter()
                .any(|s| { matches!(&s.shape, eg::Shape::Text(t) if t.galley.text() == control) }),
            "missing {control}"
        );
        assert!(desktop.options.page == page && desktop.settings);
        assert!(!desktop.active.devices.in_soundcheck());
        assert!(before == desktop.active.devices.devices);
    }
    #[test]
    fn streaming_hides_account_and_server_pages_even_for_owners() {
        let mut app = App {
            connected: true,
            ..Default::default()
        };
        app.access_rights.owner = true;
        app.prefs.streamer = true;
        assert!(Page::first(&app) == Page::Chat);
        for page in Page::LOCAL {
            assert_eq!(
                page.visible(&app),
                matches!(page, Page::Chat | Page::Voice | Page::Updates)
            );
        }
        assert!(Section::ALL
            .iter()
            .all(|&section| !Page::Server(section).visible(&app)));
        app.connected = false;
        assert!(!Page::Voice.visible(&app));
    }
    #[test]
    fn search_respects_live_rights_and_never_leaks_server_fields() {
        let (tx, _) = crate::protocol::commands();
        let mut app = App {
            connected: true,
            tx: Some(tx),
            ..Default::default()
        };
        app.packet(
            "session-info",
            &json!({"id":4,"globalPermissions":["manage_emojis"]}),
        );
        let pages = || {
            Section::ALL
                .iter()
                .copied()
                .map(Page::Server)
                .filter(|page| page.matches(&app, ""))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            pages(),
            vec![
                Page::Server(Section::Emoji),
                Page::Server(Section::Stickers)
            ]
        );
        assert!(!Page::Server(Section::Network).matches(&app, "voice"));
        assert!(Page::Voice.matches(&app, "noise"));
        for preset in &crate::voice::effects::Preset::ALL[1..] {
            assert!(Page::Voice.matches(&app, &preset.label().to_ascii_lowercase()));
        }
        assert!(Page::Voice.matches(&app, "8bit"));
        assert!(Page::Game.matches(&app, "overlay"));
        assert!(Page::Game.matches(&app, "game mode"));
        app.packet("roles-updated", &json!({"globalPermissions":[]}));
        assert!(!Page::Server(Section::Emoji).matches(&app, "emoji"));
    }
}
