//! The call strip, narrow channel header and floating controls resolve
//! the same actions. Recheck the call before executing an item.
use super::*;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CallAction {
    Share,
    StopShare,
    Clip,
    StopClips,
    OpenSounds,
    StopSound,
}

#[derive(Clone, Copy)]
pub(crate) struct CallMenu {
    start: Instant,
    share: bool,
    sharing: bool,
    clips: bool,
    pub buffering: bool,
    sounds: bool,
    playing: bool,
}
impl CallMenu {
    pub fn for_app(app: &App) -> Option<Self> {
        let call = app.call.as_ref().filter(|c| c.joined())?;
        Some(Self {
            start: call.start,
            share: call.screen.has_streams && !call.screen.choosing(),
            sharing: call.screen.live() || call.screen.requesting(),
            clips: app.can_clip(),
            buffering: call.audio.clipping(),
            sounds: app.addons.wheel(),
            playing: app.board.playing(),
        })
    }
    fn items(self, include_sounds: bool) -> impl Iterator<Item = CallAction> {
        use CallAction::*;
        [
            (include_sounds && self.sounds).then_some(OpenSounds),
            (self.sharing || self.share).then_some(if self.sharing { StopShare } else { Share }),
            self.clips.then_some(Clip),
            self.buffering.then_some(StopClips),
            self.playing.then_some(StopSound),
        ]
        .into_iter()
        .flatten()
    }
    pub fn available(self, include_sounds: bool) -> bool {
        self.items(include_sounds).next().is_some()
    }

    pub fn entries(
        self,
        ui: &mut eg::Ui,
        p: Palette,
        include_sounds: bool,
        mini: bool,
    ) -> Option<CallAction> {
        use CallAction::*;
        let mut picked = None;
        ui.spacing_mut().item_spacing.y = 2.;
        let n = self.items(include_sounds).count().max(1);
        let height = if mini {
            ((ui.available_height() + 2.) / n as f32 - 2.).min(38.)
        } else {
            36.
        };
        for action in self.items(include_sounds) {
            let (icon, label, help) = match action {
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
                OpenSounds => (i::AUDIO_LINES, "Soundboard", "Open soundboard"),
                StopSound => (i::VOLUME_X, "Stop sound", "Stop soundboard playback"),
            };
            let stop = matches!(action, StopShare | StopClips);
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
                    "Off",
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
        include_sounds: bool,
        above: bool,
    ) -> Option<CallAction> {
        let id = button.id.with(("call-actions", self.start));
        if button.clicked() || button.secondary_clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        if self.buffering {
            ui.painter()
                .circle_filled(button.rect.right_top() + eg::vec2(-7., 7.), 3., p.accent);
        }
        let side = if above {
            eg::AboveOrBelow::Above
        } else {
            eg::AboveOrBelow::Below
        };
        let mut anchor = button.clone();
        // Align the menu's right edge with the row in the sidebar.
        if above {
            anchor.rect.min.x = (button.rect.right() - 224.).max(ui.ctx().screen_rect().left());
        }
        eg::popup_above_or_below_widget(
            ui,
            id,
            &anchor,
            side,
            eg::PopupCloseBehavior::CloseOnClick,
            |ui| {
                ui.set_width(210.);
                self.entries(ui, p, include_sounds, false)
            },
        )
        .flatten()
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
        let more = menu.available(false);
        if !more && !menu.sounds {
            return;
        }
        let mut action = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            if menu.sounds {
                let width = if more {
                    (ui.available_width() - 6.) * 0.5
                } else {
                    ui.available_width()
                };
                if icon_button(
                    ui,
                    p,
                    width,
                    i::AUDIO_LINES,
                    "Soundboard",
                    menu.playing || self.board.open,
                )
                .clicked()
                {
                    action = Some(CallAction::OpenSounds);
                }
            }
            if more {
                let button = icon_button(
                    ui,
                    p,
                    ui.available_width(),
                    i::ELLIPSIS,
                    "More call actions",
                    menu.buffering || menu.sharing,
                );
                action = menu.popup(ui, p, &button, false, true).or(action);
            }
        });
        if let Some(op) = action {
            self.call_action(ui.ctx(), menu, op);
        }
    }
    pub(crate) fn header_call_menu(&mut self, ui: &mut eg::Ui, p: Palette, include_sounds: bool) {
        let Some(menu) = CallMenu::for_app(self) else {
            return;
        };
        let more = w::tool(
            ui,
            p,
            i::ELLIPSIS,
            "More call actions",
            menu.sharing || menu.buffering,
        );
        if let Some(op) = menu.popup(ui, p, &more, include_sounds, false) {
            self.call_action(ui.ctx(), menu, op);
        }
    }
    fn call_action(&mut self, ctx: &eg::Context, original: CallMenu, op: CallAction) {
        let Some(current) = CallMenu::for_app(self) else {
            return;
        };
        if current.start != original.start || !current.items(true).any(|v| v == op) {
            return;
        }
        let Some(call) = &mut self.call else { return };
        use CallAction::*;
        match op {
            Share => {
                self.nav.narrow = false;
                call.screen.choose(ctx, self.window_handle);
            }
            StopShare => call.screen.stop(),
            Clip => self.call_clip(),
            StopClips => call.audio.enable_clips(false),
            OpenSounds => {
                self.nav.narrow = false;
                self.board.open_list();
            }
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
            start: Instant::now(),
            share: false,
            sharing: false,
            clips: false,
            buffering: false,
            sounds: true,
            playing: false,
        };
        assert!(!menu.available(false));
        assert_eq!(menu.items(true).collect::<Vec<_>>(), vec![OpenSounds]);
        menu.share = true;
        assert_eq!(menu.items(false).collect::<Vec<_>>(), vec![Share]);
        menu.clips = true;
        assert_eq!(menu.items(false).collect::<Vec<_>>(), vec![Share, Clip]);
        menu.sharing = true;
        menu.buffering = true;
        assert_eq!(
            menu.items(false).collect::<Vec<_>>(),
            vec![StopShare, Clip, StopClips]
        );
        menu.playing = true;
        assert_eq!(menu.items(false).last(), Some(StopSound));
    }
}
