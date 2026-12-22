use super::*;
use crate::{
    admin::library,
    chat::preview,
    flag,
    media::{external, Load},
    protocol,
    theme::bold,
    Value, R,
};
use std::sync::mpsc::{self, Receiver};

#[derive(Debug)]
struct ResultItem {
    title: String,
    thumb: String,
    value: String,
}
fn gifs(data: &Value) -> Result<Vec<ResultItem>, String> {
    let rows = data["results"]
        .as_array()
        .ok_or("The server didn’t return any GIFs.")?;
    Ok(rows
        .iter()
        .take(36)
        .filter_map(|row| {
            let thumb = s(row, "tiny");
            let full = s(row, "full");
            let value = if full.is_empty() { thumb } else { full };
            if !safe(thumb) || !safe(value) {
                return None;
            }
            Some(ResultItem {
                title: preview(s(row, "title"), 72),
                thumb: thumb.into(),
                value: value.into(),
            })
        })
        .collect())
}
fn safe(s: &str) -> bool {
    s.starts_with("https://") && !s.contains(char::is_whitespace) && external(s).is_some()
}
fn search(host: &str, token: &str, sticker: bool, q: &str) -> Result<Vec<ResultItem>, String> {
    if sticker {
        return library::list(host, token, true).map(|items| {
            items
                .into_iter()
                .map(|a| ResultItem {
                    title: format!("{} · {}", a.name, a.pack),
                    thumb: a.url.clone(),
                    value: a.url,
                })
                .collect()
        });
    }
    let path = if q.trim().is_empty() {
        "/api/gif/trending?limit=30".into()
    } else {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("q", q.trim())
            .append_pair("limit", "30")
            .finish();
        format!("/api/gif/search?{query}")
    };
    gifs(&protocol::get_json(host, &path, Some(token))?)
}

