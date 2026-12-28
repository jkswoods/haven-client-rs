//! The call strip, narrow channel header and floating controls resolve
//! the same actions. Recheck the call before executing an item.
use super::*;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CallAction {
    Health,
    Queue,
    Camera,
    StopCamera,
    Share,
    StopShare,
    Clip,
    StopClips,
    PauseTriggers(bool),
    StopSound,
}

#[derive(Clone, Copy)]
pub(crate) struct CallMenu {
    lang: crate::language::Language,
    start: Instant,
    camera: bool,
    on_camera: bool,
    share: bool,
    sharing: bool,
    clips: bool,
    pub buffering: bool,
    pause_triggers: Option<bool>,
    playing: bool,
    health: bool,
    queue: bool,
}
impl CallMenu {
    pub fn for_app(app: &App) -> Option<Self> {
        let call = app.call.as_ref().filter(|c| c.joined())?;
        Some(Self {
            lang: app.prefs.language,
            start: call.start,
            camera: !app.prefs.streamer && call.screen.can_choose_camera(),
            on_camera: call.screen.has_camera(),
            share: !app.prefs.streamer && call.screen.has_streams && !call.screen.choosing(),
            sharing: call.screen.live() || call.screen.requesting(),
            clips: app.can_clip(),
            buffering: call.audio.clipping(),
            pause_triggers: app
                .board
                .trigger_pause_option()
                .filter(|_| app.owns_trigger_input() && app.board_ready()),
            playing: app.board.playing(),
            health: !app.prefs.streamer,
            queue: !app.prefs.streamer && app.music_allowed(),
        })
    }
    fn items(self) -> impl Iterator<Item = CallAction> {
        use CallAction::*;
        [
            (self.sharing || self.share).then_some(if self.sharing { StopShare } else { Share }),
            (self.on_camera || self.camera).then_some(if self.on_camera {
                StopCamera
            } else {
                Camera
            }),
            self.clips.then_some(Clip),
            self.buffering.then_some(StopClips),
            self.pause_triggers.map(PauseTriggers),
            self.playing.then_some(StopSound),
            self.queue.then_some(Queue),
            self.health.then_some(Health),
        ]
        .into_iter()
        .flatten()
    }
    pub(crate) fn offers(self, action: CallAction) -> bool {
        self.items().any(|item| item == action)
    }
    pub fn available(self) -> bool {
        self.items().next().is_some()
    }
    fn visible(mut self, mini: bool) -> impl Iterator<Item = CallAction> {
        if mini {
            self.queue = false;
            self.camera = false;
        }
        // Keep urgent controls reachable in the four-row floating menu.
        // The full window always offers diagnostics and trigger controls.
        if mini && self.items().count() > 4 {
            self.health = false;
        }
        if mini && self.items().count() > 4 {
            self.pause_triggers = None;
        }
        if mini && self.items().count() > 4 {
            self.clips = false;
        }
        self.items()
    }

