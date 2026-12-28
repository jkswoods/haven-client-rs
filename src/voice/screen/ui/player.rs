//! A lightweight colour wash in unused space, never over the actual picture.
//! A fixed sample budget avoids scaling or blurring a second full texture.
use super::*;
use crate::motion;

pub(super) fn live_badge(ui: &mut eg::Ui, p: Palette) {
    let (r, _) = ui.allocate_exact_size(eg::vec2(56., 24.), eg::Sense::hover());
    ui.painter()
        .rect_filled(r, 7, p.danger.gamma_multiply(0.14));
    ui.painter()
        .circle_filled(r.left_center() + eg::vec2(11., 0.), 3.5, p.danger);
    let mut label = w::dialog::region(
        ui,
        eg::Rect::from_min_max(r.min + eg::vec2(19., 0.), r.max),
        "live-badge",
    );
    label.with_layout(eg::Layout::left_to_right(eg::Align::Center), |ui| {
        ui.label(bold("LIVE", 12.).color(p.danger));
    });
}

#[derive(Default)]
pub(in crate::voice::screen) struct Surround(Option<[eg::Color32; 4]>);
impl Surround {
    pub(super) fn update(&mut self, image: &eg::ColorImage) {
        let [w, h] = image.size;
        if w == 0 || h == 0 {
            return;
        }
        let base = eg::Color32::from_rgb(10, 13, 19);
        let shades = std::array::from_fn(|quadrant| {
            let mut rgb = [0_u32; 3];
            for row in 0..4 {
                for col in 0..4 {
                    let x = ((quadrant % 2) * 8 + col * 2 + 1) * w / 16;
                    let y = ((quadrant / 2) * 8 + row * 2 + 1) * h / 16;
                    let c = image.pixels[y * w + x].to_array();
                    for (sum, cell) in rgb.iter_mut().zip(c) {
                        *sum += u32::from(cell);
                    }
                }
            }
            let [r, g, b] = rgb.map(|v| (v / 16) as u8);
            let shade = base.lerp_to_gamma(eg::Color32::from_rgb(r, g, b), 0.22);
            self.0
                .map_or(shade, |old| old[quadrant].lerp_to_gamma(shade, 0.2))
        });
        self.0 = Some(shades);
    }

    pub(super) fn paint(&self, ui: &eg::Ui, rect: eg::Rect) {
        let Some(shades) = self.0 else { return };
        if rect.width() < 24. || rect.height() < 24. || motion::reduced(ui.ctx()) {
            return;
        }
        let mut mesh = eg::Mesh::default();
        let center = rect.center();
        mesh.colored_vertex(center, eg::Color32::from_rgb(7, 9, 14));
        for index in [0, 1, 3, 2] {
            let dx = if index % 2 == 0 { -1. } else { 1. };
            let dy = if index < 2 { -1. } else { 1. };
            let dir = eg::vec2(dx, dy);
            let corner = center + rect.size() * 0.5 * dir;
            let mut points = [
                eg::vec2(0., 8.),
                eg::vec2(0.6, 5.),
                eg::vec2(2.4, 2.4),
                eg::vec2(5., 0.6),
                eg::vec2(8., 0.),
            ];
            if dx != dy {
                points.reverse()
            }
            for offset in points {
                mesh.colored_vertex(corner - offset * dir, shades[index]);
            }
        }
        for n in 1..=20 {
            mesh.add_triangle(0, n, if n == 20 { 1 } else { n + 1 });
        }
        ui.painter().add(eg::Shape::mesh(mesh));
    }
}

