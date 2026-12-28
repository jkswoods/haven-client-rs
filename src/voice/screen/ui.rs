//! Keep capture confirmation, watching and stopping inside the call.
//! The native OS picker controls what may be captured.
use super::{Feed, Screens, Stage, MAX_TILES};
mod player;
mod travel;
pub(super) use player::Surround;
pub(super) use travel::Travel;
mod picture;
pub(super) use picture::Placement;
mod watching;
mod window;
mod zoom;
use crate::{
    eg, icons as i,
    theme::{bold, Palette},
    widgets as w, App, R,
};
pub(super) use zoom::Zoom;

#[cfg(target_os = "windows")]
pub(crate) fn parent(frame: &eframe::Frame) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match frame.window_handle().map(|window| window.as_raw()) {
        Ok(RawWindowHandle::Win32(window)) => window.hwnd.get(),
        _ => 0,
    }
}
#[cfg(not(target_os = "windows"))]
pub(crate) fn parent(_: &eframe::Frame) -> isize {
    0
}

fn fitted_rect(rect: eg::Rect, size: eg::Vec2) -> eg::Rect {
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    eg::Rect::from_center_size(rect.center(), size * scale)
}

pub(super) fn picture(ui: &eg::Ui, texture: &eg::TextureHandle, rect: eg::Rect) {
    let dest = fitted_rect(rect, texture.size_vec2());
    w::picture(ui.painter(), dest, texture, 6);
}
impl Screens {
    fn available(&self) -> bool {
        !self.remote.is_empty() || self.cameras.values().any(|r| !r.stream.is_empty())
    }
    fn title(&self, feed: Feed) -> String {
        let name = self.info(feed).map_or("Someone", |r| &r.name);
        match feed {
            Feed::Screen(_) => format!("{name}’s screen"),
            Feed::Camera(_) => format!("{name}’s camera"),
        }
    }
    fn sound_control(&mut self, ui: &mut eg::Ui, p: Palette, feed: Feed) {
        let before = self.tiles[&feed].sound;
        let mut level = before;
        let icon = if level.silent() {
            i::VOLUME_X
        } else if level.volume < 50 {
            i::VOLUME_1
        } else {
            i::VOLUME_2
        };
        let button = w::tool(
            ui,
            p,
            icon,
            "Stream volume",
            !level.silent() && level.volume < 100,
        );
        eg::Popup::menu(&button)
            .id(button.id.with(feed))
            .close_behavior(eg::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(212.);
                ui.add(eg::Label::new(bold(self.title(feed), 14.)).truncate());
                ui.label(R::new("Stream volume").size(12.).color(p.muted));
                ui.spacing_mut().slider_width = 144.;
                if ui
                    .add(eg::Slider::new(&mut level.volume, 0..=100).suffix("%"))
                    .changed()
                {
                    level.muted = false;
                }
                if w::hand(ui.button(if level.silent() {
                    "Unmute stream"
                } else {
                    "Mute stream"
                }))
                .clicked()
                {
                    level.toggle();
                }
                ui.label(
                    R::new("Only you hear this change. Voice volume stays the same.")
                        .size(12.)
                        .color(p.secondary),
                );
            });
        if before != level {
            self.tiles.get_mut(&feed).unwrap().sound = level;
            self.audio.mixer.lock().unwrap().shared.adjust(level);
        }
    }
    fn feeds(&self) -> Vec<Feed> {
        self.remote
            .keys()
            .copied()
            .map(Feed::Screen)
            .chain(
                self.cameras
                    .iter()
                    .filter(|(_, c)| !c.stream.is_empty())
                    .map(|(&id, _)| Feed::Camera(id)),
            )
            .collect()
    }
    fn watch_header(&mut self, ui: &mut eg::Ui, p: Palette, stage: Stage) {
        let feeds = self.feeds();
        if feeds.is_empty() {
            return;
        }
        let watched = self.tiles.len();
        if watched == 0 {
            self.available_bar(ui, p, &feeds);
            return;
        }
        let mut toggle = None;
        let audio = self.selected.filter(|&feed| self.offers_sound(feed));
        let mut close = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let detached = self.stage == Stage::Window;
            let inline = !detached && stage == Stage::Chat;
            let compact = ui.available_width() < 312.;
            if stage == Stage::Expanded && ui.available_width() >= 560. {
                player::live_badge(ui, p);
            } else if !compact && ui.available_width() >= 425. {
                let icon = if matches!(self.selected, Some(Feed::Camera(_))) {
                    i::VIDEO
                } else {
                    i::MONITOR
                };
                ui.label(w::glyph(icon, 17., p.accent));
            }
            let expand = !detached && (!compact || !inline);
            let grid = watched > 1 && (!detached || stage == Stage::Window) && !compact;
            let dock = !compact || !inline;
            let return_to_chat = stage == Stage::Expanded && !compact;
            let to_picture = inline || (detached && !compact);
            let can_zoom =
                matches!(stage, Stage::Expanded | Stage::Window) && ui.available_width() >= 340.;
            let can_maximise = stage == Stage::Window && ui.available_width() >= 425.;
            let icons = 1 + [
                can_zoom,
                can_maximise,
                dock,
                to_picture,
                return_to_chat,
                expand,
                grid,
                audio.is_some(),
                stage == Stage::Window,
            ]
            .into_iter()
            .filter(|&v| v)
            .count();
            let slider = ui.available_width() >= 702. && audio.is_some();
            let width =
                (ui.available_width() - icons as f32 * 38. - if slider { 114. } else { 4. })
                    .max(40.);
            toggle = self.viewer_title(ui, p, &feeds, width);
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                close = w::tool(
                    ui,
                    p,
                    i::X,
                    if watched == 1 {
                        "Stop watching"
                    } else {
                        "Close all videos"
                    },
                    false,
                )
                .clicked();
                let (icon, label) = if detached {
                    (i::PANEL_RIGHT, "Return video to chat")
                } else {
                    (i::EXTERNAL_LINK, "Open video in a separate window")
                };
                if dock && w::tool(ui, p, icon, label, false).clicked() {
                    self.present(if detached { Stage::Chat } else { Stage::Window });
                }
                if stage == Stage::Window {
                    if can_maximise {
                        let max = ui.input(|s| s.viewport().maximized == Some(true));
                        let (icon, label) = if max {
                            (i::MINIMIZE, "Restore window")
                        } else {
                            (i::MAXIMIZE, "Maximise window")
                        };
                        if w::tool(ui, p, icon, label, false).clicked() {
                            window::maximise(ui.ctx());
                        }
                    }
                    if w::tool(
                        ui,
                        p,
                        if self.pinned { i::PIN_OFF } else { i::PIN },
                        if self.pinned {
                            "Stop keeping on top"
                        } else {
                            "Keep video on top"
                        },
                        self.pinned,
                    )
                    .clicked()
                    {
                        self.pinned = !self.pinned;
                    }
                } else if expand {
                    let (icon, label) = if stage == Stage::Expanded {
                        (i::MINIMIZE_2, "Picture-in-picture   Esc")
                    } else {
                        (i::MAXIMIZE_2, "Expand video")
                    };
                    if w::tool(ui, p, icon, label, false).clicked() {
                        self.present(if stage == Stage::Expanded {
                            Stage::Picture
                        } else {
                            Stage::Expanded
                        });
                    }
                }
                if return_to_chat
                    && w::tool(ui, p, i::PANEL_RIGHT, "Dock above chat", false).clicked()
                {
                    self.present(Stage::Chat);
                }
                if grid
                    && w::tool(
                        ui,
                        p,
                        i::PANELS_TOP_LEFT,
                        if self.spotlight {
                            "Return to grid"
                        } else {
                            "Focus selected video"
                        },
                        self.spotlight,
                    )
                    .clicked()
                {
                    self.spotlight = !self.spotlight;
                }
                if can_zoom {
                    ui.add_enabled_ui(
                        self.selected
                            .is_some_and(|feed| self.tiles[&feed].view.texture.is_some()),
                        |ui| self.zoom.control(ui, p),
                    );
                }
                if let Some(feed) = audio {
                    if slider {
                        self.inline_volume(ui, p, feed);
                    }
                    self.sound_control(ui, p, feed);
                }
                if to_picture
                    && w::tool(ui, p, i::MINIMIZE_2, "Picture-in-picture", false).clicked()
                {
                    self.present(Stage::Picture);
                }
            });
        });
        if close {
            self.unwatch()
        } else if let Some(feed) = toggle {
            self.toggle(feed, ui.ctx());
        }
    }
    fn surface(&mut self, ui: &mut eg::Ui, p: Palette, height: f32) {
        let feeds: Vec<_> = self.tiles.keys().copied().collect();
        let (area, _) = ui.allocate_exact_size(
            eg::vec2(ui.available_width(), height.max(64.)),
            eg::Sense::hover(),
        );
        let many = feeds.len() > 1;
        let focus = self.selected.filter(|_| self.spotlight);
        let ratio = |feed: &Feed| {
            self.tiles[feed]
                .view
                .texture
                .as_ref()
                .map(|tex| {
                    let size = tex.size_vec2();
                    (size.x / size.y).clamp(0.25, 4.)
                })
                .unwrap_or_else(|| match feed {
                    Feed::Screen(_) => 16. / 9.,
                    Feed::Camera(_) => 4. / 3.,
                })
        };
        let aspect = focus
            .as_ref()
            .map(ratio)
            .unwrap_or_else(|| feeds.iter().map(ratio).sum::<f32>() / feeds.len().max(1) as f32);
        for (feed, rect) in window::tiles(area, feeds, focus, aspect) {
            ui.push_id(feed, |ui| self.tile(ui, p, feed, rect, many));
        }
    }
    fn tile(&mut self, ui: &mut eg::Ui, p: Palette, feed: Feed, rect: eg::Rect, many: bool) {
        let focused = self.selected == Some(feed);
        let error = self.tile_error(feed);
        let image = self
            .sink
            .rendered(feed)
            .and_then(|v| Some((v.count, v.frame?)));
        let title = self.title(feed);
        let audible = self.offers_sound(feed);
        let floating = self.stage == Stage::Picture;
        let can_zoom = focused && matches!(self.stage, Stage::Expanded | Stage::Window);
        let zoomed = can_zoom && self.zoom.active();
        let hit = ui.interact(
            rect,
            ui.id().with("watch"),
            if floating || zoomed {
                eg::Sense::click_and_drag()
            } else {
                eg::Sense::click()
            },
        );
        let state = self.tiles.get_mut(&feed).unwrap();
        let retry = state.step > 0 && (image.is_none() || state.step > 1 || error.is_some());
        ui.painter().rect_filled(rect, 8, p.rail);
        if let Some((index, image)) = image {
            if state.view.frame != index {
                if !crate::motion::reduced(ui.ctx()) && self.stage != Stage::Picture {
                    state.view.surround.update(&image);
                }
                if let Some(texture) = state.view.texture.as_mut() {
                    texture.set(image, eg::TextureOptions::LINEAR)
                } else {
                    state.view.texture = Some(ui.ctx().load_texture(
                        "voice-screen",
                        image,
                        eg::TextureOptions::LINEAR,
                    ));
                }
                state.view.frame = index;
            }
            if let Some(tex) = &state.view.texture {
                let dest = if self.stage == Stage::Picture {
                    rect
                } else {
                    window::picture_rect(rect, many)
                };
                state.view.surround.paint(ui, dest);
                if can_zoom && self.zoom.draw(ui, p, &hit, dest, tex) {
                    state.view.travel = Travel::default();
                } else if focused {
                    state.view.travel.paint(ui, self.stage, dest, tex);
                } else {
                    state.view.travel = Travel::default();
                    picture(ui, tex, dest);
                }
            }
        } else {
            player::waiting(
                ui,
                p,
                window::picture_rect(rect, many),
                feed,
                state.since,
                error,
                retry,
            );
        }
        let muted = state.sound.silent();
        // Keep the image unobstructed when the pointer comes to rest on
        // the video. Controls and captions still have their own help.
        hit.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, true, &title));
        let r = if floating || zoomed {
            if floating {
                self.picture.move_from(&hit);
            }
            let cursor = if hit.dragged() {
                eg::CursorIcon::Grabbing
            } else {
                eg::CursorIcon::Grab
            };
            hit.on_hover_cursor(cursor)
        } else {
            w::hand(hit)
        };
        if r.clicked() && !focused {
            self.focus(feed)
        }
        if r.double_clicked() {
            if zoomed {
                self.zoom = Zoom::default();
            } else if self.stage == Stage::Window {
                if many {
                    self.spotlight = !self.spotlight
                } else {
                    window::maximise(ui.ctx());
                }
            } else if self.stage == Stage::Expanded {
                self.present(Stage::Picture);
            } else {
                self.spotlight = self.tiles.len() > 1;
                self.present(Stage::Expanded);
            }
        }
        if many {
            let bar = eg::Rect::from_min_size(rect.min, eg::vec2(rect.width(), window::CAPTION));
            ui.painter()
                .rect_filled(bar, 4, p.rail.gamma_multiply(0.90));
            if focused {
                ui.painter().rect_stroke(
                    rect,
                    7,
                    eg::Stroke::new(2_f32, p.accent),
                    eg::StrokeKind::Inside,
                );
            }
            let end = eg::Rect::from_center_size(
                bar.right_center() - eg::vec2(13., 0.),
                eg::vec2(20., 20.),
            );
            let mut caption = dialog_region(
                ui,
                eg::Rect::from_min_max(bar.min + eg::vec2(5., 2.), bar.max - eg::vec2(26., 0.)),
            );
            caption.horizontal(|ui| {
                if focused && audible {
                    ui.label(w::glyph(
                        if muted { i::VOLUME_X } else { i::VOLUME_2 },
                        13.,
                        p.accent,
                    ));
                }
                ui.add(eg::Label::new(bold(title, 12.)).truncate());
            });
            if w::hand(ui.put(
                end,
                eg::Button::new(w::glyph(i::X, 13., p.secondary)).frame(false),
            ))
            .on_hover_text("Close this video")
            .clicked()
            {
                self.forget(feed);
                return;
            }
        }
        if retry && rect.height() >= if many { 58. } else { 33. } {
            let center = rect.center_bottom() - eg::vec2(0., 18.);
            let button =
                eg::Rect::from_center_size(center, eg::vec2(112f32.min(rect.width()), 27.));
            if w::hand(ui.put(button, eg::Button::new("Retry video"))).clicked() {
                self.reconnect(feed, true)
            }
        }
    }
}

