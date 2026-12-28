//! The user grants a surface in the system picker. Review that exact
//! selection here, with one final send action and a way to pick again.
use super::super::ui::picture;
use super::*;
use std::sync::Arc;

#[derive(Default, PartialEq)]
enum Action {
    #[default]
    Stay,
    Cancel,
    Pick,
    Confirm,
    Stop,
}

fn choice(ui: &mut eg::Ui, p: Palette, width: f32, icon: char, title: &str, detail: &str) -> bool {
    let (r, hit) =
        dialog::choice_frame(ui, p, eg::vec2(width, 62.), &format!("{title} · {detail}"));
    let draw = ui.painter();
    let inset = if width >= 192. {
        let center = r.left_center() + eg::vec2(27., 0.);
        draw.rect_filled(
            eg::Rect::from_center_size(center, eg::Vec2::splat(34.)),
            9,
            p.accent.gamma_multiply(0.10),
        );
        w::icon(draw, center, icon, 18., p.accent);
        54.
    } else {
        11.
    };
    let region = eg::Rect::from_min_max(r.min + eg::vec2(inset, 11.), r.max - eg::vec2(31., 4.));
    let mut labels = dialog::region(ui, region, title);
    labels.spacing_mut().item_spacing.y = 3.;
    labels.style_mut().interaction.selectable_labels = false;
    labels.add(
        eg::Label::new(bold(title, 14.))
            .truncate()
            .sense(eg::Sense::hover()),
    );
    labels.add(
        eg::Label::new(R::new(detail).color(p.secondary).size(12.5))
            .truncate()
            .sense(eg::Sense::hover()),
    );
    hit.on_hover_text(format!("{title} · {detail}")).clicked()
}

fn heading(ui: &mut eg::Ui, p: Palette, room: &str, switching: bool) -> bool {
    let (area, _) = ui.allocate_exact_size(eg::vec2(ui.available_width(), 43.), eg::Sense::hover());
    let center = area.left_center() + eg::vec2(20., 0.);
    ui.painter().rect_filled(
        eg::Rect::from_center_size(center, eg::Vec2::splat(40.)),
        12,
        p.accent.gamma_multiply(0.13),
    );
    w::icon(ui.painter(), center, i::MONITOR, 22., p.accent);
    let mut labels = dialog::region(
        ui,
        eg::Rect::from_min_max(area.min + eg::vec2(52., 0.), area.max - eg::vec2(36., 0.)),
        "share-heading",
    );
    labels.spacing_mut().item_spacing.y = 2.;
    labels.add(
        eg::Label::new(bold(
            if switching {
                "Switch window"
            } else {
                "Share your screen"
            },
            20.,
        ))
        .truncate(),
    );
    labels
        .add(
            eg::Label::new(
                R::new(format!(
                    "{}  ·  {room}",
                    if switching {
                        "Share paused"
                    } else {
                        "Voice call"
                    }
                ))
                .size(13.)
                .color(p.secondary),
            )
            .truncate(),
        )
        .on_hover_text(room);
    let mut close = dialog::region(
        ui,
        eg::Rect::from_min_size(
            area.right_center() - eg::vec2(34., 16.),
            eg::Vec2::splat(34.),
        ),
        "close",
    );
    w::tool(
        &mut close,
        p,
        i::X,
        if switching {
            "Cancel switch"
        } else {
            "Cancel sharing"
        },
        false,
    )
    .clicked()
}

