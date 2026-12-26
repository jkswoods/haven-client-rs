use super::*;

fn labelled(c: &Value) -> String {
    let label = small(c, "label", 80);
    if !label.is_empty() {
        return label;
    }
    let emoji = small(&c["emoji"], "name", 32);
    if !emoji.is_empty() {
        return emoji;
    }
    "Choose".into()
}
fn pick(ui: &mut eg::Ui, c: &Value) -> Option<Value> {
    let options = list(c, "options", 25);
    let allowed = range(c)?;
    let multi = *allowed.end() > 1 || *allowed.start() == 0;
    let mut result = None;
    if c["type"] == "radio" {
        ui.horizontal_wrapped(|ui| {
            for option in options {
                if w::hand(ui.selectable_label(flag(option, "default"), labelled(option))).clicked()
                {
                    result = Some(json!([option["value"]]));
                }
            }
        });
        return result;
    }
    let id = ui.id().with("bot-select");
    let placeholder = small(c, "placeholder", 96);
    let label = if placeholder.is_empty() {
        "Choose an option"
    } else {
        &placeholder
    };
    let mut chosen = ui
        .data(|d| d.get_temp::<Vec<usize>>(id))
        .unwrap_or_else(|| {
            options
                .iter()
                .enumerate()
                .filter_map(|(n, v)| flag(v, "default").then_some(n))
                .collect()
        });
    chosen.retain(|i| *i < options.len());
    ui.menu_button(label, |ui| {
        ui.set_width(230.);
        eg::ScrollArea::vertical().max_height(200.).show(ui, |ui| {
            for (n, v) in options.iter().enumerate() {
                let text = labelled(v);
                let mut yes = chosen.contains(&n);
                let description = small(v, "description", 100);
                if multi {
                    let enable = yes || chosen.len() < *allowed.end();
                    if w::hand(ui.add_enabled(enable, eg::Checkbox::new(&mut yes, text)))
                        .on_hover_text(&description)
                        .changed()
                    {
                        if yes {
                            chosen.push(n);
                        } else {
                            chosen.retain(|i| n != *i);
                        }
                    }
                } else if w::hand(ui.selectable_label(yes, text))
                    .on_hover_text(description)
                    .clicked()
                {
                    result = Some(json!([v["value"]]));
                    ui.close();
                }
            }
        });
        if multi {
            ui.separator();
            ui.horizontal(|ui| {
                ui.weak(format!("Choose {}–{}", allowed.start(), allowed.end()));
                if w::hand(ui.add_enabled(
                    allowed.contains(&chosen.len()),
                    eg::Button::new("Send choices"),
                ))
                .clicked()
                {
                    result = Some(Value::Array(
                        chosen
                            .iter()
                            .map(|&n| options[n]["value"].clone())
                            .collect(),
                    ));
                    ui.close();
                }
            });
        }
    });
    if multi {
        ui.data_mut(|d| {
            if result.is_some() {
                d.remove::<Vec<usize>>(id);
            } else {
                d.insert_temp(id, chosen);
            }
        });
    }
    result
}
fn widget(ui: &mut eg::Ui, p: Palette, c: &Value) -> Option<Interaction> {
    let id = s(c, "custom_id");
    let mut answer = None;
    let label = labelled(c);
    if c["type"] == 2 {
        if c["style"] == 5 {
            let url = s(c, "url");
            let parsed = crate::media::external(url)?;
            let host = parsed.host_str()?;
            if w::hand(ui.link(format!("{label} ↗ {host}")))
                .on_hover_text(url)
                .clicked()
            {
                ui.ctx().open_url(eg::OpenUrl::new_tab(url));
            }
        } else if valid_id(id) {
            let color = match c["style"].as_i64() {
                Some(1) => p.accent,
                Some(3) => p.success,
                Some(4) => p.danger,
                _ => p.text,
            };
            if w::hand(ui.button(bold(label, 13.5).color(color))).clicked() {
                answer = Some(Value::Null);
            }
        }
    } else if c["type"] == 3 || c["type"] == "radio" {
        answer = pick(ui, c);
    } else {
        match s(c, "type") {
            "toggle" => {
                let mut checked = flag(c, "checked");
                if w::hand(ui.checkbox(&mut checked, label)).changed() {
                    answer = Some(json!(checked));
                }
            }
            "slider" => {
                let (min, max, step, default) = slider(c)?;
                let key = ui.id().with(("drag", default));
                let mut value = ui.data(|d| d.get_temp::<i64>(key)).unwrap_or(default);
                let r = ui.add(
                    eg::Slider::new(&mut value, min..=max)
                        .step_by(step as f64)
                        .text(label),
                );
                if r.dragged() {
                    ui.data_mut(|d| d.insert_temp(key, value));
                } else if r.drag_stopped() || r.changed() {
                    answer = Some(json!(value));
                    ui.data_mut(|d| d.remove::<i64>(key));
                }
            }
            "progress" => {
                let max = c["max"].as_f64().unwrap_or(100.).max(1.);
                let v = c["value"].as_f64().unwrap_or(0.);
                ui.add(
                    eg::ProgressBar::new((v / max).clamp(0., 1.) as f32)
                        .show_percentage()
                        .desired_width(ui.available_width().min(280.)),
                );
            }
            "countdown" => {
                if let Some(end) = crate::time_ui::date(s(c, "ends_at")) {
                    let seconds = (end - time::OffsetDateTime::now_utc())
                        .whole_seconds()
                        .max(0);
                    let r = ui.label(format!("{}:{:02} left", seconds / 60, seconds % 60));
                    if seconds > 0 && ui.is_rect_visible(r.rect) {
                        ui.ctx().request_repaint_after(Duration::from_secs(1));
                    }
                }
            }
            "divider" => {
                ui.separator();
            }
            "table" => {
                for row in std::iter::once(&c["head"]).chain(list(c, "rows", 25)) {
                    if let Some(cells) = row.as_array() {
                        let line = cells
                            .iter()
                            .take(4)
                            .filter_map(Value::as_str)
                            .map(|v| preview(v, 80))
                            .collect::<Vec<_>>()
                            .join("  ·  ");
                        ui.label(line);
                    }
                }
            }
            "image" => {
                ui.weak(small(c, "alt", 100));
            }
            _ => {}
        }
    }
    answer.map(|answer| Interaction {
        id: id.into(),
        answer,
    })
}
fn controls_row(ui: &mut eg::Ui, p: Palette, components: &[Value]) -> Option<Interaction> {
    let mut result = None;
    ui.horizontal_wrapped(|ui| {
        for (n, c) in components.iter().enumerate() {
            let event = ui
                .push_id((n, s(c, "custom_id")), |ui| {
                    ui.add_enabled_ui(!flag(c, "disabled"), |ui| widget(ui, p, c))
                        .inner
                })
                .inner;
            if event.is_some() {
                result = event;
            }
        }
    });
    result
}
fn text(source: &str, widgets: &[Value], max: usize) -> String {
    let mut label = source.chars().take(max).collect::<String>();
    for w in widgets {
        let id = s(w, "custom_id");
        if valid_id(id) {
            label = label.replace(&format!("{{{{{id}}}}}"), "");
        }
    }
    label
}