fn dialog_region(ui: &mut eg::Ui, rect: eg::Rect) -> eg::Ui {
    let mut sub = w::dialog::region(ui, rect, "tile-caption");
    sub.style_mut().interaction.selectable_labels = false;
    sub
}

impl App {
    pub(crate) fn screen_panel(&mut self, root: &mut eg::Ui, p: Palette) {
        let Some(call) = &mut self.call else { return };
        let state = &mut call.screen;
        state.picture.chat = None;
        if state.camera.announced
            || state.live()
            || state.message.is_some()
            || (state.available() && matches!(state.stage, Stage::Chat | Stage::Window))
        {
            let room_height = root.available_height();
            eg::Panel::top("video-strip")
                .frame(
                    eg::Frame::new()
                        .fill(p.nav)
                        .inner_margin(eg::Margin::symmetric(12, 5)),
                )
                .show_inside(root, |ui| {
                    state.camera_strip(ui, p, &call.name);
                    if state.live() {
                        state.on_air(ui, p, &call.name);
                    }
                    if let Some(message) = state.message {
                        ui.horizontal_wrapped(|ui| {
                            if w::tool(ui, p, i::X, "Dismiss", false).clicked() {
                                state.message = None;
                            }
                            ui.colored_label(p.secondary, message);
                        });
                    }
                    if matches!(state.stage, Stage::Chat | Stage::Window) {
                        state.video_dock(ui, p, room_height);
                    }
                });
        }
    }

