//! Navigation remains independent from each form. Filtering the index never
//! starts a device check, discards a draft or fetches a server settings page.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum VoicePage {
    Devices,
    Check,
    Input,
    Effects,
    Mix,
    Health,
}

impl VoicePage {
    pub(super) fn find(app: &App, query: &str) -> Option<Self> {
        if query.is_empty() {
            return None;
        }
        if matches!(query, "voice" | "audio" | "mic" | "voice & audio") {
            return Some(Self::Devices);
        }
        let matches = |names: &[&str]| names.iter().any(|name| name.contains(query));
        if soundcheck_search(query) || matches(&["soundcheck", "sound check", "calibration"]) {
            Some(Self::Check)
        } else if mute_search(query)
            || matches(&[
                "noise suppression",
                "echo",
                "echo cancellation",
                "aec",
                "krisp",
                "input mode",
                "push to talk",
                "push to mute",
                "sensitivity",
                "voice activity",
                "filter",
                "talking while muted",
            ])
        {
            Some(Self::Input)
        } else if matches(&[
            "call mix",
            "attenuation",
            "ducking",
            "balance",
            "soundboard",
            "headset",
            "disconnect",
            "deafen",
            "other apps",
        ]) {
            Some(Self::Mix)
        } else if !app.prefs.streamer
            && app.call.as_ref().is_some_and(|c| c.joined())
            && matches(&["call health", "latency", "jitter", "packet loss", "ping"])
        {
            Some(Self::Health)
        } else if matches(&[
            "microphone",
            "mic test",
            "speaker",
            "gain",
            "devices",
            "output volume",
            "restart audio",
            "retry audio",
            "bluetooth",
            "headphones",
        ]) {
            Some(Self::Devices)
        } else if effect_search(query) || matches(&["voice changer", "pronunciation", "effects"]) {
            Some(Self::Effects)
        } else {
            None
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Devices => "Devices",
            Self::Check => "Soundcheck",
            Self::Input => "Input mode",
            Self::Effects => "Effects",
            Self::Mix => "Call mix",
            Self::Health => "Call health",
        }
    }
    pub(super) fn open(self, app: &mut App) {
        match self {
            Self::Devices => app.open_audio_devices(),
            Self::Check => app.open_soundcheck(),
            Self::Input => app.open_input_mode(),
            Self::Effects => app.open_voice_effects(),
            Self::Mix => app.open_call_mix(),
            Self::Health => app.open_call_health(),
        }
    }
}

// Resolving a result must be side-effect free. Only a click or Enter opens
// an editor or a filtered catalogue, after checking current session rights.
pub(super) fn account_result(query: &str) -> Option<(&'static str, Destination)> {
    let target = match query {
        "profile" | "edit profile" | "status" | "picture" | "avatar" | "shape"
        | "picture shape" | "avatar shape" | "profile picture" | "bio" => {
            return Some(("Edit profile & status", Destination::Profile));
        }
        "two factor" | "two-factor" | "2fa" | "totp" | "security" | "account security"
        | "devices" | "sessions" | "passphrase" | "password" | "passwords" | "recovery codes"
        | "recovery" => return Some(("Account security", Destination::Security)),
        "keys" | "encryption" | "encrypted messages" => {
            return Some(("Encrypted messages", Destination::Keys));
        }
        "plugin" | "plugins" | "extensions" => "plugins",
        "appearance" | "theme" | "themes" | "themes & plugins" => "",
        "editor" | "editor themes" => "editor",
        "light" | "light themes" => "light",
        "dark" | "dark themes" => "dark",
        _ if query.len() >= 3 => {
            let mut matches =
                crate::theme::presets().filter(|(name, _)| name.to_lowercase().contains(query));
            let first = matches.next()?.0;
            if matches.next().is_none() {
                first
            } else {
                ""
            }
        }
        _ => return None,
    };
    let hint = match target {
        "plugins" => "Plugins",
        "editor" => "Editor themes",
        "light" => "Light themes",
        "dark" => "Dark themes",
        "" => "Themes & plugins",
        name => name,
    };
    Some((hint, Destination::Themes(target)))
}

