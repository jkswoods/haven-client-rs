//! A profile change only crosses the network on Save. Keep at most one
//! decoded source, re-encode the exact visible crop and drop it on dismissal.
use super::*;
use crate::{
    picture::render,
    protocol::api::{self, Change},
};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Kind {
    #[default]
    Avatar,
    Banner,
    Border,
}
impl Kind {
    fn field(self) -> &'static str {
        match self {
            Self::Avatar => "avatar",
            Self::Banner => "banner",
            Self::Border => "border",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Avatar => "Picture",
            Self::Banner => "Banner",
            Self::Border => "Border",
        }
    }
}
#[derive(Clone, Copy)]
struct Crop {
    zoom: f32,
    center: eg::Pos2,
}
impl Default for Crop {
    fn default() -> Self {
        Self {
            zoom: 1.,
            center: eg::pos2(0.5, 0.5),
        }
    }
}
impl Crop {
    fn area(self, (w, h): (u32, u32), kind: Kind) -> render::Area {
        let size = eg::vec2(w as f32, h as f32);
        let aspect = if kind == Kind::Banner { 3.75 } else { 1. };
        let region = w::cover(size, eg::vec2(aspect, 1.)).size() * size / self.zoom.clamp(1., 6.);
        let cw = (region.x.round() as u32).clamp(1, w);
        let ch = (region.y.round() as u32).clamp(1, h);
        let left = ((self.center.x * size.x - cw as f32 * 0.5).round() as u32).min(w - cw);
        let top = ((self.center.y * size.y - ch as f32 * 0.5).round() as u32).min(h - ch);
        render::Area {
            left,
            top,
            right: left + cw,
            bottom: top + ch,
        }
    }
    fn uv(self, size: (u32, u32), kind: Kind) -> eg::Rect {
        let a = self.area(size, kind);
        let (w, h) = (size.0 as f32, size.1 as f32);
        eg::Rect::from_min_max(
            eg::pos2(a.left as f32 / w, a.top as f32 / h),
            eg::pos2(a.right as f32 / w, a.bottom as f32 / h),
        )
    }
}

enum Input {
    Animated(Vec<u8>),
    Still(render::Loaded),
}
enum Pending {
    Fit(border::Fit),
    Remove,
    Original(Vec<u8>),
    Image {
        pixels: Arc<image::RgbaImage>,
        texture: eg::TextureHandle,
        crop: Crop,
    },
}
impl Pending {
    fn apply(self, kind: Kind, host: &str, token: &str) -> Result<Value, String> {
        let data = match self {
            Self::Fit(fit) => {
                let rsp = api::change(
                    host,
                    token,
                    "/api/set-border-transform",
                    Change::Post(json!({"transform":fit.ops()})),
                )?;
                return rsp
                    .get("transform")
                    .filter(|v| v.is_null() || v.is_array())
                    .cloned()
                    .ok_or("Haven did not confirm the border fit.".to_owned());
            }
            Self::Remove => {
                let reply = api::change(
                    host,
                    token,
                    &format!("/api/remove-{}", kind.field()),
                    Change::Post(json!({})),
                )?;
                return if reply["ok"] == true {
                    Ok(Value::Null)
                } else {
                    Err("Haven did not confirm the removal.".into())
                };
            }
            Self::Original(bytes) => bytes,
            Self::Image { pixels, crop, .. } => {
                let area = crop.area(pixels.dimensions(), kind);
                render::portrait_bytes(
                    &pixels,
                    area,
                    if kind == Kind::Banner { 1536 } else { 768 },
                )?
            }
        };
        files::profile_upload(host, token, kind.field(), &data).map(Value::String)
    }
}

