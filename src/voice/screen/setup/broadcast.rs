//! Keep Stop and the state of the shared app in the call. Audio actions
//! affect the existing Opus stream only. The microphone has its own controls.
use super::*;

pub(super) fn stop(ui: &mut eg::Ui, p: Palette, compact: bool) -> bool {
    let response = if compact {
        w::tool_at(
            ui,
            p,
            i::SQUARE_STOP,
            "Stop sharing",
            false,
            32.,
            18.,
            p.danger,
        )
    } else {
        w::hand(
            ui.add(
                eg::Button::new((
                    w::glyph(i::SQUARE_STOP, 15., p.danger),
                    bold("Stop sharing", 13.).color(p.danger),
                ))
                .fill(p.danger.gamma_multiply(0.10))
                .corner_radius(7)
                .min_size(eg::vec2(110., 30.)),
            ),
        )
    };
    response
        .on_hover_text(format!("Stop sharing   {}", w::shortcut("Shift + S")))
        .clicked()
}

fn status(state: Signal) -> (&'static str, &'static str) {
    match state {
        Signal::Starting => ("Opening…", "Connecting to the selected app."),
        Signal::Active(_) => ("App audio", "Haven is picking up sound from this app."),
        Signal::Failed => (
            "Audio lost",
            "Can’t capture this app. Retry or choose the app playing sound. Video continues.",
        ),
        Signal::Muted => ("Muted", "Your app is muted for everyone watching."),
        Signal::Waiting => ("Listening", "Play something in the app to check its level."),
        Signal::Quiet | Signal::Checked(_) => (
            "No signal",
            "No sound detected. If you hear the game, check which app is playing it.",
        ),
    }
}

fn live(
    ui: &mut eg::Ui,
    p: Palette,
    room: &str,
    count: Option<usize>,
    width: f32,
    started: Option<Instant>,
    paused: bool,
) {
    let ink = if paused { p.warning } else { p.danger };
    let badge = eg::Frame::new()
        .fill(ink.gamma_multiply(0.13))
        .corner_radius(7)
        .inner_margin(eg::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            let (area, _) = ui.allocate_exact_size(eg::vec2(8., 10.), eg::Sense::hover());
            if paused {
                w::icon(ui.painter(), area.center(), i::PAUSE, 12., ink);
            } else {
                ui.painter().circle_filled(area.center(), 3.5, ink);
            }
            ui.label(bold(if paused { "PAUSED" } else { "LIVE" }, 12.).color(ink));
        });
    badge.response.on_hover_text(if paused {
        format!("Screen and app audio paused in {room}")
    } else {
        format!("Sharing your screen in {room}")
    });
    if let Some(t) = started.filter(|_| width >= 620.) {
        let secs = t.elapsed().as_secs();
        let label = if secs < 3600 {
            format!("{:02}:{:02}", secs / 60, secs % 60)
        } else {
            format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
        };
        ui.monospace(label).on_hover_text("Time sharing");
    }
    if let Some(n) = count.filter(|_| width >= 354.) {
        ui.add_space(4.);
        ui.label(w::glyph(i::EYE, 15., p.secondary));
        ui.label(bold(n.to_string(), 13.).color(p.secondary))
            .on_hover_text(format!("{n} watching"));
    }
}

impl Screens {
    pub(crate) fn close_share_editors(&mut self) {
        self.cancel_switch();
        self.options.close_editor();
    }

    pub(in crate::voice::screen) fn on_air(&mut self, ui: &mut eg::Ui, p: Palette, room: &str) {
        let Some(source) = self.local.as_ref().filter(|s| s.live()) else {
            return;
        };
        if !self.has_streams || self.audio.stop.load(std::sync::atomic::Ordering::Acquire) {
            self.stop();
            return;
        }
        let signal = self
            .options
            .selected
            .as_ref()
            .map(|_| source.sound.signal());
        self.broadcast_bar(ui, p, room, signal);
    }