    pub fn entries(self, ui: &mut eg::Ui, p: Palette, mini: bool) -> Option<CallAction> {
        use CallAction::*;
        let mut picked = None;
        ui.spacing_mut().item_spacing.y = 2.;
        let n = self.visible(mini).count().max(1);
        let height = if mini {
            ((ui.available_height() + 2.) / n as f32 - 2.).min(38.)
        } else {
            36.
        };
        for action in self.visible(mini) {
            let (icon, label, help) = match action {
                Camera => (
                    i::VIDEO,
                    "Camera…",
                    "Choose a camera and confirm before sharing it with the call",
                ),
                StopCamera => (
                    i::SQUARE_STOP,
                    "Stop camera",
                    "Turn off your camera without stopping a screen share",
                ),
                Queue => (
                    i::MUSIC_2,
                    "Listen Together",
                    "View the call queue or sync a file from this device",
                ),
                Health => (
                    i::ACTIVITY,
                    "Call health",
                    "See latency, packet loss and jitter for each caller",
                ),
                Share => (
                    i::MONITOR,
                    "Share screen",
                    "Choose a window or display and preview it before sharing",
                ),
                StopShare => (i::SQUARE_STOP, "Stop sharing", "Stop sharing your screen"),
                Clip => (
                    i::SCISSORS,
                    "Clip last 30s",
                    if self.buffering {
                        "Trim incoming audio in the soundboard editor"
                    } else {
                        "Enable the local 30-second buffer for this call first"
                    },
                ),
                StopClips => (
                    i::SQUARE_STOP,
                    "Stop buffering",
                    "Stop and clear the last 30 seconds",
                ),
                PauseTriggers(true) => (
                    i::PAUSE,
                    "Pause voice triggers",
                    "Stop automatic sounds on this server until you resume them",
                ),
                PauseTriggers(false) => (
                    i::PLAY,
                    "Resume voice triggers",
                    "Use your enabled soundboard phrases on this server",
                ),
                StopSound => (i::VOLUME_X, "Stop sound", "Stop soundboard playback"),
            };
            let label = self.lang.tr(label);
            let help = self.lang.tr(help);
            let stop = matches!(action, StopShare | StopClips | StopCamera);
            let (rect, r) =
                ui.allocate_exact_size(eg::vec2(ui.available_width(), height), eg::Sense::click());
            r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), label));
            if r.hovered() || r.has_focus() {
                ui.painter().rect_filled(rect, 7, p.hover);
            }
            let tint = if stop { p.danger } else { p.text };
            w::icon(
                ui.painter(),
                rect.left_center() + eg::vec2(18., 0.),
                icon,
                17.,
                if stop { p.danger } else { p.secondary },
            );
            ui.painter().text(
                rect.left_center() + eg::vec2(37., 0.),
                eg::Align2::LEFT_CENTER,
                label,
                eg::FontId::proportional(14.),
                tint,
            );
            if action == Clip && !self.buffering {
                ui.painter().text(
                    rect.right_center() - eg::vec2(9., 0.),
                    eg::Align2::RIGHT_CENTER,
                    self.lang.tr("Off"),
                    eg::FontId::proportional(12.),
                    p.muted,
                );
            }
            if w::hand(r).on_hover_text(help).clicked() {
                picked = Some(action);
            }
        }
        picked
    }
    fn popup(
        self,
        ui: &mut eg::Ui,
        p: Palette,
        button: &eg::Response,
        above: bool,
    ) -> Option<CallAction> {
        let id = button.id.with(("call-actions", self.start));
        if button.clicked() || button.secondary_clicked() {
            eg::Popup::toggle_id(ui.ctx(), id);
        }
        if self.buffering {
            ui.painter()
                .circle_filled(button.rect.right_top() + eg::vec2(-7., 7.), 3., p.accent);
        }
        let side = if above {
            eg::RectAlign::TOP_START
        } else {
            eg::RectAlign::BOTTOM_START
        };
        let width = if self.lang == crate::language::Language::English {
            210.
        } else {
            256.
        };
        let mut anchor = button.clone();
        // Align the menu with its trigger in either the header or sidebar.
        anchor.rect.min.x =
            (button.rect.right() - width - 14.).max(ui.ctx().content_rect().left() + 8.);
        eg::Popup::from_response(&anchor)
            .id(id)
            .open_memory(None)
            .align(side)
            .layout(eg::Layout::top_down_justified(eg::Align::Min))
            .close_behavior(eg::PopupCloseBehavior::CloseOnClick)
            .show(|ui| {
                ui.set_width(width);
                self.entries(ui, p, false)
            })
            .and_then(|r| r.inner)
    }
}

fn icon_button(
    ui: &mut eg::Ui,
    p: Palette,
    width: f32,
    icon: char,
    label: &str,
    active: bool,
) -> eg::Response {
    let (rect, r) = ui.allocate_exact_size(eg::vec2(width, 34.), eg::Sense::click());
    r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), label));
    let over = r.hovered() || r.has_focus();
    ui.painter().rect_filled(
        rect,
        8,
        if over {
            p.hover
        } else if active {
            p.active
        } else {
            p.input
        },
    );
    w::icon(
        ui.painter(),
        rect.center(),
        icon,
        19.,
        if active {
            p.accent
        } else if over {
            p.text
        } else {
            p.secondary
        },
    );
    w::hand(r).on_hover_text(label)
}

