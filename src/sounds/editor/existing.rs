//! A shared sound can be adjusted for this device without writing anything
//! to Haven. Server edits always re-check the original path before saving.
use super::*;
use crate::sounds::deck::Adjustment;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Add,
    Local,
    Server,
    Builtin,
    Copy,
}
impl Mode {
    pub(super) fn names(self) -> bool {
        matches!(self, Self::Server | Self::Add | Self::Copy)
    }
    pub(super) fn replaces(self) -> bool {
        matches!(self, Self::Server | Self::Builtin)
    }
}
pub(super) struct Edit {
    pub original: Clip,
    pub mode: Mode,
    origin: Tab,
    pub replacement: bool,
    pub confirm: bool,
    end: u32,
    local: Option<Adjustment>,
}

impl Edit {
    fn new(original: Clip, mode: Mode, origin: Tab, local: Option<Adjustment>) -> Self {
        Self {
            original,
            mode,
            origin,
            replacement: false,
            confirm: false,
            local,
            end: 0,
        }
    }
    fn shared(clip: &Clip) -> Mode {
        if clip.path.starts_with("/uploads/") {
            Mode::Server
        } else {
            Mode::Builtin
        }
    }
    pub fn prepare(&mut self, c: &mut Cut, file: bool, kb: u32) {
        self.replacement |= file;
        self.confirm = false;
        self.end = c.duration.min(upload::max_ms(kb, 3));
        c.name = self.original.name.clone();
        c.level = (self.original.level * 100.).round() as u32;
        if !file {
            c.end = self.end
        }
        self.settings(c);
    }
    fn settings(&self, cut: &mut Cut) {
        // Personal playback always uses the same first 30 seconds as the
        // bounded wheel cache. A server edit may seek through the full file.
        let total = (cut.samples.len() / 48) as u32;
        cut.duration = if self.mode == Mode::Local {
            total.min(30_000)
        } else {
            total
        };
        cut.window = (0, cut.duration);
        match self.mode {
            Mode::Local => {
                let edit = self
                    .local
                    .filter(|e| e.end_ms <= cut.duration && e.start_ms + MIN_MS <= e.end_ms);
                cut.level = edit.map_or(100, |v| v.level.max(1));
                cut.start = edit.map_or(0, |e| e.start_ms);
                cut.end = edit.map_or(cut.duration.min(30_000), |e| e.end_ms);
                cut.name = self.original.name.clone();
            }
            Mode::Copy => {
                cut.name = format!(
                    "{} copy",
                    self.original
                        .name
                        .chars()
                        .take(25)
                        .collect::<String>()
                        .trim()
                );
                cut.level = cut.level.max(1);
            }
            _ => cut.name = self.original.name.clone(),
        }
    }
    pub fn audio_changed(&self, cut: &Cut) -> bool {
        self.replacement || cut.start != 0 || cut.end != self.end
    }
    pub fn target(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        cut: Option<&mut Cut>,
        manage: bool,
    ) -> bool {
        let previous = self.mode;
        ui.horizontal_wrapped(|ui| {
            if manage {
                w::hand(ui.selectable_value(
                    &mut self.mode,
                    Self::shared(&self.original),
                    "Server",
                ));
                w::hand(ui.selectable_value(&mut self.mode, Mode::Copy, "New copy"));
                if !self.replacement {
                    w::hand(ui.selectable_value(&mut self.mode, Mode::Local, "This device"));
                }
            } else {
                ui.label(w::glyph(i::HEADPHONES, 17., p.accent));
                ui.label(bold("Personal edit", 15.));
            }
        });
        if previous == self.mode {
            return false;
        }
        self.confirm = false;
        if let Some(cut) = cut {
            if previous == Mode::Local {
                cut.level = (self.original.level * 100.).round() as u32;
                cut.start = 0;
                cut.end = self.end;
            }
            cut.window = (0, cut.duration);
            self.settings(cut);
        }
        true
    }
}
impl Editor {
    pub(in crate::sounds) fn editing(&self) -> bool {
        self.edit.is_some()
    }
    pub(in crate::sounds) fn personal(&self) -> bool {
        self.edit
            .as_ref()
            .is_some_and(|edit| edit.mode == Mode::Local)
    }
    pub(in crate::sounds) fn close_edit(&mut self) {
        if self.edit.take().is_some() {
            self.choosing = None;
            self.cut = self.parked.take();
            self.note.clear();
            self.audition = None;
        }
    }
}
impl Board {
    #[cfg(feature = "preview-examples")]
    pub(in crate::sounds) fn example_cut(&mut self, editing: bool) {
        let id = self
            .list
            .iter()
            .position(|c| c.name == "Count me in")
            .unwrap();
        let clip = self.list[id].clone();
        let samples = self.audio(id).unwrap().samples.clone();
        let kb = self.editor.kb();
        let mut cut = Cut::from_shared("Count me in.wav".into(), clip.name.clone(), samples, kb)
            .expect("sample clip");
        if editing {
            let mut edit = Edit::new(clip, Mode::Local, Tab::Library, None);
            edit.prepare(&mut cut, false, kb);
            self.editor.edit = Some(edit);
        } else {
            cut.name = "Count me in (short)".to_owned();
        }
        cut.start = 220;
        cut.end -= 320;
        cut.level = 78;
        self.editor.cut = Some(cut);
    }

