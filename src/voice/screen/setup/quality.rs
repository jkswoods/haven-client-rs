//! Simple presets are shortcuts to the same encoder options used on air.
use super::*;

impl Options {
    fn presets(&mut self, ui: &mut eg::Ui, p: Palette) {
        let gap = 8.;
        let width = (ui.available_width() - gap * 2.) / 3.;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (title, hint, icon, size, fps) in [
                ("Smooth", "Games", i::GAMEPAD_2, Resolution::Standard, 30),
                ("Detail", "Small text", i::FILE_TEXT, Resolution::Full, 30),
                (
                    "Save data",
                    "Slow networks",
                    i::WIFI,
                    Resolution::Standard,
                    15,
                ),
            ] {
                let preset = Quality {
                    size,
                    fps,
                    kbps: None,
                };
                if width < 118. {
                    dialog::tab(ui, p, &mut self.quality, preset, title);
                    continue;
                }
                let active = self.quality == preset;
                let (r, hit) = ui.allocate_exact_size(eg::vec2(width, 66.), eg::Sense::click());
                hit.widget_info(|| {
                    eg::WidgetInfo::selected(eg::WidgetType::RadioButton, true, active, title)
                });
                let t = crate::motion::toggle(
                    ui.ctx(),
                    hit.id.with("preset"),
                    hit.hovered() || hit.has_focus(),
                    crate::motion::HOVER,
                );
                let color = if active { p.accent } else { p.text };
                let fill = if active {
                    p.active
                } else {
                    p.nav.lerp_to_gamma(p.hover, t)
                };
                let stroke = if hit.has_focus() || active {
                    p.accent
                } else {
                    p.line
                };
                let draw = ui.painter();
                draw.rect_filled(r, 9, fill);
                draw.rect_stroke(
                    r,
                    9,
                    eg::Stroke::new(if hit.has_focus() { 2_f32 } else { 1_f32 }, stroke),
                    eg::StrokeKind::Inside,
                );
                w::icon(draw, r.min + eg::vec2(21., 21.), icon, 17., color);
                if active && width >= 132. {
                    w::icon(
                        draw,
                        r.right_top() + eg::vec2(-16., 21.),
                        i::CHECK,
                        15.,
                        color,
                    );
                }
                draw.text(
                    r.min + eg::vec2(35., 21.),
                    eg::Align2::LEFT_CENTER,
                    title,
                    eg::FontId::new(14., eg::FontFamily::Name("Semibold".into())),
                    color,
                );
                draw.text(
                    r.min + eg::vec2(12., 45.),
                    eg::Align2::LEFT_CENTER,
                    hint,
                    eg::FontId::proportional(12.5),
                    p.secondary,
                );
                if w::hand(hit)
                    .on_hover_text(format!("{}p · {fps} fps · Auto bitrate", size.height()))
                    .clicked()
                {
                    self.quality = preset;
                }
            }
        });
    }

    pub(super) fn quality_page(&mut self, ctx: &eg::Context, p: Palette) {
        let mut done = false;
        let result = dialog::modal(ctx, "share-quality".into(), p).show(ctx, |ui| {
            eg::Frame::new().inner_margin(16).show(ui, |ui| {
                ui.set_width((ctx.content_rect().width() - 68.).clamp(260., 488.));
                ui.horizontal(|ui| {
                    done |= w::tool(ui, p, i::ARROW_LEFT, "Back to preview", false).clicked();
                    ui.label(bold("Stream quality", 19.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        done |= dialog::done(ui, p);
                    });
                });
                ui.add_space(10.);
                eg::ScrollArea::vertical()
                    .id_salt("quality-options")
                    .max_height((ctx.content_rect().height() - 122.).max(94.))
                    .show(ui, |ui| {
                        self.presets(ui, p);
                        ui.add_space(8.);
                        dialog::group(ui, p, |ui| self.tuning(ui, p, 60));
                        ui.add_space(6.);
                        let hint = if self.quality.fps > self.cap {
                            "60 fps needs a faster capture. Choose the window again from the preview."
                        } else if self.quality.fps == 60 || self.quality.size == Resolution::Quad {
                            "High CPU and upload usage. Reduce resolution or frame rate if motion skips."
                        } else if self.quality.kbps.is_some() {
                            "Higher bitrate can keep motion sharp, but uses more upload bandwidth."
                        } else {
                            "Auto adjusts bitrate to your picture size and frame rate."
                        };
                        dialog::hint(ui, p, hint);
                    });
            });
        });
        if done || result.should_close() {
            self.adjusting = false;
        }
    }
}
