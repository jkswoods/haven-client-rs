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
mod browser;
mod previews;
pub(crate) use browser::Browser;

fn near(ui: &eg::Ui) -> bool {
    let y = ui.next_widget_position().y;
    let clip = ui.clip_rect();
    y > clip.top() - 450. && y < clip.bottom() + 220.
}
fn public_links(ch: &Value, m: &Value, channels: &[Value]) -> bool {
    crate::chat::public_channel(ch, channels)
        && !flag(m, "_opened")
        && !flag(m, "encrypted")
        && !dm::protected(m)
}
/// Parse attachments once, with identical limits, code fences and key epochs
/// for message rows and the shared-media browser.
struct Body<'a> {
    files: Vec<(usize, bool, Attachment)>,
    text: std::borrow::Cow<'a, str>,
}
fn split_body<'a>(message: &'a Value, host: &str) -> Body<'a> {
    let raw = dm::readable(message);
    if !raw.contains("/uploads/") {
        return Body {
            files: vec![],
            text: raw.into(),
        };
    }
    let mut lines = vec![];
    let mut files = vec![];
    let mut in_code = false;
    let mut spoiler = false;
    for (n, line) in raw.lines().enumerate() {
        let t = line.trim();
        if t.matches("\x60\x60\x60").count() % 2 == 1 {
            in_code = !in_code;
        }
        if in_code {
            lines.push(line);
            continue;
        }
        if t.matches("||").count() % 2 == 1 {
            spoiler = !spoiler;
        }
        let rest = t.strip_prefix("spoiler-img:").unwrap_or(t);
        if let Some(mut file) = files::parse_at(rest, host).filter(|_| files.len() < 16) {
            file.epoch = message["_epoch"].as_u64().and_then(|v| v.try_into().ok());
            files.push((n, spoiler || t != rest, file));
        } else {
            lines.push(line);
        }
    }
    Body {
        files,
        text: lines.join("\n").into(),
    }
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
        let mut action = None;
        let mut files = vec![];
        let mut pics = vec![];
        let body = split_body(m, &self.host);
        for (n, spoiler, file) in body.files {
            let id = ui.id().with(("spoiler", n, &file.path));
            if spoiler && !self.media.folded.borrow().contains(&id) {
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
        }
        let text = body.text;
        let links = if !text.trim().is_empty() {
            rich::show(ui, &self.media, text.trim(), p, size)
        } else {
            vec![]
        };
        if !pics.is_empty() {
            action = self.gallery(ui, p, &pics, ui.available_width().min(460.), 324.);
        }
        for file in files {
            if let Some(id) = m["id"].as_i64().filter(|_| file.audio()) {
                action = self.audio_row(ui, p, id, &file, 418.).or(action);
                continue;
            }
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
        if !links.is_empty() && public_links(&self.active, m, &self.channels) {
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
                        self.dm.file_key(&self.active, file.epoch)
                    } else {
                        None
                    };
                    let sticker = files::sticker(&pic.url);
                    let max = if sticker {
                        eg::vec2(w.min(152.), 152.)
                    } else {
                        eg::vec2(w, height)
                    };
                    let request = near(ui);
                    // Haven sends attachments without dimensions. Reserve the same
                    // tile before, during and after download, even on retries.
                    let extent = if multi {
                        eg::vec2(w, (w * 0.78).min(196.))
                    } else if sticker {
                        eg::Vec2::splat(max.x.min(max.y))
                    } else {
                        eg::vec2(max.x, (max.x * 0.5).min(max.y))
                    };
                    let (rect, response) = ui.allocate_exact_size(extent, eg::Sense::click());
                    let locked = pic.file.as_ref().is_some_and(|f| f.encrypted) && cipher.is_none();
                    let state = if locked {
                        Load::Waiting
                    } else {
                        self.media.image_in(
                            ui,
                            rect,
                            &pic.url,
                            cipher,
                            if sticker { files::STICKER_SIZE } else { 1536 },
                            request,
                        )
                    };
                    match state {
                        Load::Ready(tex) => {
                            let picture = if multi {
                                rect
                            } else {
                                // Preserve a single photo's full composition. The
                                // grid shows thumbnails with the originals one click away.
                                let size = tex.size_vec2();
                                let scale =
                                    (rect.width() / size.x).min(rect.height() / size.y).min(1.);
                                if !sticker {
                                    ui.painter().rect_filled(rect, p.radius, p.input);
                                }
                                eg::Rect::from_center_size(rect.center(), size * scale)
                            };
                            w::picture(
                                ui.painter(),
                                picture,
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
                                index = Some((
                                    slides.len(),
                                    pic.url.clone(),
                                    crate::motion::Photo::from_tile(ui, picture, Some(r.id)),
                                ))
                            }
                            slides.push(media::Slide::Ready(tex, pic.file.clone()));
                        }
                        Load::Waiting => {
                            ui.painter().rect_filled(rect, p.radius, p.input);
                            if request && ui.is_rect_visible(rect) {
                                w::icon(
                                    ui.painter(),
                                    rect.center(),
                                    if locked { i::LOCK_KEYHOLE } else { i::IMAGE },
                                    24.,
                                    p.muted,
                                );
                                if locked {
                                    response.on_hover_text("Attachment locked");
                                }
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
        index.map(|(current, url, motion)| {
            Action::Photo(
                url,
                Viewer {
                    motion,
                    slides,
                    current,
                    zoom: 1.,
                    pan: eg::Vec2::ZERO,
                },
            )
        })
    }

    /// Lay out the entire preview once. A slow provider, a tall portrait,
    /// missing metadata or a thumbnail retry can only change the pixels inside.
    fn link_card(&self, ui: &mut eg::Ui, p: Palette, url: &str) -> Option<Action> {
        if let Some(item) = media::links::Target::detect(url) {
            return self.provider_card(ui, p, url, item);
        }
        let id = ui.id().with("expand");
        let folded = self.media.folded.borrow().contains(&id);
        let width = ui.available_width().clamp(1., 470.);
        let height = if folded {
            34.
        } else if width < 315. {
            154.
        } else {
            136.
        };
        let request = !folded && near(ui);
        let (card, _) = ui.allocate_exact_size(eg::vec2(width, height), eg::Sense::hover());
        if !request && !ui.is_rect_visible(card) {
            return None;
        }
        let state = self.media.preview(url, request);
        let draw = ui.painter().with_clip_rect(card.intersect(ui.clip_rect()));
        let origin = media::external(url)
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default();
        let header = card.left_top() + eg::vec2(15., 9.);
        let fold = eg::Rect::from_center_size(
            card.right_top() + eg::vec2(-17., 17.),
            eg::Vec2::splat(28.),
        );
        let toggle = w::hand(ui.interact(fold, id, eg::Sense::click())).on_hover_text(if folded {
            "Show preview"
        } else {
            "Hide preview"
        });
        if toggle.clicked() {
            let mut set = self.media.folded.borrow_mut();
            if !set.remove(&id) {
                set.insert(id);
            }
        }
        draw.rect_filled(card, p.radius, p.card);
        draw.rect_filled(
            eg::Rect::from_min_size(card.min + eg::vec2(0., 3.), eg::vec2(3., height - 6.)),
            2,
            p.link,
        );
        if toggle.hovered() {
            draw.rect_filled(fold, 7, p.hover);
        }
        w::icon(
            &draw,
            fold.center(),
            if folded {
                i::CHEVRON_DOWN
            } else {
                i::CHEVRON_UP
            },
            14.,
            p.secondary,
        );
        let text = |pos: eg::Pos2,
                    value: &str,
                    size: f32,
                    colour: C,
                    heavy: bool,
                    max: f32,
                    rows: usize| {
            let font = if heavy {
                eg::FontId::new(size, eg::FontFamily::Name("Semibold".into()))
            } else {
                eg::FontId::proportional(size)
            };
            let mut job = eg::text::LayoutJob::simple(value.to_owned(), font, colour, max.max(1.));
            job.wrap.max_rows = rows;
            job.wrap.overflow_character = Some('…');
            let line = draw.layout_job(job);
            let h = line.size().y;
            draw.galley(pos, line, colour);
            h
        };
        let (site, icon) = match &state {
            Load::Ready(data) => {
                let site = if data.site.is_empty() || data.site.eq_ignore_ascii_case(&data.host) {
                    data.host.clone()
                } else {
                    format!("{}  ·  {}", data.site, data.host)
                };
                (
                    site,
                    if data.video {
                        i::CLAPPERBOARD
                    } else {
                        i::LINK_2
                    },
                )
            }
            _ => (origin, i::LINK_2),
        };
        w::icon(&draw, header + eg::vec2(6., 8.), icon, 14., p.secondary);
        text(
            header + eg::vec2(20., 0.),
            &site,
            12.,
            p.secondary,
            true,
            width - 68.,
            1,
        );
        if folded {
            return None;
        }
        let start = header + eg::vec2(0., 25.);
        let bottom = card.right_bottom() - eg::vec2(12., 11.);
        let body = eg::Rect::from_min_max(start, bottom);
        let data = match state {
            Load::Waiting => {
                for (n, f) in [0.67, 0.91, 0.8].into_iter().enumerate() {
                    let rect = eg::Rect::from_min_size(
                        start + eg::vec2(0., 7. + 23. * n as f32),
                        eg::vec2((width - 30.).max(1.) * f, if n == 0 { 14. } else { 10. }),
                    );
                    draw.rect_filled(rect, 5, p.line);
                }
                return None;
            }
            Load::Failed(reason) => {
                let r = w::hand(ui.interact(body, id.with("retry"), eg::Sense::click()))
                    .on_hover_text(reason);
                w::icon(
                    &draw,
                    body.left_center() + eg::vec2(9., 0.),
                    i::REFRESH_CW,
                    18.,
                    p.link,
                );
                text(
                    body.left_center() + eg::vec2(25., -9.),
                    "Retry preview",
                    14.,
                    p.link,
                    true,
                    width - 55.,
                    1,
                );
                if r.clicked() {
                    self.media.retry(url)
                }
                return None;
            }
            Load::Ready(data) => data,
        };
        let mut copy = body;
        let mut action = None;
        if !data.images.is_empty() && width > 175. {
            let side = (body.width() * 0.35).clamp(54., 153.);
            let image_height = (side * 0.85).min(body.height());
            let area = eg::Rect::from_min_size(
                eg::pos2(body.right() - side, body.top()),
                eg::vec2(side, image_height),
            );
            copy.max.x = area.left() - 12.;
            let mut slides = vec![];
            let mut selected = None;
            let count = data.images.len();
            for (n, src) in data.images.iter().enumerate() {
                let bounds = if count == 1 {
                    area
                } else {
                    let h = if count == 2 {
                        area.height()
                    } else {
                        (area.height() - 3.) / 2.
                    };
                    let w = if count == 3 && n == 2 {
                        side
                    } else {
                        (side - 3.) / 2.
                    };
                    eg::Rect::from_min_size(
                        area.min + eg::vec2((n % 2) as f32 * (w + 3.), (n / 2) as f32 * (h + 3.)),
                        eg::vec2(w, h),
                    )
                };
                let r = ui.interact(bounds, id.with(("thumb", n)), eg::Sense::click());
                draw.rect_filled(bounds, 6, p.input);
                match self.media.image_in(ui, bounds, src, None, 1536, request) {
                    Load::Ready(tex) => {
                        w::picture(&draw, bounds, &tex, 6);
                        let r = r.on_hover_cursor(eg::CursorIcon::ZoomIn);
                        if r.hovered() {
                            draw.circle_filled(bounds.center(), 13., C::from_black_alpha(165));
                            w::icon(&draw, bounds.center(), i::MAXIMIZE_2, 14., C::WHITE);
                        }
                        if r.clicked() {
                            selected = Some((
                                slides.len(),
                                crate::motion::Photo::from_tile(ui, bounds, Some(r.id)),
                            ));
                        }
                        slides.push(media::Slide::Ready(tex, None));
                    }
                    Load::Waiting => w::icon(&draw, bounds.center(), i::IMAGE, 18., p.muted),
                    Load::Failed(reason) => {
                        w::icon(&draw, bounds.center(), i::REFRESH_CW, 16., p.muted);
                        if w::hand(r).on_hover_text(reason).clicked() {
                            self.media.retry(src)
                        }
                    }
                }
            }
            action = selected.map(|(current, motion)| {
                Action::View(Viewer {
                    motion,
                    slides,
                    current,
                    zoom: 1.,
                    pan: eg::Vec2::ZERO,
                })
            });
        }
        let link =
            w::hand(ui.interact(copy, id.with("link"), eg::Sense::click())).on_hover_text(url);
        let title = if data.title.is_empty() {
            &data.host
        } else {
            &data.title
        };
        let title_h = text(
            start,
            title,
            15.,
            if link.hovered() { p.text } else { p.link },
            true,
            copy.width(),
            2,
        );
        if !data.detail.is_empty() {
            let remaining = (copy.height() - title_h - 5.).max(0.);
            let lines = (remaining / 16.).floor() as usize;
            if lines > 0 {
                text(
                    start + eg::vec2(0., title_h + 5.),
                    &data.detail,
                    13.5,
                    p.secondary,
                    false,
                    copy.width(),
                    lines,
                );
            }
        }
        if link.clicked() {
            ui.ctx().open_url(eg::OpenUrl::new_tab(url))
        }
        action
    }

    pub fn lightbox(&mut self, ctx: &eg::Context, p: Palette) {
        if self.media.browser.is_some() {
            self.show_browser(ctx, p);
            return;
        }
        let Some(mut v) = self.media.viewer.take() else {
            return;
        };
        let mut transition = v.motion.frame(ctx);
        if transition.done() {
            return;
        }
        let mut close = false;
        let mut save = None;
        let id = eg::Id::new("lightbox");
        let modal = eg::Modal::new(id)
            .area(eg::Modal::default_area(id).fade_in(false))
            .backdrop_color(C::from_black_alpha(218).gamma_multiply(transition.amount))
            .frame(
                eg::Frame::new()
                    .inner_margin(10)
                    .corner_radius(12)
                    .fill(p.rail.gamma_multiply(transition.amount)),
            )
            .show(ctx, |ui| {
                ui.multiply_opacity(transition.amount);
                if transition.closing {
                    ui.disable();
                }
                let size = ctx.content_rect().size() - eg::vec2(64., 116.);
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
                        if let media::Slide::Ready(_, Some(file)) = &v.slides[v.current] {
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
                if !transition.closing && v.slides.len() > 1 && (prev || next) {
                    v.motion = Default::default();
                    transition = v.motion.frame(ctx);
                    v.current =
                        (v.current + if next { 1 } else { v.slides.len() - 1 }) % v.slides.len();
                    v.zoom = 1.;
                    v.pan = eg::Vec2::ZERO;
                }
                let slide = &v.slides[v.current];
                let tex = match slide.load(&self.media, ctx) {
                    Load::Ready(tex) => tex,
                    Load::Waiting => {
                        let (rect, _) = ui.allocate_exact_size(size, eg::Sense::hover());
                        ui.put(
                            eg::Rect::from_center_size(rect.center(), eg::Vec2::splat(28.)),
                            eg::Spinner::new().color(p.accent),
                        );
                        return;
                    }
                    Load::Failed(error) => {
                        let (rect, _) = ui.allocate_exact_size(size, eg::Sense::hover());
                        let retry = ui.put(
                            eg::Rect::from_center_size(rect.center(), eg::vec2(128., 32.)),
                            eg::Button::new("Retry image"),
                        );
                        if w::hand(retry).on_hover_text(error).clicked() {
                            if let media::Slide::Gallery { preview, original } = slide {
                                self.media.retry(preview);
                                if let Some(url) = original {
                                    self.media.retry(url);
                                }
                            }
                        }
                        return;
                    }
                };
                canvas(ui, size, &tex, &mut v.zoom, &mut v.pan, transition);
            });
        if (!modal.should_close() && !close) || v.motion.reverse(ctx, transition) {
            self.media.viewer = Some(v);
        }
        if let Some(file) = save {
            self.retrieve(file)
        }
    }
}

fn canvas(
    ui: &mut eg::Ui,
    size: eg::Vec2,
    tex: &eg::TextureHandle,
    zoom: &mut f32,
    pan: &mut eg::Vec2,
    transition: crate::motion::PhotoFrame,
) {
    let ctx = ui.ctx().clone();
    let (rect, r) = ui.allocate_exact_size(size, eg::Sense::click_and_drag());
    if r.hovered() {
        *zoom *= ctx.input(|s| (s.smooth_scroll_delta.y * 0.003).exp() * s.zoom_delta());
    }
    if r.clicked() {
        *zoom = if *zoom > 1.01 { 1. } else { 2. };
        *pan = eg::Vec2::ZERO;
    }
    *zoom = (*zoom).clamp(0.25, 10.);
    *pan += r.drag_delta();
    let full = tex.size_vec2();
    let shown = full * (size.x / full.x).min(size.y / full.y).min(1.) * *zoom;
    let bounds = (shown - size).max(eg::Vec2::ZERO) * 0.5;
    *pan = (*pan).clamp(-bounds, bounds);
    transition.paint(
        ui,
        rect,
        eg::Rect::from_center_size(rect.center() + *pan, shown),
        tex,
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
}

#[test]
fn encrypted_links_never_leave_the_client() {
    use serde_json::json;
    let public = json!({"code":"11111111"});
    let m = json!({"content":"https://example.org/path"});
    assert!(public_links(&public, &m, &[]));
    assert!(!public_links(&public, &json!({"_opened":true}), &[]));
    for field in [
        "is_private",
        "encrypted",
        "is_dm",
        "is_group",
        "is_nsfw",
        "e2e_enabled",
    ] {
        assert!(!public_links(&json!({(field):1}), &m, &[]))
    }
}
