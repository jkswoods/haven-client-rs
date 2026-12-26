//! Audio and file attachments reuse chat's playback and download actions.
//! Only visible rows are laid out. Opening a list never transfers its files.
use super::*;
use std::time::{Duration, Instant};

const ROW: f32 = 66.;
const GAP: f32 = 8.;
impl Browser {
    pub(super) fn tabs(&mut self, ui: &mut eg::Ui, p: Palette) {
        if self.index.available().count() <= 1 {
            return;
        }
        let mut chosen = self.section;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            for section in self.index.available() {
                let active = section == self.section;
                let title =
                    bold(section.label(), 14.).color(if active { p.accent } else { p.secondary });
                let tab = eg::Button::new(title)
                    .fill(if active { p.active } else { p.bg })
                    .stroke(eg::Stroke::NONE)
                    .min_size(eg::vec2(76., 30.))
                    .selected(active);
                if w::hand(ui.add(tab)).clicked() {
                    chosen = section;
                }
            }
        });
        if self.section != chosen {
            self.section = chosen;
            self.filter();
        }
    }

    pub(super) fn uploads(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) -> Option<Event> {
        let mut scroll = eg::ScrollArea::vertical()
            .id_salt(("shared-uploads", &self.room, self.section))
            .auto_shrink([false, false])
            .max_height(ui.available_height());
        // Use the same order as chat and the grid. New arrivals only append
        // to the list, so a row cannot change under the pointer on arrival.
        if let Some(index) = self.scroll_to.take() {
            let bottom = (index + 1) as f32 * (ROW + GAP) - GAP;
            scroll = scroll.vertical_scroll_offset((bottom - ui.available_height()).max(0.));
        }
        let mut event = None;
        let group = self.index.items(self.section);
        ui.spacing_mut().item_spacing.y = GAP;
        scroll.show_rows(ui, ROW, self.results.len(), |ui, range| {
            for row in range {
                let item = &group[self.results[row]];
                let Some(file) = item.file() else {
                    continue;
                };
                ui.push_id((item.message, &file.path, row), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.;
                        let width = ui.available_width() - 14.;
                        let sender = (width * 0.23).clamp(112., 190.);
                        let body = (width - sender - 46.).max(135.);
                        let cell = eg::vec2(body, ROW);
                        let response = ui.allocate_ui_with_layout(
                            cell,
                            eg::Layout::top_down(eg::Align::Min),
                            |ui| {
                                if file.video() {
                                    crate::media_ui::video::ui::row(
                                        ui,
                                        p,
                                        file,
                                        app.files.busy(),
                                        body,
                                    )
                                } else if self.section == Section::Audio {
                                    app.audio_row(ui, p, item.message, file, body)
                                } else {
                                    file_row(ui, p, file, app.files.busy())
                                }
                            },
                        );
                        if let Some(action) = response.inner {
                            event = Some(Event::Perform(item.message, action));
                        }
                        ui.allocate_ui_with_layout(
                            eg::vec2(sender, ROW),
                            eg::Layout::top_down(eg::Align::Min),
                            |ui| {
                                // Reserve the whole column even for short names.
                                ui.set_width(sender);
                                ui.spacing_mut().item_spacing.y = 3.;
                                ui.add_space(11.);
                                ui.add(
                                    eg::Label::new(bold(&item.who, 14.).color(p.text)).truncate(),
                                )
                                .on_hover_text(&item.who);
                                ui.add(
                                    eg::Label::new(R::new(&item.when).size(12.).color(p.muted))
                                        .truncate(),
                                )
                                .on_hover_text(&item.when);
                            },
                        );
                        if w::tool(ui, p, i::MESSAGE_SQUARE, "Go to message", false).clicked() {
                            event = Some(Event::Jump(item.message));
                        }
                    });
                });
            }
        });
        event
    }

    pub(super) fn transfer_status(&mut self, ui: &eg::Ui, p: Palette, note: &str, busy: bool) {
        if !busy {
            let shown = self.finished.get_or_insert_with(Instant::now);
            if shown.elapsed() >= Duration::from_secs(4) {
                self.saving = false;
                return;
            }
            ui.ctx()
                .request_repaint_after(Duration::from_secs(4).saturating_sub(shown.elapsed()));
        }
        let outer = ui.max_rect();
        let position = eg::pos2(
            outer.center().x,
            outer.bottom() - if self.selected.is_some() { 86. } else { 24. },
        );
        let message = preview(note, ((outer.width() - 56.) / 8.).max(8.) as usize);
        let caption = ui
            .painter()
            .layout_no_wrap(message, eg::FontId::proportional(14.), p.text);
        let size = caption.size() + eg::vec2(28., 16.);
        let rect = eg::Rect::from_center_size(position, size);
        ui.painter().rect_filled(rect, p.radius, p.input);
        ui.painter()
            .rect_stroke(rect, p.radius, w::stroke(p), eg::StrokeKind::Inside);
        ui.painter()
            .galley(rect.min + eg::vec2(14., 8.), caption, p.text);
    }
}

fn file_row(ui: &mut eg::Ui, p: Palette, file: &Attachment, busy: bool) -> Option<Action> {
    let (rect, r) = ui.allocate_exact_size(eg::vec2(ui.available_width(), ROW), eg::Sense::hover());
    let paint = ui.painter_at(rect);
    paint.rect_filled(rect, p.radius, p.card);
    let suffix = file.name.rsplit_once('.').map_or("", |(_, ext)| ext);
    let kind = if suffix.is_empty()
        || suffix.len() > 9
        || !suffix.bytes().all(|c| c.is_ascii_alphanumeric())
    {
        "File".to_owned()
    } else {
        suffix.to_ascii_uppercase()
    };
    let video = matches!(kind.as_str(), "MP4" | "MOV" | "M4V" | "AVI" | "MKV" | "OGV");
    w::icon(
        &paint,
        rect.left_center() + eg::vec2(26., 0.),
        if video { i::VIDEO } else { i::FILE_TEXT },
        22.,
        p.accent,
    );
    let caption =
        eg::Rect::from_min_max(rect.min + eg::vec2(48., 7.), rect.max - eg::vec2(44., 7.));
    let draw = paint.with_clip_rect(caption);
    draw.text(
        caption.min + eg::vec2(0., 15.),
        eg::Align2::LEFT_CENTER,
        preview(&file.name, (caption.width() / 7.7) as usize),
        eg::FontId::proportional(14.),
        p.text,
    );
    let mut left = caption.left_center() + eg::vec2(0., 12.);
    if file.encrypted {
        w::icon(
            &draw,
            left + eg::vec2(6., 0.),
            i::LOCK_KEYHOLE,
            13.,
            p.muted,
        );
        left.x += 18.;
    }
    draw.text(
        left,
        eg::Align2::LEFT_CENTER,
        kind,
        eg::FontId::proportional(12.),
        p.muted,
    );
    r.on_hover_text(&file.name);
    let save = eg::Rect::from_center_size(
        rect.right_center() - eg::vec2(22., 0.),
        eg::Vec2::splat(32.),
    );
    let button = eg::Button::new(w::glyph(
        i::DOWNLOAD,
        18.,
        if busy { p.muted } else { p.secondary },
    ))
    .frame(false);
    let response = ui.put(
        save,
        if busy {
            button.sense(eg::Sense::hover())
        } else {
            button
        },
    );
    let hint = if busy {
        "Transfer in progress".to_owned()
    } else {
        format!("Save {}", file.name)
    };
    let response = if busy { response } else { w::hand(response) };
    (response.on_hover_text(hint).clicked() && !busy).then(|| Action::File(file.clone()))
}
