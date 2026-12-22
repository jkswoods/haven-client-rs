//! A separate, interactive mini-window. Never turn the game list into a
//! mouse target. Pin/dismiss applies to this call only.
use super::{Corner, Display};
use crate::call_ui::{CallAction, CallMenu};
use crate::{
    eg, icons as i,
    theme::{bold, Palette},
    widgets as w, App, C, R,
};
use std::{sync::atomic::Ordering::Relaxed, time::Instant};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin {
    #[default]
    Automatic,
    Pinned,
    Hidden,
}
impl Pin {
    pub fn pinned(self) -> bool {
        self == Self::Pinned
    }
    pub fn toggle(&mut self) {
        *self = if self.pinned() {
            Self::Hidden
        } else {
            Self::Pinned
        }
    }
    fn visible(self, automatic: bool) -> bool {
        self.pinned() || self == Self::Automatic && automatic
    }
}

#[derive(Clone, Copy)]
pub enum Return {
    Main,
    Health,
    Devices,
    Share,
    Sounds,
    Clip,
}

#[derive(Default)]
pub(super) struct Panel {
    opened: Option<Instant>,
    more: bool,
    last: Option<eg::Pos2>,
    initial: Option<eg::Pos2>,
}
const SIZE: eg::Vec2 = eg::vec2(282., 99.);

fn position(screen: Display, zoom: f32, corner: Corner, last: Option<eg::Pos2>) -> eg::Pos2 {
    let factor = screen.scale * zoom;
    let rect = eg::Rect::from_min_size(
        eg::Pos2::ZERO + screen.bounds.min.to_vec2() / factor,
        screen.bounds.size() / factor,
    )
    .shrink(18.);
    if let Some(point) = last.filter(|p| {
        rect.expand(18.)
            .contains_rect(eg::Rect::from_min_size(*p, SIZE))
    }) {
        return point;
    }
    let align = if corner == Corner::BottomRight {
        eg::Align2::LEFT_BOTTOM
    } else {
        eg::Align2::RIGHT_BOTTOM
    };
    align.align_size_within_rect(SIZE, rect).min
}

fn button(
    ui: &mut eg::Ui,
    p: Palette,
    icon: char,
    label: &str,
    active: bool,
    leave: bool,
    width: f32,
) -> bool {
    let (rect, r) = ui.allocate_exact_size(eg::vec2(width, 41.), eg::Sense::click());
    r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), label));
    let alert = if leave {
        C::from_rgb(200, 57, 80)
    } else {
        p.danger.gamma_multiply(0.18)
    };
    let (fill, tint) = if leave {
        (alert, C::WHITE)
    } else if !r.enabled() {
        (p.rail, p.muted)
    } else if active {
        (alert, p.danger)
    } else {
        (p.input, p.text)
    };
    let fill = if r.hovered() || r.has_focus() {
        fill.lerp_to_gamma(if leave { C::WHITE } else { p.text }, 0.13)
    } else {
        fill
    };
    ui.painter().rect_filled(rect, 11, fill);
    w::control_icon(ui, r.id, rect, icon, 19., tint);
    w::hand(r).on_hover_text(label).clicked()
}

