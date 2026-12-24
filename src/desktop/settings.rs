//! One native preferences window. Only the contents of each page scroll,
//! keeping navigation, the close button and staged server edits in reach.
use super::*;
use crate::admin::Section;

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
    const LOCAL: [Page; 7] = [
        Self::Account,
        Self::Chat,
        Self::Voice,
        Self::Notifications,
        Self::Game,
        Self::Shortcuts,
        Self::Updates,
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
                "Undo send and local chat preferences",
            ),
            Self::Voice => (
                "Voice & audio",
                i::HEADSET,
                "Microphone, speakers, push to talk, noise suppression and effects",
            ),
            Self::Notifications => (
                "Notifications",
                i::BELL,
                "Choose which sounds play on this device",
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
            Self::Updates => (
                "Startup & updates",
                i::DOWNLOAD,
                "Choose when Haven opens and manage updates on this device",
            ),
            Self::Server(s) => s.info(),
        }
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
        match self{
            Self::Voice if effect_search(query) || mute_search(query) || soundcheck_search(query) => true,
            Self::Server(section)=>section.matches(query,&app.access_rights)||app.nav.server.to_lowercase().contains(query),
            _=>[label,hint,match self{
                Self::Account=>"add server sign out profile status account appearance themes extensions privacy plugins security encryption keys passwords",
                Self::Chat=>"privacy delay undo send message screenshot streamer mode collections reminders link preview cards steam youtube tiktok github maps dictionary twitch spotify x twitter reddit workshop reduce motion animation accessibility",
                Self::Updates=>"start at login login items start up startup autostart sign in launch automatically boot download install releases what's new what’s new whats new release notes changelog",
                Self::Voice=>"device krisp suppression voice changer filter volume gain mic test soundcheck sound check calibrate calibration output balance soundboard ducking deafen headset disconnect call health latency jitter packet loss connection ping",
                Self::Notifications=>"sounds mute volume cue preview elevenlabs tts speech aloud",
                Self::Game=>"games game overlay people highlight speaker mini panel transparency window tray",
                Self::Shortcuts=>"keybind binding record shortcut soundboard wheel mouse key combination",
                _=>""
            }].iter().any(|v|v.to_lowercase().contains(query))
        }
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
    SignOut,
    Themes,
    Keys,
    Soundboard,
    Wheel,
    News,
}
#[derive(Default)]
pub(super) struct Dialog {
    live: bool,
    page: Page,
    search: String,
    menu: bool,
    leaving: Option<Destination>,
    reset_scroll: bool,
    startup: super::startup::Startup,
}
pub(super) fn region(ui: &mut eg::Ui, rect: eg::Rect, id: &str) -> eg::Ui {
    let mut child = ui.new_child(
        eg::UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(eg::Layout::top_down(eg::Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child
}
fn item(ui: &mut eg::Ui, p: Palette, page: Page, selected: bool, update: bool) -> bool {
    let (label, icon, hint) = page.info();
    let (rect, r) = ui.allocate_exact_size(eg::vec2(ui.available_width(), 35.), eg::Sense::click());
    r.widget_info(|| {
        eg::WidgetInfo::selected(
            eg::WidgetType::SelectableLabel,
            r.enabled(),
            selected,
            label,
        )
    });
    let hover = r.hovered() || r.has_focus();
    if selected || hover {
        ui.painter()
            .rect_filled(rect, 8, if selected { p.active } else { p.hover });
    }
    let tint = if selected || hover {
        p.text
    } else {
        p.secondary
    };
    w::icon(
        ui.painter(),
        rect.left_center() + eg::vec2(19., 0.),
        icon,
        17.,
        if selected { p.accent } else { tint },
    );
    let mut row = region(
        ui,
        eg::Rect::from_min_max(rect.min + eg::vec2(39., 0.), rect.max - eg::vec2(8., 0.)),
        "nav-text",
    );
    row.horizontal_centered(|ui| {
        let text = if selected {
            bold(label, 14.)
        } else {
            R::new(label).size(14.)
        };
        ui.add(
            eg::Label::new(text.color(tint))
                .truncate()
                .selectable(false)
                .sense(eg::Sense::hover()),
        );
    });
    if update && page == Page::Updates {
        ui.painter()
            .circle_filled(rect.right_center() - eg::vec2(12., 0.), 3.5, p.success);
    }
    w::hand(r).on_hover_text(hint).clicked()
}

impl Dialog {
    pub(super) fn private(&mut self) {
        self.search.clear();
        self.leaving = None;
        self.menu = false;
        self.reset_scroll = true;
    }
    fn contents(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
        update: bool,
        compact: bool,
    ) -> Option<Destination> {
        let mut to = None;
        let width = ui.available_width();
        ui.horizontal(|ui| {
            ui.label(bold("Settings", 21.));
            if compact {
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    if w::tool(ui, p, i::X, "Close settings", false).clicked() {
                        to = Some(Destination::Close);
                    }
                });
            }
        });
        ui.add_space(6.);
        let mut changed = false;
        ui.horizontal(|ui| {
            let clear = !self.search.is_empty();
            let input = ui.edit(
                eg::TextEdit::singleline(&mut self.search)
                    .hint_text("Find a setting")
                    .margin(8)
                    .id_salt("settings-search")
                    .desired_width(width - if clear { 56. } else { 18. })
                    .char_limit(80),
            );
            if ui.input_mut(|s| s.consume_key(eg::Modifiers::COMMAND, eg::Key::F)) {
                input.request_focus();
            }
            changed = input.changed();
            if clear && w::tool_at(ui, p, i::X, "Clear search", false, 28., 16., p.muted).clicked()
            {
                self.search.clear();
                changed = true;
            }
        });
        let query = self.search.trim().to_lowercase();
        let mut first = None;
        ui.spacing_mut().scroll = eg::style::ScrollStyle::thin();
        let pane = eg::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt("options-index")
            .scroll_bar_visibility(eg::scroll_area::ScrollBarVisibility::VisibleWhenNeeded);
        let pane = if changed {
            pane.vertical_scroll_offset(0.)
        } else {
            pane
        };
        pane.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            for (heading, pages) in [
                ("This device".to_owned(), Page::LOCAL.to_vec()),
                (
                    preview(&app.nav.server, 23),
                    Section::ALL.iter().copied().map(Page::Server).collect(),
                ),
            ] {
                let mut visible = false;
                for page in pages.into_iter().filter(|page| page.matches(app, &query)) {
                    if !visible {
                        ui.add_space(11.);
                        w::caption(
                            ui,
                            p,
                            if heading.is_empty() {
                                "Server"
                            } else {
                                &heading
                            },
                        );
                        ui.add_space(3.);
                        visible = true;
                    }
                    first.get_or_insert(page);
                    let row = ui.push_id(page, |ui| item(ui, p, page, self.page == page, update));
                    if self.reset_scroll && self.page == page {
                        row.response.scroll_to_me(None);
                    }
                    if row.inner {
                        to = Some(Destination::Page(page));
                    }
                }
            }
            if first.is_none() {
                ui.add_space(10.);
                ui.label(R::new("No matching settings").color(p.muted));
            }
            ui.add_space(8.);
        });
        if changed
            && !compact
            && !app.admin.dirty()
            && !self.page.matches(app, &query)
            && to.is_none()
        {
            to = first.map(Destination::Page);
        }
        to
    }
}
fn account(ui: &mut eg::Ui, p: Palette, app: &App, tray: bool) -> Option<Destination> {
    let mut dest = None;
    let user = &app.identity;
    w::dim(p).inner_margin(16).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (area, _) = ui.allocate_exact_size(eg::vec2(60., 60.), eg::Sense::hover());
            app.avatar_at(ui, p, user, area, p.nav, true);
            ui.add_space(6.);
            ui.vertical(|ui| {
                ui.add(eg::Label::new(bold(crate::people::display(user), 20.)).truncate());
                ui.add(
                    eg::Label::new(
                        R::new(format!("@{}  ·  {}", s(user, "username"), app.nav.server))
                            .size(13.)
                            .color(p.secondary),
                    )
                    .truncate(),
                );
                let text = s(user, "statusText");
                if !text.is_empty() {
                    ui.add(eg::Label::new(R::new(text).size(12.).color(p.secondary)).truncate());
                }
            });
        });
        ui.add_space(9.);
        if w::labeled(
            ui,
            p,
            i::USER_ROUND_PEN,
            "Edit profile & status",
            true,
            203.,
            36.,
        )
        .clicked()
        {
            dest = Some(Destination::Profile);
        }
    });
    ui.add_space(12.);
    for (icon, label, detail, action) in [
        (
            i::PALETTE,
            "Themes & plugins",
            "Appearance, client plugins and server extensions",
            Destination::Themes,
        ),
        (
            i::LOCK_KEYHOLE,
            "Encrypted messages",
            "Manage your keys and encrypted DMs",
            Destination::Keys,
        ),
        (
            i::CIRCLE_PLUS,
            "Add a server",
            "Connect to another Haven community",
            Destination::Add,
        ),
    ] {
        ui.push_id(label, |ui| {
            let (rect, r) =
                ui.allocate_exact_size(eg::vec2(ui.available_width(), 59.), eg::Sense::click());
            r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), label));
            if r.hovered() || r.has_focus() {
                ui.painter().rect_filled(rect, 9, p.hover);
            }
            w::icon(
                ui.painter(),
                rect.left_center() + eg::vec2(19., 0.),
                icon,
                20.,
                p.accent,
            );
            w::icon(
                ui.painter(),
                rect.right_center() - eg::vec2(18., 0.),
                i::CHEVRON_RIGHT,
                16.,
                p.muted,
            );
            let mut content = region(
                ui,
                eg::Rect::from_min_max(rect.min + eg::vec2(45., 9.), rect.max - eg::vec2(36., 0.)),
                "link",
            );
            content.spacing_mut().item_spacing.y = 3.;
            content.add(
                eg::Label::new(bold(label, 15.))
                    .truncate()
                    .selectable(false),
            );
            content.add(
                eg::Label::new(R::new(detail).size(12.).color(p.secondary))
                    .truncate()
                    .selectable(false),
            );
            if w::hand(r).clicked() {
                dest = Some(action);
            }
        });
    }
    ui.add_space(8.);
    ui.separator();
    ui.add_space(7.);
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
        let label = if !tray {
            "System tray unavailable"
        } else if cfg!(target_os = "macos") {
            "Haven is in the menu bar"
        } else {
            "Haven is in the system tray"
        };
        ui.label(R::new(label).color(p.secondary).size(13.));
        ui.label(
            R::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                .color(p.muted)
                .size(12.),
        );
    });
    ui.add_space(9.);
    if w::hand(ui.button(R::new("Sign out of this server").color(p.danger))).clicked() {
        dest = Some(Destination::SignOut);
    }
    dest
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
            self.active.devices.close();
            self.notifications.flush();
            self.updates.close();
        }
        self.options = Default::default();
        self.settings = false;
    }
    fn destination(&mut self, ctx: &eg::Context, dest: Destination, confirmed: bool) {
        if self.updates.installing() {
            return;
        }
        if let Destination::Page(page) = dest {
            if !page.visible(&self.active) {
                return;
            }
            self.options.menu = false;
            if page == self.options.page && self.options.live {
                if page == Page::Voice {
                    let query = self.options.search.trim().to_lowercase();
                    if soundcheck_search(&query) {
                        self.active.open_soundcheck();
                        self.options.reset_scroll = true;
                    } else if effect_search(&query) {
                        self.active.open_voice_effects();
                        self.options.reset_scroll = true;
                    } else if mute_search(&query) {
                        self.active.open_input_mode();
                        self.options.reset_scroll = true;
                    }
                }
                return;
            }
        }
        if self.active.admin.waiting() {
            return;
        }
        if self.active.admin.dirty() && !confirmed {
            self.options.leaving = Some(dest);
            self.options.menu = false;
            return;
        }
        self.active.admin.reset();
        if let Destination::Page(page) = dest {
            self.settings = true;
            self.options.page = page;
            self.options.live = true;
            self.options.leaving = None;
            self.options.reset_scroll = true;
            self.options.startup = Default::default();
            if page == Page::Voice {
                let query = self.options.search.trim().to_lowercase();
                if !self.prefs.streamer
                    && self.active.call.is_some()
                    && matches!(
                        query.as_str(),
                        "health" | "call health" | "latency" | "jitter" | "packet loss" | "ping"
                    )
                {
                    self.active.open_call_health();
                } else if soundcheck_search(&query) {
                    self.active.open_soundcheck();
                } else if mute_search(&query) {
                    self.active.open_input_mode();
                } else if effect_search(&query) {
                    self.active.open_voice_effects();
                } else if !self.active.devices.open {
                    self.active.open_voice();
                }
            } else {
                self.active.devices.close();
            }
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
                    }
                }
                Destination::Themes => {
                    self.active.addons.open = true;
                    self.active.addons.search.clear();
                }
                Destination::Keys => self.active.dm.show(&self.active.active),
                Destination::SignOut => self.active.nav.signout = true,
                Destination::Add => self.open_join(),
                Destination::Soundboard => self.active.board.open_list(),
                Destination::Wheel => self.active.board.open_wheel_settings(),
                Destination::News => self.news.open(),
                _ => {}
            }
        }
        ctx.request_repaint();
    }
    fn page(&mut self, ui: &mut eg::Ui, p: Palette) -> Option<Destination> {
        match self.options.page {
            Page::Account => return account(ui, p, &self.active, self.tray.available()),
            Page::Chat => {
                let before = self.prefs;
                self.prefs.page(ui, p, &self.overlay.screenshot_error);
                if before != self.prefs {
                    self.prefs_error = self.prefs.save().is_err();
                    ui.ctx().request_repaint();
                }
                if self.prefs_error {
                    ui.colored_label(p.danger, "Couldn’t save chat settings on this device.");
                }
            }
            Page::Voice => self.active.voice_page(ui, p),
            Page::Notifications => {
                self.notifications
                    .page(ui, p, &self.active.devices.devices.output)
            }
            Page::Game => self.game.settings(ui, p, &mut self.active),
            Page::Shortcuts => return shortcuts(ui, p, &self.active),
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

    pub(super) fn show_options(&mut self, ctx: &eg::Context, p: Palette) {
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
        let size = (ctx.content_rect().size() - eg::vec2(40., 40.))
            .min(eg::vec2(904., 674.))
            .max(eg::vec2(310., 244.));
        let compact = size.x < 746.;
        let locked = self.updates.installing() || self.active.admin.waiting();
        let modal = eg::Modal::new("desktop-options".into())
            .frame(w::panel(p).inner_margin(0))
            .show(ctx, |ui| {
                let (full, _) = ui.allocate_exact_size(size, eg::Sense::hover());
                let side = if compact { 0. } else { 222. };
                if !compact || self.options.menu {
                    let mut rect = full;
                    if !compact {
                        rect.max.x = full.left() + side;
                    }
                    let corners = if compact {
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
                    let mut nav = region(ui, rect.shrink2(eg::vec2(13., 17.)), "index");
                    if locked || self.options.leaving.is_some() {
                        nav.disable();
                    }
                    to = self.options.contents(
                        &mut nav,
                        p,
                        &self.active,
                        self.updates.pending(),
                        compact,
                    );
                    if compact {
                        return;
                    }
                }
                let pad = if compact { 14. } else { 23. };
                let mut inner = full.shrink2(eg::vec2(pad, 16.));
                inner.min.x += side;
                let mut header = inner;
                header.max.y = header.min.y + 38.;
                let mut heading = region(ui, header, "heading");
                let page = self.options.page;
                let (title, _, hint) = page.info();
                heading.horizontal_centered(|ui| {
                    if compact
                        && !locked
                        && self.options.leaving.is_none()
                        && w::tool(ui, p, i::MENU, "All settings", false).clicked()
                    {
                        self.options.menu = true;
                    }
                    ui.label(bold(title, if compact { 19. } else { 22. }));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if !locked && w::tool(ui, p, i::X, "Close settings", false).clicked() {
                            to = Some(Destination::Close);
                        }
                    });
                });
                inner.min.y = header.max.y + 2.;
                if inner.height() > 405. || matches!(page, Page::Server(_)) {
                    let mut sub = region(
                        ui,
                        eg::Rect::from_min_size(inner.min, eg::vec2(inner.width(), 22.)),
                        "detail",
                    );
                    let desc = if matches!(page, Page::Server(_)) {
                        format!("{}   ·   {hint}", preview(&self.active.nav.server, 24))
                    } else {
                        hint.into()
                    };
                    sub.add(eg::Label::new(R::new(&desc).color(p.secondary).size(13.)).truncate())
                        .on_hover_text(desc);
                    inner.min.y += 23.;
                }
                inner.min.y += 10.;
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
                        self.active.devices.in_soundcheck(),
                    ))
                    .auto_shrink([false, false]);
                if std::mem::take(&mut self.options.reset_scroll) {
                    scroll = scroll.vertical_scroll_offset(0.);
                }
                scroll.show(&mut content, |ui| {
                    ui.set_width((inner.width() - 14.).max(200.));
                    ui.spacing_mut().item_spacing.y = 8.;
                    ui.push_id((page, self.active.session_id), |ui| {
                        if let Some(dest) = self.page(ui, p) {
                            to = Some(dest);
                        }
                    });
                    ui.add_space(5.);
                });
            });
        if modal.should_close() && !locked {
            if self.options.leaving.is_some() {
                self.options.leaving = None;
            } else {
                to = Some(Destination::Close);
            }
        }
        if let Some(dest) = to {
            self.destination(ctx, dest, confirmed);
        }
    }

    pub(super) fn show_release_guide(&mut self, ctx: &eg::Context, p: Palette) {
        if let Some(action) = self.news.show(ctx, p, Page::Voice.visible(&self.active)) {
            self.options.search.clear();
            let page = match action {
                news::Action::Voice => {
                    if !self.active.prefs.streamer
                        && self.active.call.as_ref().is_some_and(|c| c.joined())
                    {
                        self.active.open_call_health();
                    } else {
                        self.active.open_audio_devices();
                    }
                    Page::Voice
                }
            };
            self.destination(ctx, Destination::Page(page), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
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
            ] {
                assert!(Page::Updates.matches(&app, search));
            }
        }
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
    fn release_shortcut_opens_audio_devices_before_sign_in() {
        check_shortcut(
            Destination::News,
            &["Call health", "Voice settings"],
            Page::Voice,
            "Microphone",
        );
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
        app.packet("roles-updated", &json!({"globalPermissions":[]}));
        assert!(!Page::Server(Section::Emoji).matches(&app, "emoji"));
    }
}
