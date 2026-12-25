use super::*;
impl Import {
    pub(in crate::admin::operations) fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        if !eligible(app) {
            *self = Self::default();
            w::dialog::hint(
                ui,
                p,
                "Sign in as the owner and stop screen sharing to import history.",
            );
            return;
        }
        self.poll(app, ui.ctx());
        if !self.notice.is_empty() {
            ui.colored_label(if self.failed { p.danger } else { p.accent }, &self.notice);
        }
        if self.progress.is_some() || self.task.is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(
                    self.progress
                        .as_ref()
                        .map_or("Waiting for Haven…", |v| v.label.as_str()),
                );
            });
            w::dialog::hint(ui,p,"Leaving this page stops checking progress. Work already sent to Haven can continue.");
            return;
        }
        if self.stage.is_some() {
            self.choose(ui, p, app);
            return;
        }
        if let Some(file) = &self.file {
            ui.label(bold(&file.name, 15.));
            ui.label(format!(
                "{:.1} MB to {}",
                file.size as f64 / 1_048_576.,
                app.host
            ));
            w::dialog::hint(ui,p,"Haven receives the entire file to prepare a temporary preview. Exclude direct messages, personal data and channels you don’t have permission to share before uploading.");
            w::hand(ui.checkbox(
                &mut self.approved,
                "I’ve checked the contents and can share this export",
            ));
            ui.horizontal_wrapped(|ui| {
                if click(ui, "Cancel", true) {
                    *self = Self::default();
                }
                if click(ui, "Upload for preview", self.approved) {
                    if let Some(file) = self.file.take() {
                        self.approved = false;
                        self.run(app, ui.ctx(), Task::Upload(file));
                    }
                }
            });
            return;
        }
        if !self.source.is_empty() {
            choices(
                ui,
                "source",
                &mut self.guild,
                "Choose a Discord server",
                self.source
                    .iter()
                    .enumerate()
                    .map(|(n, (_, name))| ((n + 1) as i64, name.clone())),
            );
            ui.horizontal_wrapped(|ui| {
                if click(ui, "Back", true) {
                    *self = Self::default();
                }
                if click(ui, "List channels", self.guild().is_some()) {
                    if let Some((id, _)) = self.guild() {
                        self.run(app, ui.ctx(), Task::Channels(id.clone()));
                    }
                }
            });
            return;
        }
        w::dialog::group(ui, p, |ui| {
            ui.label(bold("From an export", 16.));
            w::dialog::hint(ui,p,"Choose a DiscordChatExporter JSON or ZIP file up to 500 MB. You’ll review it before anything leaves this computer.");
            if click(ui, "Choose export…", true) {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Discord export", &["json", "zip"])
                    .pick_file()
                {
                    match Export::open(path) {
                        Ok(file) => {
                            self.file = Some(file);
                            self.failed = false;
                            self.notice.clear();
                            self.approved = false;
                        }
                        Err(e) => {
                            self.failed = true;
                            self.notice = e;
                        }
                    }
                }
            }
        });
        w::dialog::group(ui, p, |ui| {
            ui.label(bold("Through Ferry", 16.));
            w::dialog::hint(ui,p,"Use the Discord bot already configured on Haven to list available servers and channels.");
            if click(ui, "Browse with Ferry", true) {
                self.run(app, ui.ctx(), Task::Servers);
            }
        });
    }
    fn choose(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        let fetch = self.stage == Some(Stage::Fetch);
        let count = self.channels.iter().filter(|c| c.selected).count();
        let messages = self
            .channels
            .iter()
            .filter(|c| c.selected)
            .filter_map(|c| c.count)
            .fold(0u64, u64::saturating_add);
        ui.label(bold(
            if fetch {
                "Choose history for a preview"
            } else {
                "Choose history to import"
            },
            16.,
        ));
        if self.review.is_some() {
            ui.label(if fetch {
                format!("Read {count} channels via Ferry on {}?", app.host)
            } else {
                format!(
                    "Import {messages} messages into {count} channels on {}?",
                    app.host
                )
            });
            eg::ScrollArea::vertical()
                .id_salt("review_channels")
                .max_height(118.)
                .show(ui, |ui| {
                    for c in self.channels.iter().filter(|c| c.selected) {
                        ui.label(format!(
                            "{}  #{}  ·  {}",
                            c.category,
                            c.name,
                            c.source["discordId"]
                                .as_str()
                                .or_else(|| c.source["id"].as_str())
                                .unwrap_or("Export")
                        ));
                    }
                });
            if fetch {
                w::dialog::hint(ui,p,"Haven will read and stage the selected history on the server. You can review the counts before writing any messages.");
            } else {
                w::dialog::hint(ui,p,"Haven creates channels or appends to previously imported channels. People with access can read the history. File links stay as links. An interrupted import can leave messages in place.");
            }
            w::hand(ui.checkbox(
                &mut self.approved,
                if fetch {
                    "I can share this history with Haven"
                } else {
                    "I’ve checked who can read this history"
                },
            ));
            ui.horizontal_wrapped(|ui| {
                if click(ui, "Back", true) {
                    self.review = None;
                    self.approved = false;
                }
                if click(
                    ui,
                    if fetch {
                        "Fetch preview"
                    } else {
                        "Import history"
                    },
                    self.approved,
                ) {
                    if let Some(job) = self.take_review(app) {
                        self.run(app, ui.ctx(), job);
                    }
                }
            });
            return;
        }
        w::dialog::hint(
            ui,
            p,
            if fetch {
                "Select a thread with its parent. Unreadable or ambiguous channels are disabled."
            } else {
                "Select individual channels to keep. Ambiguous export names without an ID are disabled."
            },
        );
        w::dialog::search(
            ui,
            p,
            &mut self.filter,
            ui.available_width() - 12.,
            "Find channels and threads",
        );
        let q = self.filter.trim().to_lowercase();
        let visible = self
            .channels
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                q.is_empty()
                    || c.name.to_lowercase().contains(&q)
                    || c.category.to_lowercase().contains(&q)
            })
            .map(|(n, _)| n)
            .collect::<Vec<_>>();
        eg::ScrollArea::vertical()
            .id_salt("import_channels")
            .max_height(205.)
            .auto_shrink([false, true])
            .show_rows(ui, 26., visible.len(), |ui, range| {
                for &n in &visible[range] {
                    let row = &mut self.channels[n];
                    let info = if let Some(num) = row.count {
                        format!("{num} messages")
                    } else {
                        s(&row.source, "kind").into()
                    };
                    let label = format!("{}  #{}  ·  {info}", row.category, row.name);
                    ui.push_id(n, |ui| {
                        w::hand(ui.add_enabled(
                            row.allowed && (row.selected || count < 500),
                            eg::Checkbox::new(
                                &mut row.selected,
                                eg::RichText::new(preview(&label, 48)),
                            ),
                        ))
                        .on_hover_text(label);
                    });
                }
            });
        ui.label(format!("{count} selected"));
        let plan = self.plan(app);
        if count > 0 && plan.is_none() {
            w::dialog::hint(
                ui,
                p,
                "Include each thread’s parent and keep the selection under 500 channels.",
            );
        }
        ui.horizontal_wrapped(|ui| {
            if click(ui, "Start over", true) {
                *self = Self::default();
            } else if click(ui, "Review selection", plan.is_some()) {
                self.review = plan;
                self.approved = false;
            }
        });
    }
}