    fn broadcast_bar(&mut self, ui: &mut eg::Ui, p: Palette, room: &str, signal: Option<Signal>) {
        let width = ui.available_width();
        let paused = self.local.as_ref().is_some_and(|s| s.paused());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = if width < 540. { 3. } else { 5. };
            live(
                ui,
                p,
                room,
                self.viewers,
                width,
                self.options.started,
                paused,
            );
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if stop(ui, p, width < 438.) {
                    self.stop();
                    return;
                }
                let pause = if paused && width >= 450. {
                    w::labeled(ui, p, i::PLAY, "Resume", false, 97., 30.)
                } else {
                    w::tool(
                        ui,
                        p,
                        if paused { i::PLAY } else { i::PAUSE },
                        if paused {
                            "Resume sharing"
                        } else {
                            "Pause screen and app audio"
                        },
                        paused,
                    )
                };
                if pause
                    .on_hover_text("Your mic keeps its current setting.")
                    .clicked()
                {
                    if let Some(src) = &self.local {
                        src.pause(!paused);
                    }
                }
                let change = if width >= 874. {
                    w::labeled(ui, p, i::REFRESH_CW, "Switch window", false, 148., 30.)
                } else {
                    w::tool(ui, p, i::REFRESH_CW, "Switch window", false)
                };
                if change
                    .on_hover_text("Pause screen and app audio while you pick a new window")
                    .clicked()
                {
                    self.pick_replacement(ui.ctx());
                }
                self.stream_controls(ui, p);
                if let Some(signal) = signal {
                    self.app_controls(ui, p, signal, width);
                } else if ui.available_width() >= 80. {
                    ui.label(R::new("Video only").color(p.secondary).size(13.))
                        .on_hover_text(
                            "Start a new share to include app audio. Your mic stays separate.",
                        );
                }
                if ui.available_width() >= 62. {
                    let (area, _) = ui.allocate_exact_size(
                        eg::vec2(ui.available_width(), 30.),
                        eg::Sense::hover(),
                    );
                    let mut label = dialog::region(ui, area, "call-name");
                    label.with_layout(eg::Layout::left_to_right(eg::Align::Center), |ui| {
                        ui.add_space(5.);
                        ui.add(eg::Label::new(bold(room, 14.)).truncate())
                            .on_hover_text(room);
                    });
                }
            });
        });
    }

    fn app_controls(&mut self, ui: &mut eg::Ui, p: Palette, signal: Signal, width: f32) {
        let Some(source) = self.local.as_ref() else {
            return;
        };
        let Some(app) = self.options.selected.as_ref() else {
            return;
        };
        let muted = source.sound.muted();
        let paused = source.paused();
        let action = if muted { "Unmute app" } else { "Mute app" };
        let (title, explanation) = if paused && signal != Signal::Failed {
            (
                "App paused",
                "Your viewers can’t hear app audio while your screen is paused.",
            )
        } else {
            status(signal)
        };
        let warning = matches!(signal, Signal::Quiet | Signal::Failed);
        let color = if signal == Signal::Failed {
            p.danger
        } else if warning {
            p.text
        } else {
            p.secondary
        };
        let mut toggle = false;
        if !paused && ui.available_width() >= 72. {
            toggle = w::tool(
                ui,
                p,
                if muted { i::VOLUME_X } else { i::VOLUME_2 },
                action,
                muted,
            )
            .clicked();
        }
        let detailed = ui.available_width() >= 108.;
        let button = if detailed {
            w::hand(
                ui.add(
                    eg::Button::new(bold(title, 13.).color(color))
                        .right_text(w::glyph(i::CHEVRON_DOWN, 14., color))
                        .min_size(eg::vec2(102., 29.)),
                ),
            )
        } else {
            w::tool_at(
                ui,
                p,
                if warning {
                    i::CIRCLE_ALERT
                } else if muted || paused {
                    i::VOLUME_X
                } else {
                    i::AUDIO_LINES
                },
                "Shared app audio",
                false,
                30.,
                17.,
                color,
            )
        }
        .on_hover_text(format!("{title} · {explanation}"));
        let mut change = false;
        eg::Popup::menu(&button)
            .frame(w::panel(p).inner_margin(14))
            .close_behavior(eg::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width((ui.ctx().content_rect().width() - 74.).clamp(220., 292.));
                ui.add(eg::Label::new(bold(&app.label, 16.)).truncate())
                    .on_hover_text(&app.label);
                ui.horizontal(|ui| {
                    sound::level(ui, p, signal, 88.);
                    ui.label(bold(title, 14.).color(color));
                });
                dialog::hint(ui, p, explanation);
                ui.add_space(5.);
                ui.horizontal_wrapped(|ui| {
                    toggle |= w::hand(ui.button(action)).clicked();
                    if warning && w::hand(ui.button("Retry audio")).clicked() {
                        source.sound.replace(app.clone());
                    }
                    change = w::hand(ui.button("Change app…")).clicked();
                });
                let hint = if paused {
                    "Resume in the call after changing apps. Your mic stays separate."
                } else {
                    "Changing apps pauses your share and app audio. Resume when you’re ready."
                };
                dialog::hint(ui, p, hint);
                if change {
                    ui.close();
                }
            });
        if !paused && width >= 538. && ui.available_width() >= 55. {
            sound::level(ui, p, signal, 49.);
        }
        if toggle {
            source.sound.mute(!muted);
        }
        if change {
            source.pause(true);
            self.options.pick_audio(ui.ctx());
        }
    }
}
