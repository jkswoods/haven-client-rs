//! Non-destructive trimming. Selection points are integer milliseconds at
//! 48 kHz so dragging, typing times, audition and export share the same cut.
use super::{
    upload::{self, Change, Receipt},
    *,
};
use crate::widgets::EditMenu as _;
use std::path::Path;
const MIN_MS: u32 = 50;
#[cfg(test)]
mod bench;
pub(super) mod call;
mod existing;
mod note;
mod record;
use existing::{Edit, Mode};
pub use note::Note;

#[derive(Clone, Copy)]
enum Handle {
    Start,
    End,
    Move { offset: i64 },
}
struct Cut {
    name: String,
    source: String,
    samples: Arc<Vec<f32>>,
    peaks: Vec<f32>,
    bars: Bars,
    duration: u32,
    start: u32,
    end: u32,
    window: (u32, u32),
    drag: Option<Handle>,
    level: u32,
    divisor: u32,
}

#[derive(Default)]
struct Bars {
    window: (u32, u32),
    heights: Vec<f32>,
}

impl Cut {
    fn open(path: &Path, limit: u32) -> Result<Self, String> {
        let bytes = crate::files::read(path)?;
        let source = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let samples = decode_limit(bytes, &source, 300).map_err(Problem::message)?;
        let name = upload::clean_name(&path.file_stem().unwrap_or_default().to_string_lossy());
        Self::new(source, name, samples, limit)
    }
    fn new(source: String, name: String, samples: Vec<f32>, limit: u32) -> Result<Self, String> {
        Self::from_shared(source, name, Arc::new(samples), limit)
    }
    fn from_shared(
        source: String,
        name: String,
        samples: Arc<Vec<f32>>,
        limit: u32,
    ) -> Result<Self, String> {
        let duration = (samples.len() / 48) as u32;
        if duration < MIN_MS {
            return Err("This recording is too short. Choose at least 50 ms.".into());
        }
        let mut peaks: Vec<_> = samples
            .chunks(48)
            .map(|block| block.iter().map(|v| v.abs()).fold(0., f32::max))
            .collect();
        let top = peaks.iter().copied().fold(0., f32::max);
        if top < 0.0001 {
            return Err("No audible audio found in this recording.".into());
        }
        for v in &mut peaks {
            *v = (*v / top).sqrt();
        }
        let end = duration.min(upload::max_ms(limit, 3)).min(5000);
        let divisor = upload::best_rate(end, limit);
        Ok(Self {
            name,
            source,
            samples,
            peaks,
            bars: Bars::default(),
            duration,
            start: 0,
            end,
            window: (0, duration),
            drag: None,
            level: 100,
            divisor,
        })
    }
    fn length(&self) -> u32 {
        self.end - self.start
    }
    fn samples(&self) -> &[f32] {
        &self.samples[self.start as usize * 48..self.end as usize * 48]
    }
    fn adjust(&mut self, handle: Handle, time: u32, maximum: u32) {
        let time = time.min(self.duration);
        match handle {
            Handle::Start => {
                self.start = time.clamp(self.end.saturating_sub(maximum), self.end - MIN_MS)
            }
            Handle::End => {
                self.end = time.clamp(
                    self.start + MIN_MS,
                    (self.start + maximum).min(self.duration),
                )
            }
            Handle::Move { offset } => {
                let len = self.length();
                self.start = (time as i64 - offset).clamp(0, (self.duration - len) as i64) as u32;
                self.end = self.start + len;
            }
        }
    }
    fn zoom(&mut self) {
        if self.window != (0, self.duration) {
            self.window = (0, self.duration);
            return;
        }
        let extra = (self.length() / 3).max(150);
        self.window = (
            self.start.saturating_sub(extra),
            (self.end + extra).min(self.duration),
        );
    }
    // The peaks belong to this cut and never change. Only the time window
    // and column count affect their maxima. Selection, volume, the playhead
    // and the compact layout are applied separately when painting.
    fn visible_bars(&mut self, count: usize) -> &[f32] {
        let bars = &mut self.bars;
        if bars.window != self.window || bars.heights.len() != count {
            let (from, to) = self.window;
            let peaks = &self.peaks[from as usize..to as usize];
            bars.window = self.window;
            bars.heights.clear();
            bars.heights.extend((0..count).map(|i| {
                let start = peaks.len() * i / count;
                let end = (peaks.len() * (i + 1) / count).max(start + 1);
                peaks[start..end].iter().copied().fold(0., f32::max)
            }));
        }
        &bars.heights
    }
    fn waveform(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        max: u32,
        play: Option<Instant>,
        short: bool,
    ) {
        let (rect, r) = ui.allocate_exact_size(
            eg::vec2(ui.available_width(), if short { 70. } else { 112. }),
            eg::Sense::click_and_drag(),
        );
        let draw = ui.painter_at(rect);
        draw.rect_filled(rect, 10, p.rail);
        let range = rect.shrink2(eg::vec2(12., if short { 3. } else { 9. }));
        let (from, to) = self.window;
        let x = |ms: u32| {
            eg::remap_clamp(
                ms as f32,
                from as f32..=to as f32,
                range.left()..=range.right(),
            )
        };
        let time = |pos: f32| {
            eg::remap_clamp(pos, range.left()..=range.right(), from as f32..=to as f32).round()
                as u32
        };
        let ends = (x(self.start), x(self.end));
        let nearest = |pos: f32| {
            let a = (ends.0 - pos).abs();
            let b = (ends.1 - pos).abs();
            if a.min(b) <= 10. {
                if a <= b {
                    Some(Handle::Start)
                } else {
                    Some(Handle::End)
                }
            } else {
                None
            }
        };
        if let Some(pointer) = r.interact_pointer_pos() {
            let pos = pointer.x;
            if r.drag_started() || r.clicked() {
                let press = ui
                    .input(|i| i.pointer.press_origin())
                    .map_or(pos, |point| point.x);
                self.drag = nearest(press).or_else(|| {
                    let offset = if (x(self.start)..=x(self.end)).contains(&press) {
                        time(press) as i64 - self.start as i64
                    } else {
                        self.length() as i64 / 2
                    };
                    Some(Handle::Move { offset })
                });
            }
            if let Some(handle) = self.drag {
                self.adjust(handle, time(pos), max);
            }
        }
        if r.drag_stopped() || r.clicked() {
            self.drag = None;
        }
        let hover = r.hover_pos().and_then(|pos| nearest(pos.x));
        let cursor = match self.drag.or(hover) {
            Some(Handle::Start | Handle::End) => eg::CursorIcon::ResizeHorizontal,
            Some(Handle::Move { .. }) => eg::CursorIcon::Grabbing,
            None => eg::CursorIcon::Grab,
        };
        r.on_hover_cursor(cursor).on_hover_text(
            "Drag the ends to trim. Drag the selection to move it, or click to move it here.",
        );
        let a = x(self.start);
        let b = x(self.end);
        let mid = range.center().y - 8.;
        let top = range.top() + 2.;
        let bottom = range.bottom() - 19.;
        draw.rect_filled(
            eg::Rect::from_min_max(eg::pos2(a, top), eg::pos2(b, bottom)),
            4,
            p.accent.gamma_multiply(0.13),
        );
        let bars = (range.width() / 3.5).max(1.) as usize;
        for (n, &v) in self.visible_bars(bars).iter().enumerate() {
            let px = eg::lerp(range.x_range(), (n as f32 + 0.5) / bars as f32);
            let h = (v * if short { 17. } else { 29. }).max(1.);
            draw.vline(
                px,
                mid - h..=mid + h,
                eg::Stroke::new(
                    2_f32,
                    if px >= a && px <= b {
                        p.accent
                    } else {
                        p.muted.gamma_multiply(0.45)
                    },
                ),
            );
        }
        for px in [a, b] {
            draw.vline(px, top..=bottom, eg::Stroke::new(2_f32, p.accent));
            let grip = eg::Rect::from_center_size(eg::pos2(px, mid), eg::vec2(11., 27.));
            draw.rect_filled(grip, 5, p.accent);
            draw.vline(px, (mid - 5.)..=mid + 5., eg::Stroke::new(1.5_f32, p.rail));
        }
        if let Some(start) = play {
            let at = self.start + start.elapsed().as_millis() as u32;
            if at < self.end {
                draw.vline(x(at), top..=bottom, eg::Stroke::new(2_f32, C::WHITE));
                ui.ctx().request_repaint_after(Duration::from_millis(16));
            }
        }
        for (time, align) in [
            (from, eg::Align2::LEFT_BOTTOM),
            ((to + from) / 2, eg::Align2::CENTER_BOTTOM),
            (to, eg::Align2::RIGHT_BOTTOM),
        ] {
            draw.text(
                eg::pos2(x(time), range.bottom()),
                align,
                format!("{:.2} s", time as f32 / 1000.),
                eg::FontId::proportional(11.5),
                p.muted,
            );
        }
    }
    fn controls(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        kb: u32,
        play: Option<Instant>,
        short: bool,
        mode: Mode,
    ) -> (bool, bool) {
        let mut pick = false;
        let before = (self.start, self.end, self.level, self.divisor);
        let mut renamed = false;
        let compact = ui.available_width() < 540.;
        ui.horizontal_wrapped(|ui| {
            if !mode.names() {
                ui.add(eg::Label::new(bold(&self.name, 16.)).truncate())
                    .on_hover_text(&self.name);
                return;
            }
            ui.label(bold("Sound name", 14.));
            renamed = ui
                .edit(
                    eg::TextEdit::singleline(&mut self.name)
                        .char_limit(30)
                        .margin(8)
                        .desired_width(if compact {
                            (ui.available_width() - 128.).clamp(98., 185.)
                        } else {
                            266.
                        })
                        .hint_text("Name this sound"),
                )
                .changed();
            if short {
                pick = w::hand(ui.button("Change file")).clicked();
            } else if !compact {
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    ui.add(
                        eg::Label::new(R::new(&self.source).size(12.).color(p.muted)).truncate(),
                    )
                    .on_hover_text(&self.source);
                });
            }
        });
        let max = if mode == Mode::Local {
            30_000
        } else {
            upload::max_ms(kb, 3)
        };
        self.end = self.end.min(self.start + max);
        if !short {
            ui.add_space(5.);
        }
        self.waveform(ui, p, max, play, short);
        ui.horizontal_wrapped(|ui| {
            let mut left = self.start as f64 / 1000.;
            let mut right = self.end as f64 / 1000.;
            ui.label("Start");
            if ui
                .add(
                    eg::DragValue::new(&mut left)
                        .speed(0.01)
                        .fixed_decimals(3)
                        .suffix(" s"),
                )
                .changed()
            {
                self.adjust(Handle::Start, (left * 1000.).round() as u32, max);
            }
            ui.label("End");
            if ui
                .add(
                    eg::DragValue::new(&mut right)
                        .speed(0.01)
                        .fixed_decimals(3)
                        .suffix(" s"),
                )
                .changed()
            {
                self.adjust(Handle::End, (right * 1000.).round() as u32, max);
            }
            if self.start < self.window.0 || self.end > self.window.1 {
                self.window = (0, self.duration);
            }
            let full = self.window == (0, self.duration);
            let action = |ui: &mut eg::Ui, icon, text: &str| {
                if compact {
                    w::tool_at(ui, p, icon, text, false, 30., 17., p.secondary)
                } else {
                    w::hand(ui.button(text))
                }
            };
            if self.duration > self.length()
                && action(
                    ui,
                    if full { i::ZOOM_IN } else { i::ZOOM_OUT },
                    if full {
                        "Zoom to cut"
                    } else {
                        "Full recording"
                    },
                )
                .clicked()
            {
                self.zoom();
            }
            if action(ui, i::WAND_SPARKLES, "Trim silence")
                .on_hover_text("Trim silence from both ends of this selection.")
                .clicked()
            {
                self.trim_edges(max);
            }
            if action(ui, i::ROTATE_CCW, "Reset").clicked() {
                self.start = 0;
                self.end = self.duration.min(max);
                if mode == Mode::Local {
                    self.level = 100;
                }
                self.window = (0, self.duration);
            }
        });
        if !short {
            ui.add_space(4.);
        }
        self.divisor = if mode == Mode::Local {
            1
        } else {
            upload::best_rate(self.length(), kb)
        };
        w::dim(p)
            .inner_margin(if short { 4 } else { 13 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(w::glyph(i::VOLUME_2, 17., p.secondary));
                    ui.label(if mode == Mode::Local {
                        "My volume"
                    } else {
                        "Clip volume"
                    });
                    ui.spacing_mut().slider_width = (ui.available_width() - 90.).clamp(105., 228.);
                    let floor = u32::from(!matches!(mode, Mode::Server | Mode::Builtin));
                    ui.add(eg::Slider::new(&mut self.level, floor..=100).suffix("%"));
                    if !compact && mode != Mode::Local {
                        ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                            ui.label(
                                R::new(format!("{} kHz  ·  Auto", 48 / self.divisor))
                                    .size(12.)
                                    .color(p.muted),
                            )
                            .on_hover_text(
                                "Automatically uses the best quality that fits the server limit.",
                            );
                        });
                    }
                });
                if mode == Mode::Local {
                    ui.label(
                        R::new(format!(
                            "{:.2} s selected   ·   Local playback and wheel",
                            self.length() as f32 / 1000.
                        ))
                        .size(13.)
                        .color(p.secondary),
                    );
                    return;
                }
                let bytes = upload::size(self.length(), self.divisor);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        bold(format!("{:.2} s", self.length() as f32 / 1000.), 15.).color(p.accent),
                    );
                    ui.label(
                        R::new(format!(
                            "selected   ·   {:.2} s max   ·   {} / {kb} KiB",
                            max as f32 / 1000.,
                            bytes.div_ceil(1024)
                        ))
                        .color(p.secondary)
                        .size(13.),
                    );
                });
                if !short {
                    ui.add(
                        eg::ProgressBar::new(bytes as f32 / (kb * 1024) as f32)
                            .desired_height(4.)
                            .fill(p.accent),
                    );
                }
            });
        (
            renamed || before != (self.start, self.end, self.level, self.divisor),
            pick,
        )
    }
}