impl Page {
    fn destination(self, query: &str) -> Destination {
        if self == Self::Account {
            if let Some((_, action)) = account_result(query) {
                return action;
            }
        }
        Destination::Page(self)
    }
    fn detail(self, app: &App, query: &str) -> Option<&'static str> {
        if query.is_empty() {
            return None;
        }
        match self {
            Self::Voice => VoicePage::find(app, query).map(VoicePage::label),
            Self::Chat => Some(ChatPanel::from_query(query).title()),
            Self::Shortcuts if query.contains("wheel") => Some("Wheel shortcut"),
            Self::Updates if query.contains("login") || query.contains("start") => {
                Some("Start at login")
            }
            Self::Account => account_result(query).map(|(hint, _)| hint),
            _ => None,
        }
    }

    fn row(
        (label, icon, hint): (&str, char, &str),
        ui: &mut eg::Ui,
        p: Palette,
        selected: bool,
        update: bool,
        icons: bool,
        detail: Option<&str>,
    ) -> eg::Response {
        let height = if detail.is_some() { 51. } else { 36. };
        let (rect, r) =
            ui.allocate_exact_size(eg::vec2(ui.available_width(), height), eg::Sense::click());
        r.widget_info(|| {
            eg::WidgetInfo::selected(
                eg::WidgetType::SelectableLabel,
                r.enabled(),
                selected,
                label,
            )
        });
        let hot = crate::motion::toggle(
            ui.ctx(),
            r.id.with("hover"),
            r.hovered() || r.has_focus(),
            crate::motion::HOVER,
        );
        let draw = ui.painter();
        if selected || hot > 0. {
            draw.rect_filled(
                rect,
                8,
                if selected {
                    p.active
                } else {
                    p.nav.lerp_to_gamma(p.hover, hot)
                },
            );
        }
        if r.has_focus() {
            draw.rect_stroke(
                rect,
                8,
                eg::Stroke::new(1_f32, p.accent),
                eg::StrokeKind::Inside,
            );
        }
        let ink = if selected {
            p.text
        } else {
            p.secondary.lerp_to_gamma(p.text, hot)
        };
        let at = if icons {
            rect.center()
        } else {
            rect.left_center() + eg::vec2(19., 0.)
        };
        w::icon(draw, at, icon, 17., if selected { p.accent } else { ink });
        if !icons {
            let pos = rect.left_center() + eg::vec2(39., 0.);
            let max_width = rect.right() - pos.x - if update { 19. } else { 7. };
            let line = |value: &str, y: f32, size: f32, tint: C, strong: bool| {
                let family = if strong {
                    eg::FontFamily::Name("Semibold".into())
                } else {
                    eg::FontFamily::Proportional
                };
                let mut job = eg::text::LayoutJob::simple_singleline(
                    value.to_owned(),
                    eg::FontId::new(size, family),
                    tint,
                );
                job.wrap.max_width = max_width;
                job.wrap.max_rows = 1;
                let galley = draw.layout_job(job);
                draw.galley(pos + eg::vec2(0., y - galley.size().y * 0.5), galley, tint);
            };
            if let Some(detail) = detail {
                line(detail, -9., 14., ink, true);
                line(label, 10., 12., p.muted, false);
            } else {
                line(label, 0., 14., ink, selected);
            }
        }
        if update {
            draw.circle_filled(rect.right_top() + eg::vec2(-9., 10.), 3.5, p.success);
        }
        w::hand(r).on_hover_text(if icons { label } else { hint })
    }
}

impl Dialog {
    pub(super) fn contents(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
        update: bool,
        compact: bool,
    ) -> Option<Destination> {
        let lang = app.prefs.language;
        let mut to = None;
        let icons = compact && !self.menu;
        let mut jump = false;
        let mut changed = false;
        if icons {
            ui.vertical_centered(|ui| {
                if w::tool_at(
                    ui,
                    p,
                    i::MENU,
                    lang.tr("All settings"),
                    false,
                    36.,
                    19.,
                    p.text,
                )
                .clicked()
                {
                    self.menu = true;
                }
            });
        } else {
            ui.horizontal(|ui| {
                if compact
                    && w::tool(ui, p, i::ARROW_LEFT, lang.tr("Back to settings"), false).clicked()
                {
                    self.menu = false;
                }
                ui.label(bold(lang.tr("Settings"), 21.));
                if compact {
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if dialog::done_in(ui, p, lang) {
                            to = Some(Destination::Close);
                        }
                    });
                }
            });
            ui.add_space(6.);
            let input = dialog::search(
                ui,
                p,
                &mut self.search,
                ui.available_width(),
                lang.tr("Find a setting"),
            );
            changed = input.changed();
            jump = input.lost_focus()
                && ui.input(|i| i.key_pressed(eg::Key::Enter))
                && !self.search.trim().is_empty();
        }
        let query = if icons {
            String::new()
        } else {
            self.search.trim().to_lowercase()
        };
        let mut first = None;
        ui.spacing_mut().scroll = eg::style::ScrollStyle::thin();
        let mut pane = eg::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("options-index", icons));
        if changed {
            pane = pane.vertical_scroll_offset(0.);
        }
        pane.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            let mut previous = None;
            let pages = Page::LOCAL
                .iter()
                .copied()
                .chain(Section::ALL.iter().copied().map(Page::Server));
            for page in pages.filter(|page| page.matches(app, &query)) {
                let group = match page {
                    Page::Account | Page::Chat | Page::Notifications => "Personal",
                    Page::Voice | Page::Game => "Calls",
                    Page::Shortcuts | Page::Updates | Page::Hosting => "This device",
                    Page::Server(_) => "Server",
                };
                if previous != Some(group) {
                    if !icons {
                        ui.add_space(13.);
                        let name = if matches!(page, Page::Server(_)) && !app.nav.server.is_empty()
                        {
                            preview(&app.nav.server, 23)
                        } else {
                            lang.tr(group).to_owned()
                        };
                        ui.add(
                            eg::Label::new(bold(name.to_uppercase(), 11.).color(p.muted))
                                .truncate(),
                        );
                        ui.add_space(3.);
                    } else if previous.is_some() {
                        ui.separator();
                    }
                    previous = Some(group);
                }
                first.get_or_insert(page);
                let row = ui
                    .push_id(page, |ui| {
                        Page::row(
                            page.localized(lang),
                            ui,
                            p,
                            self.page == page,
                            update && page == Page::Updates,
                            icons,
                            page.detail(app, &query).map(|s| lang.tr(s)),
                        )
                    })
                    .inner;
                if (self.reset_scroll && self.page == page) || row.gained_focus() {
                    row.scroll_to_me(None);
                }
                if row.clicked() {
                    if icons {
                        self.search.clear();
                    }
                    to = Some(page.destination(&query));
                }
            }
            if first.is_none() {
                ui.add_space(12.);
                ui.label(R::new(lang.tr("No matching settings")).color(p.secondary));
            }
            ui.add_space(4.);
        });
        if jump && to.is_none() {
            to = first.map(|page| page.destination(&query));
        }
        to
    }
}
