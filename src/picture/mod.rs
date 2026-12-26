//! The draft owns every image job. Changing channels, cancelling or removing
//! the attachment drops its receiver. Only Send can start a network transfer.
mod canvas;
pub(crate) mod render;
mod screenshot;
mod ui;

use crate::{
    eg,
    files::Pending,
    icons as i,
    theme::{bold, Palette},
    widgets as w, App, R,
};
use render::{Edits, Size};
use std::{
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
    time::Duration,
};
type ResultRx<T> = Receiver<Result<T, &'static str>>;

#[derive(Default)]
pub struct Workspace {
    capture: Option<screenshot::Capture>,
    source: Option<Pending>,
    pending: Option<ResultRx<render::Loaded>>,
    ready: Option<Original>,
    problem: Option<&'static str>,
    editor: Option<Editor>,
}

struct Original {
    pixels: Arc<image::RgbaImage>,
    // A screen frame has dimensions but no encoded file until Apply.
    size: Option<usize>,
    texture: eg::TextureHandle,
}
impl Original {
    fn description(&self) -> String {
        let (w, h) = self.pixels.dimensions();
        match self.size {
            Some(bytes) => format!("{w} × {h}  ·  {}", bytes_label(bytes)),
            None => format!("{w} × {h}"),
        }
    }
}
fn bytes_label(n: usize) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MiB", n as f64 / 1_048_576.)
    } else {
        format!("{} KiB", n.div_ceil(1024))
    }
}
impl Workspace {
    pub fn open(&self) -> bool {
        self.editor.is_some() || self.capture.is_some()
    }
    fn inspect(&mut self, ctx: &eg::Context, file: &Pending) {
        if !self.source.as_ref().is_some_and(|v| v.same_source(file)) {
            *self = Self {
                source: Some(file.clone()),
                ..Default::default()
            };
            if !file.editable() {
                return;
            }
            let (tx, rx) = mpsc::channel();
            let file = file.clone();
            let ctx = ctx.clone();
            self.pending = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(render::load(&file));
                ctx.request_repaint();
            });
        }
        let Some(work) = self.pending.as_ref() else {
            return;
        };
        let result = match work.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return,
            Err(_) => Err("Couldn’t prepare the preview."),
        };
        self.pending = None;
        match result {
            Ok(data) => {
                self.ready = Some(Original {
                    pixels: data.pixels,
                    size: data.size,
                    texture: ctx.load_texture(
                        "local-draft-image",
                        data.thumbnail,
                        eg::TextureOptions::LINEAR,
                    ),
                });
            }
            Err(problem) => self.problem = Some(problem),
        }
    }
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    #[default]
    Crop,
    Cover,
    Arrow,
}
struct Editor {
    edits: Edits,
    history: Vec<Edits>,
    future: Vec<Edits>,
    drag: Option<canvas::Gesture>,
    tool: Tool,
    saving: Option<ResultRx<Pending>>,
    error: Option<&'static str>,
}
impl Editor {
    fn new(size: Size) -> Self {
        Self {
            edits: Edits::new(size),
            history: vec![],
            future: vec![],
            drag: None,
            tool: Tool::Crop,
            saving: None,
            error: None,
        }
    }
    fn commit(&mut self, next: Edits) {
        if next != self.edits {
            if self.history.len() >= 64 {
                self.history.remove(0);
            }
            self.history.push(std::mem::replace(&mut self.edits, next));
            self.future.clear();
            self.error = None;
        }
        self.drag = None;
    }
    fn undo(&mut self, redo: bool) {
        self.drag = None;
        let (from, to) = if redo {
            (&mut self.future, &mut self.history)
        } else {
            (&mut self.history, &mut self.future)
        };
        if let Some(other) = from.pop() {
            to.push(std::mem::replace(&mut self.edits, other));
            self.error = None;
        }
    }
    fn save(&mut self, source: &Original, ctx: &eg::Context) {
        let edits = self.edits.clone();
        let pixels = source.pixels.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.saving = Some(rx);
        self.error = None;
        std::thread::spawn(move || {
            let _ = tx.send(render::export(&pixels, &edits));
            ctx.request_repaint();
        });
    }
    fn poll(&mut self) -> Option<Pending> {
        let result = match self.saving.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(_) => Err("Couldn’t finish this image."),
        };
        self.saving = None;
        match result {
            Ok(file) => Some(file),
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }
}

