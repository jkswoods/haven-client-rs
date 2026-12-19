//! Choose a clip, teach the phrase and check it privately.
use super::*;
use crate::widgets::EditMenu as _;

impl Triggers {
    pub(super) fn recording_panel(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        height: f32,
        take: &Recording,
    ) -> Option<Action> {
        let draft = self.draft.as_ref()?;
        let mut action = None;
        ui.vertical_centered(|ui| {
            ui.add_space(((height - 219.) * 0.5).max(0.));
            w::caption(
                ui,
                p,
                if self.testing {
                    "Private test"
                } else {
                    "Private recording"
                },
            );
            ui.add_space(6.);
            let seconds = take.seconds();
            let phrase = crate::chat::preview(&draft.name, 30);
            let title = if seconds == 0. {
                "Opening microphone…".into()
            } else {
                format!("Say “{phrase}”")
            };
            ui.label(bold(title, 21.));
            ui.label(
                R::new("Pause when you finish. Recording stops automatically.")
                    .size(13.)
                    .color(p.secondary),
            );
            let peaks = take.peaks();
            let (rect, _) = ui.allocate_exact_size(
                eg::vec2(ui.available_width().min(360.), 56.),
                eg::Sense::hover(),
            );
            let bars = (rect.width() / 6.) as usize;
            for n in 0..bars {
                let value = peaks
                    .len()
                    .checked_sub(bars - n)
                    .and_then(|i| peaks.get(i))
                    .copied()
                    .unwrap_or(0);
                let half = (value as f32 / 255. * 26.).max(1.5);
                ui.painter().vline(
                    rect.left() + n as f32 * 6. + 3.,
                    rect.center().y - half..=rect.center().y + half,
                    eg::Stroke::new(3_f32, if value > 6 { p.accent } else { p.line }),
                );
            }
            ui.label(
                R::new(format!("{seconds:.1} s  /  5 s"))
                    .color(p.muted)
                    .size(13.),
            );
            ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - 235.) * 0.5).max(0.));
                if w::labeled(ui, p, i::X, "Cancel", false, 102., 34.).clicked() {
                    action = Some(Action::Back);
                }
                if ui
                    .add_enabled_ui(seconds > 0.25, |ui| {
                        w::labeled(ui, p, i::SQUARE_STOP, "Finish", true, 112., 34.)
                    })
                    .inner
                    .clicked()
                {
                    take.stop();
                }
            });
        });
        ui.ctx().request_repaint_after(Duration::from_millis(40));
        action
    }
}

fn picker(ui: &mut eg::Ui, p: Palette, draft: &mut Draft, clips: &[Clip]) -> bool {
    let mut changed = false;
    let selected = clips.iter().find(|c| c.path == draft.path);
    let label = selected.map_or("Choose a sound", |c| c.name.as_str());
    ui.columns(2, |cols| {
        let ui = &mut cols[0];
        w::caption(
            ui,
            p,
            if draft.typed {
                "Trigger phrase"
            } else {
                "Phrase name"
            },
        );
        changed |= ui
            .edit(
                eg::TextEdit::singleline(&mut draft.name)
                    .hint_text("e.g. Drum roll")
                    .char_limit(NAME_LIMIT)
                    .margin(8)
                    .desired_width(ui.available_width() - 16.),
            )
            .on_hover_text(if draft.typed {
                "Type the English words to listen for on your microphone."
            } else {
                "The name is a reminder. Haven matches the examples you say aloud."
            })
            .changed();
        let ui = &mut cols[1];
        w::caption(ui, p, "Play this sound");
        let width = ui.available_width();
        ui.spacing_mut().interact_size.y = 34.;
        eg::ComboBox::from_id_salt("trigger-sound")
            .width(width)
            .height(200.)
            .close_behavior(eg::PopupCloseBehavior::CloseOnClickOutside)
            .truncate()
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.set_width((width - 18.).max(90.));
                let search = ui.edit(
                    eg::TextEdit::singleline(&mut draft.filter)
                        .hint_text("Find a sound")
                        .desired_width(ui.available_width() - 12.)
                        .margin(6),
                );
                let filter = draft.filter.trim().to_lowercase();
                let results = clips
                    .iter()
                    .filter(|c| filter.is_empty() || c.name.to_lowercase().contains(&filter))
                    .collect::<Vec<_>>();
                if results.is_empty() {
                    ui.label("No matching sounds");
                    return;
                }
                // Pin the search field and paint only visible rows, even on
                // servers with a full sound library.
                let mut scroll = eg::ScrollArea::vertical()
                    .id_salt("trigger-results")
                    .max_height(144.);
                if search.changed() {
                    scroll = scroll.vertical_scroll_offset(0.);
                }
                let mut picked = None;
                ui.spacing_mut().interact_size.y = 28.;
                scroll.show_rows(ui, 28., results.len(), |ui, range| {
                    for &clip in &results[range] {
                        let row = eg::Button::new(&clip.name)
                            .frame(false)
                            .selected(clip.path == draft.path)
                            .truncate();
                        if w::hand(ui.add_sized([ui.available_width(), 28.], row))
                            .on_hover_text(&clip.name)
                            .clicked()
                        {
                            picked = Some(clip);
                        }
                    }
                });
                if results.len() == 1
                    && search.lost_focus()
                    && ui.input(|i| i.key_pressed(eg::Key::Enter))
                {
                    picked = results.first().copied();
                }
                if let Some(clip) = picked {
                    draft.path.clone_from(&clip.path);
                    draft.filter.clear();
                    changed = true;
                    ui.memory_mut(|m| m.close_popup());
                }
            });
    });
    changed
}

