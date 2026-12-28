//! Watching is an explicit action. Docking, resizing and hiding video
//! never change the selected game audio or the server viewer list.
use super::*;
use crate::motion;

fn bounds(left: f32, width: f32, requested: Option<f32>) -> (f32, f32) {
    let max = (left - 227.).min(left * 0.76).max(72.);
    let natural = (width * 9. / 16.).min((left * 0.55).min(540.));
    (requested.unwrap_or(natural).clamp(72., max), max)
}

impl Screens {
    /// Offer a specific source before joining, even when several people
    /// start sharing together. Never join the first entry just by opening it.
    pub(super) fn available_bar(&mut self, ui: &mut eg::Ui, p: Palette, feeds: &[Feed]) {
        let Some(&first) = feeds.first() else { return };
        let single = feeds.len() == 1;
        let mut watch = None;
        let cameras = feeds
            .iter()
            .filter(|f| matches!(f, Feed::Camera(_)))
            .count();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            let width = ui.available_width();
            if width >= 400. && cameras < feeds.len() {
                player::live_badge(ui, p);
            } else if width > 248. {
                ui.label(w::glyph(
                    if cameras == feeds.len() {
                        i::VIDEO
                    } else {
                        i::MONITOR
                    },
                    18.,
                    p.accent,
                ));
            }
            let title = if single {
                self.title(first)
            } else {
                let screens = feeds.len() - cameras;
                [(screens, "screen"), (cameras, "camera")]
                    .into_iter()
                    .filter(|(n, _)| *n > 0)
                    .map(|(n, kind)| format!("{n} {kind}{}", if n > 1 { "s" } else { "" }))
                    .collect::<Vec<_>>()
                    .join("  ·  ")
            };
            let sound = single
                .then(|| self.info(first)?.has_audio)
                .flatten()
                .filter(|_| matches!(first, Feed::Screen(_)) && width >= 365.);
            let space =
                (ui.available_width() - 109. - if sound.is_some() { 111. } else { 0. }).max(32.);
            let (rect, _) = ui.allocate_exact_size(eg::vec2(space, 30.), eg::Sense::hover());
            let mut label = w::dialog::region(ui, rect, "available-video");
            label.with_layout(eg::Layout::left_to_right(eg::Align::Center), |ui| {
                ui.add(eg::Label::new(bold(&title, 14.)).truncate())
                    .on_hover_text(&title);
            });
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if single {
                    let hint = if cameras == 0 {
                        "Watch this share and join the viewer list"
                    } else {
                        "Show this camera"
                    };
                    if w::labeled(ui, p, i::EYE, "Watch", true, 96., 30.)
                        .on_hover_text(hint)
                        .clicked()
                    {
                        watch = Some(first);
                    }
                } else {
                    let button = w::labeled(ui, p, i::CHEVRON_DOWN, "Watch…", false, 96., 30.);
                    eg::Popup::menu(&button)
                        .frame(w::panel(p).inner_margin(10))
                        .show(|ui| {
                            watch = self.video_list(ui, p, feeds);
                        });
                }
                if let Some(sound) = sound {
                    ui.label(
                        R::new(if sound { "App audio" } else { "Video only" })
                            .size(12.)
                            .color(p.secondary),
                    );
                    ui.label(w::glyph(
                        if sound { i::VOLUME_2 } else { i::VOLUME_X },
                        14.,
                        p.secondary,
                    ));
                }
            });
        });
        if let Some(feed) = watch {
            self.toggle(feed, ui.ctx());
        }
    }

    pub(super) fn video_list(&self, ui: &mut eg::Ui, p: Palette, feeds: &[Feed]) -> Option<Feed> {
        let mut toggle = None;
        ui.set_width((ui.ctx().content_rect().width() - 72.).clamp(208., 292.));
        ui.label(
            R::new("Choose up to four videos")
                .size(12.)
                .color(p.secondary),
        );
        let limit = (ui.ctx().content_rect().height() - 164.).clamp(86., 324.);
        eg::ScrollArea::vertical()
            .id_salt("watch-list")
            .max_height(limit)
            .show(ui, |ui| {
                for &feed in feeds {
                    let on = self.tiles.contains_key(&feed);
                    let hint = match feed {
                        Feed::Screen(_) if on => "Stop watching this share",
                        Feed::Screen(_) => "Watch and join the viewer list",
                        Feed::Camera(_) if on => "Hide this camera",
                        Feed::Camera(_) => "Show this camera",
                    };
                    let title = self.title(feed);
                    let icon = if on {
                        i::CHECK
                    } else if matches!(feed, Feed::Camera(_)) {
                        i::VIDEO
                    } else {
                        i::MONITOR
                    };
                    let mut button = eg::Button::new((
                        w::glyph(icon, 15., if on { p.accent } else { p.secondary }),
                        R::new(&title).size(14.),
                    ))
                    .truncate()
                    .selected(on)
                    .min_size(eg::vec2(ui.available_width(), 34.));
                    if let Some(audio) = self
                        .info(feed)
                        .and_then(|v| v.has_audio)
                        .filter(|_| matches!(feed, Feed::Screen(_)))
                    {
                        button = button.right_text(w::glyph(
                            if audio { i::VOLUME_2 } else { i::VOLUME_X },
                            14.,
                            p.secondary,
                        ));
                    }
                    if w::hand(ui.add_enabled(on || self.tiles.len() < MAX_TILES, button))
                        .on_hover_text(format!("{title} · {hint}"))
                        .clicked()
                    {
                        toggle = Some(feed);
                    }
                }
            });
        toggle
    }

    pub(super) fn video_dock(&mut self, ui: &mut eg::Ui, p: Palette, room_height: f32) {
        if !self.available() {
            return;
        }
        self.watch_header(ui, p, Stage::Chat);
        if self.watching().is_none() || self.stage != Stage::Chat || self.folded {
            return;
        }
        let remaining = room_height - ui.min_rect().height();
        let (height, max) = bounds(remaining, ui.available_width(), self.dock_height);
        self.surface(ui, p, height);
        if max <= 72. {
            return;
        }
        let (bar, r) = ui.allocate_exact_size(
            eg::vec2(ui.available_width(), 10.),
            eg::Sense::click_and_drag(),
        );
        r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Slider, true, "Video height"));
        if r.dragged() {
            self.dock_height = Some((height + r.drag_delta().y).clamp(72., max));
        }
        if r.has_focus() {
            let delta = ui.input_mut(|i| {
                let up = i.consume_key(eg::Modifiers::NONE, eg::Key::ArrowUp);
                let down = i.consume_key(eg::Modifiers::NONE, eg::Key::ArrowDown);
                (i32::from(down) - i32::from(up)) as f32
            });
            if delta != 0. {
                self.dock_height = Some((height + delta * 24.).clamp(72., max));
            }
        }
        if r.double_clicked() || (r.has_focus() && ui.input(|i| i.key_pressed(eg::Key::Enter))) {
            self.dock_height = None;
        }
        let hot = r.dragged() || r.hovered() || r.has_focus();
        let amount = motion::toggle(ui.ctx(), r.id.with("highlight"), hot, motion::HOVER);
        let handle =
            eg::Rect::from_center_size(bar.center(), eg::vec2(48. + 18. * amount, 3. + amount));
        ui.painter().rect_filled(
            handle,
            2,
            if hot {
                p.accent
            } else {
                p.secondary.gamma_multiply(0.58)
            },
        );
        r.on_hover_cursor(eg::CursorIcon::ResizeVertical)
            .on_hover_text("Drag or use ↑ ↓ to resize video. Double-click to reset.");
    }
}

#[test]
fn resizing_preserves_chat_and_adapts_to_a_smaller_window() {
    for available in [100., 225., 350., 670., 1400.] {
        let (initial, max) = bounds(available, 750., None);
        assert!(initial >= 72. && initial <= max && max <= available);
        assert!(available - max >= 227. || max == 72.);
        assert_eq!(bounds(available, 750., Some(3000.)).0, max);
        assert_eq!(bounds(available, 750., Some(-1.)).0, 72.);
    }
}
