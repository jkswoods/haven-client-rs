//! The OS process name is descriptive only. Apply the exact PID and launch
//! instance selected by the user, never a same-name replacement.
use super::*;
use game_audio::Choices;
use std::sync::mpsc::TryRecvError;

#[derive(Default)]
pub(super) struct Picker {
    apps: Vec<Application>,
    pending: Option<Choices>,
    selected: Option<Application>,
    filter: String,
    focus: bool,
}
enum Action {
    Stay,
    Back,
    Use(Application),
    Stop,
}

impl Picker {
    #[cfg(feature = "preview-examples")]
    pub(super) fn example(ctx: &eg::Context, p: Palette) {
        let apps = [
            "Skyline Racers",
            "Harbor Radio",
            "Astral Notes",
            "Map Studio",
        ]
        .into_iter()
        .enumerate()
        .map(|(index, label)| {
            let mut app = game_audio::example();
            app.pid = 1364 + index as u32 * 1012;
            app.stream = 72 + index as u32;
            app.label = label.into();
            app.active = index < 2;
            app
        })
        .collect::<Vec<_>>();
        let mut picker = Self {
            selected: apps.first().cloned(),
            apps,
            ..Default::default()
        };
        picker.show(ctx, p, false);
    }
    fn refresh(&mut self, ctx: &eg::Context) {
        if self.pending.is_none() {
            self.selected = None;
            self.apps.clear();
            self.pending = Some(game_audio::scan(ctx.clone()));
        }
    }
    fn poll(&mut self) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => (),
                result => {
                    self.pending = None;
                    self.apps = result.unwrap_or_default();
                }
            }
        }
    }
    fn results(&mut self, ui: &mut eg::Ui, p: Palette, query: &str, enter: bool) {
        ui.spacing_mut().item_spacing.y = 3.;
        let mut count = 0;
        for app in self.apps.iter().filter(|app| {
            query.is_empty()
                || app.label.to_lowercase().contains(query)
                || app.pid.to_string().contains(query)
        }) {
            count += 1;
            let selected = self.selected.as_ref() == Some(app);
            if app_row(ui, p, app, selected) || (enter && count == 1) {
                self.selected = Some(app.clone());
            }
        }
        if count == 0 {
            ui.add_space(10.);
            dialog::hint(
                ui,
                p,
                if self.pending.is_some() {
                    "Finding applications…"
                } else if !self.apps.is_empty() {
                    "No matching apps. Try a different name."
                } else if cfg!(target_os = "linux") {
                    "Play sound first. Check that pactl and parec are installed, then refresh."
                } else {
                    "Start playback in the app, then refresh the list."
                },
            );
        }
    }

    fn show(&mut self, ctx: &eg::Context, p: Palette, live: bool) -> Action {
        self.poll();
        let mut action = Action::Stay;
        let modal = dialog::modal(ctx, "share-audio-select".into(), p).show(ctx, |ui| {
            eg::Frame::new().inner_margin(16).show(ui, |ui| {
                ui.set_width((ctx.content_rect().width() - 68.).clamp(265., 520.));
                ui.horizontal(|ui| {
                    if w::tool(ui, p, i::ARROW_LEFT, "Back", false).clicked() {
                        action = Action::Back;
                    }
                    ui.label(bold(
                        if live {
                            "Change app audio"
                        } else {
                            "Choose app audio"
                        },
                        19.,
                    ));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if self.pending.is_some() {
                            ui.spinner();
                        } else if w::tool(ui, p, i::REFRESH_CW, "Refresh applications", false)
                            .clicked()
                        {
                            self.refresh(ctx);
                        }
                    });
                });
                ui.add_space(5.);
                let search = dialog::search(
                    ui,
                    p,
                    &mut self.filter,
                    ui.available_width(),
                    "Find an app or process ID",
                );
                if std::mem::take(&mut self.focus) {
                    search.request_focus();
                }
                if search.changed() {
                    self.selected = None;
                }
                let query = self.filter.trim().to_lowercase();
                let enter = search.lost_focus() && ui.input(|i| i.key_pressed(eg::Key::Enter));
                ui.add_space(6.);
                let height = (ctx.content_rect().height() - 254.).clamp(84., 315.);
                eg::ScrollArea::vertical()
                    .id_salt("share-apps")
                    .auto_shrink([false, false])
                    .max_height(height)
                    .show(ui, |ui| {
                        self.results(ui, p, &query, enter);
                    });
                ui.add_space(6.);
                let hint = if live {
                    "Your share stays paused. Resume in the call when you’re ready."
                } else if cfg!(target_os = "linux") {
                    "Only this playback stream will be heard. Your microphone stays separate."
                } else {
                    "All sound from this app can be heard, including other windows and tabs."
                };
                dialog::hint(ui, p, hint);
                ui.add_space(9.);
                ui.horizontal(|ui| {
                    if live {
                        let compact = ui.available_width() < 320.;
                        if super::broadcast::stop(ui, p, compact) {
                            action = Action::Stop;
                        }
                    } else if w::hand(ui.button("Cancel")).clicked() {
                        action = Action::Back;
                    }
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        let ready = self.selected.as_ref().filter(|app| self.apps.contains(app));
                        if ui
                            .add_enabled_ui(ready.is_some(), |ui| {
                                w::labeled(
                                    ui,
                                    p,
                                    i::CHECK,
                                    if live { "Switch audio" } else { "Use app" },
                                    true,
                                    143.,
                                    34.,
                                )
                            })
                            .inner
                            .clicked()
                        {
                            if let Some(app) = ready {
                                action = Action::Use(app.clone());
                            }
                        }
                    });
                });
            });
        });
        if modal.should_close() && !matches!(action, Action::Stop) {
            Action::Back
        } else {
            action
        }
    }
}