impl App {
    pub fn attachment_bar(&mut self, ui: &mut eg::Ui, p: Palette) {
        if self.files.picture.open() && self.files.picture.source.is_none() {
            return;
        }
        let Some(file) = &self.files.pending else {
            self.files.picture = Default::default();
            return;
        };
        if matches!(file, Pending::Note(_)) {
            self.pending_note(ui, p);
            return;
        }
        let direct = crate::flag(&self.active, "is_dm");
        self.files
            .select_attachment(ui, p, direct, self.access_rights.has("manage_tags"));
        let Some(file) = self
            .files
            .pending
            .as_ref()
            .map(|f| f.at(self.files.selected))
        else {
            return;
        };
        let state = &mut self.files.picture;
        state.inspect(ui.ctx(), file);
        let mut remove = false;
        w::dim(p).inner_margin(7).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let mut edit = false;
                let width = if state.ready.is_some() { 92. } else { 0. };
                if let Some(source) = &state.ready {
                    let (frame, response) =
                        ui.allocate_exact_size(eg::vec2(58., 42.), eg::Sense::click());
                    let extent = source.texture.size_vec2();
                    let frame = eg::Rect::from_center_size(
                        frame.center(),
                        extent * (frame.width() / extent.x).min(frame.height() / extent.y),
                    );
                    let uv = eg::Rect::from_min_max(eg::Pos2::ZERO, eg::pos2(1., 1.));
                    ui.painter().add(
                        eg::epaint::RectShape::filled(frame, 5, eg::Color32::WHITE)
                            .with_texture(source.texture.id(), uv),
                    );
                    edit = w::hand(response).on_hover_text("Edit image").clicked();
                } else if state.pending.is_some() {
                    ui.add(eg::Spinner::new().size(20.));
                } else {
                    ui.label(w::glyph(i::PAPERCLIP, 18., p.secondary));
                }
                let available = (ui.available_width() - width - 42.).max(28.);
                ui.allocate_ui_with_layout(
                    eg::vec2(available, 32.),
                    eg::Layout::top_down(eg::Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 1.;
                        let title = file.name();
                        ui.add(eg::Label::new(bold(&title, 14.)).truncate())
                            .on_hover_text(title);
                        if let Some(ready) = &state.ready {
                            let data = ready.description();
                            let label =
                                if matches!(file, Pending::Edited { .. }) && available > 225. {
                                    format!("Edited copy  ·  {data}")
                                } else {
                                    data.clone()
                                };
                            ui.add(
                                eg::Label::new(R::new(label).color(p.secondary).size(12.))
                                    .truncate(),
                            )
                            .on_hover_text(data);
                        } else if let Some(reason) = state.problem {
                            ui.add(
                                eg::Label::new(R::new(reason).color(p.muted).size(12.)).truncate(),
                            )
                            .on_hover_text(reason);
                        }
                    },
                );
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    remove = w::tool(ui, p, i::X, "Remove attachment", false).clicked();
                    if let Some(ready) = &state.ready {
                        if w::labeled(ui, p, i::PENCIL, "Edit", false, 76., 32.)
                            .on_hover_text("Edit before sending")
                            .clicked()
                            || edit
                        {
                            state.editor = Some(Editor::new(ready.pixels.dimensions()));
                        }
                    }
                });
            });
        });
        if remove {
            self.files.remove_selected();
        }
    }

    pub fn picture_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        if !self.files.picture.open() {
            return;
        }
        let screenshot = self.files.picture.source.is_none();
        if screenshot {
            if !self.can_screenshot() {
                self.files.picture = Workspace::default();
                return;
            }
            if self.files.picture.capture.is_some() {
                self.poll_screenshot(ctx, p);
                return;
            }
        }
        if !self.can_post()
            || !screenshot
                && !self
                    .files
                    .pending
                    .as_ref()
                    .zip(self.files.picture.source.as_ref())
                    .is_some_and(|(a, b)| a.at(self.files.selected).same_source(b))
        {
            self.files.picture = Default::default();
            return;
        }
        let state = &mut self.files.picture;
        let (Some(editor), Some(source)) = (&mut state.editor, &state.ready) else {
            return;
        };
        if editor.dialog(ctx, p, source) {
            if screenshot {
                *state = Workspace::default();
            } else {
                state.editor = None;
            }
            self.nav.composer_focus = true;
        } else if let Some(edited) = editor.poll() {
            if !screenshot {
                if let Some(file) = self.files.pending.as_mut() {
                    file.replace_at(self.files.selected, edited);
                }
            } else {
                self.files.pending = Some(edited);
            }
            *state = Workspace::default();
            self.nav.composer_focus = true;
        } else if editor.saving.is_some() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }
}

#[cfg(test)]
pub(crate) fn fixture() -> Pending {
    let mut original = image::RgbaImage::from_pixel(320, 240, image::Rgba([34, 142, 213, 255]));
    original.put_pixel(80, 85, image::Rgba([255, 10, 75, 255]));
    let mut changes = Edits::new(original.dimensions());
    changes.crop = render::Area::drag((44., 38.), (284., 198.));
    changes
        .covers
        .push(render::Area::drag((53., 63.), (190., 125.)));
    changes.turns = 1;
    render::export(&original, &changes).unwrap()
}
#[cfg(test)]
mod tests;
