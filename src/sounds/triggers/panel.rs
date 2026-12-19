mod list;
mod setup;
use super::*;

enum Action {
    New,
    Edit(usize),
    Toggle(usize),
    Pause,
    Delete(usize),
    Confirm(usize),
    Back,
    Save,
    Record(bool),
    KeepExample,
    UndoExample,
    Reset,
    Stop,
}

impl Triggers {
    pub(in crate::sounds) fn height(&self, available: f32) -> f32 {
        let rows = if self.draft.is_some() {
            0
        } else {
            self.book.rules.len().saturating_sub(3)
        };
        let base = if self.draft.is_some() { 408. } else { 335. };
        available.min(base + rows as f32 * 62.)
    }
    pub(in crate::sounds) fn back(&mut self) -> bool {
        if self.draft.is_none() && self.remove.is_none() {
            return false;
        }
        self.close();
        true
    }
}

impl Board {
    fn trigger_action(&mut self, scope: &Scope<'_>, action: Action) {
        self.prepared = false;
        let t = &mut self.triggers;
        match action {
            Action::New => t.edit(None, self.selected.and_then(|i| self.list.get(i))),
            Action::Edit(id) => t.edit(Some(id), None),
            Action::Delete(id) => t.remove = Some(id),
            Action::Back if t.recording() => t.cancel(),
            Action::Back => t.close(),
            Action::Stop => self.stop(scope.call),
            Action::Pause => {
                let pause = !t.book.paused;
                self.pause_triggers(pause, scope.call);
            }
            Action::Record(test) => {
                let Some(devices) = scope.mic else { return };
                if t.recording()
                    || t.draft.is_none()
                    || scope.call.is_some_and(|c| {
                        c.audio.private() || c.audio.unavailable() || c.audio.deaf.load(Relaxed)
                    })
                {
                    return;
                }
                self.stop(scope.call);
                let t = &mut self.triggers;
                t.testing = test;
                if let Some(draft) = t.draft.as_mut() {
                    draft.candidate = None;
                }
                t.note.clear();
                t.recording = Some(Recording::word(devices.clone(), scope.call));
            }
            Action::Reset => {
                if let Some(draft) = &mut t.draft {
                    draft.takes.clear();
                    draft.candidate = None;
                }
                t.note.clear();
            }
            Action::KeepExample => {
                let Some(draft) = t.draft.as_mut() else {
                    return;
                };
                let Some(take) = draft.candidate.take() else {
                    return;
                };
                if Word::trained(&draft.takes, draft.sensitivity)
                    .is_some_and(|word| word.can_learn(&take))
                {
                    draft.takes.push(take);
                    t.note = "Example added. Save to use it in calls.".into();
                }
            }
            Action::UndoExample => {
                if let Some(draft) = t.draft.as_mut().filter(|d| d.takes.len() > TAKES) {
                    draft.takes.pop();
                    draft.candidate = None;
                    t.note.clear();
                }
            }
            Action::Save => {
                if let Err(e) = t.commit(&self.list) {
                    t.note = e.to_owned();
                }
            }
            change => {
                let mut book = t.book.clone();
                let mut playing = t.automatic;
                match change {
                    Action::Confirm(id) if t.remove == Some(id) => {
                        book.rules.remove(id);
                        playing = playing
                            .filter(|&i| i != id)
                            .map(|i| if i > id { i - 1 } else { i });
                        if book.rules.is_empty() {
                            book.paused = false;
                        }
                    }
                    Action::Toggle(id) => {
                        book.rules[id].enabled = !book.rules[id].enabled;
                        playing = playing.filter(|&i| i != id);
                    }
                    _ => return,
                }
                if t.save(book) && (t.automatic.is_none() || playing.is_some()) {
                    t.automatic = playing;
                } else if t.automatic.is_some() {
                    self.stop(scope.call);
                }
            }
        }
    }

    pub(in crate::sounds) fn trigger_panel(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        height: f32,
        scope: &Scope<'_>,
    ) {
        let decision =
            if let Some(result) = self.triggers.recording.as_ref().and_then(Recording::poll) {
                Some(self.triggers.finish_take(result))
            } else {
                self.triggers.poll_test()
            };
        if let Some(matched) = decision {
            if matched {
                let id = self
                    .triggers
                    .draft
                    .as_ref()
                    .and_then(|d| self.list.iter().position(|c| c.path == d.path));
                if let Some(id) = id {
                    if let Err(e) = self.play(id, scope.call, scope.output, true) {
                        self.triggers.note = format!("Matched. {e}");
                    }
                } else {
                    self.triggers.note = "Matched. Choose an available sound.".into();
                }
            }
            ui.ctx().request_repaint();
        }
        let t = &self.triggers;
        let editing = t.draft.is_some() && !t.recording();
        let footer = if editing {
            34. + ui.spacing().item_spacing.y
        } else {
            0.
        };
        let panel = eg::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("triggers", t.draft.is_some(), t.recording()))
            .max_height((height - footer).max(50.));
        let mut action = panel
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 6.).max(292.));
                if let Some(error) = self.triggers.problem {
                    ui.colored_label(p.danger, error);
                }
                if let Some(take) = self.triggers.recording.as_ref() {
                    self.triggers.recording_panel(ui, p, height, take)
                } else if self.triggers.checking.is_some() {
                    ui.ctx().request_repaint_after(Duration::from_millis(35));
                    ui.vertical_centered(|ui| {
                        ui.add_space((height * 0.35).max(4.));
                        ui.spinner();
                        ui.label("Checking your phrase offline…");
                        w::labeled(ui, p, i::X, "Cancel", false, 103., 34.)
                            .clicked()
                            .then_some(Action::Back)
                    })
                    .inner
                } else if self.triggers.draft.is_some() {
                    self.trigger_form(ui, p, scope)
                } else {
                    self.trigger_list(ui, p, height, scope)
                }
            })
            .inner;
        if editing {
            action = self.trigger_footer(ui, p).or(action);
        }
        if let Some(action) = action {
            self.trigger_action(scope, action);
            ui.ctx().request_repaint();
        }
    }
}