impl Panel {
    pub(super) fn closed(&mut self) {
        self.opened = None;
        self.more = false;
    }
    pub(super) fn show(
        &mut self,
        ctx: &eg::Context,
        app: &mut App,
        screen: Option<Display>,
        automatic: bool,
        corner: Corner,
    ) -> Option<Return> {
        let menu = CallMenu::for_app(app)?;
        let streamer = app.prefs.streamer;
        if streamer {
            self.more = false;
        }
        let call = app.call.as_mut()?;
        if !call.panel.visible(automatic) || call.screen.choosing() {
            self.closed();
            return None;
        }
        if self.opened != Some(call.start) {
            self.more = false;
            self.initial = screen.map(|d| position(d, ctx.zoom_factor(), corner, self.last));
            self.opened = Some(call.start);
        }
        let mut builder = eg::ViewportBuilder::default()
            .with_title("Haven · Call controls")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_taskbar(false)
            .with_active(false)
            .with_always_on_top()
            .with_inner_size(SIZE);
        if let Some(top) = self.initial {
            builder = builder.with_position(top);
        }
        let mut leave = false;
        let mut reply = None;
        let sounds = !streamer && app.addons.wheel();
        let p = app.addons.palette;
        ctx.show_viewport_immediate(
            eg::ViewportId::from_hash_of("haven-call-controls"),
            builder,
            |root, class| {
                let ctx = &root.ctx().clone();
                if class != eg::ViewportClass::Immediate {
                    return;
                }
                if ctx.input(|i| i.viewport().close_requested()) {
                    call.panel = Pin::Hidden;
                    return;
                }
                if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
                    self.last = Some(rect.min)
                }
                let frame = eg::Frame::new()
                    .fill(p.nav)
                    .corner_radius(16)
                    .stroke(w::stroke(p))
                    .inner_margin(eg::Margin::symmetric(11, 8));
                eg::CentralPanel::default()
                    .frame(frame)
                    .show_inside(root, |ui| {
                        if self.more && menu.available() {
                            let size = ui.available_size();
                            ui.allocate_ui_with_layout(
                                size,
                                eg::Layout::left_to_right(eg::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.;
                                    if w::tool(ui, p, i::ARROW_LEFT, "Back to call controls", false)
                                        .clicked()
                                        || ui.input_mut(|i| {
                                            i.consume_key(eg::Modifiers::NONE, eg::Key::Escape)
                                        })
                                    {
                                        self.more = false;
                                    }
                                    ui.allocate_ui_with_layout(
                                        eg::vec2(ui.available_width(), size.y),
                                        eg::Layout::top_down(eg::Align::Min),
                                        |ui| {
                                            if let Some(op) = menu.entries(ui, p, true) {
                                                self.more = false;
                                                match op {
                                                    CallAction::Share => {
                                                        reply = Some(Return::Share)
                                                    }
                                                    CallAction::Health => {
                                                        reply = Some(Return::Health)
                                                    }
                                                    CallAction::Clip => reply = Some(Return::Clip),
                                                    CallAction::StopShare => call.screen.stop(),
                                                    CallAction::StopClips => {
                                                        call.audio.enable_clips(false)
                                                    }
                                                    CallAction::PauseTriggers(pause) => {
                                                        app.board.pause_triggers(pause, Some(call))
                                                    }
                                                    CallAction::StopSound => {
                                                        app.board.stop(Some(call))
                                                    }
                                                }
                                            }
                                        },
                                    );
                                },
                            );
                            return;
                        }
                        self.more = false;
                        let deaf = call.audio.deaf.load(Relaxed);
                        let muted = call.audio.mute.load(Relaxed);
                        let private = call.audio.private();
                        let talking = call.audio.speaking.load(Relaxed) && !call.audio.silent();
                        let sharing = call.screen.live() || call.screen.requesting();
                        ui.spacing_mut().item_spacing = eg::vec2(4., 8.);
                        ui.horizontal(|ui| {
                            let (rect, drag) = ui.allocate_exact_size(
                                eg::vec2(ui.available_width() - 96., 30.),
                                eg::Sense::click_and_drag(),
                            );
                            let drag = drag
                                .on_hover_and_drag_cursor(eg::CursorIcon::Grab)
                                .on_hover_text("Drag to move · Double-click to return to Haven");
                            if drag.drag_started_by(eg::PointerButton::Primary) {
                                ctx.send_viewport_cmd(eg::ViewportCommand::StartDrag);
                            }
                            if drag.double_clicked() {
                                reply = Some(Return::Main);
                            }
                            let at = rect.left_center();
                            w::icon(
                                ui.painter(),
                                at + eg::vec2(6., 0.),
                                i::GRIP_VERTICAL,
                                15.,
                                p.muted,
                            );
                            let (title, tint) = if call.audio.unavailable() {
                                ("Audio issue", p.danger)
                            } else if sharing {
                                ("Sharing", p.danger)
                            } else if private {
                                ("Private", p.danger)
                            } else if deaf {
                                ("Deafened", p.danger)
                            } else if call.audio.silent() {
                                ("Muted", p.danger)
                            } else if talking {
                                ("Speaking", p.accent)
                            } else {
                                ("In call", p.success)
                            };
                            ui.painter().circle_filled(at + eg::vec2(23., 0.), 4., tint);
                            let elapsed = call.start.elapsed().as_secs();
                            let text = format!("{}:{:02}", elapsed / 60, elapsed % 60);
                            let details =
                                eg::Rect::from_min_max(rect.min + eg::vec2(34., 0.), rect.max);
                            let mut info = ui.new_child(
                                eg::UiBuilder::new()
                                    .max_rect(details)
                                    .layout(eg::Layout::left_to_right(eg::Align::Center)),
                            );
                            info.set_clip_rect(details);
                            info.spacing_mut().item_spacing.x = 9.;
                            info.add(
                                eg::Label::new(bold(title, 13.).color(tint)).selectable(false),
                            );
                            info.add(
                                eg::Label::new(R::new(text).size(12.).color(p.secondary))
                                    .selectable(false),
                            );
                            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 2.;
                                if w::tool_at(
                                    ui,
                                    p,
                                    i::X,
                                    "Hide controls for this call",
                                    false,
                                    29.,
                                    16.,
                                    p.muted,
                                )
                                .clicked()
                                {
                                    call.panel = Pin::Hidden;
                                }
                                if w::tool_at(
                                    ui,
                                    p,
                                    i::MAXIMIZE_2,
                                    "Return to Haven",
                                    false,
                                    29.,
                                    16.,
                                    p.secondary,
                                )
                                .clicked()
                                {
                                    reply = Some(Return::Main);
                                }
                                let pinned = call.panel.pinned();
                                if w::tool_at(
                                    ui,
                                    p,
                                    if pinned { i::PIN_OFF } else { i::PIN },
                                    if pinned {
                                        "Unpin controls"
                                    } else {
                                        "Keep controls visible"
                                    },
                                    pinned,
                                    29.,
                                    15.,
                                    p.secondary,
                                )
                                .clicked()
                                {
                                    call.panel = if pinned { Pin::Automatic } else { Pin::Pinned };
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            let more = !streamer && menu.available();
                            let stop = streamer && sharing;
                            let n = 3. + f32::from(sounds) + f32::from(more || stop);
                            let gap = 7.;
                            ui.spacing_mut().item_spacing.x = gap;
                            let width = (ui.available_width() - (n - 1.) * gap) / n;
                            let fault = call.audio.unavailable();
                            let mic_tip = if fault {
                                "Check audio devices"
                            } else if private {
                                "Finish the private recording first"
                            } else if deaf {
                                "Undeafen to use your mic"
                            } else if muted {
                                "Unmute microphone"
                            } else {
                                "Mute microphone"
                            };
                            if ui
                                .add_enabled_ui(fault || !private && !deaf, |ui| {
                                    button(
                                        ui,
                                        p,
                                        if muted || deaf || private {
                                            i::MIC_OFF
                                        } else {
                                            i::MIC
                                        },
                                        mic_tip,
                                        muted,
                                        false,
                                        width,
                                    )
                                })
                                .inner
                            {
                                if fault {
                                    reply = Some(Return::Devices);
                                } else {
                                    call.mute(!muted);
                                }
                            }
                            if button(
                                ui,
                                p,
                                if deaf {
                                    i::HEADPHONE_OFF
                                } else {
                                    i::HEADPHONES
                                },
                                if deaf { "Undeafen" } else { "Deafen" },
                                deaf,
                                false,
                                width,
                            ) {
                                call.deafen(!deaf);
                            }
                            if sounds
                                && app.board.control(
                                    ui,
                                    p,
                                    crate::sounds::Surface::Floating(width),
                                    Some(call),
                                )
                            {
                                reply = Some(Return::Sounds);
                            }
                            if stop
                                && button(ui, p, i::SQUARE_STOP, "Stop sharing", true, true, width)
                            {
                                call.screen.stop();
                            }
                            if more {
                                if button(
                                    ui,
                                    p,
                                    i::ELLIPSIS,
                                    "More call actions",
                                    sharing,
                                    false,
                                    width,
                                ) {
                                    self.more = true;
                                }
                                if menu.buffering {
                                    ui.painter().circle_filled(
                                        ui.min_rect().right_top() + eg::vec2(-8., 8.),
                                        3.,
                                        p.accent,
                                    );
                                }
                            }
                            leave = button(ui, p, i::PHONE_OFF, "Leave call", false, true, width);
                        });
                    });
            },
        );
        if leave {
            app.call = None;
            self.closed();
            return None;
        }
        if reply.is_some() {
            call.panel = Pin::Automatic;
            self.closed();
        }
        reply
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinned_controls_survive_focus_and_dismissal_only_lasts_one_call() {
        let mut mode = Pin::default();
        assert!(mode.visible(true));
        assert!(!mode.visible(false));
        mode.toggle();
        assert!(mode.visible(false));
        mode.toggle();
        assert!(!mode.visible(true));
        assert!(Pin::default().visible(true));
    }
    #[test]
    fn restores_only_positions_on_the_current_display() {
        let s = Display {
            bounds: eg::Rect::from_min_size(eg::pos2(-2048., 0.), eg::vec2(2048., 1536.)),
            scale: 2.,
        };
        let a = position(s, 1., Corner::BottomRight, Some(eg::pos2(850., 535.)));
        assert!(a.x < -990. && a.y > 600.);
        let valid = eg::pos2(-500., 400.);
        assert_eq!(position(s, 1., Corner::TopLeft, Some(valid)), valid);
    }
}
