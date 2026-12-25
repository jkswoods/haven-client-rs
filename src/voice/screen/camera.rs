//! Camera preview and publication are deliberately separate. A camera
//! never carries audio, reuses a screen ID or starts from a server message.
mod devices;
use super::*;
use crate::{
    icons as i,
    theme::{bold, Palette},
    widgets as w,
};
use devices::{Device, Pick, Picker};

pub(super) struct Camera {
    pub active: watch::Sender<Option<Arc<Source>>>,
    pub local: Option<Arc<Source>>,
    texture: Option<eg::TextureHandle>,
    shown: Option<Arc<eg::ColorImage>>,
    opened: Instant,
    picker: Option<Picker>,
    label: String,
    hide_preview: bool,
    pub(super) announced: bool,
}
impl Camera {
    pub fn new(active: watch::Sender<Option<Arc<Source>>>) -> Self {
        Self {
            active,
            local: None,
            texture: None,
            shown: None,
            opened: Instant::now(),
            picker: None,
            label: String::new(),
            hide_preview: false,
            announced: false,
        }
    }
    fn clear_preview(&mut self) {
        self.shown = None;
        self.texture = None;
    }
}
impl Screens {
    pub(crate) fn has_camera(&self) -> bool {
        self.camera.local.is_some()
    }
    pub(crate) fn choosing_camera(&self) -> bool {
        self.camera.picker.is_some() || self.has_camera() && !self.camera.announced
    }
    pub(crate) fn can_choose_camera(&self) -> bool {
        self.has_streams
            && !self.has_camera()
            && self.camera.picker.is_none()
            && (self.local.is_none() || self.live())
            && self.configuring.is_none()
            && !self.audio.stop.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub(crate) fn choose_camera(&mut self, ctx: &eg::Context) {
        if !self.can_choose_camera() {
            return;
        }
        self.message = None;
        self.stage = super::Stage::Chat;
        self.camera.opened = Instant::now();
        self.camera.picker = Some(Picker::begin(ctx));
    }
    fn open_camera(&mut self, ctx: &eg::Context, device: Device) {
        self.camera.picker = None;
        if !self.can_choose_camera() {
            return;
        }
        match Source::camera(ctx.clone(), device.key) {
            Ok(source) => {
                self.camera.label = device.label;
                self.camera.hide_preview = self.live();
                self.camera.local = Some(source);
                self.camera.opened = Instant::now();
            }
            Err(e) => self.message = Some(e),
        }
    }
    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    pub(crate) fn synthetic_camera(&mut self) -> bool {
        if self.camera.local.is_none() {
            assert!(self.can_choose_camera());
            self.camera.opened = Instant::now();
            self.camera.hide_preview = self.live();
            self.camera.local = Some(Source::fixture("camera"));
        }
        self.publish_camera();
        self.camera.announced
    }
    fn publish_camera(&mut self) {
        if !self.choosing_camera()
            || !self.has_streams
            || self.local.is_some() && !self.live()
            || self.live() && !self.camera.hide_preview
            || self.configuring.is_some()
            || self.audio.stop.load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let Some(src) = self
            .camera
            .local
            .as_ref()
            .filter(|s| !s.closed() && s.preview().is_some())
            .cloned()
        else {
            return;
        };
        // Unlike screen-share-started, Haven does not ACK webcam-started.
        // Announce the stream ID before offering it on the existing peer.
        self.wire.send("webcam-started", json!({"streamId":src.id}));
        self.camera.announced = true;
        self.camera.label.clear();
        self.camera.clear_preview();
        src.publish(frame::Quality {
            kbps: Some(750),
            ..Default::default()
        });
        self.camera.active.send_replace(Some(src));
    }
    pub(crate) fn stop_camera(&mut self) {
        self.camera.picker = None;
        self.camera.label.clear();
        self.camera.hide_preview = false;
        if let Some(src) = self.camera.local.take() {
            src.close();
        }
        self.camera.clear_preview();
        if std::mem::take(&mut self.camera.announced) {
            self.camera.active.send_replace(None);
            self.wire.send("webcam-stopped", json!({}));
        }
    }
    pub(super) fn camera_tick(&mut self, foreground: bool) {
        if !foreground
            || !self.has_streams
            || self.audio.stop.load(std::sync::atomic::Ordering::Relaxed)
        {
            self.stop_camera();
            return;
        }
        if self.choosing_camera() && self.camera.opened.elapsed() > Duration::from_secs(90) {
            self.message = Some("Camera setup timed out. Start again when you’re ready.");
            self.stop_camera();
            return;
        }
        if let Some(src) = self.camera.local.as_ref().filter(|src| src.closed()) {
            self.message = Some(src.error().unwrap_or("Camera stopped."));
            self.stop_camera();
        }
    }
    pub(super) fn camera_strip(&mut self, ui: &mut eg::Ui, p: Palette, room: &str) {
        if !self.camera.announced {
            return;
        }
        ui.horizontal(|ui| {
            ui.label(w::glyph(i::VIDEO, 17., p.danger));
            let width = (ui.available_width() - 132.).max(48.);
            ui.add_sized(
                [width, 24.],
                eg::Label::new(bold(format!("Camera on · {room}"), 14.))
                    .truncate()
                    .halign(eg::Align::Min),
            )
            .on_hover_text(room);
            if w::hand(ui.button(bold("Stop camera", 14.).color(p.danger))).clicked() {
                self.stop_camera();
            }
        });
    }
    pub(super) fn camera_dialog(&mut self, ctx: &eg::Context, p: Palette, room: &str) {
        let sharing = self.live();
        if let Some(picker) = &mut self.camera.picker {
            match picker.show(ctx, p, room, sharing) {
                Pick::Open(device) => self.open_camera(ctx, device),
                Pick::Cancel => self.stop_camera(),
                Pick::Wait => {}
            }
            return;
        }
        let hidden = sharing || self.camera.hide_preview;
        let Some(src) = self.camera.local.clone().filter(|_| !self.camera.announced) else {
            return;
        };
        let size = ctx.content_rect().size();
        let width = (size.x - 82.).clamp(228., 512.);
        let height = (size.y - 208.).clamp(90., 328.);
        let mut start = false;
        let mut cancel = false;
        let r = w::dialog::modal(ctx, eg::Id::new(("camera-check", &src.id)), p)
            .frame(w::panel(p).inner_margin(18))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.label(bold(if hidden {"Share camera with the call?"}else{"Private camera preview"}, 19.));
                ui.add(
                    eg::Label::new(
                        eg::RichText::new(format!("{} · Share with {room}",self.camera.label))
                            .color(p.secondary),
                    )
                    .truncate(),
                )
                .on_hover_text(room);
                let preview=src.preview();
                if hidden {
                    // A full-display share could capture a camera preview.
                    // Never upload its pixels to a UI texture in this path.
                    self.camera.clear_preview();
                    if preview.is_none(){ui.label("Opening camera…");}
                    w::dialog::hint(ui,p,"The preview is hidden to protect your screen share. Start camera will make your video available to the call. Your microphone setting stays the same.");
                }else{
                let (rect, _) = ui.allocate_exact_size(eg::vec2(width, height), eg::Sense::hover());
                ui.painter().rect_filled(rect, 7, p.rail);
                if let Some(next) = &preview {
                    if self
                        .camera
                        .shown
                        .as_ref()
                        .is_none_or(|old| !Arc::ptr_eq(old, next))
                    {
                        self.camera.shown = Some(next.clone());
                        if let Some(tex) = &mut self.camera.texture {
                            tex.set(next.clone(), eg::TextureOptions::LINEAR);
                        } else {
                            self.camera.texture = Some(ctx.load_texture(
                                "camera-check",
                                next.clone(),
                                eg::TextureOptions::LINEAR,
                            ));
                        }
                    }
                    if let Some(texture) = &self.camera.texture {
                        super::ui::picture(ui, texture, rect);
                    }
                } else {
                    ui.painter().text(
                        rect.center(),
                        eg::Align2::CENTER_CENTER,
                        "Opening camera…",
                        eg::FontId::proportional(15.),
                        p.secondary,
                    );
                }
                w::dialog::hint(
                    ui,
                    p,
                    "Only you can see this preview. Your microphone setting stays the same.",
                );
                }
                ui.horizontal(|ui| {
                    cancel = w::hand(ui.button("Cancel")).clicked();
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        start = w::hand(ui.add_enabled(
                            preview.is_some() && !src.closed(),
                            eg::Button::new(bold("Start camera", 14.).color(p.accent)),
                        ))
                        .clicked();
                    });
                });
            });
        if cancel || r.should_close() {
            self.stop_camera();
        } else if start {
            self.publish_camera();
        }
    }
}

