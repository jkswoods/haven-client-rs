//! Keep capture confirmation, watching and stopping inside the call.
//! The native OS picker controls what may be captured.
use super::{Feed, Screens, Stage, MAX_TILES};
mod window;
use crate::{
    eg, icons as i,
    theme::{bold, Palette},
    widgets as w, App, R,
};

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

pub(super) fn picture(ui: &eg::Ui, texture: &eg::TextureHandle, rect: eg::Rect) {
    let size = texture.size_vec2();
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let dest = eg::Rect::from_center_size(rect.center(), size * scale);
    eg::Image::from_texture(texture)
        .corner_radius(6)
        .paint_at(ui, dest);
}
fn stop(ui: &mut eg::Ui, p: Palette) -> bool {
    let style = eg::Button::new(bold("Stop sharing", 13.).color(p.danger))
        .fill(p.danger.gamma_multiply(0.10))
        .corner_radius(7)
        .min_size(eg::vec2(110., 29.));
    w::hand(ui.add(style))
        .on_hover_text(format!("Stop sharing   {}", w::shortcut("Shift + S")))
        .clicked()
}
impl Screens {
    fn confirmation(&mut self, ctx: &eg::Context, p: Palette, room: &str) {
        if self.configuring.is_some() {
            self.configure(ctx, p);
            return;
        }
        let mut cancel = false;
        let mut confirm = false;
        let waiting = self.requesting();
        let ready = self.preview();
        let modal=eg::Modal::new("screen-consent".into()).frame(w::panel(p)).show(ctx,|ui|{
            let width=(ctx.content_rect().width()-84.).clamp(320.,618.);
            ui.set_width(width);
            ui.horizontal(|ui|{
                ui.label(w::glyph(i::MONITOR,21.,p.accent));
                ui.label(bold(if ready.is_some(){"Private preview"}else{"Share your screen"},20.));
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|{
                    cancel=w::tool(ui,p,i::X,"Cancel",false).clicked();
                });
            });
            ui.add_space(4.);
            let Some(preview)=ready else{
                ui.add_space(12.);
                ui.horizontal_wrapped(|ui|{
                    ui.spinner();
                    ui.label("Choose a window or display in the system picker.");
                });
                ui.add_space(4.);
                ui.colored_label(p.secondary,"Nothing is being sent to your call.");
                ui.add_space(10.);
                if w::hand(ui.button("Cancel")).clicked(){cancel=true;}
                return;
            };
            let height=(ctx.content_rect().height()-278.).clamp(120.,width*9./16.);
            let rect=ui.allocate_exact_size(eg::vec2(width,height),eg::Sense::hover()).0;
            ui.painter().rect_filled(rect,9,p.rail);
            let texture=self.preview_texture.get_or_insert_with(||ctx.load_texture("sharing-preview",preview,eg::TextureOptions::LINEAR));
            picture(ui,texture,rect.shrink(3.));
            ui.add_space(5.);
            ui.horizontal(|ui|{
                ui.label(R::new("Share with").color(p.muted));
                ui.add(eg::Label::new(bold(room,15.)).truncate()).on_hover_text(room);
            });
            ui.label(R::new("Everyone in this call, including late joiners, can see the share. Your mic setting stays the same.").size(13.).color(p.secondary));
        ui.add_space(4.);
        self.options.summary(ui,p);
        ui.horizontal(|ui|{
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|{
                    confirm=ui.add_enabled_ui(!waiting,|ui|{
                        w::labeled(ui,p,i::MONITOR,if waiting{"Starting…"}else{"Start sharing"},!waiting,148.,36.)
                    }).inner.clicked();
                    if width>394. && w::hand(ui.button("Cancel")).clicked(){cancel=true;}
                });
            });
        });
        if cancel || modal.should_close() {
            self.stop()
        } else if confirm {
            self.confirm()
        }
    }

    fn on_air(&mut self, ui: &mut eg::Ui, p: Palette, room: &str) {
        ui.horizontal(|ui| {
            ui.label(w::glyph(i::RADIO, 17., p.danger));
            let width = (ui.available_width() - 161.).max(34.);
            ui.add_sized(
                [width, 24.],
                eg::Label::new(bold(
                    if let Some(app) = &self.options.selected {
                        format!("Sharing with {room} · Audio from {}", app.label)
                    } else {
                        format!("Sharing with {room} · Video only")
                    },
                    14.,
                ))
                .truncate()
                .halign(eg::Align::Min),
            )
            .on_hover_text(room);
            self.stream_controls(ui, p);
            if stop(ui, p) {
                self.stop()
            }
        });
    }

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
    fn watch_header(&mut self, ui: &mut eg::Ui, p: Palette, stage: Stage) {
        let feeds: Vec<_> = self
            .remote
            .keys()
            .copied()
            .map(Feed::Screen)
            .chain(
                self.cameras
                    .iter()
                    .filter(|(_, c)| !c.stream.is_empty())
                    .map(|(&id, _)| Feed::Camera(id)),
            )
            .collect();
        let Some(&first) = feeds.first() else { return };
        let mut toggle = None;
        let watched = self.tiles.len();
        let audio = self.selected.filter(|&feed| self.offers_sound(feed));
        let mut close = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let detached = self.stage == Stage::Window;
            let narrow = ui.available_width() < 310.;
            if !narrow {
                ui.label(w::glyph(i::MONITOR, 17., p.accent));
            }
            let icons = if detached && stage != Stage::Window {
                2
            } else {
                3 + usize::from(watched > 1)
            } + usize::from(audio.is_some());
            let width = (ui.available_width()
                - if watched == 0 {
                    100.
                } else {
                    icons as f32 * 38. + 6.
                })
            .max(44.);
            if feeds.len() == 1 {
                let title = self.title(first);
                ui.add_sized(
                    [width, 26.],
                    eg::Label::new(bold(&title, 14.))
                        .truncate()
                        .halign(eg::Align::Min),
                )
                .on_hover_text(title);
            } else {
                let text = match watched {
                    0 => format!("{} videos available", feeds.len()),
                    1 => self.title(self.selected.unwrap()),
                    n => format!("Watching {n} videos"),
                };
                let combo = eg::ComboBox::from_id_salt("screens")
                    .close_behavior(eg::PopupCloseBehavior::CloseOnClickOutside)
                    .width(width.min(265.))
                    .truncate()
                    .selected_text(text)
                    .show_ui(ui, |ui| {
                        ui.set_max_width(286.);
                        ui.label(R::new("Watch up to four videos").size(12.).color(p.muted));
                        for &feed in &feeds {
                            let mut on = self.tiles.contains_key(&feed);
                            ui.add_enabled_ui(on || watched < MAX_TILES, |ui| {
                                let title = self.title(feed);
                                let hint = if matches!(feed, Feed::Screen(_)) {
                                    "Watching adds you to the viewer list"
                                } else {
                                    "Show this camera"
                                };
                                if w::hand(ui.checkbox(&mut on, title))
                                    .on_hover_text(hint)
                                    .changed()
                                {
                                    toggle = Some(feed);
                                }
                            });
                        }
                    });
                w::hand(combo.response);
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if watched != 0 {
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
                    if w::tool(ui, p, icon, label, false).clicked() {
                        self.stage = if detached { Stage::Chat } else { Stage::Window };
                        self.pinned = false;
                    }
                    if stage == Stage::Window {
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
                    } else if !detached {
                        let (icon, label) = if stage == Stage::Expanded {
                            (i::MINIMIZE_2, "Show chat   Esc")
                        } else {
                            (i::MAXIMIZE_2, "Expand video")
                        };
                        if w::tool(ui, p, icon, label, false).clicked() {
                            self.stage = if stage == Stage::Expanded {
                                Stage::Chat
                            } else {
                                Stage::Expanded
                            };
                        }
                    }
                    if watched > 1
                        && (!detached || stage == Stage::Window)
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
                    if let Some(feed) = audio {
                        self.sound_control(ui, p, feed);
                    }
                } else if w::labeled(ui, p, i::EYE, "Watch", false, 90., 30.)
                    .on_hover_text(if feeds.len() == 1 {
                        "Watch this video"
                    } else {
                        "Watch the first video or choose others from the list"
                    })
                    .clicked()
                {
                    toggle = Some(first);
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
        let state = self.tiles.get_mut(&feed).unwrap();
        let retry = state.step > 0 && (image.is_none() || state.step > 1 || error.is_some());
        ui.painter().rect_filled(rect, 8, p.rail);
        if let Some((index, image)) = image {
            if state.view.frame != index {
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
                picture(ui, tex, window::picture_rect(rect, many));
            }
        } else if rect.height() > 80. || !many {
            let mut label = dialog_region(ui, rect.shrink(4.));
            label.centered_and_justified(|ui| {
                ui.add(
                    eg::Label::new(
                        R::new(error.unwrap_or("Connecting…"))
                            .size(13.)
                            .color(p.secondary),
                    )
                    .truncate(),
                );
            });
        }
        let muted = state.sound.silent();
        let r = w::hand(ui.interact(rect, ui.id().with("watch"), eg::Sense::click()))
            .on_hover_text(if many && audible {
                format!("{title} · Select to hear this stream, double-click to expand")
            } else if many {
                format!("{title} · No shared sound. Double-click to expand")
            } else {
                format!("{title} · Double-click to expand or return to chat")
            });
        if r.clicked() {
            self.focus(feed)
        }
        if r.double_clicked() {
            if self.stage == Stage::Window {
                if many {
                    self.spotlight = !self.spotlight
                }
            } else if self.stage == Stage::Expanded {
                self.stage = Stage::Chat;
            } else {
                self.spotlight = many;
                self.stage = Stage::Expanded;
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
        if retry {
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
        if state.camera.announced || state.live() || state.message.is_some() || state.available() {
            let limit = (root.available_height() * 0.42).clamp(105., 465.);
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
                    if state.available() {
                        state.watch_header(ui, p, Stage::Chat);
                        if state.watching().is_some() && state.stage == Stage::Chat {
                            state.surface(ui, p, (ui.available_width() * 9. / 16.).min(limit));
                        }
                    }
                });
        }
    }

    pub(crate) fn screen_modal(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(call) = &mut self.call else { return };
        let state = &mut call.screen;
        if state.choosing_camera() {
            state.camera_dialog(ctx, p, &call.name);
        } else if state.choosing() {
            state.confirmation(ctx, p, &call.name);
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
                state.stage = Stage::Chat;
            }
        }
    }
}
