use super::*;

pub(in crate::media_ui) fn row(
    ui: &mut eg::Ui,
    p: Palette,
    file: &Attachment,
    busy: bool,
    width: f32,
) -> Option<Action> {
    let width = width.min(ui.available_width()).max(86.);
    let (bounds, _) = ui.allocate_exact_size(eg::vec2(width, 54.), eg::Sense::hover());
    let paint = ui.painter_at(bounds);
    paint.rect_filled(bounds, p.radius, p.card);
    let mut result = None;
    for (left, icon, label) in [
        (true, i::PLAY, "Play video"),
        (false, i::DOWNLOAD, "Save video"),
    ] {
        let center = if left {
            bounds.left_center() + eg::vec2(24., 0.)
        } else {
            bounds.right_center() - eg::vec2(23., 0.)
        };
        let enabled = left || !busy;
        let mut button = eg::Button::new(w::glyph(
            icon,
            18.,
            if left { p.accent } else { p.secondary },
        ))
        .frame(false);
        if !enabled {
            button = button.sense(eg::Sense::hover());
        }
        let r = ui.put(
            eg::Rect::from_center_size(center, eg::Vec2::splat(36.)),
            button,
        );
        r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, enabled, label));
        if enabled && w::hand(r).on_hover_text(label).clicked() {
            result = Some(if left {
                Action::Video(file.clone())
            } else {
                Action::File(file.clone())
            });
        }
    }
    let label = eg::Rect::from_min_max(
        bounds.min + eg::vec2(46., 0.),
        bounds.max - eg::vec2(43., 0.),
    );
    if label.width() > 10. {
        let draw = paint.with_clip_rect(label.intersect(ui.clip_rect()));
        let text = preview(&file.name, (label.width() / 8.).max(2.) as usize);
        let font = eg::FontId::proportional;
        draw.text(
            label.left_center() - eg::vec2(0., 9.),
            eg::Align2::LEFT_CENTER,
            text,
            font(14.),
            p.text,
        );
        draw.text(
            label.left_center() + eg::vec2(0., 10.),
            eg::Align2::LEFT_CENTER,
            if file.encrypted {
                "Encrypted video"
            } else {
                "Video"
            },
            font(12.),
            p.secondary,
        );
        ui.interact(
            label,
            ui.id().with(("movie-name", &file.path)),
            eg::Sense::hover(),
        )
        .on_hover_text(&file.name);
    }
    result
}
fn clock(t: f64) -> String {
    let n = t.max(0.) as u32;
    format!("{}:{:02}", n / 60, n % 60)
}
#[derive(PartialEq, Eq, Debug)]
pub(super) enum Choice {
    Stay,
    Close,
    Save,
    Retry,
    Audio,
}
impl Video {
    pub(super) fn draw(&mut self, ctx: &eg::Context, p: Palette, deaf: bool, busy: bool) -> Choice {
        let mut result = Choice::Stay;
        let size = ctx.content_rect().size() - eg::vec2(60., 56.);
        let width = size.x.clamp(240., 1300.);
        let available = (size.y - 136.).clamp(106., 720.);
        let response = w::dialog::modal(
            ctx,
            eg::Id::new(("uploaded-video", &self.room, self.message)),
            p,
        )
        .frame(w::panel(p).inner_margin(12))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                let title = if self.file.encrypted {
                    i::LOCK_KEYHOLE
                } else {
                    i::CLAPPERBOARD
                };
                ui.label(w::glyph(title, 17., p.secondary));
                let name = preview(&self.file.name, ((width - 184.) / 9.).max(6.) as usize);
                ui.add_sized(
                    [width - 180., 32.],
                    eg::Label::new(bold(name, 14.)).truncate(),
                )
                .on_hover_text(&self.file.name);
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    if w::dialog::done(ui, p) {
                        result = Choice::Close;
                    }
                    if w::hand(ui.add_enabled(!busy, eg::Button::new("Save"))).clicked() {
                        result = Choice::Save;
                    }
                });
            });
            if let Some(problem) = self.error {
                w::dialog::group(ui, p, |ui| {
                    ui.label(bold("Video unavailable", 16.));
                    ui.label(problem);
                    ui.horizontal_wrapped(|ui| {
                        if w::hand(ui.button("Retry")).clicked() {
                            result = Choice::Retry;
                        }
                        if self.file.audio() && w::hand(ui.button("Play as audio")).clicked() {
                            result = Choice::Audio;
                        }
                    });
                });
                return;
            }
            let (rect, r) = ui.allocate_exact_size(eg::vec2(width, available), eg::Sense::click());
            ui.painter().rect_filled(rect, 6, C::BLACK);
            if let Some(image) = self.frame.as_ref() {
                let shape = image.size_vec2();
                let scale = (rect.width() / shape.x).min(rect.height() / shape.y);
                ui.painter().image(
                    image.id(),
                    eg::Rect::from_center_size(rect.center(), shape * scale),
                    eg::Rect::from_min_max(eg::Pos2::ZERO, eg::pos2(1., 1.)),
                    C::WHITE,
                );
                if !self.playing {
                    ui.painter()
                        .circle_filled(rect.center(), 26., C::from_black_alpha(164));
                    w::icon(ui.painter(), rect.center(), i::PLAY, 24., C::WHITE);
                }
                if w::hand(r).on_hover_text("Play or pause").clicked() {
                    self.toggle();
                }
            } else {
                let label = if self.sequence == 0 {
                    "Opening video…"
                } else {
                    "Seeking…"
                };
                ui.painter().text(
                    rect.center(),
                    eg::Align2::CENTER_CENTER,
                    label,
                    eg::FontId::proportional(15.),
                    C::WHITE,
                );
            }
            let Some(info) = self.info else {
                return;
            };
            let mut time = self.dragging.unwrap_or_else(|| self.time());
            ui.horizontal(|ui| {
                ui.label(R::new(clock(time)).monospace().size(13.));
                ui.spacing_mut().slider_width = (width - 103.).max(80.);
                let response = w::hand(
                    ui.add(eg::Slider::new(&mut time, 0.0..=info.duration).show_value(false)),
                )
                .on_hover_text("Seek");
                if response.dragged() {
                    self.dragging = Some(time);
                }
                if response.drag_stopped() || response.changed() && !response.dragged() {
                    self.dragging = None;
                    self.seek(time);
                }
                ui.label(R::new(clock(info.duration)).monospace().size(13.));
            });
            ui.horizontal(|ui| {
                let (icon, label) = if self.playing {
                    (i::PAUSE, "Pause")
                } else {
                    (i::PLAY, "Play")
                };
                if w::tool(ui, p, icon, label, false).clicked() {
                    self.toggle();
                }
                if w::hand(ui.button("−5 s")).clicked() {
                    self.seek(self.time() - 5.);
                }
                if w::hand(ui.button("+5 s")).clicked() {
                    self.seek(self.time() + 5.);
                }
                if !self.has_audio || self.output.output_fault.load(Relaxed) || deaf {
                    let label = if deaf {
                        "Deafened"
                    } else if !self.has_audio {
                        "No supported audio"
                    } else {
                        "Audio unavailable"
                    };
                    ui.label(R::new(label).color(p.secondary).size(12.));
                } else {
                    let (glyph, label) = if self.muted {
                        (i::VOLUME_X, "Unmute video")
                    } else {
                        (i::VOLUME_2, "Mute video")
                    };
                    if w::tool(ui, p, glyph, label, self.muted).clicked() {
                        self.muted = !self.muted;
                    }
                    ui.spacing_mut().slider_width = (ui.available_width() - 70.).clamp(44., 144.);
                    if w::hand(ui.add(eg::Slider::new(&mut self.volume, 0..=100).suffix("%")))
                        .changed()
                    {
                        self.muted = false;
                    }
                    self.sync();
                }
            });
        });
        if response.should_close() {
            return Choice::Close;
        }
        if let Some(info) = self.info.filter(|_| self.error.is_none()) {
            if ctx.memory(|m| m.focused().is_none()) {
                let pressed = |key| ctx.input_mut(|i| i.consume_key(eg::Modifiers::NONE, key));
                if pressed(eg::Key::Space) {
                    self.toggle();
                }
                if pressed(eg::Key::ArrowLeft) {
                    self.seek(self.time() - 5.);
                }
                if pressed(eg::Key::ArrowRight) {
                    self.seek((self.time() + 5.).min(info.duration));
                }
            }
        }
        result
    }
}
impl App {
    pub(crate) fn show_video(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(mut video) = self.media.video.take() else {
            return;
        };
        if !self.video_current(&video.room, video.message, &video.file, &video.original) {
            return;
        }
        let deaf = self
            .call
            .as_ref()
            .is_some_and(|c| c.audio.deaf.load(Relaxed));
        if deaf {
            video.muted = true;
        }
        video.tick(ctx);
        match video.draw(ctx, p, deaf, self.files.busy()) {
            Choice::Close => return,
            Choice::Save => {
                video.set_playing(false);
                self.retrieve(video.file.clone());
            }
            choice @ (Choice::Retry | Choice::Audio) => {
                let msg = self
                    .messages
                    .iter()
                    .find(|m| m["id"] == video.message)
                    .cloned();
                let file = video.file.clone();
                drop(video);
                if let Some(msg) = msg {
                    if choice == Choice::Audio {
                        self.play_audio(ctx, &msg, file, crate::notes::Button::Toggle);
                    } else {
                        self.play_video(ctx, &msg, file);
                    }
                }
                return;
            }
            Choice::Stay => {}
        }
        self.media.video = Some(video);
    }
}