impl Options {
    fn settings(&mut self, ui: &mut eg::Ui, p: Palette) {
        let width = ui.available_width();
        let quality = self.quality_label();
        let stacked = width < 394.;
        let card = if stacked { width } else { (width - 9.) * 0.5 };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = eg::vec2(9., 6.);
            if choice(
                ui,
                p,
                card,
                i::SLIDERS_HORIZONTAL,
                "Stream quality",
                &quality,
            ) {
                self.leave_preview();
                self.adjusting = true;
            }
            let (action, label) = self
                .selected
                .as_ref()
                .map_or(("Add app audio", "Video only"), |app| {
                    ("App audio", app.label.as_str())
                });
            if choice(ui, p, card, i::AUDIO_LINES, action, label) {
                self.pick_audio(ui.ctx());
            }
        });
        if self.selected.is_some() {
            ui.add_space(4.);
            self.check_row(ui, p);
        }
    }

    fn private_preview(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        texture: &eg::TextureHandle,
        waiting: bool,
        switching: bool,
        max: f32,
    ) -> bool {
        let controls = if switching {
            74.
        } else if self.selected.is_some() {
            158.
        } else {
            116.
        };
        let width = ui.available_width();
        let natural = (width * texture.size_vec2().y / texture.size_vec2().x)
            .clamp(124., (width * 9. / 16.).max(124.));
        let height = natural.min((max - controls).max(94.));
        let (rect, _) = ui.allocate_exact_size(eg::vec2(width, height), eg::Sense::hover());
        let draw = ui.painter();
        draw.rect_filled(rect, 10, eg::Color32::from_rgb(13, 16, 22));
        picture(ui, texture, rect);
        let badge = eg::Rect::from_min_size(rect.min + eg::vec2(10., 10.), eg::vec2(125., 26.));
        let white = eg::Color32::WHITE;
        draw.rect_filled(badge, 8, eg::Color32::from_black_alpha(205));
        w::icon(
            draw,
            badge.left_center() + eg::vec2(15., 0.),
            i::EYE_OFF,
            13.,
            white,
        );
        draw.text(
            badge.left_center() + eg::vec2(28., 0.),
            eg::Align2::LEFT_CENTER,
            "Private preview",
            eg::FontId::proportional(12.),
            white,
        );
        if !waiting {
            let pos = rect.right_bottom() - eg::vec2(147., 42.);
            let change = eg::Button::new((
                w::glyph(i::REFRESH_CW, 14., white),
                bold("Change source", 13.).color(white),
            ))
            .corner_radius(8)
            .fill(eg::Color32::from_black_alpha(207))
            .stroke(eg::Stroke::new(1_f32, eg::Color32::from_white_alpha(84)));
            if w::hand(ui.put(eg::Rect::from_min_size(pos, eg::vec2(136., 31.)), change)).clicked()
            {
                return true;
            }
        }
        ui.add_space(9.);
        if switching {
            let audio = self.selected.as_ref().map_or_else(
                || "Video only".to_string(),
                |app| format!("App audio stays with {}", app.label),
            );
            ui.add(eg::Label::new(bold(&audio, 14.)).truncate())
                .on_hover_text(&audio);
            dialog::hint(
                ui,
                p,
                "Viewers see a pause screen. Cancel keeps your original share paused.",
            );
        } else {
            ui.add_enabled_ui(!waiting, |ui| self.settings(ui, p));
            ui.add_space(5.);
            let hint = if self.quality.fps > self.cap {
                "Select the window again to capture at 60 fps. You’ll see another private preview."
            } else if self.checked() == Some(Signal::Failed) {
                "Check again, choose a different app or remove app audio to continue."
            } else if self.checked() == Some(Signal::Checked(false)) {
                "Play sound and check again, or choose the app making the sound."
            } else if self.selected.is_some() {
                "Sharing sends this picture and the app’s sound. Your mic stays separate."
            } else {
                "When you start, anyone in the call can watch. Your mic stays separate."
            };
            dialog::hint(ui, p, hint);
        }
        false
    }

    fn footer(&self, ui: &mut eg::Ui, p: Palette, waiting: bool, switching: bool) -> Action {
        let mut action = Action::Stay;
        let compact = ui.available_width() < 422.;
        ui.horizontal(|ui| {
            let cancel = eg::Button::new(bold("Cancel", 14.)).min_size(eg::vec2(80., 36.));
            if w::hand(ui.add(cancel)).clicked() {
                action = Action::Cancel;
            }
            if switching && super::broadcast::stop(ui, p, compact) {
                action = Action::Stop;
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                let repick = !switching && self.quality.fps > self.cap;
                let label = if switching {
                    if compact {
                        "Switch"
                    } else {
                        "Switch and resume"
                    }
                } else if waiting {
                    "Starting…"
                } else if repick {
                    "Choose at 60 fps…"
                } else if self.checked() == Some(Signal::Checked(false)) {
                    "Share anyway"
                } else {
                    "Start sharing"
                };
                let width: f32 = if repick || switching { 190. } else { 165. };
                let ready = !waiting && (repick || self.ready());
                let icon = if repick { i::MONITOR } else { i::RADIO };
                if ui
                    .add_enabled_ui(ready, |ui| {
                        w::labeled(
                            ui,
                            p,
                            icon,
                            label,
                            ready,
                            width.min(ui.available_width()),
                            38.,
                        )
                    })
                    .inner
                    .clicked()
                {
                    action = if repick {
                        Action::Pick
                    } else {
                        Action::Confirm
                    };
                }
            });
        });
        action
    }

    fn review(
        &mut self,
        ctx: &eg::Context,
        p: Palette,
        room: &str,
        texture: Option<&eg::TextureHandle>,
        waiting: bool,
        switching: bool,
    ) -> Action {
        if self.adjusting {
            self.quality_page(ctx, p);
            return Action::Stay;
        }
        let mut action = Action::Stay;
        let result = dialog::modal(ctx, "screen-consent".into(), p).show(ctx, |ui| {
            eg::Frame::new().inner_margin(16).show(ui, |ui| {
                ui.set_width((ctx.content_rect().width() - 68.).clamp(266., 606.));
                if heading(ui, p, room, switching) {
                    action = Action::Cancel;
                }
                ui.add_space(10.);
                let Some(texture) = texture else {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label("Choose a window or display in the system picker.");
                    });
                    let message = if switching {
                        "Your original share is paused. Cancel to return to the call."
                    } else {
                        "Your call can’t see or hear this preview."
                    };
                    dialog::hint(ui, p, message);
                    ui.horizontal(|ui| {
                        if w::hand(ui.button("Cancel")).clicked() {
                            action = Action::Cancel;
                        }
                        if switching && super::broadcast::stop(ui, p, false) {
                            action = Action::Stop;
                        }
                    });
                    return;
                };
                let max = (ctx.content_rect().height() - 178.).max(126.);
                let pick = eg::ScrollArea::vertical()
                    .id_salt("private-share-review")
                    .max_height(max)
                    .show(ui, |ui| {
                        self.private_preview(ui, p, texture, waiting, switching, max)
                    });
                if pick.inner {
                    action = Action::Pick;
                }
                ui.add_space(12.);
                let chosen = self.footer(ui, p, waiting, switching);
                if chosen != Action::Stay {
                    action = chosen;
                }
            });
        });
        if result.should_close() && action != Action::Stop {
            Action::Cancel
        } else {
            action
        }
    }
}