fn app_row(ui: &mut eg::Ui, p: Palette, app: &Application, selected: bool) -> bool {
    let mut details = match (app.active, cfg!(target_os = "linux")) {
        (true, _) => "Active audio session".to_owned(),
        (_, true) => format!("Playback stream {}", app.stream),
        _ => "Application".to_owned(),
    };
    if app.pid != 0 {
        details.push_str(&format!("  ·  PID {}", app.pid));
    }
    let width = ui.available_width().max(145.);
    let (r, hit) = ui.allocate_exact_size(eg::vec2(width, 48.), eg::Sense::click());
    hit.widget_info(|| {
        eg::WidgetInfo::selected(eg::WidgetType::RadioButton, true, selected, &app.label)
    });
    if selected || hit.hovered() || hit.has_focus() {
        ui.painter()
            .rect_filled(r, 8, if selected { p.active } else { p.hover });
    }
    if hit.has_focus() {
        ui.painter().rect_stroke(
            r,
            8,
            eg::Stroke::new(1.5_f32, p.accent),
            eg::StrokeKind::Inside,
        );
    }
    w::icon(
        ui.painter(),
        r.left_center() + eg::vec2(20., 0.),
        if app.active {
            i::AUDIO_LINES
        } else {
            i::VOLUME_2
        },
        17.,
        if app.active { p.accent } else { p.secondary },
    );
    let mut labels = dialog::region(
        ui,
        eg::Rect::from_min_max(r.min + eg::vec2(40., 5.), r.max - eg::vec2(30., 0.)),
        (app.pid, app.stream),
    );
    labels.spacing_mut().item_spacing.y = 1.;
    labels.style_mut().interaction.selectable_labels = false;
    labels.add(
        eg::Label::new(bold(&app.label, 14.))
            .truncate()
            .sense(eg::Sense::hover()),
    );
    labels.add(
        eg::Label::new(R::new(&details).size(12.).color(p.secondary))
            .truncate()
            .sense(eg::Sense::hover()),
    );
    if selected {
        w::icon(
            ui.painter(),
            r.right_center() - eg::vec2(16., 0.),
            i::CHECK,
            16.,
            p.accent,
        );
    }

    w::hand(hit)
        .on_hover_text(format!("{} · {details}", app.label))
        .clicked()
}

impl Options {
    pub(super) fn pick_audio(&mut self, ctx: &eg::Context) {
        self.leave_preview();
        let mut picker = Picker {
            focus: true,
            ..Default::default()
        };
        picker.refresh(ctx);
        self.picker = Some(picker);
    }

