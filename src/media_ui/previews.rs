//! Native interactive previews. The URL and available width determine all
//! layout, even before the first network response. Each message owns its
//! controls, while the media cache shares provider results and artwork.
use super::*;
use media::links::{
    self,
    maps::{Place, Tile, MODES},
    Album, Data, Definition, Game, GameReviews, Music, Post, Query, Repo, Repository, Target,
    ThreadLink, Twitch, Video, Workshop,
};
use std::{
    hash::Hash,
    sync::Arc,
    time::{Duration, Instant},
};

mod broadcast;
mod community;
mod games;
mod github;
mod music;
mod places;
mod reading;
mod steam_tags;
mod video;
mod web;
mod workshop;

#[derive(Default, Clone)]
struct State {
    granted: bool,
    slide: usize,
    initial_photo: bool,
    steam_cover_due: Option<f64>,
    article: bool,
    definition: Option<usize>,
    example: bool,
    seconds: Option<u32>,
    copied: Option<Instant>,
    pan: eg::Vec2,
    zoom: Option<u8>,
    mode: Option<usize>,
    dragged: Option<Instant>,
}

#[derive(Clone, Copy)]
enum Brand {
    Web,
    Steam,
    SteamTag,
    Twitch,
    Spotify,
    X,
    Reddit,
    Workshop,
    Maps,
    Github,
    YouTube,
    TikTok,
    Urban,
}
impl Brand {
    fn for_item(item: &Target) -> Self {
        match item {
            Target::Steam(_) => Self::Steam,
            Target::SteamTag(_) => Self::SteamTag,
            Target::Workshop(_) => Self::Workshop,
            Target::Twitch(_) => Self::Twitch,
            Target::Spotify(_) => Self::Spotify,
            Target::X(_) => Self::X,
            Target::Reddit(_) => Self::Reddit,
            Target::Map(_) => Self::Maps,
            Target::Github(_) => Self::Github,
            Target::Youtube { .. } => Self::YouTube,
            Target::TikTok { .. } => Self::TikTok,
            Target::Share(links::Share::Spotify(_)) => Self::Spotify,
            Target::Share(links::Share::Reddit(..)) => Self::Reddit,
            Target::Share(link) if link.is_map() => Self::Maps,
            Target::Share(_) => Self::TikTok,
            Target::Dictionary { .. } => Self::Urban,
        }
    }
    fn height(self, width: f32) -> f32 {
        match self {
            Self::Web => {
                if width < 330. {
                    178.
                } else {
                    158.
                }
            }
            Self::SteamTag => 302.,
            Self::Twitch => {
                if width < 420. {
                    358.
                } else {
                    296.
                }
            }
            Self::Spotify => {
                if width < 375. {
                    266.
                } else {
                    248.
                }
            }
            Self::X => {
                if width < 380. {
                    371.
                } else {
                    360.
                }
            }
            Self::Reddit => {
                if width < 380. {
                    266.
                } else {
                    224.
                }
            }
            Self::Workshop | Self::Steam => {
                if width < 370. {
                    308.
                } else {
                    364.
                }
            }
            Self::Maps => {
                if width < 355. {
                    302.
                } else {
                    318.
                }
            }
            Self::Github => {
                if width < 396. {
                    246.
                } else {
                    222.
                }
            }
            Self::YouTube => {
                if width < 432. {
                    332.
                } else {
                    234.
                }
            }
            Self::TikTok => {
                if width < 352. {
                    294.
                } else {
                    280.
                }
            }
            Self::Urban => {
                if width < 340. {
                    276.
                } else {
                    246.
                }
            }
        }
    }
    fn brand(self, light: bool) -> (&'static str, char, C) {
        let (title, icon, dark, day) = match self {
            Self::Web => ("Web", i::LINK_2, [122, 193, 255], [33, 91, 145]),
            Self::Steam => ("Steam", i::GAMEPAD_2, [114, 202, 255], [13, 100, 154]),
            Self::SteamTag => ("Steam Tags", i::TAGS, [114, 202, 255], [13, 100, 154]),
            Self::Maps => ("Google Maps", i::MAP_PIN, [109, 218, 174], [14, 106, 81]),
            Self::Workshop => ("Steam Workshop", i::PUZZLE, [120, 206, 255], [10, 97, 150]),
            Self::Twitch => ("Twitch", i::RADIO, [190, 151, 255], [104, 45, 176]),
            Self::Spotify => ("Spotify", i::HEADPHONES, [86, 219, 135], [7, 112, 56]),
            Self::X => ("X", i::AT_SIGN, [161, 210, 252], [23, 87, 153]),
            Self::Reddit => ("Reddit", i::MESSAGES_SQUARE, [255, 157, 103], [176, 66, 6]),
            Self::Github => ("GitHub", i::CODE, [196, 174, 255], [95, 62, 163]),
            Self::YouTube => ("YouTube", i::PLAY, [255, 126, 133], [179, 35, 48]),
            Self::TikTok => ("TikTok", i::MUSIC_2, [81, 226, 228], [8, 104, 108]),
            Self::Urban => (
                "Urban Dictionary",
                i::BOOK_OPEN,
                [255, 218, 96],
                [138, 86, 0],
            ),
        };
        let [r, g, b] = if light { day } else { dark };
        (title, icon, C::from_rgb(r, g, b))
    }
}

