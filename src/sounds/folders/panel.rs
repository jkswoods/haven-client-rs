//! Folder controls stay in the library so playback and management don't
//! compete for space. Moving sounds needs no server permissions.
use super::*;
use crate::{chat::preview, widgets::EditMenu as _};

pub(super) enum Organizer {
    Create {
        name: String,
        error: Option<&'static str>,
        focus: bool,
        sound: Option<usize>,
    },
    Move {
        id: usize,
        query: String,
    },
    Collect {
        query: String,
        selected: BTreeSet<String>,
    },
}
impl Organizer {
    fn create(sound: Option<usize>) -> Self {
        Self::Create {
            name: String::new(),
            error: None,
            focus: true,
            sound,
        }
    }
    fn collect() -> Self {
        Self::Collect {
            query: String::new(),
            selected: BTreeSet::new(),
        }
    }
}
fn label(path: &str) -> String {
    if path.is_empty() {
        "Server sounds".into()
    } else {
        path.replace(SEP, "  ›  ")
    }
}
fn one_line(ui: &mut eg::Ui, text: &str, ink: C) {
    ui.add(eg::Label::new(bold(text, 14.).color(ink)).truncate())
        .on_hover_text(text);
}

impl Board {
    fn organize(&mut self, dialog: Organizer) {
        self.deselect();
        self.assigning = false;
        self.folders.reset();
        self.folders.dialog = Some(dialog);
        self.visible_sounds(vec![]);
    }
    pub(in crate::sounds) fn move_sound(&mut self, id: usize) {
        self.organize(Organizer::Move {
            id,
            query: String::new(),
        });
    }
    pub(in crate::sounds) fn library_back(&mut self) -> bool {
        if self.folders.cancel() {
            return true;
        }
        if !self.query.is_empty() {
            self.query.clear();
            self.deselect();
        } else if !self.folders.path.is_empty() {
            self.browse(parent(&self.folders.path).into());
        } else {
            return false;
        }
        true
    }
    pub(in crate::sounds) fn row_name(&self, id: usize) -> String {
        let entry = &self.folders.tree.labels[id];
        if self.query.trim().is_empty() || entry.folder.is_empty() {
            entry.title.clone()
        } else {
            format!("{}  ·  {}", entry.title, label(&entry.folder))
        }
    }

