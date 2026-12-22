//! The sign-in illustration also appears behind the game overlay preview.
//! Both surfaces share a single, on-demand texture in the active window.
use crate::eg;
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub(crate) struct Backdrop {
    image: Option<Arc<OnceLock<Option<eg::TextureHandle>>>>,
    used: bool,
}

impl Backdrop {
    pub fn texture(&mut self, ui: &eg::Ui, rect: eg::Rect) -> Option<&eg::TextureHandle> {
        if !ui.is_rect_visible(rect) {
            return None;
        }
        self.used = true;
        let image = self.image.get_or_insert_with(|| {
            let image = Arc::new(OnceLock::new());
            let output = image.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let texture = image::load_from_memory(include_bytes!("../../assets/harbor.webp"))
                    .ok()
                    .map(|img| {
                        let img = img.into_rgba8();
                        let size = [img.width() as usize, img.height() as usize];
                        ctx.load_texture(
                            "Harbor",
                            eg::ColorImage::from_rgba_unmultiplied(size, &img),
                            Default::default(),
                        )
                    });
                let _ = output.set(texture);
                ctx.request_repaint();
            });
            image
        });
        image.get()?.as_ref()
    }

    pub fn end_frame(&mut self) {
        // Keep an in-flight decode across rapid resize or tab changes. Its
        // completion wakes the window so even a now-hidden image is released.
        if !std::mem::take(&mut self.used) && self.image.as_ref().is_some_and(|i| i.get().is_some())
        {
            self.image = None;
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
        assert!(art.image.is_none());
        art.texture(ui, ui.clip_rect());
    });
    art.end_frame();
    let id = art.image.as_ref().unwrap().wait().as_ref().unwrap().id();
    let _ = ctx.run_ui(Default::default(), |ui| {
        assert_eq!(art.texture(ui, ui.clip_rect()).unwrap().id(), id);
    });
    art.end_frame();
    assert!(ctx.tex_manager().read().meta(id).is_some());
    art.end_frame();
    assert!(ctx.tex_manager().read().meta(id).is_none());
}