#[derive(Default)]
pub(super) struct Editor {
    kind: Kind,
    load: Option<mpsc::Receiver<Result<Input, String>>>,
    stage: Option<Pending>,
}
pub(super) struct Upload {
    owner: Value,
    adjusting: bool,
    kind: Kind,
    receiver: mpsc::Receiver<Result<Value, String>>,
}
enum Source {
    Picked(PathBuf),
    Current(String, String, String),
}
impl Editor {
    pub fn loading(&self) -> bool {
        self.load.is_some()
    }
    pub fn allowed(&self, can_upload: bool) -> bool {
        self.load.is_none()
            && (self.kind != Kind::Border
                || can_upload
                || matches!(self.stage, None | Some(Pending::Remove | Pending::Fit(_))))
    }
    fn load(&mut self, src: Source) {
        let (tx, rx) = mpsc::sync_channel(1);
        self.load = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send((|| {
                let bytes = match src {
                    Source::Picked(path) => files::read(&path)?,
                    Source::Current(host, token, path) => files::download(&host, &token, &path)?,
                };
                Ok(match render::portrait(&bytes)? {
                    Some(img) => Input::Still(img),
                    None => Input::Animated(bytes),
                })
            })());
        });
    }
    fn poll(&mut self, ctx: &eg::Context) -> Result<(), String> {
        let Some(rx) = self.load.as_ref() else {
            return Ok(());
        };
        let result = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(_) => Err("Picture preparation stopped.".into()),
        };
        self.load = None;
        self.stage = Some(match result? {
            Input::Still(img) => Pending::Image {
                texture: ctx.load_texture(
                    "portrait-crop",
                    img.thumbnail,
                    eg::TextureOptions::LINEAR,
                ),
                pixels: img.pixels,
                crop: Crop::default(),
            },
            Input::Animated(data) => Pending::Original(data),
        });
        Ok(())
    }
}