impl Board {
    pub(super) fn trigger_form(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        scope: &Scope<'_>,
    ) -> Option<Action> {
        let t = &mut self.triggers;
        let draft = t.draft.as_mut()?;
        let mut action = None;
        let editing = draft.editing.is_some();
        ui.horizontal(|ui| {
            if w::tool(ui, p, i::ARROW_LEFT, "Back to triggers", false).clicked() {
                action = Some(Action::Back);
            }
            if ui.available_width() > 350. {
                ui.label(bold(
                    if editing {
                        "Edit trigger"
                    } else {
                        "New trigger"
                    },
                    17.,
                ));
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                for (typed, label, help) in [
                    (
                        false,
                        "Use recordings",
                        "Teach a name, accent or phrase in any language.",
                    ),
                    (
                        true,
                        "Match words",
                        "Type an English phrase. No training required.",
                    ),
                ] {
                    let button = ui.selectable_value(&mut draft.typed, typed, label);
                    if w::hand(button).on_hover_text(help).changed() {
                        draft.candidate = None;
                        t.note.clear();
                    }
                }
            });
        });
        if picker(ui, p, draft, &self.list) {
            self.prepared = false;
            t.note.clear();
        }
        let ready = self.list.iter().any(|c| c.path == draft.path);
        let validation = draft.typed.then(|| normalize(&draft.name).err()).flatten();
        let valid = ready && !draft.name.trim().is_empty() && validation.is_none();
        let takes = draft.takes.len();
        let done = draft.typed || takes >= TAKES;
        ui.add_space(5.);
        eg::Frame::new()
            .fill(p.card)
            .corner_radius(p.radius)
            .inner_margin(11)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(w::glyph(i::AUDIO_LINES, 19., p.accent));
                    ui.label(bold(
                        if draft.typed {
                            "English · On this device"
                        } else if done {
                            "Phrase learned"
                        } else {
                            "Teach Haven the phrase"
                        },
                        15.,
                    ));
                    if draft.typed {
                        return;
                    }
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if takes > 0
                            && w::tool(
                                ui,
                                p,
                                i::ROTATE_CCW,
                                "Clear all examples and teach the phrase again",
                                false,
                            )
                            .clicked()
                        {
                            action = Some(Action::Reset);
                        }
                        if takes > TAKES {
                            let undo = ui.small_button(format!("+{}  ×", takes - TAKES));
                            if w::hand(undo)
                                .on_hover_text("Remove the last extra example")
                                .clicked()
                            {
                                action = Some(Action::UndoExample);
                            }
                        }
                        for i in (0..TAKES).rev() {
                            let (r, _) =
                                ui.allocate_exact_size(eg::vec2(22., 5.), eg::Sense::hover());
                            ui.painter().rect_filled(
                                r,
                                3,
                                if i < takes { p.success } else { p.line },
                            );
                        }
                    });
                });
                if done {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        ui.label(R::new("Sensitivity").size(13.).color(p.secondary));
                        for (mode, name, help) in [
                            (
                                Sensitivity::Strict,
                                "Strict",
                                "Use if similar words play this sound.",
                            ),
                            (
                                Sensitivity::Balanced,
                                "Balanced",
                                "Recommended for most phrases.",
                            ),
                            (
                                Sensitivity::More,
                                "More",
                                "Catch more variations. Similar words may also trigger the sound.",
                            ),
                        ] {
                            let r = ui.selectable_value(&mut draft.sensitivity, mode, name);
                            if w::hand(r).on_hover_text(help).changed() {
                                t.note.clear();
                            }
                        }
                    });
                }
                let message =
                    if draft.typed && !draft.name.trim().is_empty() && validation.is_some() {
                        validation.unwrap_or_default()
                    } else if draft.typed && takes > 0 {
                        "Saving will replace the recorded examples with these words."
                    } else if done && draft.sensitivity == Sensitivity::More {
                        "More matches can include similar words. Test privately first."
                    } else if draft.typed {
                        "Two or three distinct words work best. Only you hear the test."
                    } else if done {
                        "Test your phrase. Only you will hear the sound."
                    } else {
                        "Say it on its own. Vary your pace a little each time."
                    };
                ui.label(R::new(message).size(13.).color(p.secondary));
                ui.add_space(3.);
                ui.horizontal_wrapped(|ui| {
                    let label = if done {
                        "Test privately".to_owned()
                    } else {
                        format!("Record {} of {TAKES}", takes + 1)
                    };
                    let available = scope.mic.is_some()
                        && scope
                            .call
                            .is_none_or(|c| !c.audio.private() && !c.audio.unavailable());
                    if ui
                        .add_enabled_ui(available && valid, |ui| {
                            w::labeled(
                                ui,
                                p,
                                if done { i::HEADPHONES } else { i::MIC },
                                &label,
                                !done,
                                146.,
                                34.,
                            )
                        })
                        .inner
                        .on_disabled_hover_text(if available {
                            "Enter a phrase name and select a sound."
                        } else {
                            "Finish any other mic test, check your devices and undeafen."
                        })
                        .clicked()
                    {
                        action = Some(Action::Record(done));
                    }
                    if done
                        && !draft.typed
                        && takes < MAX_TAKES
                        && draft.candidate.is_some()
                        && w::hand(ui.button("Keep example"))
                            .on_hover_text("Add this private test to your examples when you save.")
                            .clicked()
                    {
                        action = Some(Action::KeepExample);
                    }
                    if self.playback.is_some()
                        && w::tool(ui, p, i::SQUARE_STOP, "Stop playback", true).clicked()
                    {
                        action = Some(Action::Stop);
                    }
                    if scope.call.is_some() {
                        ui.label(
                            R::new("Your call stays muted until you unmute.")
                                .color(p.secondary)
                                .size(12.),
                        );
                    }
                });
            });
        if !t.note.is_empty() {
            ui.label(R::new(&t.note).color(p.link).size(13.));
        } else if !ready && !draft.path.is_empty() {
            ui.label(
                R::new("Sound unavailable. Choose a replacement.")
                    .color(p.danger)
                    .size(13.),
            );
        } else {
            ui.label(
                R::new(if draft.typed {
                    "Uses your mic only. No audio or transcript is saved."
                } else {
                    "Voice patterns stay on this device. Audio isn’t saved."
                })
                .color(p.muted)
                .size(12.),
            );
        }
        action
    }
    pub(super) fn trigger_footer(&self, ui: &mut eg::Ui, p: Palette) -> Option<Action> {
        let t = &self.triggers;
        let draft = t.draft.as_ref()?;
        let editing = draft.editing.is_some();
        let ready = draft.ready() && self.list.iter().any(|c| c.path == draft.path);
        let mut action = None;
        ui.horizontal(|ui| {
            if w::labeled(ui, p, i::X, "Cancel", false, 103., 34.).clicked() {
                action = Some(Action::Back);
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                let label = if editing {
                    "Save changes"
                } else if t.book.paused {
                    "Save trigger"
                } else {
                    "Save & enable"
                };
                if ui
                    .add_enabled_ui(ready, |ui| {
                        w::labeled(ui, p, i::CHECK, label, true, 151., 34.)
                    })
                    .inner
                    .clicked()
                {
                    action = Some(Action::Save);
                }
            });
        });
        action
    }
}