pub(super) struct Scope<'a> {
    pub host: &'a str,
    pub token: &'a str,
    pub output: &'a str,
    pub mic: Option<&'a crate::voice::Devices>,
    pub call: Option<&'a Voice>,
    pub allowed: bool,
    pub manage: bool,
}
type Choose = Receiver<Result<Option<Cut>, String>>;
#[derive(Default)]
pub(super) struct Editor {
    pub limit: Option<u32>,
    cut: Option<Cut>,
    recording: Option<crate::voice::recording::Recording>,
    choosing: Option<Choose>,
    pending: Option<Receiver<Result<Receipt, String>>>,
    edit: Option<Edit>,
    parked: Option<Cut>,
    pub show_after_refresh: Option<Receipt>,
    pub note: String,
    pub audition: Option<Instant>,
    changing_file: bool,
}
impl Editor {
    pub fn saving(&self) -> bool {
        self.pending.is_some()
    }
    fn kb(&self) -> u32 {
        self.limit.unwrap_or(upload::DEFAULT_KIB)
    }
    fn pick(&mut self, ctx: &eg::Context) {
        let kb = self.kb();
        let (tx, rx) = mpsc::sync_channel(1);
        self.choosing = Some(rx);
        self.changing_file = true;
        self.note.clear();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let file = rfd::FileDialog::new()
                .set_title("Choose soundboard audio")
                .add_filter(
                    "Audio",
                    &[
                        "mp3", "wav", "ogg", "opus", "webm", "weba", "flac", "m4a", "aac",
                    ],
                )
                .pick_file();
            let _ = tx.send(file.map(|path| Cut::open(&path, kb)).transpose());
            ctx.request_repaint();
        });
    }
    fn send(&mut self, request: Change, scope: &Scope<'_>, ctx: &eg::Context) {
        if self.saving() || !scope.manage {
            return;
        }
        self.note.clear();
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending = Some(rx);
        let host = scope.host.to_owned();
        let token = scope.token.to_owned();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(request.send(&host, &token));
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self, ctx: &eg::Context) -> Option<Result<Receipt, String>> {
        self.poll_take(ctx);
        if let Some(rx) = &self.choosing {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(150));
                    return None;
                }
                Ok(Ok(Some(mut cut))) => {
                    if let Some(edit) = &mut self.edit {
                        edit.prepare(
                            &mut cut,
                            self.changing_file,
                            self.limit.unwrap_or(upload::DEFAULT_KIB),
                        );
                    }
                    self.cut = Some(cut)
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) => self.note = e,
                Err(_) => self.note = "Couldn’t read that file.".into(),
            }
            self.choosing = None;
        }
        if self.audition.is_some_and(|t| {
            self.cut
                .as_ref()
                .is_none_or(|c| t.elapsed().as_millis() >= c.length() as u128)
        }) {
            self.audition = None;
        }
        let rx = self.pending.as_ref()?;
        let result = match rx.try_recv() {
            Ok(reply) => reply,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return None;
            }
            Err(_) => Err("Check the server before trying to save again.".into()),
        };
        self.pending = None;
        if result.is_ok() {
            self.cut = None;
            self.close_edit();
            self.note.clear();
        }
        Some(result)
    }
}
impl Board {
    fn choose_source(&mut self, ui: &mut eg::Ui, p: Palette, scope: &Scope<'_>) {
        let mut pick = false;
        let mut record = false;
        let room = ui.available_height();
        eg::ScrollArea::vertical()
            .id_salt("choose-sound-source")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width() - 9.;
                ui.set_width(width);
                ui.add_space(((room - 308.) * 0.36).max(0.));
                ui.label(bold("Where’s the audio coming from?", 18.));
                w::dialog::hint(
                    ui,
                    p,
                    "Trim the clip, adjust its volume and preview it privately before uploading.",
                );
                ui.add_space(7.);
                ui.horizontal(|ui| {
                    let cell = (width - ui.spacing().item_spacing.x) * 0.5;
                    pick = w::dialog::choice(
                        ui,
                        p,
                        cell,
                        i::FOLDER_OPEN,
                        "Choose audio",
                        "Up to 5 minutes and 32 MiB",
                    )
                    .clicked();
                    let caption = if scope.call.is_some() {
                        "Mute & record"
                    } else {
                        "Record mic"
                    };
                    record = ui
                        .add_enabled_ui(scope.mic.is_some(), |ui| {
                            w::dialog::choice(
                                ui,
                                p,
                                cell,
                                i::MIC,
                                caption,
                                "Up to 30 seconds with your voice settings",
                            )
                        })
                        .inner
                        .clicked();
                });
                if scope.call.is_some_and(|call| call.audio.deaf.load(Relaxed)) {
                    w::dialog::hint(ui, p, "Undeafen before recording.");
                } else if scope.mic.is_none() {
                    w::dialog::hint(
                        ui,
                        p,
                        "Check Voice settings or finish the other call to record.",
                    );
                } else if scope.call.is_some() {
                    w::dialog::hint(ui, p, "Your mic stays muted in the call until you unmute.");
                }
                ui.add_space(4.);
                w::dialog::hint(
                    ui,
                    p,
                    "Supported files include MP3, WAV, WebM, Ogg, Opus, FLAC and AAC.",
                );
                if !self.editor.note.is_empty() {
                    ui.colored_label(p.danger, &self.editor.note);
                }
                ui.add_space(10.);
                ui.separator();
                let limit = if self.editor.limit.is_some() {
                    "Server limit"
                } else {
                    "Default upload limit"
                };
                ui.label(
                    bold(format!("{limit}  ·  {} KiB", self.editor.kb()), 13.).color(p.secondary),
                );
                w::dialog::hint(ui, p, "Only upload sounds you have permission to share.");
            });
        if scope.manage {
            if pick {
                self.editor.pick(ui.ctx());
            } else if record && scope.mic.is_some() {
                self.record(scope);
            }
        }
    }
    pub(super) fn add_panel(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        height: f32,
        scope: &Scope<'_>,
    ) {
        if self
            .editor
            .recording_panel(ui, p, height, scope.call.is_some())
        {
            return;
        }
        let width = ui.available_width();
        let busy = self.busy();
        let reading = self.editor.choosing.is_some();
        if !busy && !reading && self.editor.cut.is_none() && self.editor.edit.is_none() {
            self.choose_source(ui, p, scope);
            return;
        }
        let kb = self.editor.kb();
        let mut pick = false;
        let mut stop = false;
        let mut listen = false;
        let mut publish = false;
        let mut discard = false;
        let mut clean = String::new();
        let playing = self.editor.audition;
        let compact = width < 525.;
        let short = height < 355.;
        let mut mode = self.editor.edit.as_ref().map_or(Mode::Add, |e| e.mode);
        eg::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(height)
            .id_salt(("clip-editor", self.editor.editing()))
            .show(ui, |ui| {
                ui.set_width(width - 12.);
                if short {
                    ui.spacing_mut().item_spacing.y = 4.;
                }
                ui.add_enabled_ui(!busy && !reading, |ui| {
                    if let Some(edit) = &mut self.editor.edit {
                        if edit.target(ui, p, self.editor.cut.as_mut(), scope.manage) {
                            mode = edit.mode;
                            stop = playing.is_some();
                            self.editor.note.clear();
                        }
                    }
                    if let Some(cut) = self.editor.cut.as_mut() {
                        if !short {
                            ui.horizontal(|ui| {
                                if mode == Mode::Add {
                                    ui.label(bold("Trim recording", 16.));
                                }
                                ui.with_layout(
                                    eg::Layout::right_to_left(eg::Align::Center),
                                    |ui| {
                                        if mode.names() {
                                            pick = w::hand(ui.button("Change file")).clicked();
                                        }
                                        if !compact {
                                            ui.label(
                                                R::new(
                                                    "Drag the ends to trim, or move the selection.",
                                                )
                                                .size(13.)
                                                .color(p.muted),
                                            );
                                        }
                                    },
                                );
                            });
                        }
                        let (changed, file) = cut.controls(ui, p, kb, playing, short, mode);
                        pick |= file;
                        if changed {
                            stop |= playing.is_some();
                            self.editor.note.clear();
                            if let Some(edit) = &mut self.editor.edit {
                                edit.confirm = false;
                            }
                        }
                        clean = if mode.names() {
                            upload::clean_name(&cut.name)
                        } else {
                            cut.name.clone()
                        };
                        if clean != cut.name {
                            ui.label(
                                R::new(format!("Server name  ·  {clean}"))
                                    .size(12.)
                                    .color(p.secondary),
                            );
                        }
                    } else if let Some(edit) = self.editor.edit.as_ref().filter(|_| !reading) {
                        w::dialog::group(ui, p, |ui| {
                            ui.label(bold(crate::chat::preview(&edit.original.name, 35), 18.));
                            if mode.names() {
                                w::dialog::hint(
                                    ui,
                                    p,
                                    "Choose replacement audio to repair this sound.",
                                );
                                pick = w::labeled(
                                    ui,
                                    p,
                                    i::FOLDER_OPEN,
                                    "Choose audio",
                                    true,
                                    164.,
                                    38.,
                                )
                                .clicked();
                            } else {
                                w::dialog::hint(ui, p, "This recording could not be opened.");
                            }
                        });
                    }
                });
                if self.editor.limit.is_none() && mode != Mode::Local && !short {
                    ui.colored_label(
                        p.muted,
                        "Using Haven’s default size limit until the server responds.",
                    );
                }
                if busy || reading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if reading {
                            "Reading audio…"
                        } else {
                            "Saving to Haven…"
                        });
                    });
                }
            });
        ui.add_space(6.);
        ui.separator();

        let edit = self.editor.edit.as_ref();
        let duplicate = mode.names()
            && !clean.is_empty()
            && self.list.iter().any(|c| {
                c.name.to_lowercase() == clean.to_lowercase()
                    && !(mode == Mode::Server && edit.is_some_and(|e| c.path == e.original.path))
            });
        let chosen = self.editor.cut.is_some();
        let audio_changed = edit
            .zip(self.editor.cut.as_ref())
            .is_some_and(|(e, c)| e.audio_changed(c));
        let replacing = mode == Mode::Server && audio_changed;
        let confirm = replacing && edit.is_some_and(|e| e.confirm);
        let unchanged = mode.replaces()
            && !audio_changed
            && edit.zip(self.editor.cut.as_ref()).is_some_and(|(e, c)| {
                clean == e.original.name && c.level == (e.original.level * 100.).round() as u32
            });
        let blocked = mode == Mode::Builtin && audio_changed;
        let permission = scope.manage || mode == Mode::Local;
        let message = if !permission {
            "Manage Soundboard permission required."
        } else if !self.editor.note.is_empty() {
            self.editor.note.as_str()
        } else if duplicate {
            "That name is taken. Choose another."
        } else if blocked {
            "Choose New copy or This device to trim a built-in sound."
        } else if chosen && clean.is_empty() {
            "Give this sound a name."
        } else if confirm {
            "Replace the shared audio for everyone? This can’t be undone."
        } else if mode == Mode::Local {
            "Only your playback changes. Reset restores the original."
        } else if mode == Mode::Copy {
            "Saves a new sound and keeps the original."
        } else if mode == Mode::Builtin {
            "Changes the volume of this built-in sound for everyone."
        } else if replacing {
            "Changes the shared recording. New copy keeps the original."
        } else if mode == Mode::Server {
            "Changes apply to everyone on this server."
        } else if chosen {
            "Only the selection will be uploaded."
        } else {
            "Only upload sounds you have permission to share."
        };
        ui.label(R::new(message).size(13.).color(
            if confirm || blocked || duplicate || !self.editor.note.is_empty() {
                p.danger
            } else {
                p.secondary
            },
        ));
        ui.add_space(6.);
        let permit = permission
            && !busy
            && !reading
            && chosen
            && !duplicate
            && !blocked
            && !unchanged
            && !clean.is_empty();
        ui.horizontal(|ui| {
            if chosen || edit.is_some() {
                discard = w::hand(ui.add_enabled(
                    !busy,
                    eg::Button::new(if edit.is_some() { "Cancel" } else { "Discard" }),
                ))
                .clicked();
            } else {
                ui.label(R::new(format!("Server limit  ·  {kb} KiB")).color(p.muted));
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                let (label, icon) = match mode {
                    Mode::Add => (if compact { "Upload" } else { "Upload sound" }, i::UPLOAD),
                    Mode::Copy => ("Save copy", i::COPY),
                    Mode::Local => (if compact { "Save" } else { "Save locally" }, i::CHECK),
                    _ if confirm => ("Replace", i::CHECK),
                    _ => (if compact { "Save" } else { "Save changes" }, i::CHECK),
                };
                publish = ui
                    .add_enabled_ui(permit, |ui| {
                        w::labeled(
                            ui,
                            p,
                            icon,
                            label,
                            permit,
                            if compact { 118. } else { 154. },
                            36.,
                        )
                    })
                    .inner
                    .clicked();
                if chosen {
                    listen = ui
                        .add_enabled_ui(!busy && !reading, |ui| {
                            let (g, label) = if playing.is_some() {
                                (i::SQUARE_STOP, "Stop")
                            } else {
                                (
                                    i::HEADPHONES,
                                    if compact {
                                        "Preview"
                                    } else {
                                        "Private preview"
                                    },
                                )
                            };
                            w::labeled(
                                ui,
                                p,
                                g,
                                label,
                                false,
                                if compact { 102. } else { 162. },
                                36.,
                            )
                            .on_hover_text("Only you can hear this")
                        })
                        .inner
                        .clicked();
                }
            });
        });
        if (stop || pick || discard || publish || listen) && playing.is_some() {
            self.stop(scope.call);
        }
        if discard {
            if self.editor.editing() {
                self.leave_edit();
            } else {
                self.editor.cut = None;
                self.editor.note.clear();
            }
            return;
        }
        if pick {
            self.editor.pick(ui.ctx());
            return;
        }
        if !publish && (!listen || playing.is_some()) {
            return;
        }
        if publish && mode == Mode::Local {
            self.save_personal();
            return;
        }
        if publish && replacing && !confirm {
            if let Some(e) = &mut self.editor.edit {
                e.confirm = true;
            }
            return;
        }
        let Some(cut) = &self.editor.cut else { return };
        let level = cut.level;
        // A rename or volume update must never transcode or truncate a file.
        let encode = mode != Mode::Local && (!mode.replaces() || audio_changed);
        let wave = if encode {
            match upload::wave(cut.samples(), cut.divisor) {
                Ok(w) => Some(w),
                Err(e) => {
                    self.editor.note = e;
                    return;
                }
            }
        } else {
            None
        };
        if publish {
            let change = if mode.replaces() {
                let Some(edit) = self.editor.edit.as_ref() else {
                    return;
                };
                Change::Edit {
                    original: edit.original.clone(),
                    name: clean,
                    wav: wave,
                    level,
                    limit: kb,
                }
            } else {
                let Some(wav) = wave else { return };
                Change::Add {
                    name: clean,
                    wav,
                    level,
                    limit: kb,
                }
            };
            self.editor.send(change, scope, ui.ctx());
        } else {
            let gain = level as f32 * self.prefs.level as f32 * 0.0001;
            let multiplier = if mode == Mode::Local {
                self.editor.edit.as_ref().map_or(1., |e| e.original.level)
            } else {
                1.
            };
            let gain = gain * multiplier;
            if gain == 0. {
                self.editor.note = "Raise the volume to hear a preview.".into();
                return;
            }
            let data = if let Some(w) = wave {
                match decode(w, "preview.wav") {
                    Ok(d) => ClipAudio::new(Arc::new(d), gain),
                    Err(e) => {
                        self.editor.note = e.message().into();
                        return;
                    }
                }
            } else {
                let range = cut.start as usize * 48..cut.end as usize * 48;
                let Some(clip) = ClipAudio::new(cut.samples.clone(), gain).select(range, false)
                else {
                    self.editor.note = "Select a longer clip to preview.".into();
                    return;
                };
                clip
            };
            match self.listen(scope.call, scope.output, data) {
                Ok(()) => {
                    self.editor.note.clear();
                    self.editor.audition = Some(Instant::now());
                }
                Err(e) => self.editor.note = e,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn waveform_follows_zoom_and_resize_but_not_the_selection() {
        let samples = (0..48 * 1200).map(|i| (i / 48 % 53) as f32 / 52.).collect();
        let mut cut = Cut::new("clip.wav".into(), "Clip".into(), samples, 512).unwrap();
        let full = cut.visible_bars(197).to_vec();
        cut.adjust(Handle::Start, 930, 1000);
        cut.level = 22;
        assert_eq!(cut.visible_bars(197), full);
        cut.zoom();
        let (from, to) = cut.window;
        assert!(from > 0);
        for count in [197, 540, 1, 197] {
            let span = (to - from) as usize;
            let expected = (0..count)
                .map(|i| {
                    let a = from as usize + span * i / count;
                    let b = from as usize + span * (i + 1) / count;
                    cut.peaks[a..b.max(a + 1)]
                        .iter()
                        .copied()
                        .fold(0., f32::max)
                })
                .collect::<Vec<_>>();
            assert_eq!(cut.visible_bars(count), expected);
        }
        cut.zoom();
        assert_eq!(cut.visible_bars(197), full);
    }
    #[test]
    fn personal_edit_saves_from_the_narrow_panel_without_a_server_or_upload() {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let p = Palette::default();
        p.apply(&ctx);
        let mut app = App::default();
        let path = "/uploads/test.ogg".to_owned();
        let pcm = decode(
            include_bytes!("../../tests/sound/note.ogg").to_vec(),
            "note.ogg",
        )
        .unwrap();
        app.board.list.push(Clip {
            path: path.clone(),
            name: "Note".into(),
            level: 0.75,
        });
        app.board.cache.insert(
            path.clone(),
            Sample::Ready(Audio {
                samples: Arc::new(pcm),
                peaks: [1.; 13],
                clipped: false,
            }),
        );
        app.board.open_list();
        app.board.edit_sound(
            0,
            &Scope {
                host: "",
                token: "",
                call: None,
                output: "",
                mic: None,
                manage: false,
                allowed: false,
            },
            &ctx,
        );
        let start = Instant::now();
        while app.board.editor.choosing.is_some() {
            app.board.editor.poll(&ctx);
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::yield_now();
        }
        assert!(app.board.editor.personal());
        let cut = app.board.editor.cut.as_mut().unwrap();
        cut.adjust(Handle::Start, 35, 30_000);
        cut.adjust(Handle::End, 120, 30_000);
        cut.level = 44;
        let mut frame = |events| {
            ctx.run_ui(
                eg::RawInput {
                    screen_rect: Some(eg::Rect::from_min_size(
                        eg::Pos2::ZERO,
                        eg::vec2(520., 480.),
                    )),
                    events,
                    ..Default::default()
                },
                |root| app.show_board(root.ctx(), p),
            )
        };
        for _ in 0..6 {
            frame(vec![]);
        }
        let visible = frame(vec![])
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                eg::Shape::Text(t) if s.clip_rect.contains(t.pos + t.galley.size() * 0.5) => {
                    Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                }
                _ => None,
            })
            .collect::<HashMap<_, _>>();
        for name in ["Start", "End", "My volume", "Preview", "Save"] {
            assert!(visible.contains_key(name), "Missing {name}");
        }
        assert!(!visible.contains_key("Server"));
        let pos = visible["Save"];
        for pressed in [true, false] {
            frame(vec![
                eg::Event::PointerMoved(pos),
                eg::Event::PointerButton {
                    pos,
                    button: eg::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]);
        }
        assert!(app.board.tab == Tab::Library);
        assert!(!app.board.busy() && !app.board.editor.editing());
        assert_eq!(
            app.board.prefs.edits[&path],
            Adjustment {
                start_ms: 35,
                end_ms: 120,
                level: 44
            }
        );
        assert_eq!(app.board.pcm(0).unwrap().len(), 85 * 48);
        assert_eq!(app.board.list[0].level, 0.75);
    }

    #[test]
    fn handles_move_within_the_recording_and_only_export_the_selection() {
        let mut data = vec![-0.7; 48 * 10000];
        data[48 * 2100..48 * 3200].fill(0.31);
        let mut c = Cut::new("take.wav".into(), "Clip".into(), data, 1024).unwrap();
        c.adjust(Handle::Start, 2100, 5000);
        c.adjust(Handle::End, 3200, 5000);
        assert_eq!(c.length(), 1100);
        let wav = upload::wave(c.samples(), 1).unwrap();
        let pcm = decode(wav, "selection.wav").unwrap();
        assert!(pcm.iter().all(|&x| x >= 0.));
        assert_eq!(pcm.len(), 1100 * 48);
        c.adjust(Handle::Move { offset: 0 }, 9999, 5000);
        assert_eq!((c.start, c.end), (8900, 10000));
        c.adjust(Handle::Start, 12, 1500);
        assert_eq!(c.start, 8500);
        c.adjust(Handle::End, 10, 1500);
        assert_eq!(c.length(), MIN_MS);
        c.adjust(Handle::Move { offset: 45 }, 0, 1500);
        assert_eq!((c.start, c.end), (0, MIN_MS));
        c.zoom();
        assert_eq!(c.window.0, 0);
        assert!(c.window.1 < c.duration);
        c.zoom();
        assert_eq!(c.window, (0, c.duration));
    }
}
