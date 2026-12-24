//! Keep the transport and the navigation still as the library changes.
//! Editors own their actions instead of inheriting playback controls.
use super::*;
use w::dialog::{self, region};

impl Board {
    fn switch_view(&mut self, tab: Tab) {
        self.tab = tab;
        self.assigning = false;
        self.folders.reset();
        self.prepared = false;
    }

    pub(super) fn back_from_editor(&mut self, scope: &Scope<'_>) {
        if self.recording() {
            self.cancel_recording();
            return;
        }
        if self.playing() || self.editor.audition.is_some() {
            self.stop(scope.call);
        }
        if self.editor.editing() {
            self.leave_edit();
        } else {
            self.open_list();
        }
    }

    fn heading(&mut self, ui: &mut eg::Ui, p: Palette, scope: &Scope<'_>) {
        let editor = self.tab == Tab::Add;
        let small = ui.available_width() < 525.;
        ui.horizontal_centered(|ui| {
            if editor {
                let back = ui
                    .add_enabled_ui(!self.busy(), |ui| {
                        w::tool(ui, p, i::ARROW_LEFT, "Back", false)
                    })
                    .inner;
                if back.clicked() {
                    self.back_from_editor(scope);
                }
            } else {
                ui.label(w::glyph(i::AUDIO_LINES, 22., p.accent));
            }
            let title = if !editor {
                "Soundboard"
            } else if self.editor.editing() {
                "Edit sound"
            } else {
                "Add sound"
            };
            ui.label(bold(title, if small { 20. } else { 22. }));
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if editor {
                    if !self.busy() && w::tool(ui, p, i::X, "Close soundboard", false).clicked() {
                        self.open = false;
                    }
                    return;
                }
                if dialog::done(ui, p) {
                    self.open = false;
                }
                if self.playing()
                    && (self.tab == Tab::Triggers || self.folders.organizing())
                    && w::tool(ui, p, i::SQUARE_STOP, "Stop playback", true).clicked()
                {
                    self.stop(scope.call);
                }
                if self.tab == Tab::Library && !self.folders.organizing() {
                    if scope.manage
                        && !self.busy()
                        && w::labeled(ui, p, i::PLUS, "Add sound", true, 118., 33.).clicked()
                    {
                        if self.playing() || self.manual_pending() {
                            self.stop(scope.call);
                            self.hint.clear();
                        }
                        self.switch_view(Tab::Add);
                    }
                    if w::tool(ui, p, i::REFRESH_CW, "Refresh server sounds", false).clicked() {
                        self.refresh(scope.host, scope.token);
                    }
                }
            });
        });
    }

    fn tabs(&mut self, ui: &mut eg::Ui, p: Palette) {
        let mut next = self.tab;
        ui.horizontal_centered(|ui| {
            let width = ui.available_width();
            ui.spacing_mut().item_spacing.x = 5.;
            for (tab, label) in [
                (Tab::Library, "Sounds"),
                (Tab::Wheel, "My wheel"),
                (Tab::Game, "In game"),
                (Tab::Triggers, "Triggers"),
            ] {
                if dialog::tab(ui, p, &mut next, tab, label) {
                    self.switch_view(tab);
                }
            }
            if self.prefs.enabled && matches!(self.tab, Tab::Library | Tab::Wheel) && width >= 548.
            {
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    w::keycap(ui, p, &self.prefs.shortcut.label());
                    ui.label(R::new("In game").size(13.).color(p.muted));
                });
            }
        });
    }

    pub(super) fn show_panel(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        scope: &Scope<'_>,
        talk: Option<u8>,
    ) {
        let size = (ui.ctx().content_rect().size() - eg::Vec2::splat(32.))
            .min(eg::vec2(802., 666.))
            .max(eg::vec2(366., 344.));
        let (full, _) = ui.allocate_exact_size(size, eg::Sense::hover());
        let small = size.x < 570.;
        let mut body = full.shrink2(if small {
            eg::vec2(14., 12.)
        } else {
            eg::vec2(19., 17.)
        });
        let header = body.with_max_y(body.top() + 36.);
        self.heading(&mut region(ui, header, "title"), p, scope);
        body.min.y += if small { 41. } else { 45. };
        if self.tab != Tab::Add {
            let bar = body.with_max_y(body.top() + 34.);
            self.tabs(&mut region(ui, bar, "tabs"), p);
            body.min.y += if small { 40. } else { 46. };
        }

        let tab = self.tab;
        let controls = match tab {
            Tab::Library if !self.folders.organizing() => 47.,
            Tab::Wheel => 92.,
            Tab::Game => 47.,
            _ => 0.,
        };
        let footer = body.with_min_y(body.bottom() - controls);
        body.max.y = footer.top();
        let mut content = region(ui, body, ("panel", tab));
        content.spacing_mut().item_spacing.y = 6.;
        match tab {
            Tab::Library => self.library_panel(&mut content, p, body.height(), scope),
            Tab::Game => self.game_panel(&mut content, p, body.height(), talk),
            Tab::Add => self.add_panel(&mut content, p, (body.height() - 108.).max(120.), scope),
            Tab::Triggers => self.trigger_panel(&mut content, p, body.height(), scope),
            Tab::Wheel if body.width() < 660. => self.wheel_panel(&mut content, p, body.height()),
            Tab::Wheel => {
                let split = (body.width() - body.height() - 14.).clamp(238., 307.);
                let left = body.with_max_x(body.left() + split);
                let right = body.with_min_x(left.right() + 14.);
                self.library_panel(
                    &mut region(ui, left, "wheel-sounds"),
                    p,
                    left.height(),
                    scope,
                );
                self.wheel_panel(&mut region(ui, right, "wheel"), p, right.height());
            }
        }
        if tab != self.tab {
            ui.ctx().request_repaint();
        } else if controls > 0. {
            let mut strip = region(ui, footer, ("transport", tab));
            strip.spacing_mut().item_spacing.y = 5.;
            strip.visuals_mut().widgets.inactive.bg_fill = p.line;
            strip.separator();
            self.footer(&mut strip, p, scope);
        }
    }
}