struct Panel<'a> {
    ui: &'a mut eg::Ui,
    app: &'a App,
    p: Palette,
    id: eg::Id,
    rect: eg::Rect,
    draw: eg::Painter,
    url: &'a str,
    ink: C,
    visible: bool,
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> eg::Rect {
    eg::Rect::from_min_size(eg::pos2(x, y), eg::vec2(width.max(0.), height.max(0.)))
}
// Keep small aspect mismatches edge to edge. Letterbox square covers and
// tall photos instead of losing important text or subjects to a wide crop.
fn gallery_frame(area: eg::Rect, size: eg::Vec2) -> eg::Rect {
    let ratio = area.size() / size;
    if ratio.min_elem() < ratio.max_elem() * 0.80 {
        eg::Rect::from_center_size(area.center(), size * ratio.min_elem())
    } else {
        area
    }
}
#[test]
fn gallery_preserves_square_art_and_portraits_in_wide_slots() {
    let b = rect(20., 10., 400., 211.);
    assert_eq!(gallery_frame(b, eg::vec2(1280., 720.)), b);
    for size in [
        eg::vec2(640., 640.),
        eg::vec2(400., 900.),
        eg::vec2(1600., 400.),
    ] {
        let fit = gallery_frame(b, size);
        assert!(b.expand(0.001).contains_rect(fit));
        assert!((fit.width() / fit.height() - size.x / size.y).abs() < 0.001);
        assert!((b.center() - fit.center()).length() < 0.001);
    }
}
fn count(n: u64) -> String {
    for (unit, scale) in [("B", 1_000_000_000), ("M", 1_000_000), ("k", 1000)] {
        if n >= scale {
            let number = (n as f64 / scale as f64 * 10.).round() / 10.;
            return format!("{number}{unit}");
        }
    }
    n.to_string()
}
pub(super) fn open(ui: &eg::Ui, link: &str) {
    if media::external(link).is_some() {
        ui.ctx().open_url(eg::OpenUrl::new_tab(link))
    }
}
fn font(size: f32, strong: bool) -> eg::FontId {
    eg::FontId::new(
        size,
        if strong {
            eg::FontFamily::Name("Semibold".into())
        } else {
            eg::FontFamily::Proportional
        },
    )
}

