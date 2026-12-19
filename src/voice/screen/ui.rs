//! Keep capture confirmation, watching and stopping inside the call.
//! The native OS picker controls what may be captured.
use super::Screens;
use crate::{
    eg, icons as i,
    theme::{bold, Palette},
    widgets as w, App, R,
};
use std::time::Duration;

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

fn picture(ui: &eg::Ui, texture: &eg::TextureHandle, rect: eg::Rect) {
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
        let mut cancel = false;
        let mut confirm = false;
        let waiting = self.requesting();
        let ready = self.preview();
        let modal=eg::Modal::new("screen-consent".into()).frame(w::panel(p)).show(ctx,|ui|{
            let width=(ctx.screen_rect().width()-84.).clamp(320.,618.);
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
            let height=(ctx.screen_rect().height()-250.).clamp(120.,width*9./16.);
            let rect=ui.allocate_exact_size(eg::vec2(width,height),eg::Sense::hover()).0;
            ui.painter().rect_filled(rect,9,p.rail);
            let texture=self.preview_texture.get_or_insert_with(||ctx.load_texture("sharing-preview",preview,eg::TextureOptions::LINEAR));
            picture(ui,texture,rect.shrink(3.));
            ui.add_space(5.);
            ui.horizontal(|ui|{
                ui.label(R::new("Share with").color(p.muted));
                ui.add(eg::Label::new(bold(room,15.)).truncate()).on_hover_text(room);
            });
            ui.label(R::new("Everyone in the call can see this. System sound is off. Your mic setting stays the same.").size(13.).color(p.secondary));
            ui.add_space(5.);
            ui.horizontal(|ui|{
                ui.add_enabled_ui(!waiting,|ui|{
                    w::hand(ui.checkbox(&mut self.detail,"High detail")).on_hover_text("Increase the limit from 720p to 1080p for small text. Uses more bandwidth and CPU.");
                });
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
            let width = (ui.available_width() - 122.).max(90.);
            ui.add_sized(
                [width, 24.],
                eg::Label::new(bold(format!("Sharing with {room}"), 14.))
                    .truncate()
                    .halign(eg::Align::Min),
            )
            .on_hover_text(room);
            if stop(ui, p) {
                self.stop()
            }
        });
    }

    fn watch_header(&mut self, ui: &mut eg::Ui, p: Palette, fullscreen: bool) {
        let current = self.watching();
        let Some((&first, _)) = self.remote.first_key_value() else {
            return;
        };
        let author = current.unwrap_or(first);
        let mut choose = None;
        let mut close = false;
        let mut expand = false;
        ui.horizontal(|ui| {
            ui.label(w::glyph(i::MONITOR, 17., p.accent));
            let width =
                (ui.available_width() - if current.is_some() { 93. } else { 104. }).max(90.);
            if self.remote.len() == 1 {
                let name = &self.remote[&author].name;
                let title = if current.is_some() {
                    format!("{name}’s screen")
                } else {
                    format!("{name} is sharing")
                };
                ui.add_sized(
                    [width, 26.],
                    eg::Label::new(bold(&title, 14.))
                        .truncate()
                        .halign(eg::Align::Min),
                )
                .on_hover_text(title);
            } else {
                let summary = if current.is_some() {
                    format!("{}’s screen", self.remote[&author].name)
                } else {
                    format!("{} screens available", self.remote.len())
                };
                eg::ComboBox::from_id_salt("screens")
                    .width(width.min(242.))
                    .truncate()
                    .selected_text(summary)
                    .show_ui(ui, |ui| {
                        for (id, stream) in &self.remote {
                            if w::hand(ui.selectable_label(current == Some(*id), &stream.name))
                                .clicked()
                            {
                                choose = Some(*id);
                            }
                        }
                    });
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if current.is_some() {
                    close = w::tool(ui, p, i::X, "Stop watching", false).clicked();
                    let (icon, label) = if fullscreen {
                        (i::MINIMIZE_2, "Show chat   Esc")
                    } else {
                        (i::MAXIMIZE_2, "Expand video")
                    };
                    expand = w::tool(ui, p, icon, label, false).clicked();
                } else if self.remote.len() == 1
                    && w::labeled(ui, p, i::EYE, "Watch", false, 90., 30.).clicked()
                {
                    choose = Some(first);
                }
            });
        });
        if close {
            self.unwatch();
        }
        if expand {
            self.view.fullscreen = !fullscreen;
        }
        if let Some(id) = choose {
            self.watch(id, ui.ctx());
            self.view.fullscreen = fullscreen;
        }
    }

    fn surface(&mut self, ui: &mut eg::Ui, p: Palette, height: f32) {
        let (rect, response) = ui.allocate_exact_size(
            eg::vec2(ui.available_width(), height.max(60.)),
            eg::Sense::click(),
        );
        ui.painter().rect_filled(rect, 8, p.rail);
        let error = self.video_error();
        if let Some((index, image)) = self.latest() {
            if self.view.frame != index {
                if let Some(texture) = self.view.texture.as_mut() {
                    texture.set(image, eg::TextureOptions::LINEAR);
                } else {
                    self.view.texture = Some(ui.ctx().load_texture(
                        "voice-screen",
                        image,
                        eg::TextureOptions::LINEAR,
                    ));
                }
                self.view.frame = index;
            }
            if let Some(tex) = &self.view.texture {
                picture(ui, tex, rect);
            }
            if w::hand(response)
                .on_hover_text("Double-click to expand or return to chat")
                .double_clicked()
            {
                self.view.fullscreen = !self.view.fullscreen;
            }
        } else {
            ui.painter().text(
                rect.center(),
                eg::Align2::CENTER_CENTER,
                error.unwrap_or("Connecting to the shared screen…"),
                eg::FontId::proportional(14.),
                p.secondary,
            );
            if self
                .recovery
                .is_some_and(|(t, n)| n > 0 || t.elapsed() > Duration::from_secs(3))
            {
                let button = eg::Rect::from_center_size(
                    rect.center() + eg::vec2(0., 31.),
                    eg::vec2(95., 27.),
                );
                if w::hand(ui.put(button, eg::Button::new("Retry"))).clicked() {
                    if let Some(author) = self.watching() {
                        let full = self.view.fullscreen;
                        self.watch(author, ui.ctx());
                        self.view.fullscreen = full;
                    }
                }
            }
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        }
    }
}

