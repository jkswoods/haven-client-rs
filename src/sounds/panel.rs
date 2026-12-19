use super::{editor::Scope, platform::Modifier, *};
use crate::chat::preview;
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
    fn library_panel(&mut self, ui: &mut eg::Ui, p: Palette, height: f32, scope: &Scope<'_>) {
        let full = self.tab == Tab::Library;
        let mut visible = vec![];
        ui.set_width(ui.available_width());
        let search = ui.add(
            eg::TextEdit::singleline(&mut self.query)
                .hint_text("Find a sound")
                .margin(9)
                .desired_width(ui.available_width() - 18.),
        );
        let filter = self.query.trim().to_lowercase();
        let ids = self
            .list
            .iter()
            .enumerate()
            .filter(|(_, c)| filter.is_empty() || c.name.to_lowercase().contains(&filter))
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        // Never send a previously selected clip that a new search has hidden.
        if full && search.changed() && self.selected.is_some_and(|id| !ids.contains(&id)) {
            self.deselect();
        }
        let tuning = full && self.selected.is_some() && scope.manage && self.tuning;
        if search.lost_focus() && ui.input(|i| i.key_pressed(eg::Key::Enter)) {
            if let Some(id) = ids.first() {
                self.select(*id)
            }
        }
        ui.add_space(3.);
        ui.horizontal(|ui| {
            w::caption(ui, p, &format!("Server sounds   ·   {}", ids.len()));
            if full {
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    let active = scope.allowed && scope.call.is_some_and(|c| !c.audio.silent());
                    let (label, color) = if active {
                        ("Sharing available", p.accent)
                    } else {
                        ("Preview only", p.muted)
                    };
                    ui.label(R::new(label).size(12.).color(color));
                    ui.label(w::glyph(
                        if active { i::RADIO } else { i::HEADPHONES },
                        14.,
                        color,
                    ));
                });
            }
        });
        if ids.is_empty() && self.loading.is_none() && !filter.is_empty() {
            ui.colored_label(p.muted, "No matching sounds.");
        }
        if self.loading.is_some() {
            ui.spinner();
        }
        // Leave a whole number of rows visible at rest. When scrolling we
        // still clip at the list boundary so controls below remain clear.
        let row_height = if full { 42. } else { 38. };
        let gap = ui.spacing().item_spacing.y;
        let space = height - 74. - if tuning { 42. } else { 0. };
        let rows = ((space + gap) / (row_height + gap)).floor().max(1.);
        eg::ScrollArea::vertical()
            .id_salt(("sounds", full))
            .auto_shrink([false, false])
            .max_height(rows * (row_height + gap) - gap)
            .show_rows(ui, if full { 42. } else { 38. }, ids.len(), |ui, range| {
                for index in range {
                    let id = ids[index];
                    if full {
                        visible.push(id);
                    }
                    let clip = &self.list[id];
                    let number = self.position(id);
                    let (rect, _) = ui.allocate_exact_size(
                        eg::vec2(ui.available_width() - 6., if full { 42. } else { 38. }),
                        eg::Sense::hover(),
                    );
                    let row = rect;
                    let response =
                        ui.interact(row, ui.id().with(("select", id)), eg::Sense::click());
                    let selected = self.selected == Some(id);
                    let tint = number.map_or(p.muted, radial::colour);
                    let draw = ui.painter();
                    if selected || response.hovered() {
                        draw.rect_filled(rect, 8, if selected { p.active } else { p.hover });
                    }
                    let icon = rect.left_center() + eg::vec2(19., 0.);
                    if let Some(n) = number {
                        draw.rect_filled(
                            eg::Rect::from_center_size(icon, eg::Vec2::splat(23.)),
                            6,
                            tint.gamma_multiply(0.15),
                        );
                        draw.text(
                            icon,
                            eg::Align2::CENTER_CENTER,
                            (n + 1).to_string(),
                            eg::FontId::proportional(13.),
                            tint,
                        );
                    } else {
                        w::icon(draw, icon, i::MUSIC_2, 16., p.muted);
                    }
                    let right = row.right_center() - eg::vec2(10., 0.);
                    let mut extra = 0.;
                    if full && row.width() > 360. {
                        extra = 100.;
                        if let Some(clip) = self.audio(id) {
                            radial::waveform(
                                draw,
                                right - eg::vec2(140., 0.),
                                &clip.peaks,
                                82.,
                                17.,
                                if selected { p.accent } else { tint },
                            );
                        }
                    }
                    let (caption, ink) = match self.sample(id) {
                        Some(Sample::Ready(a)) => (format!("{:.1}s", a.duration()), p.muted),
                        Some(Sample::Loading(_)) => ("…".into(), p.muted),
                        Some(Sample::Failed(_)) => ("Retry".into(), p.danger),
                        None => (String::new(), p.muted),
                    };
                    draw.text(
                        right,
                        eg::Align2::RIGHT_CENTER,
                        &caption,
                        eg::FontId::proportional(12.),
                        ink,
                    );
                    let pos = icon + eg::vec2(20., 0.);
                    let available =
                        right.x - pos.x - extra - if caption.is_empty() { 0. } else { 53. };
                    let mut text = eg::text::LayoutJob::simple_singleline(
                        clip.name.clone(),
                        eg::FontId::proportional(14.),
                        p.text,
                    );
                    text.wrap.max_width = available.max(20.);
                    text.wrap.max_rows = 1;
                    text.wrap.overflow_character = Some('…');
                    let line = draw.layout_job(text);
                    draw.galley(pos - eg::vec2(0., line.size().y / 2.), line, p.text);
                    if w::hand(response).on_hover_text(&clip.name).clicked() {
                        self.select(id);
                    }
                }
            });
        if full {
            self.visible_sounds(visible);
            if tuning && self.tuning {
                ui.add_space(3.);
                self.volume_bar(ui, p, scope);
            }
        }
    }
    fn wheel_panel(&mut self, ui: &mut eg::Ui, p: Palette, height: f32) {
        let (rect, r) =
            ui.allocate_exact_size(eg::vec2(ui.available_width(), height), eg::Sense::click());
        let radius = (rect.width().min(rect.height()) * 0.5 - 12.).max(90.);
        let hovered = r
            .hover_pos()
            .and_then(|pos| radial::hit(pos - rect.center(), radius));
        let selected = self.selected.and_then(|id| self.position(id));
        radial::Wheel {
            deck: self,
            live: false,
            hover: hovered,
            selected,
            pointer: None,
            theme: p,
        }
        .paint(ui, rect.center(), radius);
        let hotkey = if ui.ctx().wants_keyboard_input() || ui.input(|i| i.modifiers.any()) {
            None
        } else {
            DIGITS
                .iter()
                .position(|key| ui.input(|i| i.key_pressed(*key)))
        };
        let clicked = if let Some(n) = hovered {
            let label = self
                .slot(n)
                .map(|id| self.list[id].name.as_str())
                .unwrap_or("Empty slot");
            let tip = if self.assigning {
                format!("Place in slot {}", n + 1)
            } else {
                format!("{}   ·   {label}", n + 1)
            };
            if r.clicked_by(eg::PointerButton::Secondary) && self.slot(n).is_some() {
                self.select(self.slot(n).unwrap());
            }
            w::hand(r).on_hover_text(tip).clicked().then_some(n)
        } else {
            None
        };
        if let Some(n) = clicked.or(hotkey) {
            if self.assigning {
                self.place(n, self.selected);
                self.hint = format!("Saved in slot {}.", n + 1);
            } else if let Some(id) = self.slot(n) {
                self.select(id)
            } else {
                self.tab = Tab::Library;
                self.hint = "Select a sound, then choose Place on wheel.".into();
            }
        }
    }
    fn game_panel(&mut self, ui: &mut eg::Ui, p: Palette, height: f32) {
        let width = ui.available_width();
        eg::ScrollArea::vertical().id_salt("game-controls").auto_shrink([false,false]).max_height(height).show(ui,|ui|{
            ui.set_width(width-12.);
            w::dim(p).show(ui,|ui|{
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui|{
                    ui.label(w::glyph(i::MONITOR,19.,p.accent));
                    w::hand(ui.checkbox(&mut self.prefs.enabled,bold("Enable in-game wheel",16.)));
                });
                ui.label(R::new("Reserve the shortcut during voice calls. Use a windowed or borderless game. Exclusive fullscreen can hide the wheel.").color(p.secondary).size(13.));
                if cfg!(target_os="linux"){ui.colored_label(p.muted,"The desktop overlay requires X11.");}
                ui.add_space(5.);
                let binding=&mut self.prefs.shortcut;
                ui.horizontal_wrapped(|ui|{
                    ui.label("Hold");
                    eg::ComboBox::from_id_salt("wheel_mod").width(138.).selected_text(binding.modifier.label()).show_ui(ui,|ui|{
                        for m in [Modifier::Alt,Modifier::Ctrl,Modifier::AltShift,Modifier::Function]{
                            if ui.selectable_value(&mut binding.modifier,m,m.label()).changed(){binding.validate()}
                        }
                    });
                    eg::ComboBox::from_id_salt("wheel_key").width(69.).selected_text(&binding.key).show_ui(ui,|ui|{
                        for key in binding.options(){ui.selectable_value(&mut binding.key,key.clone(),key);}
                    });
                });
                ui.horizontal_wrapped(|ui|{
                    ui.label("Wheel size");
                    ui.spacing_mut().slider_width=(ui.available_width()-95.).clamp(80.,230.);
                    ui.add(eg::Slider::new(&mut self.prefs.size,65..=130).suffix("%"));
                });
                w::hand(ui.checkbox(&mut self.prefs.numbers,"Enable number keys while holding the shortcut"));
                ui.add_space(3.);
                if !self.shortcut_note.is_empty(){ui.colored_label(p.danger,&self.shortcut_note);}
                else if self.prefs.enabled{
                    ui.label(bold(format!("Hold {} here to practise privately",binding.label()),14.).color(p.accent));
                    ui.label(R::new("While this tab is open only you hear the sound. Close the soundboard to play to voice.").size(13.).color(p.secondary));
                }
            });
            ui.add_space(6.);
            ui.label(bold("How to play",15.));
            ui.label("Hold the shortcut and move towards a sound. Release to play, or move back to the starting point to cancel.");
            if self.prefs.numbers{
                ui.label("If your game locks the cursor, hold the shortcut and press 1–8 to choose. Release to play. Press 0 while holding to stop playback.");
            }
            ui.add_space(6.);
            let ready=(0..COUNT).filter_map(|n|self.slot(n)).filter(|&i|self.audio(i).is_some()).count();
            ui.colored_label(p.muted,format!("{ready} of {COUNT} slots ready   ·   Saved for this server"));
        });
    }
    fn footer(&mut self, ui: &mut eg::Ui, p: Palette, scope: &Scope<'_>) {
        let call = scope.call;
        let allowed = scope.allowed;
        let output = scope.output;
        let width = ui.available_width();
        let ready = self.selected.filter(|id| self.audio(*id).is_some());
        let selected = self.selected.and_then(|id| self.list.get(id));
        let message = if self.tab == Tab::Game {
            "Wheel volume".to_owned()
        } else if self.assigning {
            format!(
                "Choose a slot for {}",
                selected.map_or("this sound", |c| &c.name)
            )
        } else if !self.hint.is_empty() {
            self.hint.clone()
        } else if let Some((id, t, len, private)) = self.playback {
            let name = self.list.get(id).map_or("Sound", |c| c.name.as_str());
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            format!(
                "{}   ·   {}   {:.1}s",
                if private { "Private" } else { "Playing" },
                name,
                (len - t.elapsed().as_secs_f32()).max(0.)
            )
        } else if let Some(Sample::Failed(msg)) = self.selected.and_then(|id| self.sample(id)) {
            msg.clone()
        } else if let Some(clip) = selected {
            clip.name.clone()
        } else if !allowed {
            "Join a voice channel to share sounds.".into()
        } else {
            if self.tab == Tab::Library {
                "Choose a sound.".into()
            } else {
                "Choose a sound or press 1–8.".into()
            }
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
                if width > 600. && self.tab != Tab::Game {
                    ui.label(R::new("Playback").size(13.).color(p.secondary));
                }
                ui.label(w::glyph(i::VOLUME_2, 17., p.muted));
            });
        });
        ui.add_space(4.);
        let compact = width < 566.;
        let private = self.tab == Tab::Game;
        ui.horizontal(|ui| {
            if !private {
                if self.assigning {
                    if ui.button("Cancel").clicked() {
                        self.assigning = false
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
                        self.assigning = true;
                    }
                    if let Some(n) = slot {
                        if w::tool(ui, p, i::PIN_OFF, "Remove from wheel", false).clicked() {
                            self.place(n, None);
                        }
                    }
                    if self.tab == Tab::Library
                        && scope.manage
                        && w::tool(
                            ui,
                            p,
                            i::SLIDERS_HORIZONTAL,
                            "Edit this clip’s server volume",
                            self.tuning,
                        )
                        .clicked()
                    {
                        self.tuning = !self.tuning;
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
            } else {
                ui.label(w::glyph(i::HEADPHONES, 18., p.link));
                ui.label("Private practice");
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                let can_share =
                    allowed && ready.is_some() && call.is_some_and(|c| !c.audio.silent());
                if !private {
                    let play = ui
                        .add_enabled_ui(can_share, |ui| {
                            w::labeled(
                                ui,
                                p,
                                i::RADIO,
                                if compact { "To voice" } else { "Play to voice" },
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
                            if let Err(e) = self.play(id, call, output, false) {
                                self.hint = e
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
        let scope = Scope {
            host: &self.host,
            token: &self.token,
            output: &self.devices.devices.output,
            call: self.call.as_ref(),
            allowed,
            manage: upload::allowed(&self.identity),
        };
        let b = &mut self.board;
        if !self.addons.wheel() {
            b.open = false;
            return;
        }
        if !self.addons.open
            && !ctx.wants_keyboard_input()
            && ctx.input(|i| {
                i.modifiers.alt
                    && i.modifiers.shift
                    && !i.modifiers.command
                    && !i.modifiers.ctrl
                    && i.key_pressed(eg::Key::S)
            })
        {
            b.open = !b.open;
        }
        if !b.open {
            return;
        }
        if !scope.manage {
            b.tuning = false;
            if b.tab == Tab::Add {
                b.stop(scope.call);
                b.open_list();
                b.hint = "You need Manage Soundboard permission to upload.".into();
            }
        }
        let before = b.prefs.clone();
        let response = eg::Modal::new("wheel".into())
            .frame(w::panel(p))
            .show(ctx, |ui| {
                let width = (ctx.screen_rect().width() - 86.).clamp(330., 746.);
                let height = (ctx.screen_rect().height() - 252.).clamp(214., 425.);
                let compact = width < 668.;
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.label(w::glyph(i::AUDIO_LINES, 22., p.accent));
                    ui.label(bold("Soundboard", 21.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if w::tool(ui, p, i::X, "Close", false).clicked() {
                            b.open = false;
                        }
                        if w::tool(ui, p, i::REFRESH_CW, "Refresh server sounds", false).clicked() {
                            b.refresh(&self.host, &self.token)
                        }
                    });
                });
                ui.horizontal(|ui| {
                    for (tab, label) in [
                        (Tab::Library, "Sounds"),
                        (Tab::Wheel, "My wheel"),
                        (Tab::Game, "In game"),
                        (Tab::Add, "Add sound"),
                    ] {
                        if tab == Tab::Add && !scope.manage {
                            continue;
                        }
                        if w::hand(ui.selectable_value(&mut b.tab, tab, label)).changed() {
                            b.tuning = false;
                            b.assigning = false;
                        }
                    }
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if b.prefs.enabled && matches!(b.tab, Tab::Library | Tab::Wheel) && !compact
                        {
                            w::keycap(ui, p, &b.prefs.shortcut.label());
                            ui.colored_label(p.muted, "In game");
                        }
                    });
                });
                ui.add_space(6.);
                ui.allocate_ui(eg::vec2(width, height), |ui| {
                    if b.tab == Tab::Game {
                        b.game_panel(ui, p, height);
                    } else if b.tab == Tab::Add {
                        b.add_panel(ui, p, height, &scope);
                    } else if b.tab == Tab::Library {
                        b.library_panel(ui, p, height, &scope);
                    } else if compact {
                        b.wheel_panel(ui, p, height);
                    } else {
                        let left = (width - height - 16.).clamp(230., 305.);
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui_with_layout(
                                eg::vec2(left, height),
                                eg::Layout::top_down(eg::Align::Min),
                                |ui| b.library_panel(ui, p, height, &scope),
                            );
                            ui.allocate_ui_with_layout(
                                eg::vec2(ui.available_width(), height),
                                eg::Layout::top_down(eg::Align::Min),
                                |ui| b.wheel_panel(ui, p, height),
                            );
                        });
                    }
                });
                if b.tab == Tab::Add {
                    return;
                }
                ui.add_space(6.);
                ui.separator();
                b.footer(ui, p, &scope);
            });
        if response.should_close() {
            if b.assigning {
                b.assigning = false
            } else {
                b.open = false
            }
        }
        if b.prefs != before {
            b.dirty = true;
        }
    }
}
