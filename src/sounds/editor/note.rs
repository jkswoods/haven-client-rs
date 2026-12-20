//! The chat composer reuses microphone capture and trim handles, with no
//! soundboard upload path. Attaching a take only changes the current draft.
use super::*;
use crate::{
    files::Pending,
    notes::{Button, Key},
    voice::recording::Recording,
};

#[derive(Default)]
pub struct Note {
    editor: Editor,
}
impl Note {
    fn wave(&self) -> Result<Arc<[u8]>, String> {
        let cut = self
            .editor
            .cut
            .as_ref()
            .ok_or("Record a voice note first.")?;
        upload::wave(cut.samples(), 1).map(Into::into)
    }
    #[cfg(test)]
    pub(crate) fn recording_seconds(&self) -> Option<f32> {
        self.editor.recording.as_ref().map(Recording::seconds)
    }
    #[cfg(test)]
    pub(crate) fn fixture(samples: Vec<f32>) -> Pending {
        let mut note = Self::default();
        note.editor.cut = Some(Cut::microphone(samples, 4096).unwrap());
        Pending::Note(note.wave().unwrap())
    }
}
impl App {
    pub fn begin_note(&mut self) {
        if !self.can_post()
            || self.retry.is_some()
            || self.files.busy()
            || self.files.pending.is_some()
            || self.board.open
            || self.devices.open
            || self.note.is_some()
        {
            return;
        }
        self.player.stop();
        self.note = Some(Note::default());
    }
    pub fn note_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(mut note) = self.note.take() else {
            return;
        };
        if self.files.pending.is_some()
            || self.files.busy()
            || !self.can_post()
            || self.board.open
            || self.devices.open
            || self.retry.is_some()
        {
            self.player.stop_key(&Key::Preview);
            return;
        }
        note.editor.limit = Some(4096);
        note.editor.poll_take(ctx);
        let mut close = false;
        let mut retake = false;
        let mut preview = false;
        let mut attach = false;
        let response = eg::Modal::new("voice-note".into())
            .frame(w::panel(p))
            .show(ctx, |ui| {
                let width = (ctx.content_rect().width() - 86.).clamp(335., 504.);
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.label(w::glyph(i::MIC, 21., p.accent));
                    ui.label(bold("Voice note", 20.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::tool(ui, p, i::X, "Close and discard", false).clicked();
                    });
                });
                ui.add(
                    eg::Label::new(
                        R::new(format!(
                            "For {}  ·  Nothing is sent until you press Send.",
                            crate::title(&self.active)
                        ))
                        .size(13.)
                        .color(p.secondary),
                    )
                    .truncate(),
                );
                ui.add_space(5.);
                if note
                    .editor
                    .recording_panel(ui, p, 202., self.call.is_some())
                {
                    return;
                }
                if let Some(cut) = &mut note.editor.cut {
                    let current = self.player.track(&Key::Preview);
                    let (position, playing) = current.map(|a| a.position()).unwrap_or_default();
                    let error = current.and_then(|a| a.error.clone());
                    let play = playing.then(|| {
                        Instant::now()
                            .checked_sub(Duration::from_secs_f32(position))
                            .unwrap_or_else(Instant::now)
                    });
                    let before = (cut.start, cut.end);
                    cut.waveform(ui, p, 30_000, play, false);
                    ui.horizontal(|ui| {
                        ui.label(
                            bold(format!("{:.2} s", cut.length() as f32 / 1000.), 15.)
                                .color(p.accent),
                        );
                        ui.label(R::new("selected").size(13.).color(p.secondary));
                        ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                            if w::hand(ui.button("Reset")).clicked() {
                                cut.start = 0;
                                cut.end = cut.duration;
                            }
                            if w::hand(ui.button("Trim silence")).clicked() {
                                cut.trim_edges(30_000);
                            }
                        });
                    });
                    if before != (cut.start, cut.end) {
                        self.player.stop_key(&Key::Preview);
                    }
                    if let Some(message) = error {
                        ui.colored_label(p.danger, message);
                    } else {
                        ui.colored_label(
                            p.secondary,
                            "Drag the handles to keep just the part you want.",
                        );
                    }
                    ui.add_space(6.);
                    ui.horizontal(|ui| {
                        retake = w::hand(ui.button("Discard take")).clicked();
                        ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                            attach =
                                w::labeled(ui, p, i::CHECK, "Attach", true, 106., 36.).clicked();
                            let (icon, label) = if playing {
                                (i::PAUSE, "Pause")
                            } else {
                                (i::HEADPHONES, "Preview")
                            };
                            preview = w::labeled(ui, p, icon, label, false, 118., 36.).clicked();
                        });
                    });
                } else {
                    let active = self.call.is_some();
                    let devices = &self.devices.devices;
                    let reason = if self.nav.other_voice {
                        Some("Finish the call on the other server to record.")
                    } else if self
                        .call
                        .as_ref()
                        .is_some_and(|call| call.audio.deaf.load(Relaxed))
                    {
                        Some("Undeafen before recording.")
                    } else {
                        None
                    };
                    w::dim(p).inner_margin(15).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            ui.label(w::glyph(i::AUDIO_WAVEFORM, 34., p.accent));
                            ui.label(bold("Record up to 30 seconds", 17.));
                            let mic = if devices.mic.is_empty() {
                                "Default microphone"
                            } else {
                                &devices.mic
                            };
                            let fx = devices.input.effect.preset;
                            let source = if fx == crate::voice::effects::Preset::Off {
                                mic.into()
                            } else {
                                format!("{mic}  ·  {}", fx.label())
                            };
                            ui.add(
                                eg::Label::new(R::new(source).color(p.secondary).size(13.))
                                    .truncate(),
                            );
                            ui.add_space(4.);
                            let action = if active {
                                "Mute & record"
                            } else {
                                "Start recording"
                            };
                            if ui
                                .add_enabled_ui(reason.is_none(), |ui| {
                                    w::labeled(ui, p, i::MIC, action, true, 172., 38.)
                                })
                                .inner
                                .clicked()
                            {
                                note.editor.note.clear();
                                note.editor.recording =
                                    Some(Recording::start(devices.clone(), self.call.as_ref()));
                            }
                            ui.label(
                                R::new(reason.unwrap_or(if active {
                                    "Your call mic stays muted until you unmute."
                                } else {
                                    "Trim and preview the take before attaching it."
                                }))
                                .size(13.)
                                .color(p.secondary),
                            );
                        });
                    });
                }
                if !note.editor.note.is_empty() {
                    ui.colored_label(p.danger, &note.editor.note);
                }
            });
        if response.should_close() || close {
            self.player.stop_key(&Key::Preview);
            self.nav.composer_focus = true;
            return;
        }
        if retake {
            self.player.stop_key(&Key::Preview);
            note.editor.cut = None;
            note.editor.note.clear();
        } else if preview && !self.player.act(&Key::Preview, Button::Toggle) {
            match note.wave() {
                Ok(bytes) => self.player.play(
                    ctx,
                    Key::Preview,
                    "Voice note".into(),
                    self.devices.devices.output.clone(),
                    move || crate::sounds::decode_attachment(bytes.to_vec(), "note.wav"),
                ),
                Err(e) => note.editor.note = e,
            }
        } else if attach {
            match note.wave() {
                Ok(bytes) => {
                    self.player.stop_key(&Key::Preview);
                    self.files.pending = Some(Pending::Note(bytes));
                    self.nav.composer_focus = true;
                    return;
                }
                Err(e) => note.editor.note = e,
            }
        }
        self.note = Some(note);
    }
}