    pub(in crate::sounds) fn library_rows(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        height: f32,
        target: Option<&str>,
    ) -> Option<Arc<[Item]>> {
        if self.loading.is_some() {
            ui.spinner();
            return None;
        }
        self.ensure_folders();
        let full = self.tab == Tab::Library;
        if full && self.folders.organizing() {
            self.folder_form(ui, p, height);
            return None;
        }
        let width = ui.available_width();
        let mut new = false;
        let response = ui
            .horizontal(|ui| {
                let reserve = if full {
                    121. + ui.spacing().item_spacing.x
                } else {
                    0.
                };
                let r = w::dialog::search(
                    ui,
                    p,
                    &mut self.query,
                    width - reserve,
                    "Find a sound or folder",
                );
                if full {
                    new = w::labeled(ui, p, i::FOLDER_PLUS, "New folder", false, 121., 34.)
                        .on_hover_text("Create a folder on this device")
                        .clicked();
                }
                r
            })
            .inner;
        if new {
            self.organize(Organizer::create(None));
            return None;
        }
        let path = self.folders.path.clone();
        let filtering = !self.query.trim().is_empty();
        let rows = self.folders.rows(&self.query);
        if full
            && response.changed()
            && self
                .selected
                .is_some_and(|id| !rows.contains(&Item::Sound(id)))
        {
            self.deselect();
        }
        if response.lost_focus() && ui.input(|i| i.key_pressed(eg::Key::Enter)) {
            match rows.first() {
                Some(Item::Folder(folder)) => {
                    self.browse(folder.clone());
                    return None;
                }
                Some(Item::Sound(id)) => self.select(*id),
                _ => {}
            }
        }
        let inside = !path.is_empty() && !filtering;
        let removable = inside && rows.is_empty() && self.prefs.folders.created.contains(&path);
        let mut back = false;
        let mut add = false;
        let mut delete = false;
        let title = if filtering {
            format!("Results  ·  {}", rows.len())
        } else if inside {
            leaf(&path).into()
        } else {
            format!("Server sounds  ·  {}", self.list.len())
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            if inside {
                back = w::tool(ui, p, i::ARROW_LEFT, "Back to parent folder", false).clicked();
            }
            let actions = if inside && full {
                (if width > 530. { 120. } else { 34. }) + if removable { 34. } else { 0. }
            } else {
                0.
            };
            let voice_space = if !full {
                0.
            } else if width < 405. {
                30.
            } else {
                154.
            };
            let available = (ui.available_width() - actions - voice_space - 6.).max(42.);
            ui.allocate_ui_with_layout(
                eg::vec2(available, 30.),
                eg::Layout::left_to_right(eg::Align::Center),
                |ui| {
                    ui.add(
                        eg::Label::new(bold(&title, 13.).color(if inside {
                            p.text
                        } else {
                            p.secondary
                        }))
                        .truncate(),
                    )
                    .on_hover_text(if inside {
                        label(&path)
                    } else {
                        title.clone()
                    });
                },
            );
            if inside && full {
                if removable {
                    delete =
                        w::tool(ui, p, i::TRASH_2, "Remove this empty folder", false).clicked();
                }
                add = if width > 530. {
                    w::labeled(ui, p, i::PLUS, "Add sounds", false, 116., 29.)
                } else {
                    w::tool(ui, p, i::CIRCLE_PLUS, "Add sounds to this folder", false)
                }
                .clicked();
            }
            if full {
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    let (audience, icon, color) = if let Some(call) = target {
                        (format!("Play to {}", preview(call, 15)), i::RADIO, p.accent)
                    } else {
                        ("Play privately".into(), i::HEADPHONES, p.secondary)
                    };
                    ui.label(w::glyph(icon, 15., color))
                        .on_hover_text(&audience);
                    if width >= 405. {
                        ui.add(eg::Label::new(R::new(&audience).size(13.).color(color)).truncate())
                            .on_hover_text(audience);
                    }
                });
            }
        });
        if back {
            self.library_back();
            return None;
        }
        if delete {
            self.remove_empty(&path);
            return None;
        }
        if add {
            self.organize(Organizer::collect());
            return None;
        }
        if rows.is_empty() {
            ui.add_space(14.);
            ui.vertical_centered(|ui| {
                if filtering {
                    ui.colored_label(p.muted, "No matching sounds or folders.");
                } else if inside {
                    ui.label(w::glyph(i::FOLDER_OPEN, 30., p.accent));
                    ui.label(bold("This folder is empty", 15.));
                    if full
                        && w::labeled(ui, p, i::MUSIC_2, "Move sounds here", true, 168., 32.)
                            .clicked()
                    {
                        self.organize(Organizer::collect());
                    }
                } else if self.list.is_empty() && self.hint.is_empty() {
                    ui.colored_label(p.muted, "No sounds on this server.");
                }
            });
            self.visible_sounds(vec![]);
            return None;
        }
        Some(rows)
    }

    pub(in crate::sounds) fn library_location(&self) -> (&str, bool) {
        (&self.folders.path, !self.query.trim().is_empty())
    }

    pub(in crate::sounds) fn folder_row(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        path: &str,
        rect: eg::Rect,
        full: bool,
    ) -> bool {
        let mut row = rect;
        if full {
            row.max.x -= 35.
        }
        let response =
            w::hand(ui.interact(row, ui.id().with(("folder", path)), eg::Sense::click()));
        let folder = label(path);
        let count = self.folders.tree.dirs.get(path).map_or(0, |dir| dir.count);
        let slot = self.folder_position(path);
        let ink = slot.map_or(p.accent, |n| radial::colour(n, p.card));
        let title = if self.query.trim().is_empty() {
            leaf(path)
        } else {
            &folder
        };
        response.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, true, title));
        let draw = ui.painter();
        let hot = crate::motion::toggle(
            ui.ctx(),
            response.id.with("hover"),
            response.hovered() || response.has_focus(),
            crate::motion::HOVER,
        );
        draw.rect_filled(rect, 8, p.card.lerp_to_gamma(p.hover, hot));
        draw.rect_stroke(
            rect,
            8,
            eg::Stroke::new(1_f32, p.line.lerp_to_gamma(p.accent, hot)),
            eg::StrokeKind::Inside,
        );
        let stacked = full && rect.width() < 325.;
        let at = row.left_center() + eg::vec2(if stacked { 16. } else { 19. }, 0.);
        w::icon(draw, at, i::FOLDER_OPEN, 18., ink);
        let tally = match count {
            _ if !full && row.width() < 300. => count.to_string(),
            1 => "1 sound".into(),
            _ => format!("{count} sounds"),
        };
        let text_left = at.x + if stacked { 15. } else { 19. };
        let (right, dy) = if stacked {
            draw.text(
                eg::pos2(text_left, row.center().y + 8.5),
                eg::Align2::LEFT_CENTER,
                tally,
                eg::FontId::proportional(11.),
                p.muted,
            );
            (row.right(), -8.)
        } else {
            w::icon(
                draw,
                row.right_center() - eg::vec2(15., 0.),
                i::CHEVRON_RIGHT,
                16.,
                p.secondary,
            );
            let count = draw.text(
                row.right_center() - eg::vec2(32., 0.),
                eg::Align2::RIGHT_CENTER,
                tally,
                eg::FontId::proportional(12.),
                p.muted,
            );
            (count.left() - 9., 0.)
        };
        let mut text = eg::text::LayoutJob::simple_singleline(
            title.into(),
            eg::FontId::new(
                if stacked { 13. } else { 14. },
                eg::FontFamily::Name("Semibold".into()),
            ),
            p.text,
        );
        text.wrap.max_width = (right - text_left).max(12.);
        text.wrap.max_rows = 1;
        text.wrap.overflow_character = Some('…');
        let line = draw.layout_job(text);
        draw.galley(
            eg::pos2(text_left, row.center().y + dy - line.size().y / 2.),
            line,
            p.text,
        );
        let mut open = response.clicked();
        let mut assign = false;
        let mut remove = false;
        let mut collect = false;
        let mut delete = false;
        if full {
            let mut buttons = ui.new_child(
                eg::UiBuilder::new()
                    .id_salt(("pin", path))
                    .max_rect(eg::Rect::from_min_max(row.right_top(), rect.right_bottom()))
                    .layout(eg::Layout::right_to_left(eg::Align::Center)),
            );
            if let Some(n) = slot {
                remove = w::tool(
                    &mut buttons,
                    p,
                    i::PIN_OFF,
                    &format!("Remove folder from wheel slot {}", n + 1),
                    true,
                )
                .clicked();
            } else {
                assign = w::tool(&mut buttons, p, i::PIN, "Pin folder to wheel", false).clicked();
            }
            response.context_menu(|ui| {
                open |= w::hand(ui.button("Open folder")).clicked();
                collect = w::hand(ui.button("Add sounds")).clicked();
                assign |= w::hand(ui.button(if slot.is_some() {
                    "Move on wheel"
                } else {
                    "Pin to wheel"
                }))
                .clicked();
                if slot.is_some() {
                    remove |= w::hand(ui.button("Remove from wheel")).clicked();
                }
                if self.folders.tree.entries(path).is_empty()
                    && self.prefs.folders.created.contains(path)
                {
                    delete = w::hand(ui.button("Remove empty folder")).clicked();
                }
                if open || collect || assign || remove || delete {
                    ui.close()
                }
            });
        }
        response.on_hover_text(folder);
        if assign {
            self.pin_folder(path.to_owned())
        } else if let Some(n) = slot.filter(|_| remove) {
            self.place(n, None)
        } else if delete {
            self.remove_empty(path)
        } else if open || collect {
            self.browse(path.to_owned());
            if collect {
                self.organize(Organizer::collect());
            }
        } else {
            return false;
        }
        true
    }
    fn folder_form(&mut self, ui: &mut eg::Ui, p: Palette, height: f32) {
        let Some(mut dialog) = self.folders.dialog.take() else {
            return;
        };
        let location = self.folders.path.clone();
        let width = ui.available_width();
        let heading = match &dialog {
            Organizer::Create { .. } => format!("New folder in {}", label(&location)),
            Organizer::Move { id, .. } => format!("Move “{}” to…", self.sound_title(*id)),
            Organizer::Collect { .. } => format!("Add sounds to {}", label(&location)),
        };
        let mut cancel = false;
        ui.horizontal(|ui| {
            cancel = w::tool(ui, p, i::ARROW_LEFT, "Cancel", false).clicked();
            one_line(ui, &heading, p.text);
        });
        if cancel {
            return;
        }
        match &mut dialog {
            Organizer::Create {
                name,
                error,
                focus,
                sound,
            } => {
                let field = ui.edit(
                    eg::TextEdit::singleline(name)
                        .id_salt("folder-name")
                        .hint_text("Folder name")
                        .char_limit(MAX_PATH)
                        .margin(9)
                        .desired_width(width - 18.),
                );
                if std::mem::take(focus) {
                    field.request_focus()
                }
                if field.changed() {
                    *error = None
                }
                ui.label(R::new("Use “ - ” to nest folders, like Games - Reactions. Folders and moves are private to this device.").color(p.secondary).size(13.));
                if let Some(msg) = &error {
                    ui.colored_label(p.danger, *msg);
                }
                let mut submit = field.lost_focus() && ui.input(|i| i.key_pressed(eg::Key::Enter));
                ui.horizontal(|ui| {
                    submit |=
                        w::labeled(ui, p, i::CHECK, "Create folder", true, 144., 34.).clicked();
                    cancel = w::hand(ui.button("Cancel")).clicked();
                });
                if submit {
                    match self.create_folder(name) {
                        Ok(path) => {
                            if let Some(id) = sound {
                                self.move_clips(
                                    &BTreeSet::from([self.list[*id].path.clone()]),
                                    &path,
                                );
                            } else {
                                self.browse(path)
                            }
                            return;
                        }
                        Err(reason) => {
                            *error = Some(reason);
                            *focus = true
                        }
                    }
                }
            }
            Organizer::Collect { query, selected } => {
                w::dialog::search(ui, p, query, width, "Search all sounds");
                let query = query.trim().to_lowercase();
                let choices = self
                    .folders
                    .tree
                    .labels
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| l.folder != location && l.searchable.contains(&query))
                    .collect::<Vec<_>>();
                eg::ScrollArea::vertical()
                    .id_salt("choose-sounds")
                    .max_height((height - 142.).max(66.))
                    .auto_shrink([false, false])
                    .show_rows(ui, 30., choices.len(), |ui, range| {
                        if choices.is_empty() {
                            ui.colored_label(
                                p.muted,
                                if query.is_empty() {
                                    "No other sounds to move."
                                } else {
                                    "No matches."
                                },
                            );
                        }
                        for n in range {
                            let (id, entry) = choices[n];
                            let key = &self.list[id].path;
                            let name = if entry.folder.is_empty() {
                                entry.title.clone()
                            } else {
                                format!("{}  ·  {}", entry.title, label(&entry.folder))
                            };
                            let checked = selected.contains(key);
                            if w::hand(ui.add_sized(
                                [ui.available_width() - 10., 30.],
                                eg::Button::selectable(checked, &name).truncate(),
                            ))
                            .on_hover_text(&name)
                            .clicked()
                            {
                                if checked {
                                    selected.remove(key);
                                } else {
                                    selected.insert(key.clone());
                                }
                            }
                        }
                    });
                let mut submit = false;
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!selected.is_empty(), |ui| {
                        submit = w::labeled(
                            ui,
                            p,
                            i::CHECK,
                            &format!("Move here ({})", selected.len()),
                            true,
                            162.,
                            34.,
                        )
                        .clicked();
                    });
                    cancel = w::hand(ui.button("Cancel")).clicked();
                });
                if submit {
                    self.move_clips(selected, &location);
                    return;
                }
            }
            Organizer::Move { id, query } => {
                let mut new = false;
                ui.horizontal(|ui| {
                    w::dialog::search(
                        ui,
                        p,
                        query,
                        width - 121. - ui.spacing().item_spacing.x,
                        "Find a folder",
                    );
                    new =
                        w::labeled(ui, p, i::FOLDER_PLUS, "New folder", false, 121., 34.).clicked();
                });
                if new {
                    self.organize(Organizer::create(Some(*id)));
                    return;
                }
                let current = &self.folders.tree.labels[*id].folder;
                let filter = query.trim().to_lowercase();
                let choices = self
                    .folders
                    .tree
                    .dirs
                    .keys()
                    .filter(|path| {
                        filter.is_empty() || label(path).to_lowercase().contains(&filter)
                    })
                    .collect::<Vec<_>>();
                let mut target = None;
                eg::ScrollArea::vertical()
                    .id_salt("move-sound")
                    .max_height((height - 142.).max(66.))
                    .auto_shrink([false, false])
                    .show_rows(ui, 30., choices.len(), |ui, range| {
                        for n in range {
                            let folder = choices[n];
                            let name = label(folder);
                            if w::hand(ui.add_sized(
                                [ui.available_width() - 10., 30.],
                                eg::Button::selectable(current == folder, &name).truncate(),
                            ))
                            .on_hover_text(&name)
                            .clicked()
                            {
                                target = Some(folder.clone());
                            }
                        }
                    });
                let clip = &self.list[*id];
                let key = clip.path.clone();
                let mut restore = false;
                ui.horizontal(|ui| {
                    cancel = w::hand(ui.button("Cancel")).clicked();
                    if self.prefs.folders.moves.contains_key(&key) {
                        restore = w::hand(ui.button("Use original folder"))
                            .on_hover_text(label(&split(&clip.name).0))
                            .clicked();
                    }
                });
                if restore {
                    self.prefs.folders.moves.remove(&key);
                    self.index_folders();
                    self.changed();
                    self.browse(self.folders.tree.labels[*id].folder.clone());
                    return;
                }
                if let Some(path) = target {
                    self.move_clips(&BTreeSet::from([key]), &path);
                    return;
                }
            }
        }
        if !cancel {
            self.folders.dialog = Some(dialog)
        }
    }
}
