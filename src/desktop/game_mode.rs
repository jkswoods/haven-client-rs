//! A background call keeps the same audio engine, socket and hotkeys.
//! Stop drawing chat right away. Give short focus changes a grace period
//! before releasing textures and stopping client plugin processes.
use super::*;
#[cfg(test)]
mod tests;
use std::{
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};

const PARK_AFTER: Duration = Duration::from_secs(2);

#[cfg(feature = "preview-examples")]
pub(crate) fn example(root: &mut eg::Ui, p: Palette) {
    Status {
        mic: Mic::Muted,
        sharing: false,
        camera: false,
    }
    .show(root, p, Default::default());
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum GameMode {
    #[default]
    Off,
    Background,
    Parked,
}

impl GameMode {
    pub(crate) fn active(self) -> bool {
        self != Self::Off
    }

    // Audio runs independently. Input, socket traffic and the tray wake the UI.
    // Keep fast polling while joining, sharing or using push-to-talk. Visible
    // speaker overlays also schedule their own refresh.
    pub(crate) fn call_tick_ms(self, call: &crate::voice::Voice) -> u64 {
        if self == Self::Parked
            && call.joined()
            && !call.audio.push_mode.load(Relaxed)
            && !call.screen.live()
            && !call.screen.choosing()
            && !call.screen.requesting()
            && !call.screen.has_camera()
            && call.screen.watching().is_none()
        {
            250
        } else {
            90
        }
    }

    fn for_window(
        enabled: bool,
        in_call: bool,
        background: bool,
        since: &mut Option<Instant>,
        now: Instant,
    ) -> Self {
        if !enabled || !in_call || !background {
            *since = None;
            return Self::Off;
        }
        if now.saturating_duration_since(*since.get_or_insert(now)) < PARK_AFTER {
            Self::Background
        } else {
            Self::Parked
        }
    }
}

impl App {
    fn set_game_mode(&mut self, next: GameMode) {
        let old = self.game_mode;
        if next == old {
            return;
        }
        self.game_mode = next;
        if next.active() {
            self.feedback.focused = false;
            self.nav.motion = Default::default();
        }
        if next == GameMode::Parked || old == GameMode::Parked {
            let pause = next == GameMode::Parked;
            self.media.pause_for_game(pause);
            self.addons.pause_for_game(pause);
        }
    }
}

impl Desktop {
    pub(super) fn sync_game_mode(&mut self, ctx: &eg::Context) -> bool {
        let background =
            self.tray.hidden() || ctx.input(|i| !i.focused || i.viewport().minimized == Some(true));
        let call = self.active.call.is_some() || self.parked.values().any(|a| a.call.is_some());
        let next = GameMode::for_window(
            self.prefs.game_mode,
            call,
            background,
            &mut self.game_since,
            Instant::now(),
        );
        if next == GameMode::Background {
            if let Some(started) = self.game_since {
                ctx.request_repaint_after(PARK_AFTER.saturating_sub(started.elapsed()));
            }
        }
        if self.active.game_mode != next {
            if next == GameMode::Parked {
                self.images.clear();
            }
            ctx.request_repaint();
        }
        // A server can reconnect, sign in or become the call owner at any time.
        for app in std::iter::once(&mut self.active).chain(self.parked.values_mut()) {
            app.set_game_mode(next);
        }
        next.active()
    }

    pub(super) fn game_mode_setting(&mut self, ui: &mut eg::Ui, p: Palette) {
        let lang = self.prefs.language;
        if w::dialog::switch(ui, p, &mut self.prefs.game_mode, lang.tr("Haven Game Mode")).changed()
        {
            self.prefs_error = self.prefs.save().is_err();
            ui.ctx().request_repaint();
        }
        ui.label(R::new(lang.tr("During calls, pause chat, previews and client plugins when you switch away. Voice, shortcuts and overlays stay on.")).size(13.).color(p.secondary));
        if self.prefs_error {
            ui.colored_label(p.danger, "Couldn’t save chat settings on this device.");
        }
        ui.add_space(4.);
        ui.separator();
        ui.add_space(4.);
    }

    pub(super) fn game_mode_window(&mut self, root: &mut eg::Ui, p: Palette) {
        let Some(call) = std::iter::once(&self.active)
            .chain(self.parked.values())
            .find_map(|a| a.call.as_ref())
        else {
            return;
        };
        let mic = if call.audio.deaf.load(Relaxed) {
            Mic::Deaf
        } else if call.audio.unavailable() {
            Mic::Fault
        } else if call.audio.silent() {
            Mic::Muted
        } else if call.audio.push_mode.load(Relaxed) && !call.audio.held() {
            Mic::Push
        } else {
            Mic::On
        };
        let status = Status {
            mic,
            sharing: call.screen.live() || call.screen.requesting(),
            camera: call.screen.has_camera(),
        };
        if status.show(root, p, self.prefs.language) {
            self.tray.show(root.ctx());
        }
    }
}

#[derive(Clone, Copy)]
enum Mic {
    On,
    Push,
    Muted,
    Deaf,
    Fault,
}

struct Status {
    mic: Mic,
    sharing: bool,
    camera: bool,
}

impl Status {
    fn show(&self, root: &mut eg::Ui, p: Palette, lang: crate::language::Language) -> bool {
        // Never include a channel, conversation, participant or server name.
        eg::CentralPanel::default()
            .frame(eg::Frame::new().fill(p.bg))
            .show_inside(root, |ui| {
                let height = if self.sharing || self.camera {
                    260.
                } else {
                    230.
                };
                ui.add_space(((ui.available_height() - height) * 0.5).max(0.));
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 9.;
                    let (badge, _) =
                        ui.allocate_exact_size(eg::Vec2::splat(58.), eg::Sense::hover());
                    ui.painter().rect_filled(badge, 18, p.active);
                    w::icon(ui.painter(), badge.center(), i::GAMEPAD_2, 31., p.accent);
                    ui.label(bold(lang.tr("Haven Game Mode"), 23.).color(p.text));
                    let (symbol, label, fg) = match self.mic {
                        Mic::On => (i::MIC, "Mic on", p.success),
                        Mic::Push => (i::MIC, "Push to talk", p.secondary),
                        Mic::Muted => (i::MIC_OFF, "Mic muted", p.warning),
                        Mic::Deaf => (i::HEADPHONE_OFF, "Deafened", p.warning),
                        Mic::Fault => (i::MIC_OFF, "Check devices", p.danger),
                    };
                    let status = ui.label(bold(lang.tr(label), 15.).color(fg));
                    w::icon(
                        ui.painter(),
                        status.rect.left_center() - eg::vec2(15., 0.),
                        symbol,
                        16.,
                        fg,
                    );
                    if self.sharing || self.camera {
                        let labels = [(self.sharing, "Sharing screen"), (self.camera, "Camera on")]
                            .into_iter()
                            .filter_map(|(on, label)| on.then_some(lang.tr(label)))
                            .collect::<Vec<_>>();
                        ui.label(bold(labels.join(" · "), 14.).color(p.warning));
                    }
                    ui.label(
                        R::new(lang.tr("Chat and previews are paused."))
                            .color(p.secondary)
                            .size(14.),
                    );
                    ui.add_space(6.);
                    w::labeled(
                        ui,
                        p,
                        i::ARROW_LEFT,
                        lang.tr("Return to Haven"),
                        true,
                        222.,
                        36.,
                    )
                    .clicked()
                })
                .inner
            })
            .inner
    }
}