    pub(crate) fn screen_modal(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(call) = &mut self.call else { return };
        let state = &mut call.screen;
        if self.prefs.streamer {
            return;
        }
        if state.choosing_camera() {
            state.camera_dialog(ctx, p, &call.name);
        } else if state.choosing() || state.replacement.is_some() {
            state.confirmation(ctx, p, &call.name);
        } else if state.live() && state.options.editing() {
            state.sound_editor(ctx, p);
        } else if state.watching().is_some() && state.stage == Stage::Picture {
            state.picture_in_picture(ctx, p);
        } else if state.watching().is_some() && state.stage == Stage::Window {
            state.detached(ctx, p);
        } else if state.watching().is_some() && state.stage == Stage::Expanded {
            let modal = eg::Modal::new("remote-screen".into())
                .frame(eg::Frame::new().fill(p.rail).inner_margin(12))
                .show(ctx, |ui| {
                    let size = ctx.content_rect().size();
                    ui.set_width((size.x - 28.).max(240.));
                    state.camera_strip(ui, p, &call.name);
                    if state.live() {
                        state.on_air(ui, p, &call.name);
                    }
                    state.watch_header(ui, p, Stage::Expanded);
                    if state.watching().is_some() {
                        state.surface(
                            ui,
                            p,
                            size.y
                                - if state.live() { 110. } else { 70. }
                                - if state.camera.announced { 38. } else { 0. },
                        );
                    }
                });
            if modal.should_close() && state.stage == Stage::Expanded {
                state.present(Stage::Picture);
            }
        }
    }
}
