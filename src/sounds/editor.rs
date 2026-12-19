//! Non-destructive trimming. Selection points are integer milliseconds at
//! 48 kHz so dragging, typing times, audition and export share the same cut.
use super::{
    upload::{self, Change, Receipt},
    *,
};
use std::path::Path;
const MIN_MS: u32 = 50;

#[derive(Clone, Copy)]
enum Handle {
    Start,
    End,
    Move { offset: i64 },
}
struct Cut {
    name: String,
    source: String,
    samples: Vec<f32>,
    peaks: Vec<f32>,
    duration: u32,
    start: u32,
    end: u32,
    window: (u32, u32),
    drag: Option<Handle>,
    level: u32,
    divisor: u32,
}
impl Cut {
    fn open(path: &Path, limit: u32) -> Result<Self, String> {
        let bytes = crate::files::read(path)?;
        let source = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let samples = decode_limit(bytes, &source, 300)
            .map_err(|_| "Choose a supported audio file up to five minutes long.")?;
        let name = upload::clean_name(&path.file_stem().unwrap_or_default().to_string_lossy());
        Self::new(source, name, samples, limit)
    }
    fn new(source: String, name: String, samples: Vec<f32>, limit: u32) -> Result<Self, String> {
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
        for n in 0..bars {
            let px = eg::lerp(range.x_range(), (n as f32 + 0.5) / bars as f32);
            let first = from as usize + (to - from) as usize * n / bars;
            let end = (from as usize + (to - from) as usize * (n + 1) / bars).max(first + 1);
            let v = self.peaks[first..end].iter().copied().fold(0., f32::max);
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
        pick: &mut bool,
    ) -> bool {
        let before = (self.start, self.end, self.level, self.divisor);
        let compact = ui.available_width() < 540.;
        ui.horizontal_wrapped(|ui| {
            ui.label(bold("Sound name", 14.));
            ui.add(
                eg::TextEdit::singleline(&mut self.name)
                    .char_limit(30)
                    .margin(8)
                    .desired_width(if compact {
                        (ui.available_width() - 128.).clamp(98., 185.)
                    } else {
                        266.
                    })
                    .hint_text("Name this sound"),
            );
            if short {
                *pick = w::hand(ui.button("Change file")).clicked();
            } else if !compact {
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    ui.add(
                        eg::Label::new(R::new(&self.source).size(12.).color(p.muted)).truncate(),
                    )
                    .on_hover_text(&self.source);
                });
            }
        });
        let max = upload::max_ms(kb, 3);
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
            if self.duration > self.length()
                && w::hand(ui.button(if full {
                    "Zoom to cut"
                } else {
                    "Full recording"
                }))
                .clicked()
            {
                self.zoom();
            }
            if w::hand(ui.button("Reset")).clicked() {
                self.start = 0;
                self.end = self.duration.min(max).min(5000);
                self.window = (0, self.duration);
            }
        });
        if !short {
            ui.add_space(4.);
        }
        self.divisor = upload::best_rate(self.length(), kb);
        w::dim(p)
            .inner_margin(if short { 4 } else { 13 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(w::glyph(i::VOLUME_2, 17., p.secondary));
                    ui.label("Clip volume");
                    ui.spacing_mut().slider_width = (ui.available_width() - 90.).clamp(105., 228.);
                    ui.add(eg::Slider::new(&mut self.level, 1..=100).suffix("%"));
                    if !compact {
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
        before != (self.start, self.end, self.level, self.divisor)
    }
}

pub(super) struct Scope<'a> {
    pub host: &'a str,
    pub token: &'a str,
    pub output: &'a str,
    pub call: Option<&'a Voice>,
    pub allowed: bool,
    pub manage: bool,
}
type Choose = Receiver<Result<Option<Cut>, String>>;
#[derive(Default)]
pub(super) struct Editor {
    pub limit: Option<u32>,
    cut: Option<Cut>,
    choosing: Option<Choose>,
    pending: Option<Receiver<Result<Receipt, String>>>,
    uploading: bool,
    pub show_after_refresh: Option<Receipt>,
    pub note: String,
    pub audition: Option<Instant>,
    tune: Option<(String, u32)>,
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
        self.note.clear();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let file = rfd::FileDialog::new()
                .set_title("Choose soundboard audio")
                .add_filter("Audio", &["mp3", "wav", "ogg", "flac", "m4a", "aac"])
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
        self.uploading = matches!(request, Change::Add { .. });
        let host = scope.host.to_owned();
        let token = scope.token.to_owned();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(request.send(&host, &token));
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self, ctx: &eg::Context) -> Option<Result<Receipt, String>> {
        if let Some(rx) = &self.choosing {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(150));
                    return None;
                }
                Ok(Ok(Some(cut))) => self.cut = Some(cut),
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
        let uploaded = std::mem::take(&mut self.uploading);
        if result.is_ok() {
            if uploaded {
                self.cut = None;
            }
            self.note.clear();
            self.tune = None;
        }
        Some(result)
    }
}
impl Board {
    pub(super) fn volume_bar(&mut self, ui: &mut eg::Ui, p: Palette, scope: &Scope<'_>) {
        if !scope.manage {
            return;
        }
        let Some(id) = self.selected else { return };
        let Some(clip) = self.list.get(id) else {
            return;
        };
        let initial = (clip.level * 100.).round() as u32;
        if self
            .editor
            .tune
            .as_ref()
            .is_none_or(|(path, _)| path != &clip.path)
        {
            self.editor.tune = Some((clip.path.clone(), initial));
        }
        let mut level = self.editor.tune.as_ref().unwrap().1;
        let mut preview = false;
        let mut save = false;
        let ready = self.audio(id).is_some();
        let busy = self.busy();
        let compact = ui.available_width() < 500.;
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    bold(
                        if compact {
                            "Clip volume"
                        } else {
                            "Server clip volume"
                        },
                        13.,
                    )
                    .color(p.secondary),
                )
                .on_hover_text("Save this sound’s level for everyone on the server.");
                ui.spacing_mut().slider_width = (ui.available_width() - 217.).clamp(66., 230.);
                ui.add(eg::Slider::new(&mut level, 0..=100).suffix("%"));
                preview = ui
                    .add_enabled_ui(ready && level > 0, |ui| {
                        w::tool(ui, p, i::HEADPHONES, "Test this level privately", false)
                    })
                    .inner
                    .clicked();
                save = w::hand(ui.add_enabled(
                    level != initial,
                    eg::Button::new(if compact { "Save" } else { "Save for everyone" }),
                ))
                .on_hover_text("Change this sound’s volume on the server.")
                .clicked();
                if level != initial && w::tool(ui, p, i::ROTATE_CCW, "Reset level", false).clicked()
                {
                    level = initial;
                }
            });
        });
        self.editor.tune = Some((clip.path.clone(), level));
        if save {
            self.editor.send(
                Change::Level {
                    name: clip.name.clone(),
                    path: clip.path.clone(),
                    level,
                },
                scope,
                ui.ctx(),
            );
            self.hint = "Saving clip volume…".into();
        } else if preview {
            if let Some(audio) = self.audio(id) {
                let data = audio
                    .samples
                    .iter()
                    .map(|x| x * level as f32 * self.prefs.level as f32 * 0.0001)
                    .collect();
                let length = audio.duration();
                match self.listen(scope.call, scope.output, data) {
                    Ok(()) => {
                        self.hint.clear();
                        self.playback = Some((id, Instant::now(), length, true));
                    }
                    Err(e) => self.hint = e,
                }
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
        let width = ui.available_width();
        let busy = self.busy();
        let reading = self.editor.choosing.is_some();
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
        eg::ScrollArea::vertical().auto_shrink([false,false]).max_height(height).id_salt("clip-editor").show(ui,|ui|{
            ui.set_width(width-12.);
            if short { ui.spacing_mut().item_spacing.y=4.; }
            ui.add_enabled_ui(!busy&&!reading,|ui|{
                if self.editor.cut.is_none(){
                    if !short {ui.add_space((height*0.13).min(62.));}
                    w::dim(p).show(ui,|ui|{
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui|{
                            ui.add_space(12.);
                            ui.label(w::glyph(i::AUDIO_LINES,32.,p.accent));
                            ui.label(bold("Add a sound",20.));
                            ui.label(R::new("Trim your recording and hear a private preview before uploading.").color(p.secondary));
                            ui.add_space(8.);
                            pick=w::labeled(ui,p,i::FOLDER_OPEN,"Choose audio",true,164.,38.).clicked();
                            ui.label(R::new("MP3, WAV, FLAC, AAC or Ogg Vorbis  ·  Up to 5 minutes and 32 MiB").size(12.).color(p.muted));
                            ui.add_space(10.);
                        });
                    });
                }else if let Some(cut)=self.editor.cut.as_mut(){
                    if !short {ui.horizontal(|ui|{
                        ui.label(bold("Trim recording",16.));
                        ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|{
                            pick=w::hand(ui.button("Change file")).clicked();
                            if !compact {ui.label(R::new("Drag the ends to trim, or move the selection.").size(13.).color(p.muted));}
                        });
                    });
                    ui.add_space(3.);}
                    stop=cut.controls(ui,p,kb,playing,short,&mut pick) && playing.is_some();
                    clean=upload::clean_name(&cut.name);
                    if clean!=cut.name {
                        ui.label(R::new(format!("Server name  ·  {clean}")).size(12.).color(p.secondary));
                    }
                }
            });
            if !short {ui.add_space(5.);}
            if self.editor.limit.is_none(){ui.colored_label(p.muted,"Using Haven’s default size limit. This server may have a different limit.");}
            if busy||reading{
                ui.horizontal(|ui|{ ui.spinner();ui.label(if reading {"Reading audio…"}else{"Saving to Haven…"}); });
            }
        });
        ui.add_space(6.);
        ui.separator();
        let duplicate = !clean.is_empty()
            && self
                .list
                .iter()
                .any(|c| c.name.to_lowercase() == clean.to_lowercase());
        let chosen = self.editor.cut.is_some();
        let message = if !scope.manage {
            "Manage Soundboard permission required."
        } else if !self.editor.note.is_empty() {
            self.editor.note.as_str()
        } else if duplicate {
            "That name is taken. Choose a different one."
        } else if chosen && clean.is_empty() {
            "Give this sound a name before uploading."
        } else if chosen {
            "Only the selection will be shared with this server."
        } else {
            "Choose a file you have permission to share."
        };
        ui.label(
            R::new(message)
                .color(if duplicate || !self.editor.note.is_empty() {
                    p.danger
                } else {
                    p.secondary
                })
                .size(13.),
        );
        ui.add_space(7.);
        ui.horizontal(|ui| {
            if chosen {
                discard = w::hand(ui.add_enabled(!busy && !reading, eg::Button::new("Discard")))
                    .clicked();
            } else {
                ui.label(R::new(format!("Server limit  ·  {kb} KiB")).color(p.muted));
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                let okay =
                    scope.manage && !busy && !reading && chosen && !duplicate && !clean.is_empty();
                publish = ui
                    .add_enabled_ui(okay, |ui| {
                        w::labeled(
                            ui,
                            p,
                            i::UPLOAD,
                            if compact { "Upload" } else { "Upload sound" },
                            okay,
                            if compact { 108. } else { 148. },
                            36.,
                        )
                    })
                    .inner
                    .clicked();
                if chosen {
                    listen = ui
                        .add_enabled_ui(!busy && !reading, |ui| {
                            let (glyph, label) = if playing.is_some() {
                                (i::SQUARE_STOP, "Stop")
                            } else {
                                (i::HEADPHONES, "Private preview")
                            };
                            if compact {
                                w::labeled(
                                    ui,
                                    p,
                                    glyph,
                                    if playing.is_some() { "Stop" } else { "Preview" },
                                    false,
                                    108.,
                                    36.,
                                )
                                .on_hover_text(label)
                            } else {
                                w::labeled(ui, p, glyph, label, false, 162., 36.)
                            }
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
            self.editor.cut = None;
            self.editor.note.clear();
            return;
        }
        if pick {
            self.editor.pick(ui.ctx());
            return;
        }
        if !publish && (!listen || playing.is_some()) {
            return;
        }
        let Some(cut) = &self.editor.cut else { return };
        let level = cut.level;
        let wave = match upload::wave(cut.samples(), cut.divisor) {
            Ok(w) => w,
            Err(e) => {
                self.editor.note = e;
                return;
            }
        };
        if publish {
            self.editor.send(
                Change::Add {
                    name: clean,
                    wav: wave,
                    level,
                    limit: kb,
                },
                scope,
                ui.ctx(),
            );
        } else {
            let preview = decode(wave, "preview.wav")
                .map_err(|_| "Unable to play selection.".to_string())
                .and_then(|mut pcm| {
                    for x in &mut pcm {
                        *x *= level as f32 * 0.01;
                    }
                    self.listen(scope.call, scope.output, pcm)
                });
            match preview {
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