impl Screens {
    pub(in crate::voice::screen) fn confirmation(
        &mut self,
        ctx: &eg::Context,
        p: Palette,
        room: &str,
    ) {
        if !self.has_streams || self.audio.stop.load(std::sync::atomic::Ordering::Acquire) {
            self.stop();
            return;
        }
        if self.options.picker.is_some() {
            self.sound_editor(ctx, p);
            return;
        }
        if let Some(preview) = self.preview() {
            match &mut self.preview_texture {
                Some((texture, shown)) if !Arc::ptr_eq(shown, &preview) => {
                    texture.set(preview.clone(), eg::TextureOptions::LINEAR);
                    *shown = preview;
                }
                None => {
                    self.preview_texture = Some((
                        ctx.load_texture(
                            "sharing-preview",
                            preview.clone(),
                            eg::TextureOptions::LINEAR,
                        ),
                        preview,
                    ));
                }
                _ => (),
            }
        }
        let waiting = self.requesting();
        let switching = self.replacement.is_some();
        match self.options.review(
            ctx,
            p,
            room,
            self.preview_texture.as_ref().map(|(tex, _)| tex),
            waiting,
            switching,
        ) {
            Action::Cancel if switching => self.cancel_switch(),
            Action::Pick if switching => self.pick_replacement(ctx),
            Action::Confirm if switching => self.apply_switch(),
            Action::Cancel | Action::Stop => self.stop(),
            Action::Pick => self.pick_window(ctx),
            Action::Confirm => self.confirm(),
            Action::Stay => (),
        }
    }
}

#[cfg(feature = "preview-examples")]
pub(crate) fn example_share(ctx: &eg::Context, p: Palette, name: &str) {
    if name == "share-audio" {
        Picker::example(ctx, p);
        return;
    }
    let mut options = Options::default();
    if name == "share-quality" {
        options.quality_page(ctx, p);
        return;
    }
    if matches!(
        name,
        "share" | "share-switch" | "share-check" | "share-silent"
    ) {
        options.selected = Some(game_audio::example());
    }
    if name == "share-check" {
        options.check = Some(Check::example());
    } else if name == "share-silent" {
        options.check = Some(Check::silent_example());
    }
    let id = eg::Id::new("example-share");
    let tex = ctx
        .data_mut(|data| data.get_temp::<eg::TextureHandle>(id))
        .unwrap_or_else(|| {
            let img = image::load_from_memory(include_bytes!("../../../../assets/harbor.webp"))
                .unwrap()
                .into_rgba8();
            let pic = eg::ColorImage::from_rgba_unmultiplied(
                [img.width() as usize, img.height() as usize],
                &img,
            );
            let tex = ctx.load_texture("sharing-preview", pic, eg::TextureOptions::LINEAR);
            ctx.data_mut(|data| data.insert_temp(id, tex.clone()));
            tex
        });
    options.review(
        ctx,
        p,
        "Game night",
        Some(&tex),
        false,
        name == "share-switch",
    );
}