    /// One stationary row while the meter warms up, runs and finishes.
    pub(super) fn check_row(&mut self, ui: &mut eg::Ui, p: Palette) {
        let Some(app) = self.selected.clone() else {
            return;
        };
        let state = self.checked();
        let testing = matches!(
            state,
            Some(Signal::Starting | Signal::Active(_) | Signal::Quiet | Signal::Waiting)
        );
        let (text, ink) = match state {
            None => ("Test privately before sharing", p.secondary),
            Some(Signal::Starting) => ("Opening app audio…", p.secondary),
            Some(Signal::Active(_)) => ("Sound detected", p.success),
            Some(Signal::Quiet | Signal::Waiting) => ("Play sound in the app", p.secondary),
            Some(Signal::Checked(true)) => ("Test complete · Sound detected", p.success),
            Some(Signal::Checked(false)) => ("No sound · Check the app", p.warning),
            Some(Signal::Failed | Signal::Muted) => ("Can’t open audio · Change app", p.danger),
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.;
            let check = w::labeled(
                ui,
                p,
                if testing {
                    i::SQUARE_STOP
                } else {
                    i::AUDIO_WAVEFORM
                },
                if testing { "Stop test" } else { "Check sound" },
                false,
                125.,
                31.,
            )
            .on_hover_text("Check the level for 8 seconds. Nothing goes to the call.");
            if let Some(test) = self.check.as_ref().filter(|_| testing) {
                let track = check.rect.shrink2(eg::vec2(8., 2.5));
                let start = track.left_bottom();
                let end = start + eg::vec2(track.width() * test.progress(), 0.);
                ui.painter()
                    .line_segment([start, end], eg::Stroke::new(2_f32, p.accent));
            }
            if check.clicked() {
                self.check = (!testing).then(|| Check::start(app));
            }
            if ui.available_width() > 253. {
                level(
                    ui,
                    p,
                    state.unwrap_or(Signal::Waiting),
                    if ui.available_width() > 380. {
                        104.
                    } else {
                        66.
                    },
                );
            }
            let width = (ui.available_width() - 40.).max(42.);
            let (area, _) = ui.allocate_exact_size(eg::vec2(width, 30.), eg::Sense::hover());
            let mut label = dialog::region(ui, area, "signal");
            label.with_layout(eg::Layout::left_to_right(eg::Align::Center), |ui| {
                ui.add(eg::Label::new(R::new(text).size(12.5).color(ink)).truncate())
                    .on_hover_text(text);
            });
            if w::tool(ui, p, i::X, "Remove app audio", false).clicked() {
                self.check = None;
                self.selected = None;
            }
        });
        if testing {
            ui.ctx().request_repaint_after(Duration::from_millis(90));
        }
    }
}

impl Screens {
    pub(in crate::voice::screen) fn sound_editor(&mut self, ctx: &eg::Context, p: Palette) {
        if !self.has_streams || self.audio.stop.load(std::sync::atomic::Ordering::Acquire) {
            self.stop();
            return;
        }
        let live = self.live();
        let Some(picker) = self.options.picker.as_mut() else {
            return;
        };
        match picker.show(ctx, p, live) {
            Action::Stay => (),
            Action::Stop => self.stop(),
            Action::Back => self.options.picker = None,
            Action::Use(app) => {
                self.options.picker = None;
                let Some(src) = self.local.as_ref() else {
                    return;
                };
                if self.has_streams
                    && !self.requesting()
                    && !src.closed()
                    && !self.audio.stop.load(std::sync::atomic::Ordering::Acquire)
                    && (!live || src.sound.replace(app.clone()))
                {
                    if self.options.selected.as_ref() != Some(&app) {
                        self.options.check = None;
                    }
                    self.options.selected = Some(app);
                }
            }
        }
    }
}

// A bounded indicator of local samples. It says nothing about remote volume.
pub(in crate::voice::screen) fn level(ui: &mut eg::Ui, p: Palette, state: Signal, width: f32) {
    let (r, _) = ui.allocate_exact_size(eg::vec2(width, 13.), eg::Sense::hover());
    let n = if let Signal::Active(peak) = state {
        u32::from(peak).div_ceil(10)
    } else {
        0
    };
    let step = r.width() / 10.;
    for j in 0..10 {
        let h = 4. + j as f32;
        let rect = eg::Rect::from_center_size(
            eg::pos2(r.left() + step * (j as f32 + 0.5), r.center().y),
            eg::vec2((step - 1.5).max(1.), h),
        );
        ui.painter()
            .rect_filled(rect, 2, if j < n { p.success } else { p.line });
    }
}

#[cfg(test)]
mod tests;
