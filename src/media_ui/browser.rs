//! Shared media belongs to one loaded conversation. Store message and file
//! references, never a second set of image textures or decryption keys.
use super::*;
use crate::{messages, s, time_ui, widgets::EditMenu as _};

struct Photo {
    message: i64,
    who: String,
    when: String,
    picture: Picture,
}

impl Photo {
    fn name(&self) -> &str {
        self.picture
            .file
            .as_ref()
            .map_or("Linked image", |f| &f.name)
    }

    fn load(&self, app: &App, ctx: &eg::Context, small: bool) -> Load<eg::TextureHandle> {
        let key = match &self.picture.file {
            Some(file) if file.encrypted => {
                let Some(key) = app.dm.file_key(&app.active, file.epoch) else {
                    return Load::Failed("Unlock this attachment first.".into());
                };
                Some(key)
            }
            _ => None,
        };
        if small {
            app.media.thumbnail(&self.picture.url, key)
        } else {
            app.media.image(ctx, &self.picture.url, key, 1536, true)
        }
    }

    fn collect(app: &App, m: &Value, out: &mut Vec<Self>) {
        let Some(id) = m["id"].as_i64().filter(|&n| n > 0) else {
            return;
        };
        if messages::temporary(m)
            || dm::protected(m)
            || flag(m, "_unverified")
            || flag(m, "deleted")
            || flag(m, "is_deleted")
            || m["channelCode"].is_string() && m["channelCode"] != app.active["code"]
        {
            return;
        }
        let text = dm::readable(m);
        if !text.contains("/uploads/") && !text.contains("://") {
            return;
        }
        let mut add = |picture: Picture| {
            out.push(Self {
                message: id,
                who: preview(s(m, "username"), 64),
                when: time_ui::local(s(m, "created_at")),
                picture,
            });
        };
        let body = split_body(m, &app.host);
        for (_, spoiler, file) in body.files {
            if !file.image
                || spoiler
                || files::sticker(&file.path)
                || file.encrypted && app.dm.file_key(&app.active, file.epoch).is_none()
            {
                continue;
            }
            add(Picture {
                url: file.path.clone(),
                file: Some(file),
            });
        }
        if body.text.contains("://") && public_links(&app.active, m, &app.channels) {
            for url in rich::preview_links(body.text.trim()) {
                if media::external(url).is_some_and(|u| files::image_path(u.path())) {
                    add(Picture::external(url.to_owned()));
                }
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Browser {
    room: String,
    photos: Vec<Photo>,
    scanned: usize,
    // Both the filmstrip and the viewer follow the filtered conversation order.
    results: Vec<usize>,
    query: String,
    selected: Option<usize>,
    zoom: f32,
    pan: eg::Vec2,
    scroll_to: Option<usize>,
    pub(crate) dirty: bool,
}

#[derive(Default)]
enum Event {
    #[default]
    None,
    Close,
    Save(Attachment),
    Jump(i64),
    Earlier,
}

impl Browser {
    fn extend_results(&mut self, start: usize) {
        let query = self.query.trim().to_lowercase();
        self.results
            .extend(
                self.photos
                    .iter()
                    .enumerate()
                    .skip(start)
                    .filter_map(|(index, item)| {
                        (query.is_empty()
                            || item.who.to_lowercase().contains(&query)
                            || item.name().to_lowercase().contains(&query))
                        .then_some(index)
                    }),
            );
    }
    fn filter(&mut self) {
        self.results.clear();
        self.extend_results(0);
        self.selected = None;
        self.scroll_to = self.results.len().checked_sub(1);
    }
    fn find(&self, id: i64, url: &str) -> Option<usize> {
        self.results.iter().position(|&i| {
            let pic = &self.photos[i];
            pic.message == id && pic.picture.url == url
        })
    }
    // Normal traffic only appends rows. History replacement, pruning,
    // permission/key changes and edits explicitly invalidate the index.
    fn sync(&mut self, app: &App) {
        if self.dirty || app.messages.len() < self.scanned {
            self.refresh(app);
        } else if self.scanned < app.messages.len() {
            let start = self.photos.len();
            for m in &app.messages[self.scanned..] {
                Photo::collect(app, m, &mut self.photos);
            }
            self.scanned = app.messages.len();
            if self.photos.len() > start {
                self.extend_results(start);
            }
        }
    }
    fn refresh(&mut self, app: &App) {
        let previous = self.current().map(|p| (p.message, p.picture.url.clone()));
        let old_scroll = self.scroll_to.take();
        self.photos.clear();
        for message in &app.messages {
            Photo::collect(app, message, &mut self.photos);
        }
        self.filter();
        if !self.room.is_empty() {
            self.scroll_to = old_scroll;
        }
        self.room = s(&app.active, "code").to_owned();
        if let Some((message, url)) = previous {
            // A removed, edited or newly private photo immediately disappears.
            // Loading earlier rows never changes the image under the pointer.
            self.selected = self.find(message, &url);
        }
        self.scanned = app.messages.len();
        self.dirty = false;
    }
    fn current(&self) -> Option<&Photo> {
        self.photos.get(*self.results.get(self.selected?)?)
    }
    fn open(&mut self, index: usize) {
        if index < self.results.len() {
            self.selected = Some(index);
            self.zoom = 1.;
            self.pan = eg::Vec2::ZERO;
        }
    }
    fn step(&mut self, delta: isize) {
        if let Some(index) = self.selected.and_then(|i| i.checked_add_signed(delta)) {
            self.open(index);
        }
    }
}

impl App {
    pub(crate) fn can_browse_photos(&self) -> bool {
        !self.prefs.streamer
            && !s(&self.active, "code").is_empty()
            && (!flag(&self.active, "is_nsfw") || self.nav.nsfw)
    }

    pub(crate) fn browse_photos(&mut self, clicked: Option<(i64, &str)>) -> bool {
        if !self.can_browse_photos() {
            return false;
        }
        let mut browser = Box::<Browser>::default();
        browser.refresh(self);
        if let Some((message, url)) = clicked {
            let Some(index) = browser.find(message, url) else {
                return false;
            };
            browser.open(index);
        }
        self.media.viewer = None;
        self.media.browser = Some(browser);
        true
    }

    fn jump_to_photo(&mut self, id: i64) {
        if self.messages.iter().any(|m| m["id"] == id) {
            self.nav.find = false;
            self.nav.focus_find = false;
            self.nav.lookup = None;
            self.filter.clear();
            self.search.clear();
            self.nav.scroll_latest = false;
            self.nav.anchor = Some(id);
        }
    }

    pub(super) fn show_browser(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(mut browser) = self.media.browser.take() else {
            return;
        };
        if !self.can_browse_photos() || s(&self.active, "code") != browser.room {
            return;
        }
        browser.sync(self);
        let grid = browser.selected.is_none();
        let margin = if grid { 16. } else { 10. };
        let size = (ctx.content_rect().size() - eg::Vec2::splat(2. * margin + 32.)).min(if grid {
            eg::vec2(920., 710.)
        } else {
            eg::Vec2::INFINITY
        });
        let modal = eg::Modal::new("shared-media".into())
            .backdrop_color(C::from_black_alpha(212))
            .frame(
                eg::Frame::new()
                    .fill(if grid { p.bg } else { p.rail })
                    .corner_radius(14)
                    .inner_margin(margin as i8),
            )
            .show(ctx, |ui| {
                ui.set_width(size.x);
                ui.set_height(size.y);
                if grid {
                    browser.grid(ui, p, self, size)
                } else {
                    browser.photo(ui, p, self, size)
                }
            });
        if modal.should_close() || matches!(modal.inner, Event::Close) {
            return;
        }
        match modal.inner {
            Event::Jump(id) => {
                self.jump_to_photo(id);
                return;
            }
            Event::Save(file) => self.retrieve(file),
            Event::Earlier => {
                if let Some(before) = self.messages.first().and_then(|m| m["id"].as_i64()) {
                    self.history(Some(before), None);
                }
            }
            _ => {}
        }
        self.media.browser = Some(browser);
    }
}

impl Browser {
    fn tile(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
        n: usize,
        size: eg::Vec2,
        strip: bool,
    ) -> bool {
        let photo = &self.photos[self.results[n]];
        let (area, r) = ui.allocate_exact_size(size, eg::Sense::click());
        if !ui.is_rect_visible(area) {
            return false;
        }
        let name = photo.name();
        let description = format!("{} · {}\n{name}", photo.who, photo.when);
        let selected = self.selected == Some(n);
        r.widget_info(|| {
            eg::WidgetInfo::selected(eg::WidgetType::Button, r.enabled(), selected, &description)
        });
        let paint = ui.painter_at(area);
        paint.rect_filled(area, 8, p.input);
        let mut retry = false;
        let image = if strip { area.shrink(3.) } else { area };
        match photo.load(app, ui.ctx(), true) {
            Load::Ready(texture) => {
                w::picture(&paint, image, &texture, 7);
                if !strip {
                    let bar =
                        eg::Rect::from_min_max(area.left_bottom() - eg::vec2(0., 26.), area.max);
                    paint.rect_filled(
                        bar,
                        eg::CornerRadius {
                            nw: 0,
                            ne: 0,
                            sw: 7,
                            se: 7,
                        },
                        C::from_black_alpha(177),
                    );
                    paint.text(
                        bar.left_center() + eg::vec2(9., 0.),
                        eg::Align2::LEFT_CENTER,
                        preview(&photo.who, ((bar.width() - 28.) / 8.) as usize),
                        eg::FontId::proportional(12.),
                        C::WHITE,
                    );
                    if photo.picture.file.as_ref().is_some_and(|f| f.encrypted) {
                        w::icon(
                            &paint,
                            bar.right_center() - eg::vec2(13., 0.),
                            i::LOCK_KEYHOLE,
                            13.,
                            C::WHITE,
                        );
                    }
                }
            }
            Load::Waiting => w::icon(&paint, area.center(), i::IMAGE, 18., p.muted),
            Load::Failed(_) => {
                retry = true;
                w::icon(&paint, area.center(), i::REFRESH_CW, 18., p.secondary);
            }
        }
        if selected || r.hovered() || r.has_focus() {
            paint.rect_stroke(
                area,
                8,
                (2_f32, if selected { p.accent } else { p.text }),
                eg::StrokeKind::Inside,
            );
        }
        let tip = if retry {
            format!("Retry image\n{description}")
        } else {
            description
        };
        if w::hand(r).on_hover_text(tip).clicked() {
            if retry {
                app.media.retry(&photo.picture.url);
            }
            return true;
        }
        false
    }

    fn grid(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, size: eg::Vec2) -> Event {
        let mut event = Event::None;
        ui.horizontal(|ui| {
            ui.label(w::glyph(i::IMAGES, 20., p.accent));
            ui.label(bold("Shared media", 19.).color(p.text));
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if w::tool(ui, p, i::X, "Close shared media", false).clicked() {
                    event = Event::Close;
                }
                let n = self.results.len();
                let count = if n == 1 {
                    "1 photo".into()
                } else {
                    format!("{n} photos")
                };
                ui.label(R::new(count).color(p.secondary).size(13.));
            });
        });
        ui.add_space(5.);
        ui.horizontal(|ui| {
            let earlier = app.nav.older && !app.messages.is_empty() && app.retry.is_none();
            let reserve =
                if earlier { 114. } else { 0. } + if self.query.is_empty() { 0. } else { 38. };
            let search = ui.edit(
                eg::TextEdit::singleline(&mut self.query)
                    .desired_width((size.x - reserve - 24.).max(75.))
                    .margin(8)
                    .hint_text("Search by name or filename")
                    .char_limit(90)
                    .id_salt("shared-search"),
            );
            let clear =
                !self.query.is_empty() && w::tool(ui, p, i::X, "Clear search", false).clicked();
            if clear {
                self.query.clear();
                search.request_focus();
            }
            if search.changed() || clear {
                self.filter();
            }
            if search.lost_focus()
                && ui.input(|i| i.key_pressed(eg::Key::Enter))
                && !self.results.is_empty()
            {
                self.open(self.results.len() - 1);
            }
            if earlier {
                let button = eg::Button::new(if app.nav.loading {
                    "Loading…"
                } else {
                    "Load earlier"
                })
                .min_size(eg::vec2(98., 32.));
                if w::hand(ui.add_enabled(!app.nav.loading, button))
                    .on_hover_text("Load an earlier page of this conversation")
                    .clicked()
                {
                    event = Event::Earlier;
                }
            }
        });
        ui.add_space(6.);
        if self.results.is_empty() {
            let text = if self.photos.is_empty() {
                "No photos in the loaded messages"
            } else {
                "No matching photos"
            };
            let area = ui.available_rect_before_wrap();
            w::icon(
                ui.painter(),
                area.center() - eg::vec2(0., 22.),
                i::IMAGES,
                26.,
                p.muted,
            );
            ui.painter().text(
                area.center() + eg::vec2(0., 13.),
                eg::Align2::CENTER_CENTER,
                text,
                eg::FontId::proportional(14.),
                p.secondary,
            );
            return event;
        }
        let gap = 7.;
        let width = ui.available_width() - 14.;
        let cols = (width / 143.).floor().clamp(2., 6.) as usize;
        let cell = (width - gap * (cols - 1) as f32) / cols as f32;
        let height = (cell * 0.78).min(150.);
        ui.spacing_mut().item_spacing.y = gap;
        let mut scroll = eg::ScrollArea::vertical()
            .id_salt("shared-media-grid")
            .auto_shrink([false, false])
            .max_height(ui.available_height());
        if let Some(index) = self.scroll_to.take() {
            let offset =
                (index / cols) as f32 * (height + gap) - (ui.available_height() - height) / 2.;
            scroll = scroll.vertical_scroll_offset(offset.max(0.));
        }
        scroll.show_rows(ui, height, self.results.len().div_ceil(cols), |ui, rows| {
            for row in rows {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for n in row * cols..((row + 1) * cols).min(self.results.len()) {
                        if self.tile(ui, p, app, n, eg::vec2(cell, height), false) {
                            self.open(n);
                        }
                    }
                });
            }
        });
        event
    }
}