impl App {
    pub(crate) fn bot_card(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        m: &Value,
    ) -> Option<messages::Action> {
        if (!flag(m, "bot") && !flag(m, "is_webhook"))
            || self.prefs.streamer
            || !usable(m, flag(&self.active, "is_dm"))
        {
            return None;
        }
        let rows = list(m, "components", 5);
        let embeds = list(m, "embeds", 10);
        if rows.is_empty() && embeds.is_empty() {
            return None;
        }
        let mut action = None;
        let enabled = self.bot_allowed(s(&self.active, "code"))
            && self.bots.form.is_none()
            && !self
                .bots
                .last
                .as_ref()
                .is_some_and(|c| c.pending.is_some() && c.at.elapsed() < WAIT);
        ui.push_id(("bot", self.session_id, m["id"].as_i64()), |ui| {
            w::dim(p).inner_margin(10).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(450.));
                ui.horizontal_wrapped(|ui| {
                    ui.label(w::glyph(i::BOT, 15., p.secondary));
                    ui.label(
                        bold(
                            if flag(m, "is_webhook") {
                                "Webhook"
                            } else {
                                "Bot"
                            },
                            12.,
                        )
                        .color(p.secondary),
                    );
                    if flag(&self.active, "is_dm") {
                        ui.label(w::glyph(i::LOCK_KEYHOLE, 13., p.muted))
                            .on_hover_text("Replies encrypted for the bot");
                    }
                });
                for (n, e) in embeds.iter().enumerate() {
                    let widgets = list(e, "widgets", 10);
                    let title = text(s(e, "title"), widgets, 256);
                    let description = text(s(e, "description"), widgets, 4096);
                    if !title.trim().is_empty() {
                        ui.label(bold(title, 15.).color(p.text));
                    }
                    if !description.trim().is_empty() {
                        ui.label(description);
                    }
                    for f in list(e, "fields", 25) {
                        let field = text(s(f, "name"), widgets, 256);
                        let value = text(s(f, "value"), widgets, 1024);
                        if !field.trim().is_empty() {
                            ui.label(bold(field, 13.));
                        }
                        if !value.trim().is_empty() {
                            ui.label(value);
                        }
                    }
                    if !widgets.is_empty() {
                        let a = ui
                            .push_id(("inline", n), |ui| {
                                ui.add_enabled_ui(enabled, |ui| controls_row(ui, p, widgets))
                                    .inner
                            })
                            .inner;
                        if a.is_some() {
                            action = a;
                        }
                    }
                    let footer = small(&e["footer"], "text", 240);
                    if !footer.is_empty() {
                        ui.weak(footer);
                    }
                }
                for (n, row) in rows.iter().enumerate() {
                    let a = ui
                        .push_id(("row", n), |ui| {
                            ui.add_enabled_ui(enabled, |ui| {
                                controls_row(ui, p, list(row, "components", 5))
                            })
                            .inner
                        })
                        .inner;
                    if a.is_some() {
                        action = a;
                    }
                }
            });
        });
        action.map(messages::Action::Bot)
    }
}
