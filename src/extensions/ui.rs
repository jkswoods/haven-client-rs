use super::*;
use crate::{eg, theme::bold};

impl Manager {
    pub fn controls(&mut self, ui: &mut eg::Ui) {
        let p = self.palette;
        if ui
            .add(
                eg::Button::new(bold("Themes & plugins", 13.).color(p.secondary))
                    .min_size(eg::vec2(ui.available_width(), 32.)),
            )
            .clicked()
        {
            self.open = true;
            self.search.clear();
        }
        let mut actions = vec![];
        for (key, proc) in &self.scripts {
            for name in &proc.actions {
                actions.push((key.clone(), name.clone()));
            }
        }
        if !actions.is_empty() {
            ui.menu_button("Plugin actions", |ui| {
                for (key, name) in actions {
                    if ui.button(&name).clicked() {
                        self.scripts[&key].send(json!({"action":name}));
                        ui.close_menu();
                    }
                }
            });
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
                                ui.allocate_exact_size(eg::vec2(66., 49.), eg::Sense::hover());
                            let v = item.preview;
                            ui.painter().rect_filled(rect, 7, v.rail);
                            let mut a = rect.shrink(3.);
                            a.set_left(a.left() + 13.);
                            ui.painter().rect_filled(a, 4, v.bg);
                            ui.painter().rect_filled(
                                eg::Rect::from_min_size(
                                    a.min + eg::vec2(5., 7.),
                                    eg::vec2(22., 4.),
                                ),
                                2,
                                v.accent,
                            );
                            for y in [18., 26., 34.] {
                                ui.painter().rect_filled(
                                    eg::Rect::from_min_size(
                                        a.min + eg::vec2(5., y),
                                        eg::vec2(34., 2.),
                                    ),
                                    1,
                                    v.secondary,
                                );
                            }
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
                                        && !(theme && enabled),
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
                self.scripts.remove(&key);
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
    pub fn show(&mut self, ctx: &eg::Context) {
        if !self.open {
            return;
        }
        let p = self.palette;
        let response=eg::Modal::new("appearance".into()).frame(eg::Frame::new().fill(p.bg).corner_radius(16).inner_margin(22).stroke(eg::Stroke::new(1.0f32,p.line))).show(ctx,|ui|{
            ui.set_width((ctx.screen_rect().width()-100.).clamp(410.,660.));
            if let Some(key)=self.ask.clone(){return self.approval(ui,key)}
            ui.horizontal(|ui|{
                ui.label(bold("Customise Haven",23.));
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|{if ui.button("Done").clicked(){self.open=false;}});
            });
            ui.add_space(5.);
            ui.horizontal(|ui|{
                for (value,label) in [(false,"Themes"),(true,"Plugins")]{
                    if ui.selectable_label(self.plugins==value,bold(label,15.)).clicked(){self.plugins=value;self.search.clear()}
                }
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|{
                    if ui.button("Import file…").clicked(){
                        if let Some(path)=rfd::FileDialog::new().add_filter("Haven theme or plugin",&["css","js"]).pick_file(){
                            match catalog::install(&path){
                                Ok(item)=>{self.plugins=item.kind!=Kind::Theme;self.search.clear();self.notice=format!("Installed {} locally.",item.name);if !self.items.iter().any(|i|i.key==item.key){self.items.push(item);}}
                                Err(e)=>self.notice=e
                            }
                        }
                    }
                    if ui.button("Reload").clicked(){self.refresh()}
                });
            });
            ui.add(eg::TextEdit::singleline(&mut self.search).hint_text(if self.plugins{"Find plugins"}else{"Find themes"}).desired_width(f32::INFINITY).margin(9));
            if !self.notice.is_empty(){ui.colored_label(p.accent,&self.notice);}
            let hint=if self.prefs.safe{"Safe mode is active. Turn it off to restore your choices."}else if self.plugins{"Native layouts adapt the sidebar and message spacing. Scripts run only after approval."}else{"Apply a server palette or import a local .theme.css file. Native widgets use Haven’s colour and size tokens."};
            ui.label(eg::RichText::new(hint).size(13.).color(p.muted));
            let query=self.search.to_lowercase();
            eg::ScrollArea::vertical().max_height((ctx.screen_rect().height()-340.).clamp(145.,465.)).id_salt(self.plugins).auto_shrink([false,false]).show(ui,|ui|{
                let mut rows=self.items.iter().enumerate().filter(|(_,i)|self.plugins!=(i.kind==Kind::Theme)&&format!("{} {} {}",i.name,i.author,i.detail).to_lowercase().contains(&query)).map(|(idx,it)|(idx,match it.origin{Origin::Local=>0,Origin::Server=>1,Origin::BuiltIn=>2})).collect::<Vec<_>>();
                rows.sort_by_key(|(_,rank)|*rank);
                if rows.is_empty(){ui.label("No matching files.");}
                for (idx,_) in rows{let before=self.items.len();self.card(ui,idx);if self.items.len()!=before{break}}
            });
            ui.separator();
            ui.horizontal(|ui|{
                if ui.checkbox(&mut self.prefs.safe,"Safe mode").changed(){self.save();self.refresh();}
                if ui.button("Restore defaults").clicked(){self.prefs=Preferences::default();self.save();self.refresh();}
                if ui.button("Copy folder path").clicked(){ui.ctx().copy_text(catalog::folder(!self.plugins).to_string_lossy().to_string());self.notice="Folder path copied.".into();}
            });
        });
        if response.should_close() && self.ask.take().is_none() {
            self.open = false
        }
    }
}