impl Browser {
    fn photo(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, size: eg::Vec2) -> Event {
        if ui.input_mut(|s| s.consume_key(eg::Modifiers::NONE, eg::Key::ArrowLeft)) {
            self.step(-1);
        }
        if ui.input_mut(|s| s.consume_key(eg::Modifiers::NONE, eg::Key::ArrowRight)) {
            self.step(1);
        }
        let Some(n) = self.selected else {
            return Event::None;
        };
        let item = &self.photos[self.results[n]];
        let total = self.results.len();
        let mut event = Event::None;
        let mut grid = false;
        ui.spacing_mut().item_spacing.y = 7.;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            grid = w::tool(ui, p, i::IMAGES, "Back to shared media", false).clicked();
            ui.label(bold(format!("{} / {total}", n + 1), 13.).color(p.secondary));
            ui.separator();
            if w::tool(ui, p, i::ZOOM_OUT, "Zoom out", false).clicked() {
                self.zoom /= 1.25;
            }
            if size.x > 510. {
                ui.label(
                    R::new(format!("{:.0}%", self.zoom * 100.))
                        .size(13.)
                        .color(p.muted),
                );
            }
            if w::tool(ui, p, i::ZOOM_IN, "Zoom in", false).clicked() {
                self.zoom *= 1.25;
            }
            if w::tool(ui, p, i::MAXIMIZE, "Fit to window", false).clicked() {
                self.zoom = 1.;
                self.pan = eg::Vec2::ZERO;
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if w::tool(ui, p, i::X, "Close", false).clicked() {
                    event = Event::Close;
                }
                let jump = if size.x >= 600. {
                    w::labeled(ui, p, i::MESSAGE_SQUARE, "Go to message", false, 145., 30.)
                } else {
                    w::tool(ui, p, i::MESSAGE_SQUARE, "Go to message", false)
                };
                if jump.clicked() {
                    event = Event::Jump(item.message);
                }
                if let Some(file) = &item.picture.file {
                    let save = ui.add_enabled_ui(!app.files.busy(), |ui| {
                        w::tool(ui, p, i::DOWNLOAD, "Save original", false)
                    });
                    if save.inner.clicked() {
                        event = Event::Save(file.clone());
                    }
                }
            });
        });
        let subtitle = [item.who.as_str(), item.when.as_str(), item.name()]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join("   ·   ");
        ui.add(eg::Label::new(R::new(&subtitle).size(13.).color(p.secondary)).truncate())
            .on_hover_text(subtitle);
        let strip = total > 1;
        let area = eg::vec2(
            size.x,
            (ui.available_height() - if strip { 65. } else { 0. }).max(50.),
        );
        let image = item.load(app, ui.ctx(), false);
        match image {
            Load::Ready(tex) => canvas(ui, area, &tex, &mut self.zoom, &mut self.pan),
            Load::Waiting => {
                let (rect, _) = ui.allocate_exact_size(area, eg::Sense::hover());
                if let Load::Ready(tex) = item.load(app, ui.ctx(), true) {
                    let full = tex.size_vec2();
                    let fitted = full * (area.x / full.x).min(area.y / full.y);
                    w::picture(
                        ui.painter(),
                        eg::Rect::from_center_size(rect.center(), fitted),
                        &tex,
                        0,
                    );
                }
                ui.put(
                    eg::Rect::from_center_size(rect.center(), eg::Vec2::splat(28.)),
                    eg::Spinner::new().color(p.accent),
                );
            }
            Load::Failed(error) => {
                let (rect, _) = ui.allocate_exact_size(area, eg::Sense::hover());
                let retry = ui.put(
                    eg::Rect::from_center_size(rect.center(), eg::vec2(128., 32.)),
                    eg::Button::new("Retry image"),
                );
                if w::hand(retry).on_hover_text(error).clicked() {
                    app.media.retry(&item.picture.url);
                }
            }
        }
        if strip {
            self.strip(ui, p, app, n);
        }
        if grid {
            self.scroll_to = self.selected.take();
        }
        event
    }

    fn strip(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, n: usize) {
        let total = self.results.len();
        let cells = (((ui.available_width() - 86.) / 62.).floor() as usize)
            .clamp(1, 11)
            .min(total);
        let first = n.saturating_sub(cells / 2).min(total - cells);
        let mut chosen = None;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            ui.add_space(((ui.available_width() - 78. - cells as f32 * 62.) * 0.5).max(0.));
            if ui
                .add_enabled_ui(n > 0, |ui| {
                    w::tool(ui, p, i::CHEVRON_LEFT, "Previous photo   ←", false)
                })
                .inner
                .clicked()
            {
                chosen = n.checked_sub(1);
            }
            for index in first..first + cells {
                if self.tile(ui, p, app, index, eg::vec2(56., 50.), true) {
                    chosen = Some(index);
                }
            }
            if ui
                .add_enabled_ui(n + 1 < total, |ui| {
                    w::tool(ui, p, i::CHEVRON_RIGHT, "Next photo   →", false)
                })
                .inner
                .clicked()
            {
                chosen = Some(n + 1);
            }
        });
        if let Some(index) = chosen {
            self.open(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chat() -> App {
        App {
            active: json!({"code":"examples"}),
            messages: vec![
                json!({"id":1,"username":"Amber","content":"![Harbour.png](/uploads/one.png)\n/uploads/two.jpg"}),
                json!({"id":2,"username":"Jules","content":"Check this out\nhttps://example.org/dusk.jpg"}),
                json!({"id":3,"username":"Amber","content":"[file:Sunrise.gif](/uploads/dawn.gif)"}),
            ],
            ..Default::default()
        }
    }
    #[test]
    fn browsing_includes_unloaded_photos_and_rechecks_changed_messages() {
        let mut app = chat();
        assert!(app.browse_photos(Some((1, "/uploads/two.jpg"))));
        let mut b = app.media.browser.take().unwrap();
        assert_eq!(b.selected, Some(1));
        assert_eq!(b.results.len(), 4);
        b.zoom = 3.;
        b.pan = eg::vec2(23., 0.);
        b.step(1);
        assert_eq!(b.current().unwrap().message, 2);
        assert_eq!(b.zoom, 1.);
        assert_eq!(b.pan, eg::Vec2::ZERO);
        app.messages
            .insert(0, json!({"id":8,"content":"/uploads/older.jpg"}));
        b.refresh(&app);
        assert_eq!(b.selected, Some(3));
        assert_eq!(b.current().unwrap().message, 2);
        app.messages[2]["content"] = json!("Photo removed");
        b.refresh(&app);
        assert!(b.current().is_none());
        b.query = "AMBER".into();
        b.filter();
        assert_eq!(b.results.len(), 3);
        b.open(1);
        b.step(1);
        assert_eq!(b.current().unwrap().message, 3);
        b.step(1);
        assert_eq!(b.current().unwrap().message, 3);
        b.query = "arbOUR".into();
        b.filter();
        assert_eq!(b.results.len(), 1);
        app.media.browser = Some(b);
        app.remove_message(&json!(1));
        assert!(app.media.browser.as_ref().unwrap().dirty);
        app.media.background(true);
        assert!(app.media.browser.is_none());
    }

    #[test]
    fn private_temporary_locked_and_spoiler_media_cannot_leak_to_the_grid() {
        let mut app = chat();
        app.messages = vec![
            json!({"id":1,"content":"spoiler-img:/uploads/secret.png"}),
            json!({"id":2,"content":"||\n/uploads/spoiler.png\n||\n||https://example.org/secret.jpg||"}),
            json!({"id":3,"content":"\u{60}\u{60}\u{60}\n/uploads/code.png\n\u{60}\u{60}\u{60}\n<https://example.org/suppressed.jpg>"}),
            json!({"id":4,"content":"/uploads/a.png","burn_seconds":10}),
            json!({"id":5,"content":"/uploads/b.png","destruct_at":"2030-01-01 11:20:00"}),
            json!({"id":6,"content":"e2e-img:image/png:/uploads/locked"}),
            json!({"id":7,"content":"/uploads/d.png","encrypted":true}),
            json!({"id":8,"content":"/uploads/stickers/cat.png"}),
            json!({"id":9,"content":"/uploads/f.png","_unverified":true}),
            json!({"id":10,"content":"/uploads/g.png","channelCode":"other"}),
            json!({"id":11,"content":"/uploads/deleted.png","deleted":true}),
            json!({"id":12,"content":"https://example.org/private.png","_opened":true}),
        ];
        assert!(app.browse_photos(None));
        assert!(app.media.browser.as_ref().unwrap().photos.is_empty());
        assert!(!app.browse_photos(Some((1, "/uploads/secret.png"))));
        let mut app = chat();
        app.active["is_dm"] = json!(true);
        assert!(app.browse_photos(None));
        assert_eq!(app.media.browser.as_ref().unwrap().photos.len(), 3);
        app.active["is_dm"] = json!(false);
        app.active["parent_channel_id"] = json!(15);
        assert!(app.browse_photos(None));
        assert_eq!(app.media.browser.as_ref().unwrap().photos.len(), 3);
        app.active["is_nsfw"] = json!(1);
        assert!(!app.browse_photos(None));
        app.nav.nsfw = true;
        assert!(app.browse_photos(None));
        app.prefs.streamer = true;
        assert!(!app.browse_photos(None));
    }

    #[test]
    fn new_messages_only_extend_matching_photos_and_never_shift_the_selection() {
        let mut app = chat();
        let mut browser = Browser::default();
        browser.refresh(&app);
        browser.query = "amber".into();
        browser.filter();
        browser.open(1);
        browser.zoom = 2.;
        for n in 4..104 {
            app.messages.push(json!({"id":n,"content":"Ordinary chat"}));
            browser.sync(&app);
        }
        assert_eq!(browser.scanned, 103);
        assert_eq!(browser.photos.len(), 4);
        assert_eq!(browser.results.len(), 3);
        for (id, who) in [(104, "River"), (105, "Amber")] {
            app.messages
                .push(json!({"id":id,"username":who,"content":"/uploads/river.png"}));
        }
        browser.sync(&app);
        assert_eq!(browser.results.len(), 4);
        assert_eq!(browser.photos.len(), 6);
        assert_eq!(browser.current().unwrap().picture.url, "/uploads/two.jpg");
        assert_eq!(browser.zoom, 2.);
        browser.dirty = true;
        app.messages[0]["content"] = json!("Edited");
        browser.sync(&app);
        assert!(browser.current().is_none());
        assert_eq!(browser.results.len(), 2);
    }

    #[test]
    fn jump_clears_search_without_clearing_the_draft() {
        let mut app = chat();
        app.draft = "My unfinished message".into();
        app.nav.lookup = Some(vec![]);
        app.nav.find = true;
        app.filter = "Something else".into();
        app.nav.scroll_latest = true;
        app.jump_to_photo(3);
        assert_eq!(app.nav.anchor, Some(3));
        assert!(!app.nav.scroll_latest && !app.nav.find);
        assert!(app.nav.lookup.is_none() && app.filter.is_empty());
        assert_eq!(app.draft, "My unfinished message");
    }

    #[test]
    fn arrow_keys_select_a_photo_across_rows_and_escape_closes() {
        let mut app = chat();
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let p = Palette::default();
        let paint = |app: &mut App, button: Option<eg::Key>| {
            let events = button
                .into_iter()
                .flat_map(|key| {
                    [true, false].map(|pressed| eg::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Default::default(),
                    })
                })
                .collect();
            let _ = ctx.run_ui(
                eg::RawInput {
                    screen_rect: Some(eg::Rect::from_min_size(
                        eg::Pos2::ZERO,
                        eg::vec2(520., 480.),
                    )),
                    events,
                    ..Default::default()
                },
                |_| app.lightbox(&ctx, p),
            );
        };
        app.browse_photos(Some((1, "/uploads/two.jpg")));
        paint(&mut app, None);
        paint(&mut app, None);
        paint(&mut app, Some(eg::Key::ArrowRight));
        assert_eq!(
            app.media
                .browser
                .as_ref()
                .unwrap()
                .current()
                .unwrap()
                .message,
            2
        );
        paint(&mut app, Some(eg::Key::ArrowLeft));
        assert_eq!(app.media.browser.as_ref().unwrap().selected, Some(1));
        paint(&mut app, Some(eg::Key::Escape));
        assert!(app.media.browser.is_none());
        app.browse_photos(None);
        paint(&mut app, None);
        app.active["code"] = json!("changed");
        paint(&mut app, None);
        assert!(app.media.browser.is_none());
    }
}
