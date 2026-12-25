//! Bot forms are responses to recent local clicks, never unsolicited
//! sign-in prompts. An uncertain submission cannot be sent a second time.
use super::*;
use zeroize::Zeroize;
const FORM_TIME: Duration = Duration::from_secs(15 * 60);

struct Field {
    id: String,
    label: String,
    hint: String,
    required: bool,
    multi: bool,
    min: usize,
    max: usize,
    text: String,
}
impl Drop for Field {
    fn drop(&mut self) {
        self.text.zeroize();
    }
}
pub(super) struct Form {
    id: String,
    from: String,
    title: String,
    action: String,
    fields: Vec<Field>,
    opened: Instant,
    pub sending: Option<(u64, Instant)>,
    pub problem: String,
}
impl Form {
    fn parse(outer: &Value, form: &Value, direct: bool) -> Option<Self> {
        let id = s(outer, "formId");
        let title = small(form, "title", 45);
        let action = s(form, "custom_id");
        let rows = list(form, "components", 5);
        if !valid_id(id) || title.is_empty() || rows.is_empty() || (direct && !valid_id(action)) {
            return None;
        }
        let mut seen = HashSet::new();
        let mut fields = vec![];
        for row in rows {
            let c = list(row, "components", 1).first()?;
            let key = s(c, "custom_id");
            let label = small(c, "label", 45);
            let min = c["min_length"].as_u64().unwrap_or(0) as usize;
            let max = c["max_length"].as_u64().unwrap_or(4000) as usize;
            let text = s(c, "value");
            if c["type"] != 4
                || !valid_id(key)
                || !seen.insert(key)
                || label.is_empty()
                || !(1..=4000).contains(&max)
                || min > max
                || text.encode_utf16().count() > max
            {
                return None;
            }
            fields.push(Field {
                id: key.into(),
                label,
                hint: small(c, "placeholder", 100),
                required: c["required"] != false && c["required"] != 0,
                multi: c["style"] == 2,
                min,
                max,
                text: text.into(),
            });
        }
        let from = small(outer, "from", 80);
        Some(Self {
            id: id.into(),
            from: if from.is_empty() {
                "Haven bot".into()
            } else {
                from
            },
            title,
            action: action.into(),
            fields,
            opened: Instant::now(),
            sending: None,
            problem: String::new(),
        })
    }
    fn complete(&self) -> bool {
        self.fields.iter().all(|f| {
            let n = f.text.encode_utf16().count();
            (!f.required && n == 0)
                || ((!f.required || !f.text.trim().is_empty())
                    && (f.min..=f.max).contains(&n)
                    && (f.multi || !f.text.contains(['\r', '\n'])))
        })
    }
    fn answers(&self) -> Value {
        Value::Array(
            self.fields
                .iter()
                .map(|f| json!({"custom_id":f.id,"value":f.text}))
                .collect(),
        )
    }
}
impl App {
    pub(super) fn accept_bot_form(&mut self, data: &Value) {
        let Some(click) = self
            .bots
            .last
            .as_ref()
            .filter(|c| c.at.elapsed() < WAIT && self.bot_allowed(&c.room))
        else {
            return;
        };
        if self.bots.form.is_some() || flag(&self.active, "is_dm") != click.key.is_some() {
            return;
        }
        let parsed;
        let form = if let Some(key) = click.key {
            let Some(bot) = click.bot.filter(|id| data["botId"] == *id) else {
                return;
            };
            let Some(cipher) = self
                .dm
                .bot_cipher(&self.active, bot)
                .filter(|c| c.id() == key)
            else {
                return;
            };
            let Some(v) = cipher.bot_form(s(data, "sealed")) else {
                return;
            };
            parsed = v;
            &parsed
        } else {
            if !data["sealed"].is_null() {
                return;
            }
            data
        };
        self.bots.form = Form::parse(data, form, click.key.is_some());
    }
    pub(super) fn submit_bot_form(&mut self) {
        let Some(click) = &self.bots.last else { return };
        let Some(f) = self.bots.form.as_ref() else {
            return;
        };
        if !self.bot_allowed(&click.room)
            || f.sending.is_some()
            || f.opened.elapsed() >= FORM_TIME
            || !f.complete()
            || flag(&self.active, "is_dm") != click.key.is_some()
        {
            return;
        }
        let payload = if let Some(key) = click.key {
            let Some(cipher) = click
                .bot
                .and_then(|id| self.dm.bot_cipher(&self.active, id))
                .filter(|c| c.id() == key)
            else {
                return;
            };
            let Ok(sealed) =
                cipher.encrypt(&json!({"custom_id":f.action,"fields":f.answers()}).to_string())
            else {
                return;
            };
            json!({"formId":f.id,"sealed":sealed})
        } else {
            json!({"formId":f.id,"fields":f.answers()})
        };
        let id = self.request("submit-bot-modal", payload);
        if let Some(f) = self.bots.form.as_mut() {
            f.problem.clear();
            f.sending = Some((id, Instant::now()));
        }
    }
    pub(crate) fn bot_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(c) = &self.bots.last else { return };
        if !self.bot_allowed(&c.room) || self.bots.form.is_none() && c.at.elapsed() >= WAIT {
            if c.pending.is_some() {
                self.status =
                    "Bot action unconfirmed. Check the message before trying again.".into();
            }
            self.bots = Default::default();
            return;
        }
        let Some(f) = &mut self.bots.form else {
            ctx.request_repaint_after(WAIT.saturating_sub(c.at.elapsed()));
            return;
        };
        if f.opened.elapsed() >= FORM_TIME {
            self.status = "This bot form has expired.".into();
            self.bots = Default::default();
            return;
        }
        ctx.request_repaint_after(FORM_TIME.saturating_sub(f.opened.elapsed()));
        if let Some((_, start)) = f.sending {
            if let Some(left) = WAIT.checked_sub(start.elapsed()) {
                ctx.request_repaint_after(left);
            } else {
                f.problem = "No confirmation. Check with the bot before trying again.".into();
            }
        }
        let mut close = false;
        let mut send = false;
        let modal = w::dialog::modal(ctx, eg::Id::new(("bot-form", self.session_id, &f.id)), p)
            .frame(w::panel(p).inner_margin(16))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 76.).clamp(210., 450.));
                ui.horizontal_wrapped(|ui| {
                    ui.label(w::glyph(i::BOT, 18., p.accent));
                    ui.label(bold(format!("Bot form · {}", f.from), 14.).color(p.secondary));
                });
                ui.label(bold(&f.title, 19.).color(p.text));
                ui.colored_label(
                    p.secondary,
                    "Answers go to this bot. Never share passwords, login codes or recovery keys.",
                );
                ui.separator();
                ui.add_enabled_ui(f.sending.is_none(), |ui| {
                    eg::ScrollArea::vertical()
                        .max_height((ctx.content_rect().height() - 265.).max(92.))
                        .show(ui, |ui| {
                            for (n, field) in f.fields.iter_mut().enumerate() {
                                ui.push_id(n, |ui| {
                                    let suffix = if field.required { "" } else { " (optional)" };
                                    ui.label(bold(format!("{}{suffix}", field.label), 14.));
                                    let input = if field.multi {
                                        eg::TextEdit::multiline(&mut field.text).desired_rows(3)
                                    } else {
                                        eg::TextEdit::singleline(&mut field.text)
                                    };
                                    ui.edit(
                                        input
                                            .hint_text(&field.hint)
                                            .char_limit(field.max)
                                            .desired_width(ui.available_width() - 14.),
                                    );
                                    if field.min > 0
                                        || field.max < 100
                                        || field.text.encode_utf16().count() > field.max
                                    {
                                        ui.weak(format!("{}–{} characters", field.min, field.max));
                                    }
                                    ui.add_space(5.);
                                });
                            }
                        });
                });
                if !f.problem.is_empty() {
                    ui.colored_label(p.danger, &f.problem);
                }
                ui.separator();
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    let title = if f.sending.is_some() {
                        "Submitted"
                    } else {
                        "Send to bot"
                    };
                    send = w::hand(ui.add_enabled(
                        f.sending.is_none() && f.complete(),
                        eg::Button::new(bold(title, 14.).color(p.on_accent)).fill(p.accent),
                    ))
                    .clicked();
                    close = w::hand(ui.button(if f.sending.is_some() {
                        "Close"
                    } else {
                        "Cancel"
                    }))
                    .clicked();
                });
            });
        if close || modal.should_close() {
            self.bots = Default::default();
        } else if send {
            self.submit_bot_form();
        }
    }
}
