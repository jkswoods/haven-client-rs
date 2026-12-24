//! The sign-in illustration also appears behind the game overlay preview.
//! Both surfaces share a single, on-demand texture in the active window.
use crate::eg;
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub(crate) struct Backdrop {
    image: Image,
    used: bool,
}

#[derive(Default)]
enum Image {
    #[default]
    Hidden,
    Loading(Arc<OnceLock<Option<eg::ImageData>>>),
    Ready(Option<eg::TextureHandle>),
}

impl Backdrop {
    #[cfg(feature = "preview-examples")]
    pub(crate) fn loading(&self) -> bool {
        matches!(self.image, Image::Loading(_))
    }

    pub fn texture(&mut self, ui: &eg::Ui, rect: eg::Rect) -> Option<&eg::TextureHandle> {
        if !ui.is_rect_visible(rect) {
            return None;
        }
        self.used = true;
        if matches!(self.image, Image::Hidden) {
            let image = Arc::new(OnceLock::new());
            let output = image.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let pixels = image::load_from_memory(include_bytes!("../../assets/harbor.webp"))
                    .ok()
                    .map(|img| {
                        let img = img.into_rgba8();
                        let size = [img.width() as usize, img.height() as usize];
                        eg::ColorImage::from_rgba_unmultiplied(size, &img).into()
                    });
                let _ = output.set(pixels);
                ctx.request_repaint();
            });
            self.image = Image::Loading(image);
            return None;
        }
        // Only a visible surface uploads the decoded pixels. The worker may
        // still be waking the window, but it never owns the texture handle.
        if let Image::Loading(image) = &self.image {
            let pixels = image.get()?.clone();
            self.image = Image::Ready(
                pixels.map(|img| ui.ctx().load_texture("Harbor", img, Default::default())),
            );
        }
        match &self.image {
            Image::Ready(texture) => texture.as_ref(),
            _ => None,
        }
    }

    pub fn end_frame(&mut self) {
        // Keep an in-flight decode across rapid resize or tab changes. Its
        // completion wakes the window so even a now-hidden image is released.
        if !std::mem::take(&mut self.used)
            && !matches!(&self.image, Image::Loading(i) if i.get().is_none())
        {
            self.image = Image::Hidden;
        }
    }
}

#[test]
fn only_visible_surfaces_hold_the_backdrop() {
    let ctx = eg::Context::default();
    let mut art = Backdrop::default();
    let _ = ctx.run_ui(Default::default(), |ui| {
        let hidden = eg::Rect::from_min_size(eg::pos2(-80., -80.), eg::Vec2::splat(30.));
        assert!(art.texture(ui, hidden).is_none());
        assert!(matches!(art.image, Image::Hidden));
        assert!(art.texture(ui, ui.clip_rect()).is_none());
    });
    art.end_frame();
    // Hold the producer's reference until after the last frame, exactly as
    // if the worker paused between publishing its result and returning.
    let Image::Loading(worker) = &art.image else {
        panic!("first visible frame should begin decoding")
    };
    let worker = worker.clone();
    assert!(worker.wait().is_some());
    let mut id = None;
    let _ = ctx.run_ui(Default::default(), |ui| {
        let rect = ui.clip_rect();
        id = Some(art.texture(ui, rect).unwrap().id());
        assert_eq!(Some(art.texture(ui, rect).unwrap().id()), id);
    });
    art.end_frame();
    let id = id.unwrap();
    assert!(ctx.tex_manager().read().meta(id).is_some());
    art.end_frame();
    assert!(ctx.tex_manager().read().meta(id).is_none());
    drop(worker);
}

#[test]
fn hidden_surface_keeps_pending_work_and_drops_completed_pixels() {
    let worker = Arc::new(OnceLock::new());
    let mut art = Backdrop {
        image: Image::Loading(worker.clone()),
        used: false,
    };
    art.end_frame();
    assert!(matches!(&art.image, Image::Loading(i) if Arc::ptr_eq(i, &worker)));

    let pixels = Arc::new(eg::ColorImage::filled([2, 2], eg::Color32::BLACK));
    let weak = Arc::downgrade(&pixels);
    assert!(worker.set(Some(pixels.into())).is_ok());
    drop(worker);
    assert!(weak.upgrade().is_some());
    art.end_frame();
    assert!(matches!(art.image, Image::Hidden));
    assert!(weak.upgrade().is_none());
}
