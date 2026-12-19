//! Per-server trigger list, listening status and individual switches.
use super::*;

fn switch(ui: &mut eg::Ui, p: Palette, rule: &Rule) -> eg::Response {
    let (rect, response) = ui.allocate_exact_size(eg::vec2(40., 30.), eg::Sense::click());
    response.widget_info(|| {
        eg::WidgetInfo::selected(eg::WidgetType::Checkbox, true, rule.enabled, &rule.name)
    });
    let track = rect.shrink2(eg::vec2(1., 4.));
    let center = track.center() + eg::vec2(if rule.enabled { 8. } else { -8. }, 0.);
    let (bg, fg) = if rule.enabled {
        (p.accent, p.on_accent)
    } else {
        (p.line, p.secondary)
    };
    ui.painter().rect_filled(track, 11, bg);
    ui.painter()
        .circle_filled(center, if response.hovered() { 9. } else { 8. }, fg);
    w::hand(response).on_hover_text(if rule.enabled {
        "Disable trigger"
    } else {
        "Enable trigger"
    })
}

impl Board {
    pub(super) fn trigger_list(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        height: f32,
        scope: &Scope<'_>,
    ) -> Option<Action> {
        let t = &self.triggers;
        let mut action = None;
        if t.book.rules.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(((height - 215.) * 0.45).max(0.));
                ui.label(w::glyph(i::AUDIO_LINES, 36., p.accent));
                ui.label(bold("Play a sound with your voice", 19.));
                ui.add_space(4.);
                ui.label(
                    R::new("Type a phrase like “Drum roll” and choose a sound.")
                        .size(14.)
                        .color(p.secondary),
                );
                ui.label(
                    R::new("Only your live mic in this server’s calls can trigger it.")
                        .size(14.)
                        .color(p.secondary),
                );
                ui.add_space(11.);
                let button = ui
                    .add_enabled_ui(!self.list.is_empty() && t.file.is_some(), |ui| {
                        w::labeled(ui, p, i::PLUS, "Add trigger", true, 148., 36.)
                    })
                    .inner;
                if button.clicked() {
                    action = Some(Action::New);
                }
                ui.add_space(5.);
                if self.loading.is_some() {
                    ui.spinner();
                } else if self.list.is_empty() {
                    ui.label(
                        R::new(if self.hint.is_empty() {
                            "Add a server sound first."
                        } else {
                            &self.hint
                        })
                        .color(p.muted)
                        .size(13.),
                    );
                } else {
                    ui.label(
                        R::new("Offline matching   ·   2.5 seconds between plays")
                            .color(p.muted)
                            .size(12.),
                    );
                }
            });
            return action;
        }
        let book = &t.book;
        ui.horizontal(|ui| {
            ui.label(bold("Voice triggers", 17.));
            if ui.available_width() > 310. {
                ui.label(
                    R::new(format!("{} / {LIMIT}", book.rules.len()))
                        .color(p.muted)
                        .size(13.),
                );
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                let compact = ui.available_width() < 255.;
                if ui
                    .add_enabled_ui(book.rules.len() < LIMIT && !self.list.is_empty(), |ui| {
                        if compact {
                            w::tool(ui, p, i::PLUS, "Add trigger", true)
                        } else {
                            w::labeled(ui, p, i::PLUS, "Add trigger", true, 126., 33.)
                        }
                    })
                    .inner
                    .on_disabled_hover_text("Keep up to eight triggers for this server.")
                    .clicked()
                {
                    action = Some(Action::New);
                }
                let (icon, label) = if book.paused {
                    (i::PLAY, "Resume")
                } else {
                    (i::PAUSE, "Pause all")
                };
                if w::labeled(ui, p, icon, label, false, 106., 33.).clicked() {
                    action = Some(Action::Pause);
                }
            });
        });
        let status = if book.paused {
            "Paused for this server"
        } else if !t.enabled() {
            "No triggers enabled"
        } else if scope.call.is_none() {
            "Join voice on this server to use triggers"
        } else if !scope.allowed {
            "Soundboard unavailable in this call"
        } else if scope.call.is_some_and(|c| c.audio.silent()) {
            "Paused while your mic is off"
        } else if self.prefs.level == 0 {
            "Turn up soundboard volume to use triggers"
        } else if self.playback.is_some() {
            "Playing a sound"
        } else if t.cooling() {
            "Waiting before the next trigger"
        } else if t.live.as_ref().is_some_and(|l| !l.listener.ready()) {
            "Preparing offline matching…"
        } else if scope.call.is_some_and(|c| c.audio.push_mode.load(Relaxed)) {
            "Only while you hold push to talk"
        } else if t.live.is_some() {
            "Listening to your mic"
        } else {
            "Waiting for an available sound"
        };
        ui.horizontal(|ui| {
            if self.playback.is_some()
                && w::tool(ui, p, i::SQUARE_STOP, "Stop playback", true).clicked()
            {
                action = Some(Action::Stop);
            }
            let listening = t.live.as_ref().is_some_and(|l| l.listener.ready());
            let color = if listening { p.success } else { p.secondary };
            ui.label(w::glyph(
                if listening { i::MIC } else { i::MIC_OFF },
                15.,
                color,
            ));
            ui.add(eg::Label::new(R::new(status).color(color).size(13.)).truncate())
                .on_hover_text(status);
        });
        ui.add_space(4.);
        for (id, rule) in book.rules.iter().enumerate() {
            let clip = self.list.iter().find(|c| c.path == rule.path);
            let failed = matches!(self.cache.get(&rule.path), Some(Sample::Failed(_)));
            let muted = clip.is_some_and(|c| c.level <= 0.)
                || self
                    .prefs
                    .edits
                    .get(&rule.path)
                    .is_some_and(|a| a.level == 0);
            let detail = if t.remove == Some(id) {
                "Delete this trigger?"
            } else if self.loading.is_some() {
                "Loading sounds…"
            } else if failed {
                "Couldn’t load sound. Refresh to retry."
            } else if muted {
                "Sound volume is zero"
            } else {
                clip.map_or("Sound unavailable · edit to replace", |c| c.name.as_str())
            };
            ui.push_id(id, |ui| {
                eg::Frame::new()
                    .fill(p.card)
                    .corner_radius(p.radius)
                    .inner_margin(9)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let deleting = t.remove == Some(id);
                            let color = if deleting {
                                p.danger
                            } else if rule.enabled && !book.paused {
                                p.accent
                            } else {
                                p.muted
                            };
                            ui.label(w::glyph(
                                if deleting {
                                    i::TRASH_2
                                } else if rule.enabled {
                                    i::AUDIO_LINES
                                } else {
                                    i::PAUSE
                                },
                                18.,
                                color,
                            ));
                            let room = ui.available_width() - if deleting { 152. } else { 134. };
                            ui.allocate_ui_with_layout(
                                eg::vec2(room.max(50.), 40.),
                                eg::Layout::top_down(eg::Align::Min),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 2.;
                                    ui.add(eg::Label::new(bold(&rule.name, 15.)).truncate())
                                        .on_hover_text(&rule.name);
                                    ui.add(
                                        eg::Label::new(R::new(detail).size(13.).color(
                                            if failed || clip.is_none() {
                                                p.danger
                                            } else {
                                                p.secondary
                                            },
                                        ))
                                        .truncate(),
                                    )
                                    .on_hover_text(detail);
                                },
                            );
                            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                                if deleting {
                                    if w::tool(ui, p, i::X, "Keep trigger", false).clicked() {
                                        action = Some(Action::Back);
                                    }
                                    if w::labeled(ui, p, i::TRASH_2, "Delete", false, 94., 30.)
                                        .clicked()
                                    {
                                        action = Some(Action::Confirm(id));
                                    }
                                    return;
                                }
                                if w::tool(ui, p, i::TRASH_2, "Delete trigger", false).clicked() {
                                    action = Some(Action::Delete(id));
                                }
                                if w::tool(ui, p, i::PENCIL, "Edit or test privately", false)
                                    .clicked()
                                {
                                    action = Some(Action::Edit(id));
                                }
                                if switch(ui, p, rule).clicked() {
                                    action = Some(Action::Toggle(id));
                                }
                            });
                        });
                    });
            });
        }
        ui.add_space(5.);
        ui.label(
            R::new("Your mic only   ·   On this device   ·   2.5 seconds between plays")
                .size(12.)
                .color(p.muted),
        );
        action
    }
}