pub(super) struct Gallery {
    pub sticker: bool,
    query: String,
    last: Option<String>,
    recv: Option<Receiver<Result<Vec<ResultItem>, String>>>,
    items: Vec<ResultItem>,
    problem: String,
    mode_link: bool,
    first: bool,
    revision: u64,
}
impl Gallery {
    pub fn new(sticker: bool, query: String) -> Self {
        Self {
            sticker,
            query,
            last: None,
            recv: None,
            items: Vec::new(),
            problem: String::new(),
            mode_link: false,
            first: true,
            revision: 0,
        }
    }
    fn start(&mut self, app: &App, ctx: &eg::Context) {
        let query = self.query.trim().to_owned();
        self.last = Some(query.clone());
        self.items.clear();
        self.problem.clear();
        self.revision += 1;
        let (host, token, ctx, sticker) = (
            app.host.clone(),
            app.token.clone(),
            ctx.clone(),
            self.sticker,
        );
        let (tx, rx) = mpsc::channel();
        self.recv = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(search(&host, &token, sticker, &query));
            ctx.request_repaint();
        });
    }
    fn tile(&self, ui: &mut eg::Ui, p: Palette, app: &App, item: &ResultItem, width: f32) -> bool {
        let height = if self.sticker {
            width + 21.
        } else {
            width * 0.72
        };
        let (rect, r) = ui.allocate_exact_size(eg::vec2(width, height), eg::Sense::click());
        if !ui.is_rect_visible(rect) {
            return false;
        }
        let area = if self.sticker {
            eg::Rect::from_min_size(rect.min, eg::Vec2::splat(width))
        } else {
            rect
        };
        let active = r.hovered() || r.has_focus();
        ui.painter()
            .rect_filled(rect, 10, if active { p.active } else { p.nav });
        let label;
        let accessible = if self.sticker {
            label = format!("Send sticker · {}", item.title);
            &label
        } else if item.title.is_empty() {
            "Insert GIF"
        } else {
            &item.title
        };
        r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), accessible));
        let mut retry = false;
        let size = if self.sticker {
            crate::files::STICKER_SIZE
        } else {
            256
        };
        match app.media.image(ui.ctx(), &item.thumb, None, size, true) {
            Load::Ready(t) => {
                let inset = area.shrink(if self.sticker { 9. } else { 2. });
                let aspect = inset.size() / t.size_vec2();
                let bounds = eg::Align2::CENTER_CENTER
                    .align_size_within_rect(t.size_vec2() * aspect.x.min(aspect.y), inset);
                w::picture(ui.painter(), bounds, &t, 7);
            }
            Load::Waiting => {
                w::icon(ui.painter(), area.center(), i::IMAGES, 20., p.muted);
            }
            Load::Failed(_) => {
                retry = true;
                ui.painter_at(area).text(
                    area.center(),
                    eg::Align2::CENTER_CENTER,
                    "Retry preview",
                    eg::FontId::proportional(12.),
                    p.secondary,
                );
            }
        }
        if self.sticker {
            ui.painter_at(rect).text(
                rect.center_bottom() - eg::vec2(0., 6.),
                eg::Align2::CENTER_BOTTOM,
                preview(item.title.split(" · ").next().unwrap_or_default(), 14),
                eg::FontId::proportional(12.),
                p.secondary,
            );
        }
        if active {
            ui.painter().rect_stroke(
                rect,
                10,
                eg::Stroke::new(1.5_f32, p.accent),
                eg::StrokeKind::Inside,
            );
        }
        let clicked = w::hand(r).on_hover_text(accessible).clicked();
        if retry && clicked {
            app.media.retry(&item.thumb);
        }
        clicked && !retry
    }
    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &mut App, height: f32) -> bool {
        let available = app.nav.gif_search != Some(false);
        if !self.sticker {
            ui.horizontal_wrapped(|ui| {
                if available {
                    if w::hand(ui.selectable_value(&mut self.mode_link, false, "Search GIFs"))
                        .changed()
                    {
                        self.query.clear();
                    }
                    if w::hand(ui.selectable_value(&mut self.mode_link, true, "Paste a link"))
                        .changed()
                    {
                        self.query.clear();
                    }
                } else {
                    ui.label(
                        R::new("GIF search is off on this server. You can still insert a link.")
                            .size(13.)
                            .color(p.secondary),
                    );
                    self.mode_link = true;
                }
            });
        }
        let mut submit = false;
        ui.horizontal(|ui| {
            let hint = if self.sticker {
                "Find a sticker or pack"
            } else if self.mode_link {
                "https://…"
            } else {
                "Search for a GIF"
            };
            let w = (ui.available_width() - if self.sticker { 18. } else { 128. }).max(120.);
            let input = ui.edit(
                eg::TextEdit::singleline(&mut self.query)
                    .char_limit(if self.mode_link { 2048 } else { 100 })
                    .margin(9)
                    .hint_text(hint)
                    .desired_width(w),
            );
            if self.first {
                input.request_focus();
            }
            if !self.sticker {
                submit = input.lost_focus() && ui.input(|i| i.key_pressed(eg::Key::Enter))
                    || w::labeled(
                        ui,
                        p,
                        if self.mode_link { i::PLUS } else { i::SEARCH },
                        if self.mode_link { "Insert" } else { "Search" },
                        true,
                        96.,
                        35.,
                    )
                    .clicked();
            }
        });
        if self.mode_link {
            self.first = false;
            if submit && safe(self.query.trim()) {
                app.insert_option(ui.ctx(), self.query.trim());
                return true;
            }
            if !self.query.is_empty() && !safe(self.query.trim()) {
                ui.colored_label(p.danger, "Enter a complete HTTPS link.");
            }
            return false;
        }
        let dm = flag(&app.active, "is_dm");
        if dm && !self.sticker {
            ui.label(R::new("Your server and its GIF provider receive the search. The message itself is encrypted.").size(12.).color(p.secondary));
        }
        if (self.first && (self.sticker || !dm) || submit) && self.recv.is_none() {
            self.start(app, ui.ctx());
        }
        self.first = false;
        if let Some(rx) = &self.recv {
            match rx.try_recv() {
                Ok(Ok(v)) => self.items = v,
                Err(mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                    return false;
                }
                _ => {
                    self.problem =
                        "Couldn’t load the library. Check your connection or try again.".into()
                }
            }
            self.recv = None;
        }
        if self.last.is_none() {
            return false;
        }
        if !self.problem.is_empty() {
            ui.colored_label(p.danger, &self.problem);
            if w::hand(ui.button("Retry")).clicked() {
                self.start(app, ui.ctx());
            }
            return false;
        }
        let q = self.query.trim().to_lowercase();
        let filtered = self
            .items
            .iter()
            .filter(|a| !self.sticker || q.is_empty() || a.title.to_lowercase().contains(&q))
            .collect::<Vec<_>>();
        if filtered.is_empty() {
            ui.label(bold("No results", 14.));
            return false;
        }
        let mut chosen = None;
        if self.sticker {
            ui.label(
                R::new("Choose a sticker to send it on its own. Your draft stays here.")
                    .color(p.secondary)
                    .size(12.),
            );
        }
        let gap = 7.;
        let width = ui.available_width() - 14.;
        let count = (width / if self.sticker { 110. } else { 145. })
            .floor()
            .clamp(2., 5.) as usize;
        let cell = (width - gap * (count - 1) as f32) / count as f32;
        let h = if self.sticker {
            cell + 21.
        } else {
            cell * 0.72
        };
        eg::ScrollArea::vertical()
            .id_salt((
                "result-tiles",
                self.revision,
                if self.sticker { &q } else { "" },
            ))
            .auto_shrink([false, true])
            .max_height((height - 107.).max(104.))
            .show_rows(ui, h, filtered.len().div_ceil(count), |ui, range| {
                for n in range {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for item in filtered.iter().skip(n * count).take(count) {
                            if self.tile(ui, p, app, item, cell) {
                                chosen = Some(item.value.clone());
                            }
                        }
                    });
                }
            });
        if let Some(value) = chosen {
            if self.sticker {
                if app.send_sticker(&value) {
                    return true;
                }
                self.problem = std::mem::take(&mut app.status);
                return false;
            }
            let split = " ";
            let range = &app.options.selection;
            let before = if range.start > 0 { split } else { "" };
            let after = if range.end < app.draft.chars().count() {
                split
            } else {
                ""
            };
            app.insert_option(ui.ctx(), &format!("{before}{value}{after}"));
            return true;
        }
        false
    }
}