impl App {
    /// Show the actions once, at the call controls. The sticky status strip
    /// above the feed remains visible with the room sidebar collapsed.
    pub(crate) fn call_actions(&mut self, ui: &mut eg::Ui, p: Palette) {
        let Some(call) = &mut self.call else { return };
        let show_share = call.screen.has_streams && !call.screen.live();
        let sounds = self.addons.wheel();
        if !show_share && !sounds {
            return;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            let width = ui.available_width();
            if show_share {
                let len = if sounds { width - 97. } else { width };
                let title = if len >= 119. { "Share screen" } else { "Share" };
                if w::labeled(ui, p, i::MONITOR, title, false, len, 32.)
                    .on_hover_text("Share a window or display with the call")
                    .clicked()
                {
                    self.nav.narrow = false;
                    call.screen.choose(ui.ctx(), self.window_handle);
                }
            }
            if sounds {
                let playing = self.board.playing();
                let icon = if playing {
                    i::SQUARE_STOP
                } else {
                    i::AUDIO_LINES
                };
                let label = if playing {
                    "Stop"
                } else if show_share {
                    "Sounds"
                } else {
                    "Soundboard"
                };
                let hover = if playing {
                    "Stop sound"
                } else {
                    "Open soundboard"
                };
                if w::labeled(
                    ui,
                    p,
                    icon,
                    label,
                    self.board.open,
                    ui.available_width(),
                    32.,
                )
                .on_hover_text(hover)
                .clicked()
                {
                    if playing {
                        self.board.stop(Some(call));
                    } else {
                        self.nav.narrow = false;
                        self.board.open_list();
                    }
                }
            }
        });
    }

    pub(crate) fn screen_panel(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(call) = &mut self.call else { return };
        let state = &mut call.screen;
        if state.live() || state.message.is_some() || !state.remote.is_empty() {
            let limit = (ctx.available_rect().height() * 0.42).clamp(105., 465.);
            eg::TopBottomPanel::top("video-strip")
                .frame(
                    eg::Frame::new()
                        .fill(p.nav)
                        .inner_margin(eg::Margin::symmetric(12, 5)),
                )
                .show(ctx, |ui| {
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
                    if !state.remote.is_empty() {
                        state.watch_header(ui, p, false);
                        if state.watching().is_some() && !state.view.fullscreen {
                            state.surface(ui, p, (ui.available_width() * 9. / 16.).min(limit));
                        }
                    }
                });
        }
    }

    pub(crate) fn screen_modal(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(call) = &mut self.call else { return };
        let state = &mut call.screen;
        if state.choosing() {
            state.confirmation(ctx, p, &call.name);
        } else if state.watching().is_some() && state.view.fullscreen {
            let modal = eg::Modal::new("remote-screen".into())
                .frame(eg::Frame::new().fill(p.rail).inner_margin(12))
                .show(ctx, |ui| {
                    let size = ctx.screen_rect().size();
                    ui.set_width((size.x - 28.).max(240.));
                    if state.live() {
                        state.on_air(ui, p, &call.name);
                    }
                    state.watch_header(ui, p, true);
                    if state.watching().is_some() {
                        state.surface(ui, p, size.y - if state.live() { 110. } else { 70. });
                    }
                });
            if modal.should_close() {
                state.view.fullscreen = false;
            }
        }
    }
}
