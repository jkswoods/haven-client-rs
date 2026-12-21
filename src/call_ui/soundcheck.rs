use super::*;
use crate::voice::{
    process::Input,
    soundcheck::{input_name, Report, Run, Tuning, EXCERPT_SECS, PREVIEW_SECS, SECONDS, STEPS},
};
use std::collections::{BTreeMap, VecDeque};

// Resolve "System default" to the actual device. An untested mic inherits
// the user's old settings, never the gain of the previous headset.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Profiles {
    baseline: Option<Tuning>,
    approved: BTreeMap<String, Tuning>,
    #[serde(skip)]
    active: Option<String>,
}
impl Profiles {
    pub(super) fn empty(&self) -> bool {
        self.approved.is_empty()
    }
    pub(super) fn restore(&mut self, devices: &mut Devices) {
        if !self.empty() {
            self.select(input_name(&devices.mic), &mut devices.input);
        }
    }
    fn select(&mut self, name: Option<String>, input: &mut Input) {
        self.active = name.filter(|n| self.approved.contains_key(n));
        if let Some(tuning) = self
            .active
            .as_ref()
            .map(|n| self.approved[n])
            .or(self.baseline)
        {
            tuning.apply(input);
        }
    }
    fn approve(&mut self, name: String, tuning: Tuning, input: &mut Input) {
        self.baseline.get_or_insert((*input).into());
        self.approved.insert(name.clone(), tuning);
        self.active = Some(name);
        tuning.apply(input);
    }
    pub(super) fn update(&mut self, input: Input) {
        if let Some(name) = &self.active {
            self.approved.insert(name.clone(), input.into());
        } else if !self.empty() {
            self.baseline = Some(input.into());
        }
    }
    fn forget(&mut self, input: &mut Input) {
        if let Some(name) = self.active.take() {
            self.approved.remove(&name);
            self.select(None, input);
            if self.empty() {
                self.baseline = None;
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    run: Option<Run>,
    report: Option<Report>,
    playing: Option<(usize, test_audio::Test)>,
    error: String,
    levels: VecDeque<i32>,
}
impl Panel {
    fn poll(&mut self, ctx: &eg::Context) {
        if self.report.is_none() {
            if let Some(run) = &self.run {
                ctx.request_repaint_after(Duration::from_millis(40));
                match run.poll() {
                    Some(Ok(report)) => self.report = Some(report),
                    Some(Err(error)) => {
                        self.error = error;
                        self.run = None;
                    }
                    None => {
                        if self.levels.len() == 72 {
                            self.levels.pop_front();
                        }
                        self.levels.push_back(run.progress().1);
                    }
                }
            }
        }
        if let Some((_, test)) = &self.playing {
            ctx.request_repaint_after(Duration::from_millis(60));
            match test.done.try_recv() {
                Ok(Ok(())) => self.playing = None,
                Ok(Err(e)) => {
                    self.error = e;
                    self.playing = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.error = "Playback was interrupted.".into();
                    self.playing = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
    }
}

impl CallSettings {
    pub(crate) fn in_soundcheck(&self) -> bool {
        self.soundcheck.is_some()
    }

    #[cfg(any(test, feature = "preview-examples"))]
    pub(crate) fn example_soundcheck(&mut self, finished: bool) {
        self.devices = Devices::default();
        self.devices.mic = "USB headset".to_owned();
        self.profiles = Profiles::default();
        self.begin_soundcheck();
        if finished {
            self.soundcheck.as_mut().unwrap().report = Some(Report {
                name: self.devices.mic.clone(),
                proposed: Tuning {
                    gain: 130,
                    automatic: false,
                    threshold: -46,
                    suppression: Suppression::Strong,
                },
                room_db: -57,
                speech_db: -25,
                peak_db: -8,
                clipping: false,
                keyboard: true,
                soft_at_risk: true,
                still_at_risk: false,
                previews: Default::default(),
            });
        }
    }

    pub(super) fn begin_soundcheck(&mut self) {
        self.clear_test();
        self.binding = false;
        self.tab = 0;
        self.note.clear();
        self.soundcheck = Some(Panel::default());
    }

    pub(super) fn mic_tests(&mut self, ui: &mut eg::Ui, p: Palette, call: Option<&Voice>) {
        ui.horizontal_wrapped(|ui| {
            if w::labeled(ui, p, i::AUDIO_WAVEFORM, "Soundcheck", true, 148., 35.).clicked() {
                self.begin_soundcheck();
            }
            if call.is_none()
                && w::labeled(ui, p, i::PLAY, "4 s mic test", false, 138., 35.)
                    .on_hover_text("Record four seconds, play it back privately and discard it.")
                    .clicked()
            {
                self.note.clear();
                self.test = Some(test_audio::Test::start(
                    true,
                    self.devices.clone(),
                    self.volume,
                    call,
                ));
            }
        });
        if let Some(name) = &self.profiles.active {
            let message = format!("Soundcheck profile · {name}");
            ui.horizontal_wrapped(|ui| {
                hint(ui, p, &message);
                if w::hand(ui.link("Forget"))
                    .on_hover_text("Restore your previous mic settings for this input.")
                    .clicked()
                {
                    self.profiles.forget(&mut self.devices.input);
                }
            });
        } else {
            hint(
                ui,
                p,
                "Soundcheck tunes your mic in about 30 seconds. Both tests stay on this device.",
            );
        }
    }

    pub(super) fn soundcheck_page(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        call: Option<&Voice>,
        other_input: bool,
    ) {
        let mut panel = self.soundcheck.take().unwrap();
        let unavailable = call.is_some_and(|c| c.audio.unavailable() || c.audio.deaf.load(Relaxed));
        if other_input || unavailable {
            panel = Panel {
                error: if other_input {
                    "Finish the other call or recording before running Soundcheck."
                } else {
                    "Check your audio devices and undeafen before running Soundcheck."
                }
                .into(),
                ..Default::default()
            };
        }
        panel.poll(ui.ctx());
        let mut back = false;
        ui.horizontal(|ui| {
            back = w::tool(
                ui,
                p,
                i::ARROW_LEFT,
                "Back to devices and discard this take",
                false,
            )
            .clicked();
            ui.label(bold("Soundcheck", 20.).color(p.text));
        });
        let name = panel
            .report
            .as_ref()
            .map(|r| r.name.as_str())
            .unwrap_or_else(|| {
                if self.devices.mic.is_empty() {
                    "System default"
                } else {
                    &self.devices.mic
                }
            });
        ui.horizontal(|ui| {
            ui.label(w::glyph(i::MIC, 15., p.muted));
            ui.add(eg::Label::new(R::new(name).size(13.).color(p.secondary)).truncate());
        });
        if !panel.error.is_empty() {
            ui.colored_label(p.danger, &panel.error);
        }
        if let Some(report) = &panel.report {
            results(ui, p, &self.devices.input, report);
            let mut play = None;
            ui.horizontal_wrapped(|ui| {
                for (idx, name) in ["Current", "Suggested"].into_iter().enumerate() {
                    let active = panel.playing.as_ref().is_some_and(|(n, _)| *n == idx);
                    let label = if active {
                        format!("Stop {name}")
                    } else {
                        name.to_owned()
                    };
                    let icon = if active { i::SQUARE_STOP } else { i::PLAY };
                    if w::labeled(ui, p, icon, &label, false, 166., 35.).clicked() {
                        panel.playing = None;
                        panel.error.clear();
                        if !active {
                            play = Some(idx);
                        }
                    }
                }
            });
            if let Some(idx) = play {
                if self.volume == 0 {
                    panel.error = "Raise output volume in Devices before comparing.".into();
                } else {
                    panel.playing = Some((
                        idx,
                        test_audio::Test::soundcheck(
                            report.previews[idx].clone(),
                            self.devices.clone(),
                            self.volume,
                            call,
                        ),
                    ));
                }
            }
            if let Some((_, test)) = &panel.playing {
                let elapsed = test.started.elapsed().as_secs() as usize;
                let passage = (2 + elapsed / EXCERPT_SECS).min(STEPS.len() - 1);
                hint(
                    ui,
                    p,
                    &format!(
                        "{}  ·  {} s of {PREVIEW_SECS} s",
                        STEPS[passage].title,
                        elapsed.min(PREVIEW_SECS)
                    ),
                );
            } else {
                hint(ui,p,"Same take through the call codec, with voice effects off. Leaving clears the recording.");
            }
            ui.separator();
            let mut apply = false;
            let mut retry = false;
            ui.horizontal_wrapped(|ui| {
                apply = w::labeled(ui, p, i::CHECK, "Apply", true, 126., 37.).clicked();
                retry = w::labeled(ui, p, i::ROTATE_CW, "Try again", false, 126., 37.).clicked();
                back |= w::hand(ui.button("Cancel")).clicked();
            });
            if apply {
                if input_name(&self.devices.mic).as_deref() != Some(&report.name) {
                    panel.error =
                        "The input changed. Select the original mic or run the test again.".into();
                } else {
                    self.profiles.approve(
                        report.name.clone(),
                        report.proposed,
                        &mut self.devices.input,
                    );
                    self.note = "Soundcheck applied to this microphone.".into();
                    self.save();
                    if let Some(call) = call {
                        call.apply(&self.devices, self.volume, false);
                    }
                    back = true;
                }
            } else if retry {
                panel = Panel::default();
            }
        } else if let Some(run) = &panel.run {
            let (elapsed, db) = run.progress();
            recording(ui, p, elapsed, db, &panel.levels);
            back |= w::labeled(ui, p, i::X, "Cancel", false, 130., 36.).clicked();
        } else {
            introduction(ui, p, call.is_some(), self.devices.input.push);
            let can_start = !other_input && !unavailable;
            let label = if call.is_some() {
                "Mute and start"
            } else {
                "Start Soundcheck"
            };
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled_ui(can_start, |ui| {
                        w::labeled(ui, p, i::MIC, label, true, 190., 38.).clicked()
                    })
                    .inner
                {
                    panel = Panel {
                        run: Some(Run::start(self.devices.clone(), call)),
                        ..Default::default()
                    };
                    ui.ctx().request_repaint();
                }
                back |= w::hand(ui.button("Cancel")).clicked();
            });
        }
        if call.is_some() && panel.run.is_some() {
            hint(ui, p, "Your call mic stays muted until you unmute.");
        }
        if !back {
            self.soundcheck = Some(panel);
        }
    }
}

fn hint(ui: &mut eg::Ui, p: Palette, text: &str) {
    ui.add(eg::Label::new(R::new(text).color(p.secondary).size(13.)).wrap());
}

#[cfg(feature = "preview-examples")]
pub(crate) fn example_capture(ui: &mut eg::Ui, p: Palette) {
    let levels = (0..72)
        .map(|n| {
            let t = n as f32;
            -67 + (t * 0.22).sin().abs().mul_add(39., (t * 1.53).cos() * 10.) as i32
        })
        .collect();
    recording(ui, p, 16.6, -24, &levels);
}

fn introduction(ui: &mut eg::Ui, p: Palette, call: bool, push: bool) {
    w::dim(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(w::glyph(i::AUDIO_WAVEFORM, 22., p.accent));
            ui.label(bold("Tune your microphone", 18.));
            ui.label(R::new(format!("{SECONDS} seconds")).size(13.).color(p.muted));
        });
        hint(ui,p,"Follow the prompts, then listen to the same take with your current and suggested settings.");
        ui.separator();
        for (icon, text) in [
            (i::AUDIO_LINES,"Pause so we can measure room noise."),
            (i::KEYBOARD,"Read a sentence, then try typing as you speak."),
            (i::VOLUME_2,"Speak softly, then a little louder to check the range."),
        ] {
            ui.horizontal_top(|ui| {
                ui.label(w::glyph(icon,16.,p.accent));
                ui.add(eg::Label::new(R::new(text).size(14.)).wrap());
            });
        }
    });
    ui.horizontal_top(|ui| {
        ui.label(w::glyph(i::SHIELD_CHECK,17.,p.success));
        hint(ui,p,"Audio stays in memory on this device and is cleared when you leave. Only Apply saves a profile for this mic.");
    });
    if call {
        hint(
            ui,
            p,
            "Use headphones. Starting mutes your call mic. It stays muted until you unmute.",
        );
    }
    if push {
        hint(
            ui,
            p,
            "Speak without holding your key. Push to talk stays enabled for calls.",
        );
    }
}

fn recording(ui: &mut eg::Ui, p: Palette, elapsed: f32, db: i32, levels: &VecDeque<i32>) {
    let idx = STEPS.partition_point(|step| step.end as f32 <= elapsed);
    let Some(step) = STEPS.get(idx) else {
        w::dim(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(bold("Preparing your comparison…",16.));
            });
            hint(ui,p,"Recording finished. Checking the filters and preparing both audio samples locally.");
        });
        return;
    };
    let remaining = (step.end as f32 - elapsed).ceil() as usize;
    w::dim(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(bold(format!("Step {} of {}", idx + 1, STEPS.len()), 13.).color(p.accent));
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                ui.label(
                    R::new(format!("{} s left", SECONDS - elapsed as usize))
                        .size(13.)
                        .color(p.secondary),
                );
            });
        });
        let (bar, _) =
            ui.allocate_exact_size(eg::vec2(ui.available_width(), 5.), eg::Sense::hover());
        let width = (bar.width() + 4.) / STEPS.len() as f32;
        let mut start = 0;
        for (n, s) in STEPS.iter().enumerate() {
            let rect = eg::Rect::from_min_size(
                bar.min + eg::vec2(n as f32 * width, 0.),
                eg::vec2(width - 4., 5.),
            );
            ui.painter().rect_filled(rect, 3, p.input);
            let t = ((elapsed - start as f32) / (s.end - start) as f32).clamp(0., 1.);
            if t > 0. {
                ui.painter().rect_filled(
                    eg::Rect::from_min_size(rect.min, eg::vec2(t * rect.width(), 5.)),
                    3,
                    p.accent,
                );
            }
            start = s.end;
        }
        ui.add_space(7.);
        ui.horizontal_wrapped(|ui| {
            ui.label(bold(step.title, 21.));
            ui.label(bold(format!("{remaining} s"), 18.).color(p.accent));
        });
        ui.label(R::new(step.prompt).size(15.).color(p.secondary));
        let (rect, _) =
            ui.allocate_exact_size(eg::vec2(ui.available_width(), 78.), eg::Sense::hover());
        let step_width = rect.width() / 72.;
        for n in 0..72 {
            let value = (n + levels.len())
                .checked_sub(72)
                .and_then(|j| levels.get(j))
                .copied()
                .unwrap_or(-90);
            let height = ((value + 72) as f32 / 72.).clamp(0., 1.).powf(1.5) * 65. + 3.;
            let size = eg::vec2((step_width * 0.60).max(1.), height);
            let center = eg::pos2(rect.left() + (n as f32 + 0.5) * step_width, rect.center().y);
            let color = if value >= -3 {
                p.danger
            } else if value <= -72 {
                p.line
            } else {
                p.accent
            };
            ui.painter()
                .rect_filled(eg::Rect::from_center_size(center, size), 3, color);
        }
        ui.horizontal(|ui| {
            ui.label(w::glyph(i::MIC, 15., p.success));
            let caption = if elapsed == 0. {
                "Opening your microphone…".into()
            } else if db <= -85 {
                "No signal".into()
            } else {
                format!("Input level   {db} dB")
            };
            ui.label(R::new(caption).size(13.).color(p.secondary));
        });
    });
    let next = STEPS
        .get(idx + 1)
        .map_or("Review your settings", |s| s.title);
    hint(ui, p, &format!("Up next · {next}"));
}

