//! Shared media belongs to one loaded conversation. Store message and file
//! references, never a second set of image textures or decryption keys.
use super::*;
use crate::{messages, s, time_ui, widgets::EditMenu as _};

mod catalog;
mod index;
mod list;
use index::{Index, Item, Section};

#[derive(Default)]
pub(crate) struct Browser {
    pub(crate) motion: crate::motion::Photo,
    room: String,
    index: Index,
    catalog: Option<catalog::Catalog>,
    section: Section,
    saving: bool,
    finished: Option<std::time::Instant>,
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
    Perform(i64, Action),
    Stop,
    Jump(i64),
    Earlier,
}

impl Browser {
    fn extend_results(&mut self, start: usize) {
        let query = self.query.trim().to_lowercase();
        self.results.extend(
            self.index
                .items(self.section)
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
        if self.section != Section::Photos {
            return None;
        }
        self.results.iter().position(|&i| {
            let pic = &self.index.photos[i];
            pic.message == id && pic.url() == url
        })
    }
    fn ensure_section(&mut self) -> bool {
        if !self.index.items(self.section).is_empty() {
            return false;
        }
        let next = self.index.available().next().unwrap_or_default();
        let changed = next != self.section;
        self.section = next;
        changed
    }
    // Normal traffic only appends rows. History replacement, pruning,
    // permission/key changes and edits explicitly invalidate the index.
    fn sync(&mut self, app: &App) {
        if self.dirty || app.messages.len() < self.scanned {
            self.refresh(app);
        } else if self.scanned < app.messages.len() {
            let start = self.index.items(self.section).len();
            for m in &app.messages[self.scanned..] {
                self.index.collect(app, m);
            }
            self.scanned = app.messages.len();
            if self.ensure_section() {
                self.filter();
            } else if self.index.items(self.section).len() > start {
                self.extend_results(start);
            }
        }
    }
    fn refresh(&mut self, app: &App) {
        let previous = self.current().map(|p| (p.message, p.url().to_owned()));
        let old_scroll = self.scroll_to.take();
        self.index = Index::default();
        for message in &app.messages {
            self.index.collect(app, message);
        }
        let switched = self.ensure_section();
        self.filter();
        if !self.room.is_empty() && !switched {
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
    fn current(&self) -> Option<&Item> {
        self.index.photos.get(*self.results.get(self.selected?)?)
    }
    fn open(&mut self, index: usize) {
        if self.section == Section::Photos && index < self.results.len() {
            self.motion = Default::default();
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
    pub(crate) fn can_browse_shared_media(&self) -> bool {
        !self.prefs.streamer
            && !s(&self.active, "code").is_empty()
            && (!flag(&self.active, "is_nsfw") || self.nav.nsfw)
    }

    pub(crate) fn browse_shared_media(&mut self, clicked: Option<(i64, &str)>) -> bool {
        if !self.can_browse_shared_media() {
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

    fn jump_to_media(&mut self, id: i64) {
        if self.messages.iter().any(|m| m["id"] == id) {
            self.nav.find = false;
            self.nav.focus_find = false;
            self.nav.lookup = None;
            self.filter.clear();
            self.search.clear();
            self.nav.scroll_latest = false;
            self.nav.anchor = Some(id);
        } else if self.can_index(s(&self.active, "code")) && id > 0 {
            self.nav.find = false;
            self.nav.focus_find = false;
            self.nav.lookup = None;
            self.nav.restore = None;
            self.filter.clear();
            self.search.clear();
            self.history(None, Some(id));
        }
    }

    pub(super) fn show_browser(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(mut browser) = self.media.browser.take() else {
            return;
        };
        if !self.can_browse_shared_media() || s(&self.active, "code") != browser.room {
            return;
        }
        browser.sync(self);
        if browser.selected.is_none() {
            browser.motion = Default::default();
        }
        let from_grid = browser.motion.in_grid();
        let mut transition = browser.motion.frame(ctx);
        if transition.done() {
            if !from_grid {
                return;
            }
            browser.scroll_to = browser.selected.take();
            browser.motion = Default::default();
            transition = browser.motion.frame(ctx);
        }
        let grid = browser.selected.is_none();
        // Going from the grid into its viewer should never flash the chat
        // underneath. Only the photo and controls move inside this surface.
        let backdrop = if from_grid { 1. } else { transition.amount };
        let margin = if grid { 16. } else { 10. };
        let size = (ctx.content_rect().size() - eg::Vec2::splat(2. * margin + 32.)).min(if grid {
            eg::vec2(920., 710.)
        } else {
            eg::Vec2::INFINITY
        });
        let id = eg::Id::new("shared-media");
        let modal = eg::Modal::new(id)
            .area(eg::Modal::default_area(id).fade_in(false))
            .backdrop_color(C::from_black_alpha(212).gamma_multiply(backdrop))
            .frame(
                eg::Frame::new()
                    .fill(if grid {
                        p.bg
                    } else {
                        p.rail.gamma_multiply(backdrop)
                    })
                    .corner_radius(14)
                    .inner_margin(margin as i8),
            )
            .show(ctx, |ui| {
                ui.multiply_opacity(transition.amount);
                if transition.closing {
                    ui.disable();
                }
                ui.set_width(size.x);
                ui.set_height(size.y);
                let event = if grid {
                    browser.grid(ui, p, self, size)
                } else {
                    browser.photo(ui, p, self, size, transition)
                };
                if browser.saving && !self.files.note.is_empty() {
                    browser.transfer_status(ui, p, &self.files.note, self.files.busy());
                }
                event
            });
        if modal.should_close() || matches!(modal.inner, Event::Close) {
            if !from_grid && browser.motion.reverse(ctx, transition) {
                self.media.browser = Some(browser);
            }
            return;
        }
        match modal.inner {
            Event::Jump(id) => {
                self.jump_to_media(id);
                return;
            }
            Event::Stop => self.player.stop(),
            Event::Perform(id, action) => {
                if let Some(m) = self.messages.iter().find(|m| m["id"] == id).cloned() {
                    let saving = matches!(action, Action::File(_)) && !self.files.busy();
                    self.action(ctx, m, action);
                    if saving {
                        browser.saving = self.files.busy();
                        browser.finished = None;
                    }
                }
            }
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
    ) -> Option<eg::Rect> {
        let photo = &self.index.photos[self.results[n]];
        let (area, r) = ui.allocate_exact_size(size, eg::Sense::click());
        if !ui.is_rect_visible(area) {
            return None;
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
                    if photo.file().is_some_and(|f| f.encrypted) {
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
                app.media.retry(photo.url());
                return None;
            }
            return Some(image);
        }
        None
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
                if app.player.active.as_ref().is_some_and(|a| {
                    matches!(a.key, crate::notes::Key::Message(..)) && a.position().1
                }) && w::tool(ui, p, i::SQUARE_STOP, "Stop audio", false).clicked()
                {
                    event = Event::Stop;
                }
                if self.catalog.is_none() {
                    let count = self.section.count(self.results.len());
                    ui.label(R::new(count).color(p.secondary).size(13.));
                }
            });
        });
        if let Some(output) = self.browse_catalog(ui, p, app) {
            return if matches!(event, Event::None) {
                output
            } else {
                event
            };
        }
        self.tabs(ui, p);
        ui.add_space(5.);
        ui.horizontal(|ui| {
            let earlier = app.nav.older && !app.messages.is_empty() && app.retry.is_none();
            // Decide before editing. Typing the first character must not
            // briefly expand the modal to fit the clear button.
            let show_clear = !self.query.is_empty();
            let reserve = if earlier { 114. } else { 0. } + if show_clear { 38. } else { 0. };
            let search = ui.edit(
                eg::TextEdit::singleline(&mut self.query)
                    .desired_width((size.x - reserve - 24.).max(75.))
                    .margin(8)
                    .hint_text("Search by name or filename")
                    .char_limit(90)
                    .id_salt("shared-search"),
            );
            let clear = show_clear && w::tool(ui, p, i::X, "Clear search", false).clicked();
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
            let text = if self.index.items(self.section).is_empty() {
                "No media in the loaded messages"
            } else {
                match self.section {
                    Section::Photos => "No matching photos",
                    Section::Videos => "No matching videos",
                    Section::Audio => "No matching audio",
                    Section::Files => "No matching files",
                }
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
        if self.section != Section::Photos {
            return self.uploads(ui, p, app).unwrap_or(event);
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
                        if let Some(tile) = self.tile(ui, p, app, n, eg::vec2(cell, height), false)
                        {
                            self.open(n);
                            self.motion = crate::motion::Photo::from_tile(ui, tile, None);
                        }
                    }
                });
            }
        });
        event
    }
}

impl Browser {
    fn photo(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
        size: eg::Vec2,
        mut transition: crate::motion::PhotoFrame,
    ) -> Event {
        let original = self.selected;
        if !transition.closing
            && ui.input_mut(|s| s.consume_key(eg::Modifiers::NONE, eg::Key::ArrowLeft))
        {
            self.step(-1);
        }
        if !transition.closing
            && ui.input_mut(|s| s.consume_key(eg::Modifiers::NONE, eg::Key::ArrowRight))
        {
            self.step(1);
        }
        if self.selected != original {
            transition = self.motion.frame(ui.ctx());
        }
        let Some(n) = self.selected else {
            return Event::None;
        };
        let item = &self.index.photos[self.results[n]];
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
                if let Some(file) = item.file() {
                    let save = ui.add_enabled_ui(!app.files.busy(), |ui| {
                        w::tool(ui, p, i::DOWNLOAD, "Save original", false)
                    });
                    if save.inner.clicked() {
                        event = Event::Perform(item.message, Action::File(file.clone()));
                    }
                } else if w::tool(
                    ui,
                    p,
                    i::EXTERNAL_LINK,
                    "Open linked image in browser",
                    false,
                )
                .on_hover_text(item.url())
                .clicked()
                {
                    previews::open(ui, item.url());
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
            Load::Ready(tex) => canvas(ui, area, &tex, &mut self.zoom, &mut self.pan, transition),
            Load::Waiting => {
                let (rect, _) = ui.allocate_exact_size(area, eg::Sense::hover());
                if let Load::Ready(tex) = item.load(app, ui.ctx(), true) {
                    let full = tex.size_vec2();
                    let fitted = full * (area.x / full.x).min(area.y / full.y);
                    transition.paint(
                        ui,
                        rect,
                        eg::Rect::from_center_size(rect.center(), fitted),
                        &tex,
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
                    app.media.retry(item.url());
                }
            }
        }
        if strip {
            self.strip(ui, p, app, n);
        }
        if grid && !(self.motion.in_grid() && self.motion.reverse(ui.ctx(), transition)) {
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
                if self
                    .tile(ui, p, app, index, eg::vec2(56., 50.), true)
                    .is_some()
                {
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
mod tests;