impl Panel<'_> {
    fn area(&self) -> eg::Rect {
        let padding = if self.rect.width() < 330. { 10. } else { 14. };
        eg::Rect::from_min_max(
            self.rect.left_top() + eg::vec2(padding, 52.),
            self.rect.right_bottom() - eg::vec2(padding, 12.),
        )
    }
    fn text(
        &self,
        area: eg::Rect,
        text: &str,
        size: f32,
        ink: C,
        strong: bool,
        rows: usize,
    ) -> f32 {
        if text.is_empty() || area.width() < 4. || area.height() < 3. {
            return 0.;
        }
        let (mut job, decor) = crate::rich::preview_job(
            self.ui,
            &self.app.media,
            text,
            font(size, strong),
            ink,
            area.width(),
        );
        job.wrap.max_rows = rows;
        job.wrap.overflow_character = Some('…');
        let galley = self.draw.layout_job(job);
        let height = galley.size().y;
        let pad = if rows == 1 {
            ((area.height() - height) * 0.5).max(0.)
        } else {
            0.
        };
        let pos = area.min + eg::vec2(0., pad);
        let clip = self.draw.clip_rect().intersect(area);
        self.draw
            .with_clip_rect(clip)
            .galley(pos, galley.clone(), ink);
        decor.paint(self.ui, &self.app.media, &galley, pos, clip, false);
        height
    }
    fn centred(&self, b: eg::Rect, text: &str, size: f32, color: C) {
        self.draw
            .with_clip_rect(b.intersect(self.draw.clip_rect()))
            .text(
                b.center(),
                eg::Align2::CENTER_CENTER,
                text,
                font(size, true),
                color,
            );
    }
    fn hit(&self, key: impl Hash, area: eg::Rect, tip: &str) -> eg::Response {
        let r = w::hand(self.ui.interact(
            area.intersect(self.rect),
            self.id.with(key),
            eg::Sense::click(),
        ));
        r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), tip));
        r.on_hover_text(tip)
    }
    fn icon(&self, key: impl Hash, b: eg::Rect, icon: char, tip: &str) -> bool {
        let r = self.hit(key, b, tip);
        let amount = self.hover(&r);
        if amount > 0. {
            self.draw
                .rect_filled(b, 7, self.ink.gamma_multiply(0.14 * amount));
        }
        w::icon(
            &self.draw,
            b.center(),
            icon,
            16.,
            self.p.secondary.lerp_to_gamma(self.ink, amount),
        );
        r.clicked()
    }
    fn hover(&self, r: &eg::Response) -> f32 {
        crate::motion::toggle(
            self.ui.ctx(),
            r.id.with("heat"),
            r.hovered() || r.has_focus(),
            crate::motion::HOVER,
        )
    }
    fn button(
        &self,
        key: impl Hash,
        b: eg::Rect,
        icon: char,
        label: &str,
        tip: &str,
        primary: bool,
    ) -> bool {
        let r = self.hit(key, b, tip);
        let hot = self.hover(&r);
        let fill = if primary {
            self.p.card.lerp_to_gamma(self.ink, 0.12 + hot * 0.1)
        } else {
            self.p.input.lerp_to_gamma(self.p.hover, hot)
        };
        let fg = if primary { self.ink } else { self.p.text };
        self.draw.rect_filled(b, 7, fill);
        if primary || hot > 0. {
            self.draw.rect_stroke(
                b,
                7,
                eg::Stroke::new(
                    1_f32,
                    self.ink.gamma_multiply(if primary {
                        0.30 + hot * 0.36
                    } else {
                        hot * 0.4
                    }),
                ),
                eg::StrokeKind::Inside,
            );
        }
        let text = self
            .draw
            .layout_no_wrap(label.to_owned(), font(12.5, true), fg);
        if label.is_empty() || text.size().x + 30. > b.width() {
            w::icon(&self.draw, b.center(), icon, 16., fg);
        } else {
            let x = b.center().x - (text.size().x + 21.) * 0.5;
            w::icon(&self.draw, eg::pos2(x + 7., b.center().y), icon, 15., fg);
            self.draw.galley(
                eg::pos2(x + 21., b.center().y - text.size().y * 0.5),
                text,
                fg,
            );
        }
        r.clicked()
    }
    fn copy(&self, state: &mut State, value: &str) {
        self.ui.ctx().copy_text(value.to_owned());
        state.copied = Some(Instant::now());
        self.ui
            .ctx()
            .request_repaint_after(Duration::from_millis(1500))
    }
    fn header(
        &self,
        brand: Brand,
        state: &mut State,
        folded: bool,
        info: Option<&media::Card>,
    ) -> bool {
        let (mut title, mut icon, _) = brand.brand(false);
        let p = self.p;
        let b = self.rect;
        let host = media::external(self.url)
            .and_then(|u| {
                u.host_str()
                    .map(|v| v.trim_start_matches("www.").to_owned())
            })
            .unwrap_or_default();
        if matches!(brand, Brand::Web) {
            title = info
                .map(|c| c.site.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&host);
            if info.is_some_and(|c| c.video) {
                icon = i::CLAPPERBOARD;
            }
        }
        let head = b.with_max_y(b.top() + 40.);
        let centre = head.left_center() + eg::vec2(22., 0.);
        let radius = eg::CornerRadius {
            nw: 12,
            ne: 12,
            sw: if folded { 12 } else { 0 },
            se: if folded { 12 } else { 0 },
        };
        self.draw
            .rect_filled(head, radius, p.card.lerp_to_gamma(self.ink, 0.065));
        if matches!(brand, Brand::YouTube) {
            self.draw.rect_filled(
                eg::Rect::from_center_size(centre, eg::vec2(21., 15.)),
                4,
                C::from_rgb(230, 32, 50),
            );
            self.draw.add(eg::Shape::convex_polygon(
                vec![
                    centre + eg::vec2(-2., -4.),
                    centre + eg::vec2(4., 0.),
                    centre + eg::vec2(-2., 4.),
                ],
                C::WHITE,
                eg::Stroke::NONE,
            ));
        } else if matches!(brand, Brand::TikTok) {
            w::icon(
                &self.draw,
                centre + eg::vec2(1.5, 1.),
                icon,
                18.,
                C::from_rgb(255, 33, 96),
            );
            w::icon(&self.draw, centre - eg::vec2(0.5, 1.), icon, 18., self.ink);
        } else {
            w::icon(&self.draw, centre, icon, 19., self.ink);
        }
        let copied = state
            .copied
            .is_some_and(|t| t.elapsed() < Duration::from_millis(1450));
        let mut right = b.right() - 5.;
        let mut next = || {
            right -= 30.;
            rect(right, b.top() + 6., 28., 28.)
        };
        if self.icon(
            "toggle",
            next(),
            if folded {
                i::CHEVRON_DOWN
            } else {
                i::CHEVRON_UP
            },
            if folded {
                "Show preview"
            } else {
                "Hide preview"
            },
        ) {
            let mut set = self.app.media.folded.borrow_mut();
            if !set.remove(&self.id) {
                set.insert(self.id);
            }
        }
        if b.width() >= 310. && self.icon("source", next(), i::EXTERNAL_LINK, self.url) {
            open(self.ui, self.url)
        }
        if b.width() >= 160.
            && self.icon(
                "copy",
                next(),
                if copied { i::CHECK } else { i::COPY },
                "Copy link",
            )
        {
            self.copy(state, self.url)
        }
        let mut refreshing = false;
        if b.width() >= 178. && !folded && info.is_some() {
            let refresh = next();
            let over = self.ui.rect_contains_pointer(refresh);
            let age = if over {
                self.app
                    .media
                    .preview_age(self.url)
                    .map(|age| match age.as_secs() {
                        0..60 => " · Loaded just now".to_owned(),
                        n @ 60..3600 => format!(" · Loaded {} min ago", n / 60),
                        n @ 3600..86400 => format!(" · Loaded {} hr ago", n / 3600),
                        n => format!(" · Loaded {} d ago", n / 86400),
                    })
                    .unwrap_or_default()
            } else {
                String::new()
            };
            refreshing = self.icon(
                "refresh",
                refresh,
                i::REFRESH_CW,
                &format!("Refresh preview{age}"),
            );
        }
        let left = b.left() + 39.;
        if matches!(brand, Brand::Web)
            && w::text_width(self.ui, title, font(13., true))
                + w::text_width(self.ui, &host, font(12., false))
                + 18.
                > right - left
        {
            title = &host;
        }
        let title_width = w::text_width(self.ui, title, font(13., true));
        let link = self.hit("brand", head.with_max_x(right - 4.), self.url);
        self.text(
            rect(left, b.top(), right - left - 6., 40.),
            title,
            13.,
            if link.hovered() || link.has_focus() {
                self.ink
            } else {
                p.text
            },
            true,
            1,
        );
        if link.clicked() {
            open(self.ui, self.url)
        }
        let x = left + title_width + 12.;
        let label = if copied {
            "Copied"
        } else if title.eq_ignore_ascii_case(&host) {
            ""
        } else {
            &host
        };
        if right - x >= w::text_width(self.ui, label, font(12., false)) + 6. {
            self.text(
                rect(x, b.top(), right - x, 40.),
                label,
                12.,
                if copied { p.success } else { p.muted },
                false,
                1,
            );
        }
        refreshing
    }
    fn image(&self, b: eg::Rect, src: &str, size: u32, round: u8) -> Option<eg::TextureHandle> {
        self.artwork(b, src, size, round, false)
    }
    fn artwork(
        &self,
        b: eg::Rect,
        src: &str,
        size: u32,
        round: u8,
        gallery: bool,
    ) -> Option<eg::TextureHandle> {
        let image = self.app.media.artwork(self.ui, b, src, size, self.visible);
        self.paint_artwork(b, src, size, round, gallery, image)
    }
    fn paint_artwork(
        &self,
        b: eg::Rect,
        src: &str,
        size: u32,
        round: u8,
        gallery: bool,
        image: Load<eg::TextureHandle>,
    ) -> Option<eg::TextureHandle> {
        self.draw.rect_filled(b, round, self.p.input);
        match image {
            Load::Ready(t) => {
                let frame = if gallery {
                    gallery_frame(b, t.size_vec2())
                } else {
                    b
                };
                w::picture(&self.draw, frame, &t, round);
                Some(t)
            }
            Load::Waiting => {
                w::icon(&self.draw, b.center(), i::IMAGE, 19., self.p.muted);
                None
            }
            Load::Failed(reason) => {
                let retry = eg::Rect::from_center_size(b.center(), eg::vec2(26., 26.));
                if self.icon(
                    ("retry-image", src, gallery, size),
                    retry,
                    i::REFRESH_CW,
                    &reason,
                ) {
                    self.app.media.retry(src)
                }
                None
            }
        }
    }
    fn status(&self, text: &str, failed: bool) {
        let a = self.area();
        let b = eg::Rect::from_center_size(a.center(), eg::vec2(a.width().min(242.), 34.));
        if failed {
            if self.button("base-retry", b, i::REFRESH_CW, "Retry preview", text, false) {
                self.app.media.retry(self.url)
            }
        } else {
            for (n, f) in [0.62, 0.9, 0.77].into_iter().enumerate() {
                self.draw.rect_filled(
                    rect(a.left(), a.top() + 6. + n as f32 * 23., a.width() * f, 12.),
                    5,
                    self.p.line,
                );
            }
            self.draw.rect_filled(
                rect(a.left(), a.top() + 80., a.width(), a.height() - 84.),
                8,
                self.p.input,
            );
        }
    }

    fn scroll_text(&mut self, area: eg::Rect, body: &str, key: impl Hash) {
        let mut child = self.ui.new_child(
            eg::UiBuilder::new()
                .id_salt(key)
                .max_rect(area)
                .layout(eg::Layout::top_down(eg::Align::Min)),
        );
        child.set_clip_rect(area.intersect(self.ui.clip_rect()));
        eg::ScrollArea::vertical()
            .max_height(area.height())
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                ui.set_width((area.width() - 10.).max(1.));
                let (job, decor) = crate::rich::preview_job(
                    ui,
                    &self.app.media,
                    body,
                    font(14., false),
                    self.p.secondary,
                    ui.available_width(),
                );
                let galley = ui.painter().layout_job(job);
                let response = ui.add(eg::Label::new(galley.clone()).selectable(true));
                decor.paint(ui, &self.app.media, &galley, response.rect.min, area, false);
            });
    }
}

