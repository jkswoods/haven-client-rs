use super::{editor::Scope, *};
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
        let target = scope
            .call
            .filter(|c| scope.allowed && c.joined() && !c.audio.silent())
            .map(|c| c.name.as_str());
        let to_voice = target.is_some();
        let Some(items) = self.library_rows(ui, p, height, target) else {
            return;
        };
        // Leave a whole number of rows visible at rest. When scrolling we
        // still clip at the list boundary so controls below remain clear.
        let row_height = if full { 42. } else { 38. };
        let gap = ui.spacing().item_spacing.y;
        let space = height - 80.;
        let rows = ((space + gap) / (row_height + gap)).floor().max(1.);
        eg::ScrollArea::vertical()
            .id_salt(("sounds", full, self.library_location()))
            .auto_shrink([false, false])
            .max_height(rows * (row_height + gap) - gap)
            .show_rows(ui, row_height, items.len(), |ui, range| {
                for index in range {
                    let id = match &items[index] {
                        Item::Sound(id) => *id,
                        Item::Folder(path) => {
                            if self.folder_row(ui, p, path, row_height, full) {
                                break;
                            }
                            continue;
                        }
                        _ => continue,
                    };
                    if full {
                        visible.push(id);
                    }
                    let clip = &self.list[id];
                    let number = self.position(id);
                    let (rect, _) = ui.allocate_exact_size(
                        eg::vec2(ui.available_width() - 6., if full { 42. } else { 38. }),
                        eg::Sense::hover(),
                    );
                    let queued = self.queued(id);
                    let playing = self.playback.filter(|(k, _, _, _)| *k == id);
                    let failure = match self.sample(id) {
                        Some(Sample::Failed(e)) => Some(*e),
                        _ => None,
                    };
                    let wide = rect.width() > 526.;
                    let edit_width = if wide { 72. } else { 30. };
                    let actions = if full {
                        120. + edit_width + if to_voice { 36. } else { 0. }
                    } else {
                        0.
                    };
                    let mut row = rect;
                    row.max.x -= actions;
                    let response = ui.interact(
                        row,
                        ui.id().with(("select", &clip.path)),
                        eg::Sense::click(),
                    );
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
                    if full && row.width() > 349. {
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
                    let edit = self.prefs.edits.get(&clip.path);
                    let (caption, ink) = match self.sample(id) {
                        Some(Sample::Ready(_)) if edit.is_some() => {
                            let e = edit.unwrap();
                            (
                                format!("{:.1}s", (e.end_ms - e.start_ms) as f32 * 0.001),
                                p.accent,
                            )
                        }
                        Some(Sample::Ready(a)) => (
                            if a.clipped {
                                "30s+".into()
                            } else {
                                format!("{:.1}s", a.duration())
                            },
                            p.muted,
                        ),
                        Some(Sample::Loading(_)) => ("…".into(), p.muted),
                        _ => (String::new(), p.muted),
                    };
                    let caption = if row.width() < 165. {
                        String::new()
                    } else {
                        caption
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
                        self.row_name(id),
                        eg::FontId::proportional(14.),
                        p.text,
                    );
                    text.wrap.max_width = available.max(20.);
                    text.wrap.max_rows = 1;
                    text.wrap.overflow_character = Some('…');
                    let line = draw.layout_job(text);
                    draw.galley(pos - eg::vec2(0., line.size().y / 2.), line, p.text);
                    let tip = if let Some(e) = failure {
                        e.message()
                    } else {
                        &clip.name
                    };
                    let mut relocate = false;
                    if full {
                        response.context_menu(|ui| {
                            if w::hand(ui.button("Move to folder…")).clicked() {
                                relocate = true;
                                ui.close()
                            }
                        });
                    }
                    let select = w::hand(response).on_hover_text(tip).clicked();
                    let mut request = None;
                    let mut edit_requested = false;
                    if full {
                        let mut buttons = ui.new_child(
                            eg::UiBuilder::new()
                                .id_salt(("quick-play", &clip.path))
                                .max_rect(eg::Rect::from_min_max(
                                    row.right_top(),
                                    rect.right_bottom(),
                                ))
                                .layout(eg::Layout::right_to_left(eg::Align::Center)),
                        );
                        buttons.spacing_mut().item_spacing.x = 4.;
                        let stopping =
                            queued || playing.is_some_and(|(_, _, _, private)| private != to_voice);
                        let (glyph, label, tip) = if stopping {
                            (i::SQUARE_STOP, "Stop", "Stop playback")
                        } else if let Some(err) = failure {
                            if err.retryable() {
                                (i::REFRESH_CW, "Retry", err.message())
                            } else {
                                (i::CIRCLE_ALERT, "Info", err.message())
                            }
                        } else if to_voice {
                            (i::PLAY, "Play", "Play to everyone in this call")
                        } else {
                            (i::PLAY, "Play", "Only you will hear this")
                        };
                        let play = w::labeled(
                            &mut buttons,
                            p,
                            glyph,
                            label,
                            stopping || selected && failure.is_none(),
                            78.,
                            31.,
                        )
                        .on_hover_text(tip);
                        if play.clicked() {
                            request = Some(!to_voice)
                        }
                        if to_voice {
                            let previewing = playing.is_some_and(|(_, _, _, private)| private);
                            if w::tool(
                                &mut buttons,
                                p,
                                if previewing {
                                    i::SQUARE_STOP
                                } else {
                                    i::HEADPHONES
                                },
                                if previewing {
                                    "Stop preview"
                                } else {
                                    "Preview privately"
                                },
                                previewing,
                            )
                            .clicked()
                            {
                                request = Some(true);
                            }
                        }
                        edit_requested = if wide {
                            w::labeled(&mut buttons, p, i::PENCIL, "Edit", false, edit_width, 31.)
                                .on_hover_text("Edit sound")
                                .clicked()
                        } else {
                            w::tool(&mut buttons, p, i::PENCIL, "Edit sound", false).clicked()
                        };
                        relocate |=
                            w::tool(&mut buttons, p, i::FOLDER_INPUT, "Move to folder", false)
                                .clicked();
                    }
                    if relocate {
                        self.move_sound(id);
                        visible.clear();
                        break;
                    }
                    if select {
                        self.select(id);
                    }
                    if let Some(private) = request {
                        self.request(id, scope, private);
                    }
                    if edit_requested {
                        self.edit_sound(id, scope, ui.ctx());
                    }
                }
            });
        if full {
            self.visible_sounds(visible);
        }
    }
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
        let width = ui.available_width();
        eg::ScrollArea::vertical().id_salt("game-controls").auto_shrink([false,false]).max_height(height).show(ui,|ui|{
            ui.set_width(width-12.);
            w::dim(p).show(ui,|ui|{
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui|{
                    ui.label(w::glyph(i::MONITOR,19.,p.accent));
                    w::hand(ui.checkbox(&mut self.prefs.enabled,bold("Enable in-game wheel",16.)));
                });
                ui.label(R::new("Use a windowed or borderless game. Exclusive fullscreen can hide the wheel.").color(p.secondary).size(13.));
                if cfg!(target_os="linux"){ui.colored_label(p.muted,"The desktop overlay requires X11.");}
                ui.add_space(5.);
                let binding=&mut self.prefs.shortcut;
                self.recorder.ui(ui,p,binding,talk);
                ui.horizontal_wrapped(|ui|{
                    ui.label("Wheel size");
                    ui.spacing_mut().slider_width=(ui.available_width()-95.).clamp(80.,230.);
                    ui.add(eg::Slider::new(&mut self.prefs.size,65..=130).suffix("%"));
                });
                w::hand(ui.checkbox(&mut self.prefs.numbers,"Enable number keys while holding the shortcut"));
                ui.add_space(3.);
                if !self.shortcut_note.is_empty(){ui.colored_label(p.danger,&self.shortcut_note);}
                else if self.prefs.enabled&&!self.recorder.active()&&!binding.conflicts(talk){
                    let where_to=if binding.ordinary_click(){"in another app"}else{"here"};
                    ui.label(bold(format!("Hold {} {where_to} to practise privately",binding.label()),14.).color(p.accent));
                    ui.label(R::new("While this tab is open only you hear the sound. Close the soundboard to play to voice.").size(13.).color(p.secondary));
                }
            });
            ui.add_space(6.);
            ui.label(bold("How to play",15.));
            ui.label("Hold the shortcut to open the wheel in the centre of your screen. Move to a sound and release to play. Hold over a folder to open it, then move again. Return to the centre to cancel.");
            if self.prefs.numbers{
                ui.label("If your game locks the cursor, hold the shortcut and press 1–8 to choose. Inside a folder, 8 goes back and 7 turns the page when shown. Release to play. Press 0 to stop.");
            }
            ui.add_space(6.);
            let ready=self.ready_slots();
            ui.colored_label(p.muted,format!("{ready} of {COUNT} slots ready   ·   Saved for this server"));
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
                self.folders
                    .pin
                    .as_deref()
                    .map(folders::leaf)
                    .or_else(|| selected.map(|c| c.name.as_str()))
                    .unwrap_or("this sound")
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
            msg.message().into()
        } else if let Some(clip) = selected {
            clip.name.clone()
        } else if let Some(folder) = self.folders.page.caption(self) {
            format!("{folder}  ·  8 to go back")
        } else if !allowed {
            "Join a voice channel to share sounds.".into()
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
                    if self.tab == Tab::Wheel
                        && w::tool(ui, p, i::PENCIL, "Edit sound", false).clicked()
                    {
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
            } else {
                ui.label(w::glyph(i::HEADPHONES, 18., p.link));
                ui.label("Private practice");
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                let can_share =
                    allowed && ready.is_some() && call.is_some_and(|c| !c.audio.silent());
                if !private && self.tab == Tab::Wheel {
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
            b.open = false;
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
                b.open = false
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
                prefs.shortcut.clone(),
            )
        };
        let before = controls(&b.prefs);
        b.wheel_bounds = None;
        let id = eg::Id::new("wheel");
        let response = eg::Modal::new(id)
            .area(eg::Modal::default_area(id).fade_in(!crate::motion::reduced(ctx)))
            .backdrop_color(p.rail.linear_multiply(0.42))
            .frame(w::panel(p))
            .show(ctx, |ui| {
                let width = (ctx.content_rect().width() - 86.).clamp(330., 746.);
                let height = (ctx.content_rect().height() - 252.).clamp(214., 425.);
                let compact = width < 668.;
                let editing = b.editor.editing() && b.tab == Tab::Add;
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.label(w::glyph(i::AUDIO_LINES, 22., p.accent));
                    ui.label(bold(if editing { "Edit sound" } else { "Soundboard" }, 21.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if w::tool(ui, p, i::X, "Close", false).clicked() {
                            b.open = false;
                        }
                        if !editing
                            && w::tool(ui, p, i::REFRESH_CW, "Refresh server sounds", false)
                                .clicked()
                        {
                            b.refresh(&self.host, &self.token)
                        }
                    });
                });
                if !editing {
                    ui.horizontal(|ui| {
                        for (tab, label) in [
                            (Tab::Library, "Sounds"),
                            (Tab::Wheel, if width < 410. { "Wheel" } else { "My wheel" }),
                            (Tab::Game, "In game"),
                            (Tab::Triggers, "Triggers"),
                            (Tab::Add, if width < 410. { "Add" } else { "Add sound" }),
                        ] {
                            if tab == Tab::Add && !scope.manage {
                                continue;
                            }
                            if w::hand(ui.selectable_value(&mut b.tab, tab, label)).changed() {
                                b.assigning = false;
                                b.folders.reset();
                                b.prepared = false;
                            }
                        }
                        ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                            if b.prefs.enabled
                                && matches!(b.tab, Tab::Library | Tab::Wheel)
                                && !compact
                            {
                                w::keycap(ui, p, &b.prefs.shortcut.label());
                                ui.colored_label(p.muted, "In game");
                            }
                        });
                    });
                }
                ui.add_space(6.);
                let height = match b.tab {
                    Tab::Library => height + 44.,
                    Tab::Triggers => b.triggers.height(height + 86.),
                    _ if editing => height + 38.,
                    _ => height,
                };
                ui.allocate_ui(eg::vec2(width, height), |ui| {
                    if b.tab == Tab::Game {
                        b.game_panel(ui, p, height, talk);
                    } else if b.tab == Tab::Triggers {
                        b.trigger_panel(ui, p, height, &scope);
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
                if matches!(b.tab, Tab::Add | Tab::Triggers) || b.folders.organizing() {
                    return;
                }
                ui.add_space(6.);
                ui.separator();
                b.footer(ui, p, &scope);
            });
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
            } else if b.editor.editing() && !b.busy() {
                b.stop(scope.call);
                b.open_list();
            } else {
                b.open = false;
            }
        }
        if !b.open || b.tab != Tab::Game {
            b.recorder = Default::default();
        }
        if !b.open || b.tab != Tab::Add {
            b.cancel_editor_recording();
        }
        if !b.open || b.tab != Tab::Triggers {
            b.triggers.close();
        }
        if controls(&b.prefs) != before {
            b.dirty = true;
        }
    }
}