impl App {
    pub(super) fn picture_panel(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        picture: Option<&eg::TextureHandle>,
    ) {
        let allowed = self.access_rights.has("upload_files");
        let border_tex = if self.profiles.editor.kind == Kind::Border {
            self.profile_picture(ui.ctx(), s(&self.identity, "border"), 220)
        } else {
            None
        };
        let q = &mut self.profiles;
        let e = &mut q.editor;
        if q.upload.is_some() {
            ui.label("Saving picture…");
            return;
        }
        if e.loading() {
            ui.horizontal(|ui| {
                ui.spinner();
                if w::hand(ui.button("Cancel loading")).clicked() {
                    e.load = None;
                }
            });
            return;
        }
        let staged = e.stage.is_some();
        ui.add_enabled_ui(!staged, |ui| {
            ui.horizontal(|ui| {
                for k in [Kind::Avatar, Kind::Banner, Kind::Border] {
                    w::dialog::tab(ui, p, &mut e.kind, k, k.name());
                }
            });
        });
        let path = s(&self.identity, e.kind.field());
        let current = files::valid(path);
        let can = e.kind != Kind::Border || allowed;
        if let Some(stage) = &mut e.stage {
            match stage {
                Pending::Fit(fit) => {
                    let (row, _) = ui.allocate_exact_size(
                        eg::vec2(ui.available_width(), 107.),
                        eg::Sense::hover(),
                    );
                    let face = eg::Rect::from_center_size(row.center(), eg::Vec2::splat(89.));
                    let shape = q
                        .shape
                        .or_else(|| Shape::record(&self.identity))
                        .unwrap_or_default();
                    shape.fill(ui.painter(), face, p.input);
                    if let Some(tex) = picture {
                        shape.portrait(ui.painter(), face, tex);
                    }
                    if let Some(tex) = &border_tex {
                        border::paint(ui.painter(), face.expand(7.), tex, &fit.ops());
                    }
                    fit.ui(ui);
                }
                Pending::Remove => {
                    ui.label(format!("{} will be removed when you save.", e.kind.name()));
                }
                Pending::Original(bytes) => {
                    ui.label(format!("Animated picture · {} KiB", bytes.len() / 1024));
                    ui.weak(
                        "Save uploads the original animation, including any embedded metadata.",
                    );
                }
                Pending::Image {
                    pixels,
                    texture,
                    crop,
                } => {
                    let banner = e.kind == Kind::Banner;
                    let size = if banner {
                        eg::vec2(ui.available_width(), ui.available_width() / 3.75)
                    } else {
                        eg::Vec2::splat(126.)
                    };
                    let (row, _) = ui.allocate_exact_size(
                        eg::vec2(ui.available_width(), size.y),
                        eg::Sense::hover(),
                    );
                    let rect = eg::Rect::from_center_size(row.center(), size);
                    let r = ui
                        .interact(rect, ui.id().with("crop"), eg::Sense::drag())
                        .on_hover_cursor(eg::CursorIcon::Grab);
                    if r.dragged() {
                        let uv = crop.uv(pixels.dimensions(), e.kind);
                        let movement = r.drag_delta() / size * uv.size();
                        crop.center = (uv.center() - movement).clamp(
                            eg::Pos2::ZERO + uv.size() * 0.5,
                            eg::pos2(1., 1.) - uv.size() * 0.5,
                        );
                        ui.ctx().set_cursor_icon(eg::CursorIcon::Grabbing);
                    }
                    ui.painter().rect_filled(rect, 8, p.input);
                    if e.kind == Kind::Border {
                        if let Some(photo) = picture {
                            let shape = q.shape.unwrap_or_else(|| {
                                Shape::record(&self.identity).unwrap_or_default()
                            });
                            shape.portrait(ui.painter(), rect.shrink(9.), photo);
                        }
                    }
                    ui.painter().image(
                        texture.id(),
                        rect,
                        crop.uv(pixels.dimensions(), e.kind),
                        C::WHITE,
                    );
                    ui.horizontal(|ui| {
                        ui.add(
                            eg::Slider::new(&mut crop.zoom, 1.0..=6.0)
                                .text("Zoom")
                                .fixed_decimals(1),
                        );
                        if w::hand(ui.small_button("Reset")).clicked() {
                            *crop = Crop::default();
                        }
                    });
                    ui.weak("Drag to position. Only the cropped area is uploaded.");
                }
            }
            if !e.allowed(allowed) {
                ui.label("You no longer have permission to upload borders.");
            }
            if w::hand(ui.button("Discard picture change")).clicked() {
                e.stage = None;
            }
            return;
        }
        if can {
            if w::labeled(
                ui,
                p,
                i::IMAGE,
                "Choose a picture…",
                false,
                ui.available_width(),
                35.,
            )
            .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Picture", &["png", "jpg", "jpeg", "webp", "gif"])
                    .pick_file()
                {
                    q.note.clear();
                    e.load(Source::Picked(path));
                }
            }
        } else {
            ui.weak("Adding a border requires permission to upload files.");
        }
        if current {
            ui.horizontal_wrapped(|ui| {
                if e.kind == Kind::Border && w::hand(ui.button("Adjust fit")).clicked() {
                    e.stage = Some(Pending::Fit(border::Fit::new(
                        &self.identity["borderTransform"],
                    )));
                }
                if can && w::hand(ui.button("Crop existing")).clicked() {
                    q.note.clear();
                    e.load(Source::Current(
                        self.host.clone(),
                        self.token.clone(),
                        path.into(),
                    ));
                }
                if w::hand(ui.button("Remove on save")).clicked() {
                    e.stage = Some(Pending::Remove);
                }
            });
        }
        ui.weak("Choose a square picture or border, or a wide banner. Save one picture at a time.");
    }
    pub(super) fn save_picture(&mut self) {
        let e = &mut self.profiles.editor;
        if !e.allowed(self.access_rights.has("upload_files"))
            || !self.connected
            || self.retry.is_some()
            || self.prefs.streamer
            || self.profiles.upload.is_some()
        {
            return;
        }
        let Some(stage) = e.stage.take() else { return };
        let kind = e.kind;
        let (tx, receiver) = mpsc::sync_channel(1);
        self.profiles.upload = Some(Upload {
            kind,
            adjusting: matches!(&stage, Pending::Fit(_)),
            owner: self.identity["id"].clone(),
            receiver,
        });
        let host = self.host.clone();
        let token = self.token.clone();
        self.profiles.note = "Saving picture…".into();
        std::thread::spawn(move || {
            let _ = tx.send(stage.apply(kind, &host, &token));
        });
    }
    pub fn poll_avatar(&mut self, ctx: &eg::Context) {
        self.check_shape();
        let q = &mut self.profiles;
        if !q.editing || q.card.is_none() {
            q.editor = Editor::default();
        }
        if let Err(e) = q.editor.poll(ctx) {
            q.note = e;
        }
        let Some(upload) = &q.upload else {
            return;
        };
        let done = match upload.receiver.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Picture update interrupted. Reopen your profile to check.".into()),
        };
        let upload = q.upload.take().unwrap();
        if upload.owner != self.identity["id"] {
            return;
        }
        let field = if upload.adjusting {
            "borderTransform"
        } else {
            upload.kind.field()
        };
        match done {
            Ok(url) => {
                q.note = format!("{} updated.", upload.kind.name());
                for u in std::iter::once(&mut self.identity)
                    .chain(self.people.iter_mut())
                    .chain(q.card.iter_mut())
                    .filter(|u| u["id"] == upload.owner)
                {
                    u[field] = url.clone();
                    if upload.kind == Kind::Border && !upload.adjusting {
                        u["borderTransform"] = Value::Null;
                    }
                }
                if upload.adjusting {
                    self.emit("set-border-transform", json!({"transform":url}));
                    return;
                }
                match upload.kind {
                    Kind::Avatar => {
                        self.emit("set-avatar", json!({"url":url}));
                        self.emit("get-channels", json!({}));
                    }
                    Kind::Border => {
                        self.emit("set-border", json!({"url":url}));
                        self.emit("set-border-transform", json!({"transform":null}));
                    }
                    Kind::Banner => {}
                }
            }
            Err(e) => q.note = e,
        }
    }
}

