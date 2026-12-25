use super::*;
use crate::widgets::dialog;
use crate::{eg, icons as i, theme::bold, widgets as w};

impl Manager {
    pub fn controls(&mut self, ui: &mut eg::Ui) {
        let mut actions = vec![];
        for (key, proc) in &self.scripts {
            for name in &proc.actions {
                actions.push((key.clone(), name.clone()));
            }
        }
        if !actions.is_empty() && self.room.is_some() && !self.dirty {
            w::hand(
                ui.menu_button("Plugin actions", |ui| {
                    for (key, name) in actions {
                        if w::hand(ui.button(&name))
                            .on_hover_text(key.rsplit(':').next().unwrap_or("Plugin"))
                            .clicked()
                        {
                            self.scripts[&key].send(json!({"scope":self.scope,"action":name}));
                            ui.close();
                        }
                    }
                })
                .response,
            );
        }
    }
    fn card(&mut self, ui: &mut eg::Ui, i: usize) {
        let p = self.palette;
        let item = &self.items[i];
        let key = item.key.clone();
        let theme = item.kind == Kind::Theme;
        let enabled = match item.kind {
            Kind::Theme => self.prefs.theme == item.key || (self.prefs.theme.is_empty() && i == 0),
            Kind::Layout(_) => self.prefs.layout == item.key,
            Kind::Wheel => self.wheel(),
            Kind::Script => self.scripts.contains_key(&key),
        };
        let working = self.loading.contains(&key);
        let mut clicked = false;
        let mut remove = false;
        ui.push_id(&key, |ui| {
            let line = if enabled { p.accent } else { p.line };
            eg::Frame::new()
                .fill(p.card)
                .stroke(eg::Stroke::new(1.0f32, line))
                .corner_radius(p.radius)
                .inner_margin(13)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if theme {
                            let (rect, _) =
                                ui.allocate_exact_size(eg::vec2(84., 52.), eg::Sense::hover());
                            themes::sample(ui.painter(), rect, item.preview);
                        }
                        let width = (ui.available_width() - 113.).max(150.);
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui.label(bold(&item.name, 15.).color(p.text));
                            let site = match item.origin {
                                Origin::Server => "Server",
                                Origin::Local => "Local",
                                Origin::BuiltIn => "Built in",
                            };
                            let typ = match item.kind {
                                Kind::Layout(_) => "Native layout",
                                Kind::Wheel => "Native soundboard",
                                Kind::Theme => "Palette",
                                Kind::Script => "Plugin script",
                            };
                            let by = if item.author.is_empty() {
                                String::new()
                            } else {
                                format!("   ·   {}", item.author)
                            };
                            ui.label(
                                eg::RichText::new(format!("{site}   ·   {typ}{by}"))
                                    .color(p.muted)
                                    .size(12.),
                            );
                            if !item.detail.is_empty() {
                                ui.add(
                                    eg::Label::new(
                                        eg::RichText::new(&item.detail)
                                            .size(13.)
                                            .color(p.secondary),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                        ui.vertical(|ui| {
                            let label = if item.blocked {
                                "Unsupported"
                            } else if working {
                                "Loading…"
                            } else if theme {
                                if enabled {
                                    "Selected"
                                } else {
                                    "Apply"
                                }
                            } else if enabled {
                                "Disable"
                            } else if item.kind == Kind::Script {
                                "Review"
                            } else {
                                "Enable"
                            };
                            clicked = ui
                                .add_enabled(
                                    !working
                                        && !item.blocked
                                        && !self.prefs.safe
                                        && !(theme && enabled && self.loading_theme.is_none()),
                                    eg::Button::new(bold(label, 13.).color(if enabled {
                                        p.accent
                                    } else {
                                        p.text
                                    }))
                                    .min_size(eg::vec2(88., 31.)),
                                )
                                .on_hover_text(&item.file)
                                .clicked();
                            if item.origin == Origin::Local && !enabled {
                                remove = ui.small_button("Uninstall").clicked();
                            }
                        });
                    });
                });
        });
        if remove {
            // Move imported copies into a recoverable disabled folder.
            let dir = catalog::folder(theme);
            let dest = dir.join("disabled");
            let name = format!(
                "{}-{}",
                time::OffsetDateTime::now_utc().unix_timestamp_nanos(),
                item.file
            );
            if fs::create_dir_all(&dest)
                .and_then(|_| fs::rename(dir.join(&item.file), dest.join(name)))
                .is_ok()
            {
                self.items.remove(i);
                self.prefs.data.remove(&key);
                self.prefs.enabled.remove(&key);
                self.save();
            } else {
                self.notice = "Cannot move this file into the disabled folder.".into()
            }
        } else if clicked {
            if !enabled || item.kind == Kind::Wheel {
                self.choose(&key, false)
            } else {
                if matches!(item.kind, Kind::Layout(_)) {
                    self.prefs.layout.clear();
                    self.layout = Layout::Standard;
                }
                self.forget_script(&key);
                self.prefs.enabled.remove(&key);
                self.save();
            }
        }
    }
    fn approval(&mut self, ui: &mut eg::Ui, key: String) {
        let Some(item) = self.items.iter().find(|i| i.key == key) else {
            self.ask = None;
            return;
        };
        let p = self.palette;
        let Some(code) = item.source.as_deref() else {
            return;
        };
        ui.label(bold(format!("Enable {}?", item.name), 21.).color(p.text));
        ui.colored_label(
            p.muted,
            if item.origin == Origin::Server {
                &self.host
            } else {
                "On this device"
            },
        );
        ui.add_space(6.);
        ui.label("This script can read your username and recent messages in the open public channel, save its settings locally, add badges and menu actions, and suggest drafts.");
        ui.label("It runs in a separate process. Only enable code you trust. Plugins that need a full browser page may fail to start.");
        ui.add_space(4.);
        ui.monospace(format!("SHA-256   {}…", &digest(code)[..20]));
        if ui
            .link(if self.review {
                "Hide source"
            } else {
                "View source"
            })
            .clicked()
        {
            self.review = !self.review
        }
        if self.review {
            eg::ScrollArea::both().max_height(170.).show(ui, |ui| {
                ui.monospace(code.chars().take(30000).collect::<String>());
            });
        }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if ui
                .add(
                    eg::Button::new(bold("Enable this version", 14.).color(p.on_accent))
                        .fill(p.accent),
                )
                .clicked()
            {
                self.activate(&key);
                self.ask = None;
            }
            if ui.button("Cancel").clicked() {
                self.ask = None;
            }
        });
    }
    fn import(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Haven theme or plugin", &["css", "js"])
            .pick_file()
        else {
            return;
        };
        match catalog::install(&path) {
            Ok(item) => {
                self.plugins = item.kind != Kind::Theme;
                self.filter = themes::Filter::All;
                self.search.clone_from(&item.name);
                self.notice = format!("Installed {} locally.", item.name);
                if !self.items.iter().any(|i| i.key == item.key) {
                    self.items.push(item);
                }
            }
            Err(e) => self.notice = e,
        }
    }
    fn catalogue(&mut self, ui: &mut eg::Ui, available: f32) {
        let query = self.search.trim().to_lowercase();
        let mut tiles = vec![];
        let mut rows = vec![];
        for (index, item) in self.items.iter().enumerate() {
            let theme = item.kind == Kind::Theme;
            if self.plugins == theme || (theme && !self.filter.accepts(item)) {
                continue;
            }
            if !query.is_empty()
                && ![&item.name, &item.author, &item.detail]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&query))
            {
                continue;
            }
            if theme && item.origin == Origin::BuiltIn {
                tiles.push(index);
            } else {
                rows.push(index);
            }
        }
        if tiles.is_empty() && rows.is_empty() {
            ui.label(if self.plugins {
                "No matching plugins."
            } else {
                "No matching themes."
            });
            return;
        }
        if !tiles.is_empty() {
            tiles.sort_by_key(|&idx| {
                let item = &self.items[idx];
                (
                    themes::Filter::Editor.accepts(item),
                    crate::theme::light(item.preview.bg),
                )
            });
            self.theme_grid(ui, &tiles, available);
        }
        rows.sort_by_key(|&idx| match self.items[idx].origin {
            Origin::Local => 0,
            Origin::Server => 1,
            Origin::BuiltIn => 2,
        });
        if !self.plugins && !rows.is_empty() {
            w::caption(ui, self.palette, "Local and server themes");
        }
        for index in rows {
            let before = self.items.len();
            self.card(ui, index);
            if self.items.len() != before {
                break;
            }
        }
    }
    fn toolbar(&mut self, ui: &mut eg::Ui) {
        let p = self.palette;
        ui.horizontal(|ui| {
            ui.label(bold("Customise Haven", 22.).color(p.text));
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if dialog::done(ui, p) {
                    self.open = false;
                }
            });
        });
        ui.horizontal(|ui| {
            for (value, label) in [(false, "Themes"), (true, "Plugins")] {
                if dialog::tab(ui, p, &mut self.plugins, value, label) {
                    self.search.clear();
                }
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if w::hand(ui.button("Import file…")).clicked() {
                    self.import()
                }
                if w::tool(ui, p, i::REFRESH_CW, "Reload themes and plugins", false).clicked() {
                    self.refresh()
                }
            });
        });
        ui.horizontal(|ui| {
            let reserve = if self.plugins { 0. } else { 234. };
            dialog::search(
                ui,
                p,
                &mut self.search,
                ui.available_width() - reserve,
                if self.plugins {
                    "Find plugins"
                } else {
                    "Find themes"
                },
            );
            if !self.plugins {
                use themes::Filter;
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    for (filter, label) in [
                        (Filter::Editor, "Editor"),
                        (Filter::Dark, "Dark"),
                        (Filter::Light, "Light"),
                        (Filter::All, "All"),
                    ] {
                        w::hand(ui.selectable_value(&mut self.filter, filter, bold(label, 13.)));
                    }
                });
            }
        });
    }
    pub fn show(&mut self, ctx: &eg::Context) {
        self.ask_plugin(ctx);
        if !self.open {
            return;
        }
        let p = self.palette;
        let response = dialog::modal(ctx, "appearance".into(), p)
            .frame(w::panel(p).inner_margin(18))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 74.).clamp(350., 694.));
                if let Some(key) = self.ask.clone() {
                    return self.approval(ui, key);
                }
                self.toolbar(ui);
                let hint = if self.prefs.safe {
                    "Safe mode is active. Turn it off to restore your choices."
                } else if self.plugins {
                    "Scripts run only after approval."
                } else {
                    ""
                };
                let mut reserve = 226.;
                if !self.notice.is_empty() {
                    ui.add(
                        eg::Label::new(eg::RichText::new(&self.notice).color(p.accent)).truncate(),
                    )
                    .on_hover_text(&self.notice);
                    reserve += 25.;
                }
                if !hint.is_empty() {
                    ui.label(eg::RichText::new(hint).size(13.).color(p.muted));
                    reserve += 25.;
                }
                let height = (ctx.content_rect().height() - reserve).clamp(115., 494.);
                let scroll = eg::ScrollArea::vertical()
                    .max_height(height)
                    .id_salt((self.plugins, self.filter))
                    .auto_shrink([false, false]);
                scroll.show(ui, |ui| self.catalogue(ui, height));
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if w::hand(ui.checkbox(&mut self.prefs.safe, "Safe mode")).changed() {
                        self.save();
                        self.refresh();
                    }
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if w::hand(ui.button("Restore defaults")).clicked() {
                            self.prefs = Preferences::default();
                            self.save();
                            self.refresh();
                        }
                        if w::hand(ui.button("Copy folder path")).clicked() {
                            ui.ctx().copy_text(
                                catalog::folder(!self.plugins).to_string_lossy().to_string(),
                            );
                            self.notice = "Folder path copied.".into();
                        }
                    });
                });
            });
        if response.should_close() && self.ask.take().is_none() {
            self.open = false
        }
    }
}
