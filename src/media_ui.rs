use crate::{
    chat::preview,
    dm, eg,
    files::{self, Attachment},
    flag, icons as i,
    media::{self, Load, Viewer},
    messages::Action,
    rich,
    theme::{bold, Palette},
    widgets as w, App, C, R,
};
use serde_json::Value;

fn near(ui: &eg::Ui) -> bool {
    let y = ui.next_widget_position().y;
    let clip = ui.clip_rect();
    y > clip.top() - 450. && y < clip.bottom() + 220.
}
fn public_links(ch: &Value, m: &Value) -> bool {
    ![
        "is_dm",
        "is_group",
        "is_private",
        "is_nsfw",
        "encrypted",
        "e2e_enabled",
    ]
    .iter()
    .any(|k| flag(ch, k))
        && !flag(m, "_opened")
        && !flag(m, "encrypted")
        && !dm::protected(m)
}
struct Picture {
    url: String,
    file: Option<Attachment>,
}
impl Picture {
    fn external(url: String) -> Self {
        Self { url, file: None }
    }
}
impl App {
    pub fn message_content(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        m: &Value,
        size: f32,
    ) -> Option<Action> {
        if dm::protected(m) {
            return ui
                .horizontal(|ui| {
                    ui.label(w::glyph(i::LOCK_KEYHOLE, 15., p.muted));
                    ui.label(R::new(dm::readable(m)).italics().size(14.).color(p.muted));
                    if flag(&self.active, "is_dm") && w::hand(ui.link("Keys")).clicked() {
                        Some(Action::Unlock)
                    } else {
                        None
                    }
                })
                .inner;
        }
        let allow = public_links(&self.active, m);
        let mut action = None;
        let mut files = vec![];
        let mut pics = vec![];
        let mut lines = vec![];
        let mut in_code = false;
        for (n, line) in dm::readable(m).lines().enumerate() {
            let t = line.trim();
            if t.matches("\x60\x60\x60").count() % 2 == 1 {
                in_code = !in_code;
            }
            if in_code {
                lines.push(line);
                continue;
            }
            let rest = t.strip_prefix("spoiler-img:").unwrap_or(t);
            if let Some(mut file) =
                files::parse_at(rest, &self.host).filter(|_| files.len() + pics.len() < 16)
            {
                file.epoch = m["_epoch"].as_u64().and_then(|v| v.try_into().ok());
                let id = ui.id().with(("spoiler", n, &file.path));
                if t != rest && !self.media.folded.borrow().contains(&id) {
                    if w::labeled(
                        ui,
                        p,
                        i::EYE_OFF,
                        "Reveal attachment",
                        false,
                        ui.available_width().min(220.),
                        50.,
                    )
                    .clicked()
                    {
                        self.media.folded.borrow_mut().insert(id);
                    }
                    continue;
                }
                if file.image {
                    pics.push(Picture {
                        url: file.path.clone(),
                        file: Some(file),
                    });
                } else {
                    files.push(file);
                }
            } else {
                lines.push(line)
            }
        }
        let text = lines.join("\n");
        let links = if !text.trim().is_empty() {
            rich::show(ui, &self.media, text.trim(), p, size)
        } else {
            vec![]
        };
        if !pics.is_empty() {
            action = self.gallery(ui, p, &pics, ui.available_width().min(460.), 324.);
        }
        for file in files {
            let width = ui.available_width().min(325.);
            let (rect, r) = ui.allocate_exact_size(eg::vec2(width, 54.), eg::Sense::click());
            ui.painter()
                .rect_filled(rect, p.radius, if r.hovered() { p.hover } else { p.card });
            w::icon(
                ui.painter(),
                rect.left_center() + eg::vec2(23., 0.),
                if file.encrypted {
                    i::LOCK_KEYHOLE
                } else {
                    i::FILE_TEXT
                },
                22.,
                p.link,
            );
            let text = preview(&file.name, ((width - 88.) / 8.).max(3.) as _);
            ui.painter()
                .with_clip_rect(rect.intersect(ui.clip_rect()))
                .text(
                    rect.left_center() + eg::vec2(45., 0.),
                    eg::Align2::LEFT_CENTER,
                    text,
                    eg::FontId::proportional(14.),
                    p.text,
                );
            w::icon(
                ui.painter(),
                rect.right_center() - eg::vec2(22., 0.),
                i::DOWNLOAD,
                17.,
                p.muted,
            );
            if w::hand(r)
                .on_hover_text(format!("Save {}", file.name))
                .clicked()
            {
                action = Some(Action::File(file))
            }
        }
        if allow {
            for url in links {
                let a = ui
                    .push_id(&url, |ui| {
                        if media::external(&url).is_some_and(|u| files::image_path(u.path())) {
                            return self.gallery(
                                ui,
                                p,
                                &[Picture::external(url.clone())],
                                ui.available_width().min(440.),
                                310.,
                            );
                        }
                        self.link_card(ui, p, &url)
                    })
                    .inner;
                if a.is_some() {
                    action = a
                }
            }
        }
        action
    }
    fn gallery(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        pics: &[Picture],
        width: f32,
        height: f32,
    ) -> Option<Action> {
        let multi = pics.len() > 1;
        let cols = if !multi {
            1
        } else if pics.len() >= 3 && pics.len() % 2 == 1 {
            3
        } else {
            2
        };
        let w = (width - 4. * (cols - 1) as f32) / cols as f32;
        let mut index = None;
        let mut slides = vec![];
        for group in pics.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                for pic in group {
                    let cipher = if let Some(file) = pic.file.as_ref().filter(|f| f.encrypted) {
                        let Some(key) = self.dm.file_key(&self.active, file.epoch) else {
                            ui.colored_label(p.muted, "Attachment locked");
                            continue;
                        };
                        Some(key)
                    } else {
                        None
                    };
                    let sticker = pic.url.starts_with("/uploads/stickers/");
                    let max = if sticker {
                        eg::vec2(w.min(152.), 152.)
                    } else {
                        eg::vec2(w, height)
                    };
                    let visible = near(ui);
                    let state = self.media.image(
                        ui.ctx(),
                        &pic.url,
                        cipher,
                        if sticker { 350 } else { 1536 },
                        visible,
                    );
                    let extent = if multi {
                        eg::vec2(w, (w * 0.78).min(196.))
                    } else if let Load::Ready(tex) = &state {
                        let sz = tex.size_vec2();
                        sz * (max.x / sz.x).min(max.y / sz.y).min(1.)
                    } else {
                        eg::vec2(max.x.min(310.), max.y.min(136.))
                    };
                    let (rect, response) = ui.allocate_exact_size(extent, eg::Sense::click());
                    match state {
                        Load::Ready(tex) => {
                            w::picture(
                                ui.painter(),
                                rect,
                                &tex,
                                if sticker { 0 } else { p.radius },
                            );
                            let r = response.on_hover_cursor(eg::CursorIcon::ZoomIn);
                            if r.hovered() && extent.x > 65. && !sticker {
                                let at = rect.right_top() + eg::vec2(-19., 19.);
                                ui.painter()
                                    .circle_filled(at, 13., C::from_black_alpha(165));
                                w::icon(ui.painter(), at, i::MAXIMIZE_2, 14., C::WHITE);
                            }
                            if r.clicked() {
                                index = Some(slides.len())
                            }
                            slides.push((tex, pic.file.clone()));
                        }
                        Load::Waiting => {
                            ui.painter().rect_filled(rect, p.radius, p.input);
                            if visible && ui.is_rect_visible(rect) {
                                w::icon(ui.painter(), rect.center(), i::IMAGE, 24., p.muted);
                            }
                        }
                        Load::Failed(reason) => {
                            ui.painter().rect_filled(rect, p.radius, p.input);
                            w::icon(
                                ui.painter(),
                                rect.center() - eg::vec2(0., 12.),
                                i::REFRESH_CW,
                                19.,
                                p.muted,
                            );
                            ui.painter().text(
                                rect.center() + eg::vec2(0., 12.),
                                eg::Align2::CENTER_CENTER,
                                "Retry",
                                eg::FontId::proportional(13.),
                                p.secondary,
                            );
                            if w::hand(response).on_hover_text(reason).clicked() {
                                self.media.retry(&pic.url)
                            }
                        }
                    }
                }
            });
        }
        index.map(|current| {
            Action::View(Viewer {
                slides,
                current,
                zoom: 1.,
                pan: eg::Vec2::ZERO,
            })
        })
    }

    fn link_card(&self, ui: &mut eg::Ui, p: Palette, url: &str) -> Option<Action> {
        let id = ui.id().with("expand");
        let folded = self.media.folded.borrow().contains(&id);
        let width = ui.available_width().min(420.);
        let mut action = None;
        let state = self.media.preview(url, !folded && near(ui));
        if let Load::Failed(reason) = state {
            let r = ui.small_button("Retry preview").on_hover_text(reason);
            if w::hand(r).clicked() {
                self.media.retry(url)
            }
            return None;
        }
        let card = eg::Frame::new()
            .fill(p.card)
            .corner_radius(p.radius)
            .inner_margin(eg::Margin {
                left: 15,
                right: 12,
                top: 8,
                bottom: 12,
            })
            .show(ui, |ui| {
                ui.set_width((width - 27.).max(30.));
                ui.spacing_mut().item_spacing.y = 5.;
                let Load::Ready(data) = state else {
                    if folded {
                        if w::hand(ui.link("Show preview")).clicked() {
                            self.media.folded.borrow_mut().remove(&id);
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.add(eg::Spinner::new().size(13.).color(p.muted));
                            ui.label(R::new("Loading preview…").size(12.).color(p.muted));
                        });
                    }
                    return;
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.;
                    if data.video {
                        ui.label(w::glyph(i::CLAPPERBOARD, 15., p.secondary));
                    }
                    let site = if data.site.is_empty() || data.site.eq_ignore_ascii_case(&data.host)
                    {
                        data.host.clone()
                    } else {
                        format!("{}  ·  {}", data.site, data.host)
                    };
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if w::tool_at(
                            ui,
                            p,
                            if folded {
                                i::CHEVRON_DOWN
                            } else {
                                i::CHEVRON_UP
                            },
                            "Toggle preview",
                            false,
                            21.,
                            14.,
                            p.muted,
                        )
                        .clicked()
                        {
                            let mut set = self.media.folded.borrow_mut();
                            if !set.remove(&id) {
                                set.insert(id);
                            }
                        }
                        ui.with_layout(eg::Layout::left_to_right(eg::Align::Center), |ui| {
                            ui.add(eg::Label::new(bold(site, 12.).color(p.secondary)).truncate());
                        });
                    });
                });
                if folded {
                    return;
                }
                let title = if data.title.is_empty() {
                    &data.host
                } else {
                    &data.title
                };
                let r = ui.add(
                    eg::Label::new(bold(title, 15.).color(p.link))
                        .wrap()
                        .selectable(false)
                        .sense(eg::Sense::click()),
                );
                if w::hand(r).on_hover_text(url).clicked() {
                    ui.ctx().open_url(eg::OpenUrl::new_tab(url))
                }
                if !data.detail.is_empty() {
                    ui.label(R::new(&data.detail).color(p.secondary).size(13.5));
                }
                if !data.images.is_empty() {
                    ui.add_space(2.);
                    let pics = data
                        .images
                        .iter()
                        .cloned()
                        .map(Picture::external)
                        .collect::<Vec<_>>();
                    action = self.gallery(ui, p, &pics, ui.available_width(), 222.);
                }
            });
        let r = card.response.rect;
        ui.painter().rect_filled(
            eg::Rect::from_min_size(r.min + eg::vec2(0., 3.), eg::vec2(3., r.height() - 6.)),
            2,
            p.link,
        );
        action
    }
    pub fn lightbox(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(v) = &mut self.media.viewer else {
            return;
        };
        let mut close = false;
        let mut save = None;
        let modal = eg::Modal::new("lightbox".into())
            .backdrop_color(C::from_black_alpha(218))
            .frame(
                eg::Frame::new()
                    .inner_margin(10)
                    .corner_radius(12)
                    .fill(p.rail),
            )
            .show(ctx, |ui| {
                let size = ctx.screen_rect().size() - eg::vec2(64., 116.);
                ui.set_width(size.x);
                let mut prev = ctx.input(|s| s.key_pressed(eg::Key::ArrowLeft));
                let mut next = ctx.input(|s| s.key_pressed(eg::Key::ArrowRight));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.;
                    if v.slides.len() > 1 {
                        prev |= w::tool(ui, p, i::CHEVRON_LEFT, "Previous image", false).clicked();
                        ui.label(bold(format!("{} / {}", v.current + 1, v.slides.len()), 13.));
                        next |= w::tool(ui, p, i::CHEVRON_RIGHT, "Next image", false).clicked();
                    }
                    if w::tool(ui, p, i::ZOOM_OUT, "Zoom out", false).clicked() {
                        v.zoom /= 1.25
                    }
                    if w::tool(ui, p, i::ZOOM_IN, "Zoom in", false).clicked() {
                        v.zoom *= 1.25
                    }
                    if w::tool(ui, p, i::MAXIMIZE, "Fit to window", false).clicked() {
                        v.zoom = 1.;
                        v.pan = eg::Vec2::ZERO
                    }
                    ui.label(
                        R::new(format!("{:.0}%", v.zoom * 100.))
                            .size(13.)
                            .color(p.muted),
                    );
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::tool(ui, p, i::X, "Close", false).clicked();
                        if let Some(file) = v.slides[v.current].1.as_ref() {
                            if w::tool(ui, p, i::DOWNLOAD, "Save original", false).clicked() {
                                save = Some(file.clone());
                            }
                            ui.add(
                                eg::Label::new(R::new(&file.name).size(13.).color(p.secondary))
                                    .truncate(),
                            );
                        }
                    });
                });
                if v.slides.len() > 1 && (prev || next) {
                    v.current =
                        (v.current + if next { 1 } else { v.slides.len() - 1 }) % v.slides.len();
                    v.zoom = 1.;
                    v.pan = eg::Vec2::ZERO;
                }
                let tex = &v.slides[v.current].0;
                let (rect, r) = ui.allocate_exact_size(size, eg::Sense::click_and_drag());
                if r.hovered() {
                    v.zoom *=
                        ctx.input(|s| (s.smooth_scroll_delta.y * 0.003).exp() * s.zoom_delta());
                }
                if r.clicked() {
                    v.zoom = if v.zoom > 1.01 { 1. } else { 2. };
                    v.pan = eg::Vec2::ZERO;
                }
                v.zoom = v.zoom.clamp(0.25, 10.);
                v.pan += r.drag_delta();
                let full = tex.size_vec2();
                let shown = full * (size.x / full.x).min(size.y / full.y).min(1.) * v.zoom;
                let bounds = (shown - size).max(eg::Vec2::ZERO) * 0.5;
                v.pan = v.pan.clamp(-bounds, bounds);
                ui.painter_at(rect).image(
                    tex.id(),
                    eg::Rect::from_center_size(rect.center() + v.pan, shown),
                    eg::Rect::from_min_max(eg::Pos2::ZERO, eg::pos2(1., 1.)),
                    C::WHITE,
                );
                if r.dragged() {
                    ui.ctx().set_cursor_icon(eg::CursorIcon::Grabbing)
                } else {
                    r.on_hover_cursor(if bounds == eg::Vec2::ZERO {
                        eg::CursorIcon::ZoomIn
                    } else {
                        eg::CursorIcon::Grab
                    });
                }
            });
        if modal.should_close() || close {
            self.media.viewer = None
        }
        if let Some(file) = save {
            self.retrieve(file)
        }
    }
}

#[test]
fn encrypted_links_never_leave_the_client() {
    use serde_json::json;
    let public = json!({"code":"11111111"});
    let m = json!({"content":"https://example.org/path"});
    assert!(public_links(&public, &m));
    assert!(!public_links(&public, &json!({"_opened":true})));
    for field in [
        "is_private",
        "encrypted",
        "is_dm",
        "is_group",
        "is_nsfw",
        "e2e_enabled",
    ] {
        assert!(!public_links(&json!({(field):1}), &m))
    }
}