fn results(ui: &mut eg::Ui, p: Palette, input: &Input, report: &Report) {
    let tuning = report.proposed;
    let current = Tuning::from(*input);
    let sensitivity = |t: Tuning| {
        if t.automatic {
            "Auto".to_string()
        } else {
            format!("{} dB", t.threshold)
        }
    };
    let suppress = |s| match s {
        Suppression::Off => "Off",
        Suppression::Balanced => "Balanced",
        Suppression::Strong => "Strong",
    };
    ui.columns(3, |columns| {
        for (column, (key, level)) in columns.iter_mut().zip([
            ("Room", report.room_db),
            ("Voice", report.speech_db),
            ("Peak", report.peak_db),
        ]) {
            w::dim(p).inner_margin(10).show(column, |ui| {
                ui.set_width(ui.available_width());
                ui.label(R::new(key).color(p.secondary).size(12.));
                let c = if key == "Peak" && report.clipping {
                    p.danger
                } else {
                    p.text
                };
                ui.label(bold(format!("{level} dB"), 17.).color(c));
            });
        }
    });
    if report.clipping {
        ui.colored_label(p.danger,"The mic clipped before processing. Lower the hardware gain or move back, then try again.");
    }
    w::dim(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(w::glyph(i::SLIDERS_HORIZONTAL, 17., p.accent));
            ui.label(bold("Suggested settings", 16.));
        });
        let mut row = |label: &str, old: &str, new: &str, reason: &str| {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.label(bold(label, 14.));
                if old != new {
                    ui.label(R::new(old).size(13.).color(p.muted));
                    ui.label(w::glyph(i::ARROW_RIGHT, 14., p.muted));
                }
                ui.label(bold(new, 14.).color(if old != new { p.accent } else { p.secondary }));
            });
            hint(ui, p, reason);
        };
        let why = match tuning.gain.cmp(&current.gain) {
            std::cmp::Ordering::Greater => {
                "Lift your normal speaking level while leaving room for louder words."
            }
            std::cmp::Ordering::Less => "Leave more headroom for the loudest parts of your speech.",
            _ => "Your input volume is already in range.",
        };
        row(
            "Input volume",
            &format!("{}%", current.gain),
            &format!("{}%", tuning.gain),
            why,
        );
        row(
            "Noise suppression",
            suppress(input.suppression),
            suppress(tuning.suppression),
            if report.keyboard {
                "Key taps came through. Listen for them during the typing sample."
            } else if tuning.suppression == Suppression::Strong {
                "Room noise was close to your speaking level."
            } else {
                "Keep softer sounds audible while you speak."
            },
        );
        if input.push {
            row(
                "Input mode",
                "Push to talk",
                "Push to talk",
                "Your key and voice threshold stay unchanged.",
            );
        } else {
            row(
                "Voice threshold",
                &sensitivity(current),
                &sensitivity(tuning),
                if report.still_at_risk {
                    "Quiet words may still be cut off. Move closer to the mic and try again."
                } else if report.soft_at_risk {
                    "Some soft words fell below your current threshold."
                } else {
                    "This fixed level balances room noise with quieter speech."
                },
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_settings_round_trip_by_mic_default_and_manual_edits() {
        let old: Saved = serde_json::from_str(
            r#"{"devices":{"input":{"gain":74,"push":true},"listen_only":true}}"#,
        )
        .unwrap();
        let mut input = old.devices.input;
        let mut profiles = old.profiles;
        assert!(profiles.empty());
        let a = Tuning {
            gain: 135,
            threshold: -40,
            automatic: false,
            suppression: Suppression::Strong,
        };
        profiles.approve("A".into(), a, &mut input);
        assert_eq!(Tuning::from(input), a);
        profiles.select(None, &mut input);
        assert_eq!(input.gain, 74);
        profiles.select(Some("B".into()), &mut input);
        assert_eq!(input.gain, 74);
        profiles.approve("B".into(), Tuning { gain: 90, ..a }, &mut input);
        input.gain = 85;
        profiles.update(input);
        let saved = Saved { profiles, ..old };
        let mut loaded: Saved =
            serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
        assert!(loaded.devices.join_muted);
        for (mic, level) in [("A", 135), ("B", 85), ("C", 74), ("B", 85)] {
            loaded.devices.mic = mic.into();
            loaded.profiles.restore(&mut loaded.devices);
            assert_eq!(loaded.devices.input.gain, level);
            assert!(loaded.devices.input.push);
        }
        loaded.profiles.forget(&mut loaded.devices.input);
        assert_eq!(loaded.devices.input.gain, 74);
        assert!(loaded.profiles.approved.contains_key("A"));
    }

    #[test]
    fn leaving_review_forgets_samples_and_changes_nothing() {
        let mut settings = CallSettings::default();
        settings.example_soundcheck(true);
        let before = settings.value();
        let clip = std::sync::Arc::downgrade(
            &settings
                .soundcheck
                .as_ref()
                .unwrap()
                .report
                .as_ref()
                .unwrap()
                .previews[0],
        );
        settings.close();
        assert!(clip.upgrade().is_none());
        assert!(before == settings.value());
        assert!(!settings.dirty && settings.profiles.empty());
    }
}