impl App {
    // Undo and delivery recovery return a normal message body. Show the same
    // image as the picker and timeline, without exposing the upload path.
    pub(super) fn sticker_draft(&mut self, ui: &mut eg::Ui, p: Palette, available: bool) {
        let path = self.draft.trim().to_owned();
        self.delivery_chips(ui, p);
        ui.add_enabled_ui(available, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (tile, response) =
                    ui.allocate_exact_size(eg::Vec2::splat(56.), eg::Sense::click());
                match self
                    .media
                    .image(ui.ctx(), &path, None, crate::files::STICKER_SIZE, true)
                {
                    Load::Ready(tex) => {
                        let size = tex.size_vec2();
                        let scale = tile.size() / size;
                        let rect =
                            eg::Rect::from_center_size(tile.center(), size * scale.x.min(scale.y));
                        w::picture(ui.painter(), rect, &tex, 0);
                    }
                    Load::Waiting => w::icon(ui.painter(), tile.center(), i::IMAGES, 20., p.muted),
                    Load::Failed(reason) => {
                        w::icon(ui.painter(), tile.center(), i::REFRESH_CW, 20., p.muted);
                        if w::hand(response).on_hover_text(reason).clicked() {
                            self.media.retry(&path);
                        }
                    }
                }
                let send = w::hand(ui.button("Send sticker"));
                if available && self.nav.composer_focus {
                    send.request_focus();
                    self.nav.composer_focus = false;
                }
                let remove = w::hand(ui.button("Remove"));
                let cancel = remove.clicked()
                    || available
                        && (send.has_focus() || remove.has_focus())
                        && ui.input_mut(|s| s.consume_key(eg::Modifiers::NONE, eg::Key::Escape));
                if cancel || send.clicked() && self.send_sticker(&path) {
                    self.draft.clear();
                    self.nav.composer_focus = true;
                }
            });
        });
    }

    fn send_sticker(&mut self, path: &str) -> bool {
        if !crate::files::sticker(path)
            || !self.text_post()
            || self.active["media_enabled"] == 0
            || self.active["media_enabled"] == false
            || !self.can_post()
            || self.tx.is_none()
            || self.retry.is_some()
            || self.files.busy()
            || self.files.picture.open()
            || self.note.is_some()
        {
            self.status = "Can't send a sticker here right now. Your draft is unchanged.".into();
            return false;
        }
        // Haven renders a standalone same-server upload path as a sticker.
        // Use the ordinary send path for reply, timer, undo and DM encryption,
        // keeping any unsent text and attachment out of this message.
        let draft = std::mem::replace(&mut self.draft, path.to_owned());
        let attachment = self.files.pending.take();
        self.submit();
        let sent = self.draft.is_empty();
        self.draft = draft;
        self.files.pending = attachment;
        sent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sticker_is_a_standalone_image_and_never_sends_the_existing_draft() {
        let (tx, mut rx) = crate::protocol::commands();
        let mut app = App {
            active: json!({"code":"green","id":7,"text_enabled":1,"media_enabled":1}),
            identity: json!({"id":1}),
            draft: "Still typing".into(),
            tx: Some(tx),
            ..App::default()
        };
        app.files.pending = Some(Pending::Disk("draft.txt".into()));
        app.nav.reply = Some(json!({"id":19}));
        app.options.delivery.silent = true;
        let path = "/uploads/stickers/wave.webp";
        assert!(app.send_sticker(path));
        let (name, payload) = rx.try_recv().unwrap();
        assert_eq!(name, "send-message");
        assert_eq!(
            payload,
            json!({"code":"green","content":path,"replyTo":19,"silent":true})
        );
        assert_eq!(app.draft, "Still typing");
        assert!(app.files.pending.is_some());
        assert!(app.nav.reply.is_none());
        let file = crate::files::parse_at(s(&payload, "content"), "https://example.org").unwrap();
        assert!(file.image && crate::files::sticker(&file.path));
        assert_eq!(preview(&file.path, 20), "Sticker");
        for bad in [
            "/uploads/photo.jpg",
            "/uploads/stickers/../file.png",
            "/uploads/stickers/clip.wav",
            "https://example.org/uploads/stickers/1.gif",
        ] {
            assert!(!app.send_sticker(bad));
        }
        app.active["media_enabled"] = json!(0);
        assert!(!app.send_sticker(path));
        assert!(rx.try_recv().is_err());
        assert_eq!(app.draft, "Still typing");
        assert!(app.files.pending.is_some());
    }
    #[test]
    fn gif_results_must_have_safe_preview_and_selection_urls() {
        let items = gifs(&json!({"results":[
            {"tiny":"https://example.org/1.webp","full":"https://example.org/1.gif"},
            {"tiny":"javascript:bad","full":"https://example.org/2.gif"},
            {"tiny":"https://example.org/3.webp","full":"file:///secret"},
            {"tiny":"https://example.org/4.webp","full":"https://example.org/4.gif\n@everyone"}
        ]}))
        .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].value, "https://example.org/1.gif");
    }
}
