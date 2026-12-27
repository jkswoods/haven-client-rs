use super::{editor::Scope, *};
use crate::chat::preview;
mod layout;
mod library;
const DIGITS: [eg::Key; COUNT] = [
    eg::Key::Num1,
    eg::Key::Num2,
    eg::Key::Num3,
    eg::Key::Num4,
    eg::Key::Num5,
    eg::Key::Num6,
    eg::Key::Num7,
    eg::Key::Num8,
];

impl Board {
    fn wheel_panel(&mut self, ui: &mut eg::Ui, p: Palette, height: f32) {
        let (rect, r) =
            ui.allocate_exact_size(eg::vec2(ui.available_width(), height), eg::Sense::click());
        let radius = (rect.width().min(rect.height()) * 0.5 - 12.).max(90.);
        self.wheel_bounds = Some((rect.center(), radius));
        let hovered = r
            .hover_pos()
            .and_then(|pos| radial::hit(pos - rect.center(), radius));
        let items = self.folders.page.items(self);
        let selected = self.selected.and_then(|id| {
            items
                .iter()
                .position(|node| node.as_ref().and_then(Item::sound) == Some(id))
        });
        let nested = self.folders.page.nested();
        radial::Wheel {
            deck: self,
            items: &items,
            caption: self.folders.page.caption(self),
            live: false,
            hover: hovered,
            selected,
            pointer: None,
            theme: p,
        }
        .paint(ui, rect.center(), radius);
        let hotkey = if ui.ctx().egui_wants_keyboard_input() || ui.input(|i| i.modifiers.any()) {
            None
        } else {
            DIGITS
                .iter()
                .position(|key| ui.input(|i| i.key_pressed(*key)))
        };
        let clicked = if let Some(n) = hovered {
            let label = items[n]
                .as_ref()
                .map(|item| item.title(self))
                .unwrap_or("Empty slot");
            let tip = if self.assigning {
                format!("Place in slot {}", n + 1)
            } else {
                format!("{}   ·   {label}", n + 1)
            };
            if r.clicked_by(eg::PointerButton::Secondary) && !self.assigning {
                if let Some(id) = items[n].as_ref().and_then(Item::sound) {
                    self.select(id);
                }
            }
            w::hand(r).on_hover_text(tip).clicked().then_some(n)
        } else {
            if nested
                && r.hover_pos()
                    .is_some_and(|pos| pos.distance(rect.center()) < radius * 0.39)
                && w::hand(r).on_hover_text("Go back").clicked()
            {
                self.wheel_navigate(&Item::Back);
                return;
            }
            None
        };
        if let Some(n) = clicked.or(hotkey) {
            self.choose_slot(n, items[n].as_ref());
        }
    }
    fn game_panel(&mut self, ui: &mut eg::Ui, p: Palette, height: f32, talk: Option<u8>) {
        use w::dialog::{group, hint, switch};
        let width = ui.available_width();
        eg::ScrollArea::vertical().id_salt("game-controls").auto_shrink([false,false]).max_height(height).show(ui,|ui|{
            ui.set_width(width-9.);
            group(ui,p,|ui|{
                switch(ui,p,&mut self.prefs.enabled,"Enable in-game wheel");
                hint(ui,p,"Use a windowed or borderless game. Exclusive fullscreen can hide the wheel.");
                if cfg!(target_os="linux"){ui.colored_label(p.muted,"The desktop overlay requires X11.");}
                let binding=&mut self.prefs.shortcut;
                self.recorder.ui(ui,p,binding,talk);
                if !self.shortcut_note.is_empty(){ui.colored_label(p.danger,&self.shortcut_note);}
                else if self.prefs.enabled&&!self.recorder.active()&&!binding.conflicts(talk){
                    let where_to=if binding.ordinary_click(){"in another app"}else{"here"};
                    ui.label(bold(format!("Hold {} {where_to} to practise privately",binding.label()),14.).color(p.accent));
                    hint(ui,p,"Only you hear sounds on this tab. Close the soundboard to play to voice.");
                }
            });
            ui.add_space(5.);
            group(ui,p,|ui|{
                if cfg!(target_os = "windows") {
                    switch(ui,p,&mut self.prefs.game_focus,"Give the wheel focus in games");
                    hint(ui,p,"In borderless fullscreen, hold to aim the wheel and release to return to the game. Turn off if the game minimises.");
                }
                ui.horizontal(|ui|{
                    ui.label(bold("Wheel size",15.));
                    ui.visuals_mut().widgets.inactive.bg_fill=p.line;
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|{
                        ui.spacing_mut().slider_width=(ui.available_width()-88.).clamp(80.,248.);
                        ui.add(eg::Slider::new(&mut self.prefs.size,65..=130).suffix("%"));
                    });
                });
                switch(ui,p,&mut self.prefs.numbers,"Use number keys on the wheel");
                if self.prefs.numbers{
                    hint(ui,p,"Hold the shortcut and press 1–8 to choose a slot. In a folder, 8 goes back and 7 turns the page when shown. Release to play. Press 0 to stop.");
                }
            });
            ui.add_space(5.);
            w::caption(ui,p,"How to play");
            hint(ui,p,"Hold the shortcut, point at a sound and release. Pause over a folder to open it. Return to the centre to cancel.");
            let ready=self.ready_slots();
            ui.label(R::new(format!("{ready} of {COUNT} slots ready   ·   Saved for this server")).size(13.).color(p.muted));
        });
    }
    fn practice_footer(&mut self, ui: &mut eg::Ui, p: Palette, scope: &Scope<'_>) {
        ui.horizontal(|ui| {
            if self.playing() {
                if w::tool(ui, p, i::SQUARE_STOP, "Stop playback", true).clicked() {
                    self.stop(scope.call);
                }
            } else {
                ui.label(w::glyph(i::HEADPHONES, 17., p.link));
            }
            let label = match self.playback {
                Some((_, _, _, false)) => "Playing to voice",
                Some(_) => "Private preview",
                None => "Private practice",
            };
            ui.label(bold(label, 14.));
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                ui.spacing_mut().slider_width = 90.;
                ui.add(eg::Slider::new(&mut self.prefs.level, 0..=100).suffix("%"))
                    .on_hover_text("Wheel volume");
                ui.label(w::glyph(i::VOLUME_2, 17., p.muted));
            });
        });
    }
    fn library_footer(&mut self, ui: &mut eg::Ui, p: Palette, scope: &Scope<'_>) {
        let width = ui.available_width();
        let compact = width < 570.;
        let shares = scope.allowed && scope.call.is_some_and(|c| !c.audio.silent());
        ui.horizontal(|ui| {
            let left = (width - if compact { 194. } else { 273. }).max(108.);
            ui.allocate_ui_with_layout(
                eg::vec2(left, 34.),
                eg::Layout::left_to_right(eg::Align::Center),
                |ui| {
                    if let Some((id, at, duration, private)) = self.playback {
                        let name = self.list.get(id).map_or("Sound", |clip| &clip.name);
                        let label = format!(
                            "{}   {:.1}s   ·   {name}",
                            if private { "Preview" } else { "Playing" },
                            (duration - at.elapsed().as_secs_f32()).max(0.)
                        );
                        if w::tool(ui, p, i::SQUARE_STOP, "Stop playback", true).clicked() {
                            self.stop(scope.call);
                        }
                        ui.add(eg::Label::new(bold(&label, 14.).color(p.accent)).truncate())
                            .on_hover_text(label);
                        ui.ctx().request_repaint_after(Duration::from_millis(80));
                    } else if !self.hint.is_empty() {
                        ui.add(eg::Label::new(bold(&self.hint, 14.).color(p.secondary)).truncate())
                            .on_hover_text(&self.hint);
                    } else if let Some(id) = self.selected {
                        let slot = self.position(id);
                        let label = if slot.is_some() {
                            "Move on wheel"
                        } else if compact {
                            "Add to wheel"
                        } else {
                            "Place on wheel"
                        };
                        if w::labeled(ui, p, i::PIN, label, false, 144., 32.).clicked() {
                            self.tab = Tab::Wheel;
                            self.folders.reset();
                            self.assigning = true;
                        }
                        if let Some(n) = slot {
                            if w::tool(ui, p, i::PIN_OFF, "Remove from wheel", false).clicked() {
                                self.place(n, None);
                            }
                        }
                    } else if shares {
                        ui.label(w::glyph(i::HEADPHONES, 17., p.secondary));
                        ui.label(R::new("Private preview").color(p.secondary).size(14.));
                    } else {
                        ui.add(
                            eg::Label::new(
                                R::new(if scope.allowed {
                                    "Unmute to play to the call"
                                } else {
                                    "Join voice to share sounds"
                                })
                                .size(13.)
                                .color(p.secondary),
                            )
                            .truncate(),
                        );
                    }
                },
            );
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                ui.spacing_mut().slider_width = if compact { 80. } else { 96. };
                ui.add(eg::Slider::new(&mut self.prefs.level, 0..=100).suffix("%"))
                    .on_hover_text("Your playback volume for previews and sounds sent to voice");
                if !compact {
                    ui.label(R::new("Playback").size(13.).color(p.secondary));
                }
                ui.label(w::glyph(i::VOLUME_2, 17., p.muted));
            });
        });
    }
    fn footer(&mut self, ui: &mut eg::Ui, p: Palette, scope: &Scope<'_>) {
        if self.tab == Tab::Library {
            self.library_footer(ui, p, scope);
            return;
        }
        if self.tab == Tab::Game {
            self.practice_footer(ui, p, scope);
            return;
        }
        let call = scope.call;
        let allowed = scope.allowed;
        let output = scope.output;
        let width = ui.available_width();
        let ready = self.selected.filter(|id| self.audio(*id).is_some());
        let selected = self.selected.and_then(|id| self.list.get(id));
        let message = if self.assigning {
            format!(
                "Choose a slot for {}",
                self.folders
                    .pin
                    .as_deref()
                    .map(folders::leaf)
                    .or_else(|| selected.map(|c| c.name.as_str()))
                    .unwrap_or("this sound")
            )
        } else if let Some((id, t, len, private)) = self.playback {
            let name = self.list.get(id).map_or("Sound", |c| c.name.as_str());
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            format!(
                "{}   ·   {}   {:.1}s",
                if private { "Private" } else { "Playing" },
                name,
                (len - t.elapsed().as_secs_f32()).max(0.)
            )
        } else if !self.hint.is_empty() {
            self.hint.clone()
        } else if let Some(Sample::Failed(msg)) = self.selected.and_then(|id| self.sample(id)) {
            msg.message().into()
        } else if let Some(clip) = selected {
            clip.name.clone()
        } else if let Some(folder) = self.folders.page.caption(self) {
            format!("{folder}  ·  8 to go back")
        } else if !allowed {
            "Join voice to share sounds".into()
        } else {
            "Choose a sound or press 1–8.".into()
        };
        ui.horizontal(|ui| {
            let limit = ((width - if width > 600. { 290. } else { 205. }) / 8.).max(13.) as usize;
            ui.label(
                bold(preview(&message, limit), 14.).color(if self.assigning {
                    p.accent
                } else {
                    p.secondary
                }),
            )
            .on_hover_text(message);
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                ui.spacing_mut().slider_width = 88.;
                ui.add(eg::Slider::new(&mut self.prefs.level, 0..=100).suffix("%"))
                    .on_hover_text("Your playback volume for previews and sounds sent to voice.");
                if width > 600. {
                    ui.label(R::new("Playback").size(13.).color(p.secondary));
                }
                ui.label(w::glyph(i::VOLUME_2, 17., p.muted));
            });
        });
        ui.add_space(4.);
        let compact = width < 566.;
        ui.horizontal(|ui| {
            if self.assigning {
                if w::hand(ui.button("Cancel")).clicked() {
                    self.assigning = false;
                    self.folders.reset();
                }
            } else if let Some(id) = self.selected {
                let slot = self.position(id);
                let label = if slot.is_some() {
                    "Move"
                } else if compact {
                    "Place"
                } else {
                    "Place on wheel"
                };
                if w::labeled(
                    ui,
                    p,
                    i::PIN,
                    label,
                    false,
                    if label.len() > 8 { 143. } else { 81. },
                    34.,
                )
                .clicked()
                {
                    self.tab = Tab::Wheel;
                    self.folders.reset();
                    self.assigning = true;
                }
                if let Some(n) = slot {
                    if w::tool(ui, p, i::PIN_OFF, "Remove from wheel", false).clicked() {
                        self.place(n, None);
                    }
                }
                if w::tool(ui, p, i::PENCIL, "Edit sound", false).clicked() {
                    self.edit_sound(id, scope, ui.ctx());
                }
            } else {
                ui.colored_label(
                    p.muted,
                    if compact {
                        "My wheel"
                    } else {
                        "Your wheel   ·   8 slots"
                    },
                );
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                let can_share =
                    allowed && ready.is_some() && call.is_some_and(|c| !c.audio.silent());
                if self.tab == Tab::Wheel {
                    let play = ui
                        .add_enabled_ui(can_share, |ui| {
                            w::labeled(
                                ui,
                                p,
                                i::RADIO,
                                if compact { "Play" } else { "Play to voice" },
                                can_share,
                                if compact { 102. } else { 141. },
                                36.,
                            )
                        })
                        .inner;
                    if play
                        .on_disabled_hover_text(
                            "Select a sound and unmute in a voice channel that allows soundboards.",
                        )
                        .clicked()
                    {
                        if let Some(id) = ready {
                            match self.play(id, call, output, false) {
                                Ok(()) => self.fold_wheel(ui.ctx()),
                                Err(e) => self.hint = e,
                            }
                        }
                    }
                    let preview = ui
                        .add_enabled_ui(ready.is_some(), |ui| {
                            if width < 416. {
                                w::tool(ui, p, i::HEADPHONES, "Private preview", false)
                            } else {
                                w::labeled(
                                    ui,
                                    p,
                                    i::HEADPHONES,
                                    if compact {
                                        "Preview"
                                    } else {
                                        "Private preview"
                                    },
                                    false,
                                    if compact { 104. } else { 157. },
                                    36.,
                                )
                                .on_hover_text("Listen privately on this device")
                            }
                        })
                        .inner;
                    if preview.clicked() {
                        if let Some(id) = ready {
                            if let Err(e) = self.play(id, call, output, true) {
                                self.hint = e
                            }
                        }
                    }
                }
                if self.playback.is_some()
                    && w::tool(ui, p, i::SQUARE_STOP, "Stop playback", false).clicked()
                {
                    self.stop(call)
                }
            });
        });
    }
}
impl App {
    pub fn show_board(&mut self, ctx: &eg::Context, p: Palette) {
        let allowed = self.board_ready();
        let talk = self
            .devices
            .global_key
            .filter(|_| self.devices.global_talk());
        let scope = Scope {
            host: &self.host,
            token: &self.token,
            output: &self.devices.devices.output,
            mic: (!self.nav.other_voice
                && !self.devices.open
                && !self
                    .call
                    .as_ref()
                    .is_some_and(|c| c.audio.deaf.load(Relaxed)))
            .then_some(&self.devices.devices),
            call: self.call.as_ref(),
            allowed,
            manage: upload::allowed(&self.identity),
        };
        let b = &mut self.board;
        if !self.addons.wheel() {
            if b.open {
                b.close_panel();
            }
            return;
        }
        if !self.addons.open
            && !ctx.egui_wants_keyboard_input()
            && ctx.input(|i| {
                i.modifiers.alt
                    && i.modifiers.shift
                    && !i.modifiers.command
                    && !i.modifiers.ctrl
                    && i.key_pressed(eg::Key::S)
            })
        {
            if b.open {
                b.close_panel()
            } else {
                b.open_list()
            }
        }
        if !b.open {
            return;
        }
        if !scope.manage && b.tab == Tab::Add && !b.editor.personal() {
            b.stop(scope.call);
            b.open_list();
            b.hint = "You need Manage Soundboard permission to upload.".into();
        }
        let controls = |prefs: &Settings| {
            (
                prefs.enabled,
                prefs.size,
                prefs.level,
                prefs.numbers,
                prefs.game_focus,
                prefs.shortcut.clone(),
            )
        };
        let before = controls(&b.prefs);
        b.wheel_bounds = None;
        let id = eg::Id::new(("soundboard", self.session_id));
        let response =
            w::dialog::modal(ctx, id, p).show(ctx, |ui| b.show_panel(ui, p, &scope, talk));
        if response.should_close() {
            if b.recording() {
                b.cancel_recording();
            } else if b.tab == Tab::Triggers && b.triggers.back() {
                b.prepared = false;
            } else if b.assigning {
                b.assigning = false;
                b.folders.reset();
            } else if b.tab == Tab::Library && b.library_back() {
                b.prepared = false;
            } else if b.tab == Tab::Wheel && b.folders.page.nested() {
                b.wheel_navigate(&Item::Back);
            } else if b.tab == Tab::Add {
                if !b.busy() {
                    b.back_from_editor(&scope);
                }
            } else {
                b.open = false;
            }
        }
        b.end_inactive_tasks();
        if controls(&b.prefs) != before {
            b.dirty = true;
        }
    }
}

impl Board {
    fn close_panel(&mut self) {
        self.open = false;
        self.end_inactive_tasks();
    }

    fn end_inactive_tasks(&mut self) {
        if !self.open || self.tab != Tab::Game {
            self.recorder = Default::default();
        }
        if !self.open || self.tab != Tab::Add {
            self.cancel_editor_recording();
        }
        if !self.open || self.tab != Tab::Triggers {
            self.triggers.close();
        }
    }
}