enum Access {
    Ask,
    Paused,
    Loading,
    Unavailable(String, Query),
    Allowed,
}
impl Panel<'_> {
    fn extra(&self, b: eg::Rect, state: &mut State, access: &Access, label: &str) {
        let (glyph,text,hint)=match access{
            Access::Ask=>(i::PLUS,label,"Load this preview directly from the provider. It will see your IP address. You can enable automatic details in Chat & privacy."),
            Access::Unavailable(error,_)=>(i::REFRESH_CW,"Retry details",error.as_str()),
            Access::Paused=>{self.text(b,"Streamer Mode",12.,self.p.muted,false,1);return}
            Access::Loading=>{self.text(b,"Loading details…",12.,self.p.secondary,false,1);return}
            Access::Allowed=>return,
        };
        let text = if w::text_width(self.ui, text, font(12.5, true)) + 30. <= b.width() {
            text
        } else if matches!(access, Access::Unavailable(..)) {
            "Retry"
        } else if b.width() >= 109. {
            "Load details"
        } else {
            "Details"
        };
        if self.button("extra", b, glyph, text, hint, true) {
            state.granted = true;
            if let Access::Unavailable(_, q) = access {
                self.app.media.retry_lookup(q)
            }
            self.ui.ctx().request_repaint()
        }
    }
    fn fetch(&self, query: Query, access: &mut Access) -> Option<Arc<Data>> {
        if !matches!(access, Access::Allowed) {
            return None;
        }
        match self.app.media.lookup(&query, self.visible) {
            Load::Ready(data) => return Some(data),
            Load::Waiting => *access = Access::Loading,
            Load::Failed(reason) => *access = Access::Unavailable(reason, query),
        }
        None
    }
    fn body(
        &mut self,
        state: &mut State,
        mut target: Target,
        info: &media::Card,
    ) -> Option<Action> {
        let mut access = if self.app.prefs.streamer {
            Access::Paused
        } else if self.app.prefs.provider_previews || state.granted {
            Access::Allowed
        } else {
            Access::Ask
        };
        if matches!(target, Target::Share(_)) {
            if let Some(real) = &info.resolved {
                target = real.clone()
            } else if let Some(Data::Resolved(real)) = target
                .lookup()
                .and_then(|q| self.fetch(q, &mut access))
                .as_deref()
            {
                target = real.clone()
            }
        }
        let extra = if matches!(target, Target::Share(_)) {
            None
        } else {
            target.lookup().and_then(|q| self.fetch(q, &mut access))
        };
        match target {
            Target::Steam(id) => return self.steam(state, info, id, extra.as_deref(), &access),
            Target::SteamTag(tag) => self.steam_tag(state, info, &tag, extra.as_deref(), &access),
            Target::Workshop(id) => {
                return self.workshop(state, info, id, extra.as_deref(), &access)
            }
            Target::X(post) => return self.post(state, info, &post),
            Target::Reddit(thread) => return self.thread(state, info, &thread),
            Target::Twitch(source) => self.twitch(state, info, &source, extra.as_deref(), &access),
            Target::Spotify(track) => self.spotify(state, info, &track, extra.as_deref(), &access),
            Target::Github(repo) => self.github(state, info, &repo, extra.as_deref(), &access),
            Target::Map(place) => self.maps(state, info, &place, &access),
            Target::Youtube { id, seconds } => self.youtube(state, info, &id, seconds),
            Target::TikTok { author, id } => {
                self.tiktok(state, info, &author, &id, extra.as_deref(), &access)
            }
            Target::Dictionary { term, definition } => {
                self.urban(state, info, &term, definition, extra.as_deref(), &access)
            }
            Target::Share(share) => {
                let b = self.area();
                let title = if !info.title.is_empty() {
                    &info.title
                } else if matches!(share, links::Share::Spotify(_)) {
                    "Shared music"
                } else if matches!(share, links::Share::Reddit(..)) {
                    "Shared discussion"
                } else if share.is_map() {
                    "Shared place"
                } else {
                    "Shared video"
                };
                self.text(
                    rect(b.left(), b.top(), b.width(), 50.),
                    title,
                    18.,
                    self.p.text,
                    true,
                    2,
                );
                if let Some(src) = info.images.first() {
                    self.image(
                        rect(b.left(), b.top() + 53., b.width(), b.height() - 99.),
                        src,
                        640,
                        8,
                    );
                }
                if matches!(share, links::Share::Reddit(..)) {
                    if self.button(
                        "discussion",
                        rect(b.left(), b.bottom() - 32., b.width().min(164.), 32.),
                        i::MESSAGES_SQUARE,
                        "Open on Reddit",
                        "Open the shared discussion on Reddit",
                        true,
                    ) {
                        open(self.ui, self.url)
                    }
                    return None;
                }
                let action = if matches!(share, links::Share::Spotify(_)) {
                    "Load Spotify details"
                } else if share.is_map() {
                    "Locate on map"
                } else {
                    "Show video details"
                };
                self.extra(
                    rect(b.left(), b.bottom() - 32., b.width().min(184.), 32.),
                    state,
                    &access,
                    action,
                );
            }
        }
        None
    }
}