#[test]
fn adding_a_camera_to_a_live_share_keeps_the_preview_off_the_display() {
    use crate::widgets::dialog::harness::Dialog;
    for size in [eg::vec2(520., 480.), eg::vec2(1260., 880.)] {
        let (mut screen, mut rx) = super::tests::viewer();
        screen.synthetic();
        let share = screen.local.clone().unwrap();
        share.start(false);
        assert!(screen.can_choose_camera());
        let video = Source::fixture("camera");
        let opened = Instant::now();
        while video.preview().is_none() {
            assert!(opened.elapsed() < Duration::from_secs(4));
            std::thread::yield_now();
        }
        screen.camera.local = Some(video.clone());
        screen.camera.hide_preview = true;
        screen.camera.label = "Camera 1".into();
        let mut d = Dialog::new(screen, size, |s, ctx, p| s.camera_dialog(ctx, p, "Games"));
        assert!(d.visible("Share camera with the call?"));
        assert!(!d.visible("Private camera preview"));
        assert!(d.item.camera.texture.is_none() && d.item.camera.shown.is_none());
        assert!(rx.try_recv().is_err() && !video.live());
        d.click("Start camera");
        assert!(video.live() && share.live());
        assert_eq!(rx.try_recv().unwrap().0, "webcam-started");
        d.item.stop_camera();
        assert!(share.live() && video.closed());
        assert_eq!(rx.try_recv().unwrap().0, "webcam-stopped");
    }
}