impl App {
    pub(crate) fn call_actions(&mut self, ui: &mut eg::Ui, p: Palette) {
        let Some(menu) = CallMenu::for_app(self) else {
            return;
        };
        let more = menu.available();
        let sounds = self.addons.wheel();
        if !more && !sounds {
            return;
        }
        let mut action = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            if sounds {
                let width = if more {
                    (ui.available_width() - 6.) * 0.5
                } else {
                    ui.available_width()
                };
                if self.board.control(
                    ui,
                    p,
                    crate::sounds::Surface::Strip(width),
                    self.call.as_ref(),
                ) {
                    self.nav.narrow = false;
                    self.board.open_list();
                }
            }
            if more {
                let button = icon_button(
                    ui,
                    p,
                    ui.available_width(),
                    i::ELLIPSIS,
                    menu.lang.tr("More call actions"),
                    menu.buffering || menu.sharing,
                );
                action = menu.popup(ui, p, &button, true);
            }
        });
        if let Some(op) = action {
            self.call_action(ui.ctx(), menu, op);
        }
    }
    pub(crate) fn header_call_menu(&mut self, ui: &mut eg::Ui, p: Palette, menu: CallMenu) {
        let more = w::tool(
            ui,
            p,
            i::ELLIPSIS,
            menu.lang.tr("More call actions"),
            menu.sharing || menu.buffering,
        );
        if let Some(op) = menu.popup(ui, p, &more, false) {
            self.call_action(ui.ctx(), menu, op);
        }
    }
    pub(crate) fn call_action(&mut self, ctx: &eg::Context, original: CallMenu, op: CallAction) {
        let Some(current) = CallMenu::for_app(self) else {
            return;
        };
        if current.start != original.start || !current.offers(op) {
            return;
        }
        let Some(call) = &mut self.call else { return };
        use CallAction::*;
        match op {
            Health => self.open_call_health(),
            Queue => call.queue.open = true,
            Camera => call.screen.choose_camera(ctx),
            StopCamera => call.screen.stop_camera(),
            Share => {
                self.nav.narrow = false;
                call.screen.choose(ctx, self.window_handle);
            }
            StopShare => call.screen.stop(),
            Clip => self.call_clip(),
            StopClips => call.audio.enable_clips(false),
            PauseTriggers(pause) => self.board.pause_triggers(pause, Some(call)),
            StopSound => self.board.stop(Some(call)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn call_actions_follow_capabilities_and_stop_controls_follow_live_state() {
        use CallAction::*;
        let mut menu = CallMenu {
            lang: Default::default(),
            start: Instant::now(),
            camera: false,
            on_camera: false,
            share: false,
            sharing: false,
            clips: false,
            buffering: false,
            pause_triggers: None,
            playing: false,
            health: false,
            queue: false,
        };
        assert!(!menu.available());
        menu.queue = true;
        assert!(menu.offers(Queue));
        assert!(menu.visible(true).next().is_none());
        assert_eq!(menu.visible(false).collect::<Vec<_>>(), [Queue]);
        menu.queue = false;
        menu.health = true;
        assert_eq!(menu.visible(true).collect::<Vec<_>>(), [Health]);
        menu.health = false;
        menu.share = true;
        assert_eq!(menu.items().collect::<Vec<_>>(), vec![Share]);
        menu.clips = true;
        assert_eq!(menu.items().collect::<Vec<_>>(), vec![Share, Clip]);
        assert!(menu.offers(Share));
        menu.sharing = true;
        assert!(!menu.offers(Share));
        menu.buffering = true;
        assert_eq!(
            menu.items().collect::<Vec<_>>(),
            vec![StopShare, Clip, StopClips]
        );
        menu.playing = true;
        assert_eq!(menu.items().last(), Some(StopSound));
        menu.pause_triggers = Some(true);
        menu.health = true;
        assert!(menu.visible(false).any(|op| op == Health));
        assert!(!menu.visible(true).any(|op| op == Health));
        assert!(menu.visible(false).any(|op| op == PauseTriggers(true)));
        assert_eq!(menu.visible(true).count(), 4);
        assert_eq!(menu.visible(true).last(), Some(StopSound));
        menu.playing = false;
        menu.pause_triggers = Some(false);
        assert_eq!(menu.visible(true).last(), Some(PauseTriggers(false)));
    }
}
