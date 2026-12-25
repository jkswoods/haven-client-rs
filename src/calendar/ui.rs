use super::*;
impl Month {
    fn navigate(&mut self, date: Date, app: &App) {
        if self.pending.is_some() || !(1970..2200).contains(&date.year()) {
            return;
        }
        if first(date) == first(self.date) {
            self.date = date;
            return;
        }
        self.date = date;
        self.selected = None;
        self.people.clear();
        self.events.clear();
        self.counts = [0; 42];
        self.loaded = false;
        self.ask(app, Request::List, None);
    }
    pub(super) fn show(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        ui.set_width(ui.available_width());
        let busy = self.pending.is_some();
        let now = today();
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                if w::tool(ui, p, i::CHEVRON_LEFT, "Previous month", false).clicked() {
                    self.navigate(dates::shift(self.date, -1), app);
                }
                ui.label(bold(
                    format!("{} {}", self.date.month(), self.date.year()),
                    16.,
                ));
                if w::tool(ui, p, i::CHEVRON_RIGHT, "Next month", false).clicked() {
                    self.navigate(dates::shift(self.date, 1), app);
                }
                if w::hand(ui.button("Today")).clicked() {
                    self.navigate(now, app);
                }
                if w::tool(ui, p, i::REFRESH_CW, "Refresh calendar", false).clicked() {
                    self.ask(app, Request::List, None);
                }
            });
            if self.can_edit(app, None)
                || self
                    .paused
                    .as_ref()
                    .is_some_and(|e| self.can_edit(app, e.id))
            {
                let resume = self
                    .paused
                    .as_ref()
                    .is_some_and(|e| self.can_edit(app, e.id));
                ui.add_enabled_ui(!busy, |ui| {
                    if w::labeled(
                        ui,
                        p,
                        i::PLUS,
                        if resume { "Resume draft" } else { "New event" },
                        true,
                        124.,
                        32.,
                    )
                    .clicked()
                    {
                        self.editor = if resume {
                            self.paused.take()
                        } else {
                            Some(Editor::new(self.date))
                        };
                        self.error.clear();
                    }
                });
            }
        });
        if !self.error.is_empty() && self.selected.is_none() && self.editor.is_none() {
            ui.colored_label(p.danger, &self.error);
        }
        if self.pending.is_some_and(|p| p.2 == Request::List) {
            ui.colored_label(p.muted, "Loading calendar…");
        }
        ui.add_space(4.);
        let wide = ui.available_width() > 672.;
        let h = ui.available_height();
        if wide {
            let width = (ui.available_width() * 0.58).min(615.);
            ui.horizontal_top(|ui| {
                let column = eg::Layout::top_down(eg::Align::Min);
                ui.allocate_ui_with_layout(eg::vec2(width, h), column, |ui| {
                    ui.set_width(width);
                    self.grid(ui, p, app, now, h);
                });
                ui.separator();
                ui.allocate_ui_with_layout(ui.available_size(), column, |ui| {
                    eg::ScrollArea::vertical()
                        .id_salt("day-events")
                        .show(ui, |ui| self.agenda(ui, p, app));
                });
            });
        } else {
            eg::ScrollArea::vertical()
                .id_salt("calendar-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.grid(ui, p, app, now, h - 144.);
                    ui.separator();
                    self.agenda(ui, p, app);
                });
        }
        if self.editor.is_some() {
            self.edit(ui.ctx(), p, app);
        } else if let Some(id) = self.selected {
            self.details(ui.ctx(), p, app, id);
        }
    }
    fn grid(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, now: Date, height: f32) {
        let start = dates::start(self.date);
        let width = ui.available_width();
        let cell = (width - 6. * 3.) / 7.;
        let h = (cell * 0.74).min((height - 40.) / 6.).clamp(28., 57.);
        let mut choose = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = eg::vec2(3., 3.);
            ui.horizontal(|ui| {
                for day in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] {
                    ui.add_sized(
                        [cell, 19.],
                        eg::Label::new(R::new(day).size(12.).color(p.muted)),
                    );
                }
            });
            for week in 0..6 {
                ui.horizontal(|ui| {
                    for column in 0..7 {
                        let n = week * 7 + column;
                        let date = start + Span::days(n as i64);
                        let active = date == self.date;
                        let count = self.counts[n];
                        let (rect, r) =
                            ui.allocate_exact_size(eg::vec2(cell, h), eg::Sense::click());
                        let fill = if active {
                            p.accent
                        } else if r.hovered() {
                            p.hover
                        } else if count > 0 {
                            p.active
                        } else {
                            p.card
                        };
                        let fg = if active {
                            p.on_accent
                        } else if date.month() != self.date.month() {
                            p.muted
                        } else {
                            p.text
                        };
                        ui.painter().rect_filled(rect, 7, fill);
                        if date == now && !active {
                            ui.painter().rect_stroke(
                                rect,
                                7,
                                eg::Stroke::new(1.4_f32, p.accent),
                                eg::StrokeKind::Inside,
                            );
                        }
                        let label = if count > 0 {
                            format!("{date} · {count} events")
                        } else {
                            date.to_string()
                        };
                        r.widget_info(|| {
                            eg::WidgetInfo::labeled(eg::WidgetType::Button, true, &label)
                        });
                        ui.painter().text(
                            rect.center() - eg::vec2(0., if count > 0 { 3. } else { 0. }),
                            eg::Align2::CENTER_CENTER,
                            date.day(),
                            eg::FontId::proportional(14.),
                            fg,
                        );
                        let dots = count.min(3);
                        for k in 0..dots {
                            ui.painter().circle_filled(
                                rect.center_bottom()
                                    + eg::vec2((k as f32 - (dots as f32 - 1.) * 0.5) * 5., -5.),
                                1.7,
                                if active { fg } else { p.accent },
                            );
                        }
                        if w::hand(r).on_hover_text(label).clicked() {
                            choose = Some(date);
                        }
                    }
                });
            }
        });
        if let Some(day) = choose {
            self.navigate(day, app);
        }
    }
    fn agenda(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        ui.set_width(ui.available_width());
        ui.label(bold(
            format!("{} {}", self.date.day(), self.date.month()),
            16.,
        ));
        let mut selected = None;
        let mut count = 0;
        for event in self.events.iter().filter(|ev| ev.covers(self.date)) {
            count += 1;
            let time = if event.all_day {
                "All day".to_owned()
            } else if event.begin.date() != self.date {
                "Continues".to_owned()
            } else {
                dates::clock(event.begin)
            };
            ui.push_id(event.id, |ui| {
                let title = s(&event.raw, "title");
                let going = event.raw["going"].as_u64().unwrap_or_default();
                w::dialog::group(ui, p, |ui| {
                    ui.label(
                        R::new(format!("{time}  ·  {going} going"))
                            .size(12.)
                            .color(p.secondary),
                    );
                    if w::hand(ui.link(bold(title, 15.).color(p.text)))
                        .on_hover_text("Event details and RSVP")
                        .clicked()
                    {
                        selected = Some(event.id);
                    }
                    if !s(&event.raw, "location").is_empty() {
                        ui.add(eg::Label::new(s(&event.raw, "location")).truncate());
                    }
                    if let Some(status) = event.raw["mine"].as_str() {
                        ui.colored_label(
                            p.accent,
                            match status {
                                "going" => "Going",
                                "maybe" => "Maybe",
                                _ => "Can’t go",
                            },
                        );
                    }
                });
            });
        }
        if count == 0 && self.loaded {
            ui.colored_label(p.muted, "No events on this day.");
        }
        if self.events.len() >= 500 {
            ui.label("This range reached Haven’s 500 event limit.");
        }
        if let Some(id) = selected.filter(|_| self.pending.is_none()) {
            self.selected = Some(id);
            self.people.clear();
            self.deleting = false;
            self.ask(app, Request::Details(id), None);
        }
    }
    fn details(&mut self, ctx: &eg::Context, p: Palette, app: &App, id: i64) {
        let Some(e) = self.event(id).cloned() else {
            self.selected = None;
            return;
        };
        let mut close = false;
        let mut change = false;
        let mut remove = false;
        let mut answer = None;
        let busy = self.pending.is_some();
        let result = w::dialog::modal(ctx, eg::Id::new(("calendar-details", id)), p)
            .frame(w::panel(p).inner_margin(16))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 80.).clamp(224., 460.));
                ui.horizontal(|ui| {
                    ui.label(bold("Event details", 17.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::tool(ui, p, i::X, "Close event", false).clicked();
                    });
                });
                ui.separator();
                eg::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 238.).clamp(85., 370.))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(bold(s(&e.raw, "title"), 19.));
                        ui.colored_label(p.accent, e.label());
                        if !s(&e.raw, "creatorName").is_empty() {
                            ui.label(format!("Hosted by {}", s(&e.raw, "creatorName")));
                        }
                        for field in ["location", "description"] {
                            if !s(&e.raw, field).is_empty() {
                                ui.label(s(&e.raw, field));
                            }
                        }
                        ui.separator();
                        ui.label(format!(
                            "{} going  ·  {} maybe",
                            e.raw["going"].as_u64().unwrap_or(0),
                            e.raw["maybe"].as_u64().unwrap_or(0)
                        ));
                        for person in &self.people {
                            let status = match s(person, "status") {
                                "going" => "Going",
                                "maybe" => "Maybe",
                                "declined" => "Can’t go",
                                _ => continue,
                            };
                            ui.label(format!("{}  ·  {status}", preview(s(person, "name"), 42)));
                        }
                    });
                if !self.error.is_empty() {
                    ui.colored_label(p.danger, &self.error);
                }
                ui.separator();
                ui.add_enabled_ui(!busy, |ui| {
                    if self.deleting {
                        ui.label("Delete this event for everyone?");
                        ui.horizontal(|ui| {
                            if w::hand(ui.button("Cancel")).clicked() {
                                self.deleting = false;
                            }
                            remove = w::hand(ui.button(R::new("Delete event").color(p.danger)))
                                .clicked();
                        });
                    } else {
                        ui.label(
                            R::new("Your answer is visible to this channel.")
                                .size(12.)
                                .color(p.muted),
                        );
                        ui.horizontal_wrapped(|ui| {
                            for (value, label) in [
                                ("going", "Going"),
                                ("maybe", "Maybe"),
                                ("declined", "Can’t go"),
                            ] {
                                let selected = e.raw["mine"] == value;
                                if w::hand(ui.selectable_label(selected, label))
                                    .on_hover_text(if selected {
                                        "Clear answer"
                                    } else {
                                        "Set answer"
                                    })
                                    .clicked()
                                {
                                    answer = Some((!selected).then_some(value));
                                }
                            }
                        });
                        if self.own(app, id) || self.moderate {
                            ui.horizontal(|ui| {
                                if self.can_edit(app, Some(id)) {
                                    change = w::hand(ui.button("Edit event")).clicked();
                                }
                                if w::hand(ui.button("Delete…")).clicked() {
                                    self.deleting = true;
                                }
                            });
                        }
                    }
                });
            });
        if close || result.should_close() {
            self.selected = None;
            self.deleting = false;
            self.people.clear();
            if self
                .pending
                .is_some_and(|p| matches!(p.2, Request::Details(_)))
            {
                self.pending = None;
            }
        } else if let Some(value) = answer {
            self.ask(app, Request::Rsvp(id), value);
        } else if remove {
            self.ask(app, Request::Delete(id), None);
        } else if change {
            self.editor = Some(Editor::edit(&e));
            self.deleting = false;
        }
    }

    fn edit(&mut self, ctx: &eg::Context, p: Palette, app: &App) {
        let mut close = false;
        let mut save = false;
        let mut discard = false;
        let busy = self.pending.is_some();
        let id = self.editor.as_ref().and_then(|e| e.id);
        let allowed = self.can_edit(app, id);
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let result = w::dialog::modal(ctx, eg::Id::new(("event-editor", &self.code)), p)
            .frame(w::panel(p).inner_margin(16))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 80.).clamp(242., 466.));
                ui.horizontal(|ui| {
                    ui.label(bold(
                        if id.is_some() {
                            "Edit event"
                        } else {
                            "New event"
                        },
                        18.,
                    ));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::tool(ui, p, i::X, "Keep draft", false).clicked();
                    });
                });
                ui.separator();
                eg::ScrollArea::vertical()
                    .id_salt("event-fields")
                    .max_height((ctx.content_rect().height() - 194.).clamp(112., 475.))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add_enabled_ui(!busy, |ui| {
                            let width = ui.available_width() - 12.;
                            ui.edit(
                                eg::TextEdit::singleline(&mut editor.title)
                                    .hint_text("Event title")
                                    .char_limit(100)
                                    .desired_width(width),
                            );
                            w::dialog::switch(ui, p, &mut editor.all_day, "All day");
                            for (label, date, clock) in [
                                ("Starts", &mut editor.start, &mut editor.from),
                                ("Ends", &mut editor.finish, &mut editor.to),
                            ] {
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_sized(
                                        [48., 24.],
                                        eg::Label::new(label).halign(eg::Align::LEFT),
                                    );
                                    ui.edit(
                                        eg::TextEdit::singleline(date)
                                            .hint_text("YYYY-MM-DD")
                                            .char_limit(10)
                                            .desired_width(110.),
                                    );
                                    if !editor.all_day {
                                        ui.edit(
                                            eg::TextEdit::singleline(clock)
                                                .hint_text("HH:MM")
                                                .char_limit(8)
                                                .desired_width(66.),
                                        );
                                    }
                                });
                            }
                            w::dialog::hint(
                                ui,
                                p,
                                if editor.all_day {
                                    "Include the last day of the event."
                                } else {
                                    "Use local dates and times. Everyone sees their own local time."
                                },
                            );
                            ui.edit(
                                eg::TextEdit::singleline(&mut editor.location)
                                    .hint_text("Location or channel")
                                    .char_limit(200)
                                    .desired_width(width),
                            );
                            ui.edit(
                                eg::TextEdit::multiline(&mut editor.description)
                                    .hint_text("Description")
                                    .char_limit(2000)
                                    .desired_rows(4)
                                    .desired_width(width),
                            );
                            if editor.uncertain {
                                ui.label(
                                    "Check the calendar for an earlier save before trying again.",
                                );
                                if w::hand(ui.button("I’ve checked")).clicked() {
                                    editor.uncertain = false;
                                }
                            }
                        });
                    });
                if !self.error.is_empty() {
                    ui.colored_label(p.danger, &self.error);
                }
                if !allowed {
                    ui.colored_label(p.danger, "You can no longer save this event.");
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    discard = w::hand(ui.add_enabled(!busy, eg::Button::new("Cancel"))).clicked();
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        ui.add_enabled_ui(!busy && allowed && !editor.uncertain, |ui| {
                            save = w::labeled(
                                ui,
                                p,
                                i::CHECK,
                                if busy { "Saving…" } else { "Save event" },
                                true,
                                132.,
                                34.,
                            )
                            .clicked();
                        });
                    });
                });
            });
        if discard || !busy && (close || result.should_close()) {
            if discard {
                self.editor = None;
            } else {
                self.paused = self.editor.take();
            }
            self.error.clear();
        } else if save {
            self.ask(app, Request::Save(id), None);
        }
    }
}