    pub(in crate::sounds) fn leave_edit(&mut self) {
        self.tab = self
            .editor
            .edit
            .as_ref()
            .map_or(Tab::Library, |edit| edit.origin);
        self.editor.close_edit();
        self.prepared = false;
    }

    pub(in crate::sounds) fn edit_sound(
        &mut self,
        id: usize,
        scope: &Scope<'_>,
        ctx: &eg::Context,
    ) {
        if self.busy() || self.editor.choosing.is_some() {
            self.hint = "Finish the current sound first.".into();
            return;
        }
        let Some(original) = self.list.get(id).cloned() else {
            return;
        };
        self.stop(scope.call);
        self.select(id);
        let origin = self.tab;
        self.tab = Tab::Add;
        let local = self.prefs.edits.get(&original.path).copied();
        let mode = if !scope.manage || local.is_some() {
            Mode::Local
        } else {
            Edit::shared(&original)
        };
        let cached = self
            .audio(id)
            .filter(|a| !a.clipped || !scope.manage)
            .map(|a| a.samples.clone());
        let editor = &mut self.editor;
        editor.close_edit();
        editor.parked = editor.cut.take();
        editor.edit = Some(Edit::new(original.clone(), mode, origin, local));
        editor.note.clear();
        editor.changing_file = false;
        let kb = editor.kb();
        let (tx, rx) = mpsc::sync_channel(1);
        editor.choosing = Some(rx);
        let (host, token, ctx) = (scope.host.to_owned(), scope.token.to_owned(), ctx.clone());
        std::thread::spawn(move || {
            let data = match cached {
                Some(data) => Ok(data),
                None => decoder::download(&host, &token, &original.path, true)
                    .map(Arc::new)
                    .map_err(|e| e.message().to_string()),
            };
            let result = data
                .and_then(|pcm| Cut::from_shared("Server sound".into(), original.name, pcm, kb))
                .map(Some);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub(super) fn save_personal(&mut self) {
        let (Some(edit), Some(cut)) = (&self.editor.edit, &self.editor.cut) else {
            return;
        };
        if edit.mode != Mode::Local || edit.replacement {
            return;
        }
        let path = &edit.original.path;
        if !self.list.iter().any(|c| &c.path == path) {
            self.editor.note = "Sound changed. Refresh the library.".into();
            return;
        }
        if cut.level == 100 && cut.start == 0 && cut.end == cut.duration.min(30_000) {
            self.prefs.edits.remove(path);
            self.hint = "Original playback restored.".into();
        } else {
            self.prefs.edits.insert(
                path.clone(),
                Adjustment {
                    start_ms: cut.start,
                    end_ms: cut.end,
                    level: cut.level,
                },
            );
            self.hint = "Saved on this device.".into();
        }
        self.dirty = true;
        self.leave_edit();
    }
}