impl App {
    pub(super) fn link_card(&self, ui: &mut eg::Ui, p: Palette, url: &str) -> Option<Action> {
        let target = Target::detect(url);
        let brand = target.as_ref().map_or(Brand::Web, Brand::for_item);
        let id = ui.id().with(("provider", url));
        let folded = self.media.folded.borrow().contains(&id);
        let width = ui.available_width().clamp(1., 544.);
        let height = if folded {
            40.
        } else if width < 210. {
            136.
        } else {
            brand.height(width) + 10.
        };
        let request = !folded && near(ui);
        let (rect, _) = ui.allocate_exact_size(eg::vec2(width, height), eg::Sense::hover());
        let visible = ui.is_rect_visible(rect);
        if !visible && !request {
            return None;
        }
        let mut state = ui.data(|d| d.get_temp::<State>(id)).unwrap_or_default();
        let draw = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let ink = if target.is_some() {
            brand.brand(crate::theme::light(p.card)).2
        } else {
            p.link
        };
        draw.rect_filled(rect, 12, p.card);
        let mut card = Panel {
            app: self,
            p,
            ui,
            id,
            rect,
            draw,
            url,
            ink,
            visible,
        };
        let result = self.media.preview(url, request);
        let info = match &result {
            Load::Ready(data) => Some(data.as_ref()),
            _ => None,
        };
        let refresh = card.header(brand, &mut state, folded, info);
        card.draw.rect_stroke(
            rect,
            12,
            eg::Stroke::new(1_f32, p.line.lerp_to_gamma(ink, 0.14)),
            eg::StrokeKind::Inside,
        );
        let mut action = None;
        if refresh {
            // Do not run the body with the previous permission on this frame.
            self.media.refresh_preview(url);
            card.status("", false);
            card.ui.ctx().request_repaint();
        } else if !folded {
            match result {
                Load::Ready(data) => {
                    if width >= 210. {
                        action = match target {
                            Some(target) => card.body(&mut state, target, &data),
                            None => card.web(&data),
                        }
                    } else {
                        let area = card.area();
                        card.text(area, &data.title, 14., p.text, true, 5);
                        if card.hit("tiny", area, url).clicked() {
                            open(card.ui, url)
                        }
                    }
                }
                Load::Waiting => card.status("", false),
                Load::Failed(reason) => card.status(&reason, true),
            }
        }
        card.ui.data_mut(|d| d.insert_temp(id, state));
        action
    }
}