#[test]
fn portrait_crop_stays_inside_the_oriented_grid_and_exports_only_visible_pixels() {
    for (w, h) in [(1, 1), (120, 960), (257, 101), (1000, 1)] {
        for kind in [Kind::Avatar, Kind::Border, Kind::Banner] {
            for zoom in [1., 2.5, 6.] {
                for x in [0., 0.5, 1.] {
                    let crop = Crop {
                        zoom,
                        center: eg::pos2(x, 1. - x),
                    };
                    let a = crop.area((w, h), kind);
                    assert!(a.left < a.right && a.top < a.bottom && a.right <= w && a.bottom <= h);
                    if kind != Kind::Banner {
                        assert_eq!(a.size().0, a.size().1);
                    }
                }
            }
        }
    }
    let image = image::RgbaImage::from_fn(8, 4, |x, _| image::Rgba([x as u8, 4, 8, 255]));
    let a = Crop {
        center: eg::pos2(1., 0.5),
        zoom: 1.,
    }
    .area((8, 4), Kind::Avatar);
    let png = render::portrait_bytes(&image, a, 768).unwrap();
    let copy = image::load_from_memory(&png).unwrap().into_rgba8();
    assert_eq!(copy.dimensions(), (4, 4));
    assert_eq!(copy.get_pixel(0, 0)[0], 4);
}

#[test]
#[ignore = "requires a fresh local Haven server with profile uploads"]
fn profile_art_round_trip() {
    use crate::loopback::{feature_room, scratch_room, until};
    let _ = scratch_room("art");
    let ctx = eg::Context::default();
    let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let mut viewer = feature_room("HAVEN_TEST_SECOND", "clubhouse");
    let id = app.identity["id"].as_i64().unwrap();
    let save = |a: &mut App| {
        a.save_picture();
        assert!(a.profiles.upload.is_some());
        until(a, "picture upload", |a| {
            a.poll_avatar(&ctx);
            a.profiles.upload.is_none()
        });
        assert!(
            a.profiles.note.ends_with("updated."),
            "Picture update was not confirmed"
        );
    };
    let read = |a: &mut App| {
        a.open_profile(id);
        until(a, "read profile", |a| a.profiles.requested.is_none());
        a.profiles.card.as_ref().unwrap().clone()
    };
    for kind in [Kind::Avatar, Kind::Border, Kind::Banner] {
        read(&mut app);
        app.start_profile_edit();
        app.profiles.editor.kind = kind;
        app.profiles
            .editor
            .load(Source::Picked("assets/icon.png".into()));
        until(&mut app, "portrait preview", |a| {
            a.poll_avatar(&ctx);
            !a.profiles.editor.loading()
        });
        let Some(Pending::Image { crop, .. }) = app.profiles.editor.stage.as_mut() else {
            panic!("Expected a crop preview")
        };
        crop.zoom = 1.3;
        save(&mut app);
        let url = s(&app.identity, kind.field());
        assert!(files::valid(url));
        let card = read(&mut viewer);
        assert_eq!(s(&card, kind.field()), url);
        if kind == Kind::Border {
            let ops = json!([{"type":"move","x":0.03,"y":0.02}]);
            app.profiles.editor.stage = Some(Pending::Fit(border::Fit::new(&ops)));
            save(&mut app);
            assert_eq!(read(&mut viewer)["borderTransform"], ops);
        }
        app.profiles.editor.stage = Some(Pending::Remove);
        save(&mut app);
        assert!(read(&mut viewer)[kind.field()].is_null());
    }
}
