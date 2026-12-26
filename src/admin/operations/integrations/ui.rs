use super::*;
impl Secret {
    fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) -> bool {
        let Some(left) = self.until.checked_duration_since(Instant::now()) else {
            return false;
        };
        let value = if let Some(channel) = self.channel {
            if room(app, channel).is_none() {
                return false;
            }
            let Ok(host) = crate::protocol::origin(&app.host) else {
                return false;
            };
            Zeroizing::new(format!(
                "{}/api/webhooks/{}",
                host.trim_end_matches('/'),
                self.value.as_str()
            ))
        } else {
            self.value.clone()
        };
        ui.ctx().request_repaint_after(left);
        ui.label(bold(
            if self.channel.is_some() {
                "Webhook URL"
            } else {
                "Bot token"
            },
            16.,
        ));
        w::dialog::hint(ui,p,"Keep this private. This view clears after two minutes. Copying leaves a copy on your system clipboard.");
        if self.channel.is_none() {
            ui.label("Store the new token now. Haven won’t show it again.");
        }
        if self.show {
            ui.add(eg::Label::new(R::new(value.as_str()).monospace()).wrap());
        } else {
            ui.label(R::new("••••••••••••••••••••••").color(p.secondary));
        }
        ui.horizontal_wrapped(|ui| {
            if click(ui, if self.show { "Hide" } else { "Reveal" }, true) {
                self.show = !self.show;
            }
            if click(ui, if self.copied { "Copied" } else { "Copy" }, true) {
                ui.ctx().copy_text(value.to_string());
                self.copied = true;
            }
            !click(ui, "Clear and close", true)
        })
        .inner
    }
}
impl Integrations {
    pub(in crate::admin::operations) fn ui(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
        page: Section,
    ) -> Option<Request> {
        let a = &app.access_rights;
        let hook = page == Section::Webhooks;
        if let Some(secret) = &mut self.secret {
            if !secret.ui(ui, p, app) {
                self.secret = None;
            }
            return None;
        }
        if let Some(v) = &self.review {
            ui.label(bold(&v.heading, 16.));
            if !v.detail.is_empty() {
                ui.label(&v.detail);
            }
            if !v.required.is_empty() {
                ui.label(format!("Type {} to confirm.", v.required));
                input(ui, &mut self.typed, "Exact name", 60);
            }
            let enabled = (v.required.is_empty() || self.typed == v.required)
                && self.review(app, page, v.action).as_ref() == Some(v);
            return ui
                .horizontal_wrapped(|ui| {
                    if click(ui, "Back", true) {
                        self.review = None;
                        self.typed.clear();
                    }
                    if click(ui, "Confirm", enabled) {
                        return self.confirm(app, page);
                    }
                    None
                })
                .inner;
        }
        if !self.loaded {
            if !self.requested || click(ui, "Reload", true) {
                return Some(self.load(page));
            }
            return None;
        }
        if let Some(d) = &mut self.draft {
            if click(ui, "Back to list", true) {
                self.draft = None;
                return None;
            }
            ui.label(bold(
                if d.id == 0 {
                    if hook {
                        "Create webhook"
                    } else {
                        "Create bot"
                    }
                } else {
                    &d.original
                },
                17.,
            ));
            input(
                ui,
                &mut d.name,
                if hook {
                    "Display name"
                } else {
                    "Name · letters, digits and underscores"
                },
                if hook { 32 } else { 20 },
            );
            let mut action = None;
            let item = self.items.iter().find(|v| v.id == d.id);
            if hook {
                if item.is_none_or(|v|matches!(v.kind,Kind::Hook{callback:false,privileged,..} if a.owner||!privileged)){
                    choices(ui,"destination",&mut d.channel,"Choose a channel",app.channels.iter().filter(|v|valid_channel(v)&&(item.is_some_and(|entry|v["id"]==entry.channel())||crate::chat::public_channel(v,&app.channels))).map(channel_option));
                }else{w::dialog::hint(ui,p,"The channel is fixed for this integration because it has an outgoing callback or elevated access.");}
            }
            if d.id == 0 {
                if click(
                    ui,
                    "Review creation",
                    self.review(app, page, Action::Save).is_some(),
                ) {
                    self.review = self.review(app, page, Action::Save);
                }
                return None;
            }
            let item = item.filter(|v| v.allowed(app, page))?;
            if click(
                ui,
                "Review edits",
                clean(d.name.trim(), hook)
                    && (d.name.trim() != d.original || item.channel() != d.channel),
            ) {
                action = Some(Action::Save);
            }
            if let Kind::Account {
                full: true,
                creators,
                ..
            } = &item.kind
            {
                if a.has("manage_bots") {
                    ui.collapsing("Bot creators", |ui| {
                        ui.label("Creators can manage the bot and replace its token.");
                        for (id, name) in creators {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!("{name}  ·  {id}"));
                                if click(ui, "Remove…", true) {
                                    action = Some(Action::Access(*id, false));
                                }
                            });
                        }
                        choices(
                            ui,
                            "creator",
                            &mut d.creator,
                            "Choose a member",
                            app.people.iter().filter_map(|m| {
                                let id = valid_id(m)?;
                                (!flag(m, "isBot")
                                    && !flag(m, "bot")
                                    && !flag(m, "is_bot")
                                    && !creators.iter().any(|(n, _)| *n == id))
                                .then(|| (id, format!("{} · {id}", display(m))))
                            }),
                        );
                        if click(ui, "Add creator…", d.creator > 0) {
                            action = Some(Action::Access(d.creator, true));
                        }
                    });
                }
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if click(
                    ui,
                    if item.enabled {
                        "Disable…"
                    } else {
                        "Enable…"
                    },
                    true,
                ) {
                    action = Some(Action::Toggle);
                }
                if click(
                    ui,
                    if hook {
                        "Get webhook URL…"
                    } else {
                        "Replace token…"
                    },
                    true,
                ) {
                    action = Some(if hook {
                        Action::Show
                    } else {
                        Action::Regenerate
                    });
                }
                if (hook || matches!(item.kind, Kind::Account { delete: true, .. }))
                    && click(ui, "Delete…", true)
                {
                    action = Some(Action::Delete);
                }
            });
            if let Some(action) = action {
                self.review = self.review(app, page, action);
            }
            return None;
        }
        let mut reload = false;
        ui.horizontal_wrapped(|ui| {
            if self.create_allowed(a, page)
                && click(ui, if hook { "Create webhook" } else { "Create bot" }, true)
            {
                self.draft = Some(Draft::default());
            }
            reload = click(ui, "Refresh", true);
        });
        if reload {
            return Some(self.load(page));
        }
        if self.items.is_empty() {
            ui.label(if hook {
                "No webhooks you can manage."
            } else {
                "No bot accounts you can manage."
            });
            return None;
        }
        w::dialog::search(
            ui,
            p,
            &mut self.search,
            ui.available_width() - 12.,
            if hook { "Find a webhook" } else { "Find a bot" },
        );
        let query = self.search.to_lowercase();
        for item in self
            .items
            .iter()
            .filter(|i| i.allowed(app, page) && i.name.to_lowercase().contains(&query))
        {
            let state = if item.enabled { "Enabled" } else { "Disabled" };
            let room_name = room(app, item.channel())
                .map_or(String::new(), |c| format!(" in #{}", s(c, "name")));
            if w::hand(
                ui.selectable_label(false, format!("{}{}  ·  {state}", item.name, room_name)),
            )
            .clicked()
            {
                self.draft = Some(Draft {
                    id: item.id,
                    name: item.name.clone(),
                    original: item.name.clone(),
                    channel: item.channel(),
                    creator: 0,
                });
            }
        }
        None
    }
}
