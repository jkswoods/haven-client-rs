use super::*;

impl Ferry {
    pub(in crate::admin::operations) fn ui(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
    ) -> Option<Request> {
        if let Some(v) = &self.review {
            ui.label(bold(&v.title, 16.));
            ui.label(&v.detail);
            w::hand(ui.checkbox(&mut self.consent, "I’ve checked the scope of this change"));
            let allowed = self.consent && self.plan(app, v.action).as_ref() == Some(v);
            return ui
                .horizontal_wrapped(|ui| {
                    if click(ui, "Back", true) {
                        self.review = None;
                        self.consent = false;
                    }
                    if click(ui, "Confirm", allowed) {
                        return self.confirm(app);
                    }
                    None
                })
                .inner;
        }
        let Some(cfg) = self.config.as_ref() else {
            w::dialog::hint(ui,p,"Ferry is the server’s Discord bridge. Review the connected bot, paired channels and which roles can relay messages.");
            return click(ui, "Load Ferry settings", true)
                .then(|| Request::broadcast("ferry:get-config", json!({})));
        };
        let mut refresh = false;
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(bold(
                if cfg.connected {
                    format!("Connected · {}", cfg.bot)
                } else if cfg.enabled {
                    "Connecting to Discord".into()
                } else if cfg.ready {
                    "Paused".into()
                } else {
                    "No bot connected".into()
                },
                15.,
            ));
            refresh = click(ui, "Refresh", true);
        });
        if refresh {
            self.sent = None;
            return Some(Request::broadcast("ferry:get-config", json!({})));
        }
        ui.horizontal_wrapped(|ui| {
            for (tab, name) in [
                (Page::Links, "Pairings"),
                (Page::Pair, "Add pairing"),
                (Page::Options, "Bot & settings"),
                (Page::Roles, "Roles"),
            ] {
                if tab != Page::Pair || cfg.connected {
                    w::dialog::tab(ui, p, &mut self.page, tab, name);
                }
            }
        });
        if !cfg.connected && self.page == Page::Pair {
            self.page = Page::Links;
        }
        ui.add_space(5.);
        match self.page {
            Page::Links => {
                if cfg.links.is_empty() {
                    ui.label(if cfg.connected {
                        "Choose Add pairing to connect two channels."
                    } else {
                        "Connect a bot under Bot & settings to add a pairing."
                    });
                }
                for link in &cfg.links {
                    let ch = room(app, link.room);
                    ui.push_id(link.id, |ui| {
                        w::dialog::group(ui, p, |ui| {
                            ui.label(bold(
                                ch.map_or_else(|| "Unavailable channel".into(), caption),
                                15.,
                            ));
                            ui.label(&link.caption);
                            ui.label(
                                R::new(format!(
                                    "{}  ·  {}",
                                    DIRECTIONS[link.direction].1,
                                    if link.direction == 0 {
                                        "Incoming"
                                    } else if link.all {
                                        "All messages"
                                    } else {
                                        "By command"
                                    }
                                ))
                                .color(p.secondary),
                            );
                            ui.horizontal_wrapped(|ui| {
                                if click(
                                    ui,
                                    if link.active { "Pause…" } else { "Resume…" },
                                    link.active || ch.is_some_and(|c| open(app, c)),
                                ) {
                                    change = Some(Action::Activate(link.id, !link.active));
                                }
                                if click(ui, "Remove…", true) {
                                    change = Some(Action::Remove(link.id));
                                }
                            });
                        })
                    });
                }
            }
            Page::Pair => {
                w::dialog::hint(
                    ui,
                    p,
                    "Only public channels can be paired here. Forums can only connect to forums.",
                );
                let old = self.channel;
                choices(
                    ui,
                    "haven",
                    &mut self.channel,
                    "Haven channel",
                    app.channels
                        .iter()
                        .filter(|r| open(app, r))
                        .map(channel_option),
                );
                let ch = room(app, self.channel)?;
                let forum = flag(ch, "is_forum");
                let before = self.guild;
                choices(
                    ui,
                    "guild",
                    &mut self.guild,
                    "Discord server",
                    cfg.guilds
                        .iter()
                        .enumerate()
                        .map(|(i, g)| ((i + 1) as i64, g.name.clone())),
                );
                if old != self.channel || self.guild != before {
                    self.discord = 0;
                    self.direction = 0;
                    self.all = false;
                }
                let g = pick(&cfg.guilds, self.guild)?;
                choices(
                    ui,
                    "target",
                    &mut self.discord,
                    "Discord channel",
                    g.targets
                        .iter()
                        .enumerate()
                        .filter(|(_, (_, _, is_forum))| *is_forum == forum)
                        .map(|(i, (id, name, _))| ((i + 1) as i64, format!("#{name} · {id}"))),
                );
                ui.label(bold("Direction", 14.));
                for (idx, (_, name)) in DIRECTIONS.iter().enumerate() {
                    w::hand(ui.radio_value(&mut self.direction, idx, *name));
                }
                if self.direction != 0 {
                    if forum {
                        ui.colored_label(p.danger, "Forums relay every post and reply.");
                    } else {
                        w::hand(ui.checkbox(&mut self.all, "Relay all eligible posts from Haven"));
                        if !self.all {
                            ui.label("Outgoing posts require a command.");
                        }
                    }
                }
                if click(ui, "Review pairing", self.plan(app, Action::Pair).is_some()) {
                    change = Some(Action::Pair);
                }
            }
            Page::Options => {
                if cfg.ready {
                    if click(
                        ui,
                        if cfg.enabled {
                            "Pause Ferry…"
                        } else {
                            "Enable Ferry…"
                        },
                        cfg.enabled || cfg.valid(app),
                    ) {
                        change = Some(Action::Enabled(!cfg.enabled));
                    }
                    if !cfg.valid(app) {
                        w::dialog::hint(ui,p,"Pause pairings in restricted or unavailable channels before enabling outgoing access.");
                    }
                }
                if !cfg.enabled {
                    ui.label("Discord bot token");
                    ui.edit(
                        eg::TextEdit::singleline(&mut *self.token)
                            .password(true)
                            .hint_text("Bot token only")
                            .desired_width(f32::INFINITY)
                            .char_limit(120),
                    );
                    if click(
                        ui,
                        if cfg.ready {
                            "Replace token…"
                        } else {
                            "Connect bot…"
                        },
                        self.plan(app, Action::Token).is_some(),
                    ) {
                        change = Some(Action::Token);
                    }
                }
                if cfg.ready {
                    ui.separator();
                    for (n, (key, _, label)) in OPTIONS.iter().enumerate() {
                        let on = cfg.options[n];
                        if *key == "ferry_allow_dms" && !on {
                            continue;
                        }
                        let mut enabled = on;
                        if w::hand(ui.add_enabled(
                            on || cfg.valid(app),
                            eg::Checkbox::new(&mut enabled, *label),
                        ))
                        .changed()
                        {
                            change = Some(Action::Option(n, !on));
                        }
                    }
                    if click(ui, "Remove token…", true) {
                        change = Some(Action::Clear);
                    }
                }
            }
            Page::Roles => {
                w::dialog::hint(ui, p, "Choose which roles can send messages through Ferry.");
                for (id, name, on) in &cfg.roles {
                    let mut allow = *on;
                    if w::hand(ui.checkbox(&mut allow, name)).changed() {
                        change = Some(Action::SetRole(*id, allow));
                    }
                }
            }
        }
        if let Some(action) = change {
            self.review = self.plan(app, action);
            self.consent = false;
        }
        None
    }
}