impl Screens {
    pub(super) fn viewer_title(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        feeds: &[Feed],
        width: f32,
    ) -> Option<Feed> {
        let feed = self.selected?;
        let name = self.title(feed);
        let count = self.tiles.len();
        let extra = if count > 1 {
            format!("   +{}", count - 1)
        } else {
            String::new()
        };
        let title = if width < 130. && count > 1 {
            format!("{count} videos")
        } else {
            format!("{name}{extra}")
        };
        let mut toggle = None;
        let chooser = feeds.len() > 1;
        let title_size = ui
            .painter()
            .layout_no_wrap(title.clone(), eg::FontId::proportional(14.), p.text)
            .size();
        let desired = title_size.x + if chooser { 50. } else { 20. };
        let size = eg::vec2((width - 4.).clamp(40., desired.clamp(76., 239.)), 32.);
        let (r, hit) = ui.allocate_exact_size(
            size,
            if chooser {
                eg::Sense::click()
            } else {
                eg::Sense::hover()
            },
        );
        if chooser {
            hit.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::ComboBox, true, &title));
            let t = motion::toggle(
                ui.ctx(),
                hit.id.with("highlight"),
                hit.hovered() || hit.has_focus(),
                motion::HOVER,
            );
            ui.painter()
                .rect_filled(r, 7, p.nav.lerp_to_gamma(p.hover, t));
            if hit.has_focus() {
                ui.painter().rect_stroke(
                    r,
                    7,
                    eg::Stroke::new(1_f32, p.accent),
                    eg::StrokeKind::Inside,
                );
            }
            w::icon(
                ui.painter(),
                r.right_center() - eg::vec2(13., 0.),
                i::CHEVRON_DOWN,
                15.,
                p.secondary,
            );
        }
        let mut region = w::dialog::region(
            ui,
            eg::Rect::from_min_max(
                r.min + eg::vec2(5., 0.),
                r.max - eg::vec2(if chooser { 26. } else { 1. }, 0.),
            ),
            "source-title",
        );
        region.with_layout(eg::Layout::left_to_right(eg::Align::Center), |ui| {
            ui.style_mut().interaction.selectable_labels = false;
            ui.add(
                eg::Label::new(bold(&title, 14.))
                    .sense(eg::Sense::hover())
                    .truncate(),
            );
        });
        if chooser {
            let button = w::hand(hit).on_hover_text(format!("{name} · Choose screens and cameras"));
            eg::Popup::menu(&button)
                .frame(w::panel(p).inner_margin(10))
                .close_behavior(eg::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    toggle = self.video_list(ui, p, feeds);
                });
        } else {
            hit.on_hover_text(name);
        }
        if width >= 368. {
            if let Some(image) = self.sink.rendered(feed).and_then(|frame| frame.frame) {
                ui.label(
                    R::new(format!("{} × {}", image.width(), image.height()))
                        .size(12.)
                        .color(p.secondary),
                )
                .on_hover_text("Received video size");
            }
        }
        toggle
    }

    pub(super) fn inline_volume(&mut self, ui: &mut eg::Ui, p: Palette, feed: Feed) {
        let level = self.tiles[&feed].sound;
        let mut value = if level.muted { 0 } else { level.volume };
        ui.scope(|ui| {
            ui.spacing_mut().slider_width = 91.;
            ui.visuals_mut().selection.bg_fill = p.accent;
            let response = ui.add(
                eg::Slider::new(&mut value, 0..=100)
                    .show_value(false)
                    .trailing_fill(true),
            );
            let changed = response.changed();
            response.on_hover_text(format!("Stream volume · {value}%"));
            if changed {
                let sound = &mut self.tiles.get_mut(&feed).unwrap().sound;
                sound.muted = false;
                sound.volume = value;
                self.audio.mixer.lock().unwrap().shared.adjust(*sound);
            }
        });
    }
}

// The retry timer belongs to Screens::check_one. This view never retries
// from a paint pass and the opening animation settles without a busy loop.
pub(super) fn waiting(
    ui: &mut eg::Ui,
    p: Palette,
    rect: eg::Rect,
    feed: Feed,
    since: std::time::Instant,
    error: Option<&str>,
    retry: bool,
) {
    let mut area = rect.shrink(5.);
    if retry {
        area.max.y -= 32.;
    }
    if area.height() < 20. || area.width() < 70. {
        return;
    }
    let mut center = area.center();
    let ink = if error.is_some() { p.warning } else { p.accent };
    if area.height() > 79. {
        let mark = center - eg::vec2(0., 12.);
        let icon = match (error, feed) {
            (Some(_), _) => i::CIRCLE_ALERT,
            (_, _) if retry => i::REFRESH_CW,
            (_, Feed::Screen(_)) => i::MONITOR,
            (_, Feed::Camera(_)) => i::VIDEO,
        };
        let t = motion::ease(motion::progress(ui.ctx(), since, motion::PANEL));
        ui.painter()
            .circle_filled(mark, 19. + t * 3., ink.gamma_multiply(0.12));
        w::icon(ui.painter(), mark, icon, 20., ink);
        center.y += 24.;
    }
    let message = error.unwrap_or(if retry {
        "Waiting for video · Trying again…"
    } else {
        "Connecting…"
    });
    let line = eg::Rect::from_center_size(center, eg::vec2(area.width(), 22.));
    let mut label = dialog_region(ui, line);
    label.centered_and_justified(|ui| {
        ui.add(eg::Label::new(R::new(message).size(13.).color(p.secondary)).truncate())
            .on_hover_text(message);
    });
}
