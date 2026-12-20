//! Explicit system picker → one frame in memory → existing image editor.
//! No attachment exists until Apply. The draft owns and cancels the job.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Capture {
    result: ResultRx<Option<render::Loaded>>,
    cancelled: Arc<AtomicBool>,
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}
impl App {
    pub(crate) fn can_screenshot(&self) -> bool {
        self.connected
            && self.retry.is_none()
            && !self.prefs.streamer
            && self.can_post()
            && self.can_upload()
            && self.note.is_none()
            && !self.files.busy()
            && self.files.pending.is_none()
            && !self
                .call
                .as_ref()
                .is_some_and(|c| c.screen.live() || c.screen.choosing() || c.screen.requesting())
    }
    pub(crate) fn begin_screenshot(&mut self, ctx: &eg::Context) {
        if self.files.picture.open() || self.prefs.streamer {
            return;
        }
        if !self.can_screenshot() {
            self.status =
                if self.files.pending.is_some() {
                    "Remove the current attachment before taking a screenshot."
                } else if self.call.as_ref().is_some_and(|c| {
                    c.screen.live() || c.screen.choosing() || c.screen.requesting()
                }) {
                    "Finish screen sharing before taking a screenshot."
                } else {
                    "Finish your current task and choose a chat that allows uploads."
                }
                .into();
            return;
        }
        let parent = self.window_handle;
        let ctx = ctx.clone();
        let (tx, result) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let run = std::thread::Builder::new()
            .name("Haven screenshot".into())
            .stack_size(6 * 1024 * 1024)
            .spawn(move || {
                let load = || {
                    let Some(pixels) = crate::voice::screen::screenshot(parent, &stop)? else {
                        return Ok(None);
                    };
                    if stop.load(Ordering::Acquire) {
                        return Ok(None);
                    }
                    render::prepare(pixels, None).map(Some)
                };
                let shot = std::panic::catch_unwind(std::panic::AssertUnwindSafe(load))
                    .unwrap_or(Err("Couldn’t capture that source."));
                if tx.send(shot).is_ok() {
                    ctx.request_repaint();
                }
            });
        if run.is_err() {
            self.status = "Couldn’t start the screenshot picker.".into();
            return;
        }
        self.status.clear();
        self.files.picture = Workspace {
            capture: Some(Capture { result, cancelled }),
            ..Workspace::default()
        };
    }
    pub(super) fn poll_screenshot(&mut self, ctx: &eg::Context, p: Palette) {
        let state = &mut self.files.picture;
        let Some(job) = &state.capture else {
            return;
        };
        let result = match job.result.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => {
                let mut close = false;
                let modal = eg::Modal::new(eg::Id::new("screenshot-picker"))
                    .frame(w::panel(p))
                    .show(ctx, |ui| {
                        ui.set_width((ctx.content_rect().width() - 80.).clamp(260., 344.));
                        ui.horizontal(|ui| {
                            ui.label(w::glyph(i::MONITOR, 21., p.accent));
                            ui.label(bold("Take screenshot", 17.));
                            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                                close = w::tool(ui, p, i::X, "Cancel screenshot", false).clicked();
                            });
                        });
                        let label = concat!(
                            "Choose a window or screen in the system picker. ",
                            "You can crop and cover details before attaching it."
                        );
                        ui.label(R::new(label).color(p.secondary));
                    });
                if close || modal.should_close() {
                    *state = Workspace::default();
                }
                return;
            }
            Err(_) => Err("The screenshot picker closed unexpectedly."),
        };
        *state = Workspace::default();
        match result {
            Ok(Some(data)) => {
                state.editor = Some(Editor::new(data.pixels.dimensions()));
                state.ready = Some(Original {
                    pixels: data.pixels,
                    size: data.size,
                    texture: ctx.load_texture(
                        "screenshot-preview",
                        data.thumbnail,
                        eg::TextureOptions::LINEAR,
                    ),
                });
                ctx.send_viewport_cmd(eg::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(eg::ViewportCommand::Focus);
            }
            Ok(None) => self.nav.composer_focus = true,
            Err(reason) => self.status = reason.into(),
        }
        ctx.request_repaint();
    }
}
#[cfg(test)]
pub(super) fn fixture(app: &mut App) -> Arc<AtomicBool> {
    let (tx, result) = mpsc::channel();
    let cancelled = Arc::new(AtomicBool::new(false));
    app.files.picture.capture = Some(Capture {
        result,
        cancelled: cancelled.clone(),
    });
    let frame = image::RgbaImage::from_pixel(480, 220, image::Rgba([40, 50, 80, 255]));
    tx.send(render::prepare(frame, None).map(Some)).unwrap();
    cancelled
}
