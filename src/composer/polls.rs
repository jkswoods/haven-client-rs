use super::*;
use crate::widgets::EditMenu as _;
use crate::{flag, theme::bold, Value, R};

#[derive(Default)]
pub(super) struct Pending {
    room: String,
    started: Option<Instant>,
    problem: String,
}
pub(super) struct Poll {
    question: String,
    answers: Vec<String>,
    multiple: bool,
    anonymous: bool,
}
impl Poll {
    pub fn new(question: &str) -> Self {
        Self {
            question: question.into(),
            answers: vec![String::new(); 2],
            multiple: false,
            anonymous: false,
        }
    }
    fn payload(&self, max: usize) -> Result<Value, &'static str> {
        let question = self.question.trim();
        let answers = self
            .answers
            .iter()
            .map(|a| a.trim())
            .filter(|a| !a.is_empty())
            .collect::<Vec<_>>();
        if question.is_empty() || question.encode_utf16().count() > 300 {
            return Err("Enter a question up to 300 characters.");
        }
        if !(2..=max).contains(&answers.len()) {
            return Err("Add at least two answers within the server limit.");
        }
        if answers.iter().any(|s| s.encode_utf16().count() > 100) {
            return Err("Use up to 100 characters per answer.");
        }
        let unique = answers
            .iter()
            .map(|s| s.to_lowercase())
            .collect::<std::collections::HashSet<_>>();
        if unique.len() != answers.len() {
            return Err("Give each option a different answer.");
        }
        Ok(
            json!({"question":question,"options":answers,"multiVote":self.multiple,"anonymous":self.anonymous}),
        )
    }
}
impl App {
    pub(super) fn check_poll(&mut self) {
        let pending = &mut self.options.polls;
        if pending
            .started
            .is_some_and(|v| v.elapsed() > Duration::from_secs(12) || self.retry.is_some())
        {
            pending.problem = "No reply. Check the channel before posting again.".into();
            pending.started = None;
        }
    }
    pub(super) fn poll_receipt(&mut self, event: &str, data: &Value) {
        let pending = &mut self.options.polls;
        if pending.started.is_none() {
            return;
        }
        if event == "error-msg" {
            pending.problem = crate::chat::preview(data.as_str().unwrap_or("Poll rejected."), 160);
            pending.started = None;
            return;
        }
        if data["channelCode"] == pending.room
            && data["message"]["user_id"] == self.identity["id"]
            && data["message"]["poll"].is_object()
        {
            if self.active["code"] == pending.room
                && matches!(self.options.sheet, Some(Sheet::Poll(_)))
            {
                self.options.sheet = None;
                self.nav.scroll_latest = true;
            }
            *pending = Pending::default();
        }
    }
    pub(super) fn poll_editor(&mut self, ui: &mut eg::Ui, p: Palette, poll: &mut Poll) -> bool {
        if flag(&self.active, "is_dm") || !self.text_post() {
            return true;
        }
        let max = if self.nav.max_poll_options < 2 {
            10
        } else {
            self.nav.max_poll_options.min(25)
        };
        let pending = self.options.polls.started.is_some();
        ui.add_enabled_ui(!pending, |ui| {
            ui.set_width(ui.available_width());
            ui.label(bold("Question", 15.));
            ui.edit(
                eg::TextEdit::singleline(&mut poll.question)
                    .char_limit(300)
                    .hint_text("What would you like to ask?")
                    .desired_width(f32::INFINITY)
                    .margin(9),
            );
            ui.add_space(8.);
            ui.label(bold("Answers", 15.));
            let mut remove = None;
            let count = poll.answers.len();
            for (n, value) in poll.answers.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.edit(
                        eg::TextEdit::singleline(value)
                            .id_salt(("answer", n))
                            .char_limit(100)
                            .hint_text(format!("Option {}", n + 1))
                            .desired_width(ui.available_width() - 57.)
                            .margin(8),
                    );
                    if count > 2 && w::tool(ui, p, i::X, "Remove answer", false).clicked() {
                        remove = Some(n);
                    }
                });
            }
            if let Some(n) = remove {
                poll.answers.remove(n);
            }
            if count < max && w::hand(ui.button("+ Add answer")).clicked() {
                poll.answers.push(String::new());
            }
            ui.add_space(7.);
            w::hand(ui.checkbox(&mut poll.multiple, "Allow multiple answers"));
            w::hand(ui.checkbox(&mut poll.anonymous, "Anonymous voting"));
        });
        ui.add_space(8.);
        if !self.options.delivery.plain()
            || self.nav.reply.is_some()
            || self.files.pending.is_some()
        {
            ui.colored_label(p.secondary,"A poll is a separate post. Attachments, replies and delivery options stay with your draft.");
        }
        if pending {
            ui.spinner();
            return false;
        }
        if !self.options.polls.problem.is_empty() {
            ui.colored_label(p.danger, &self.options.polls.problem);
        }
        let request = poll.payload(max);
        if let Err(e) = &request {
            ui.label(R::new(*e).size(13.).color(p.muted));
        }
        if ui
            .add_enabled_ui(request.is_ok() && self.retry.is_none(), |ui| {
                w::labeled(ui, p, i::CHART_NO_AXES_COLUMN, "Post poll", true, 136., 36.)
            })
            .inner
            .clicked()
        {
            if let Ok(payload) = request {
                self.options.polls = Pending {
                    room: s(&self.active, "code").to_owned(),
                    started: Some(Instant::now()),
                    problem: String::new(),
                };
                self.emit("create-poll", payload);
            }
        }
        false
    }
    pub(crate) fn poll_card(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        m: &Value,
        search: bool,
    ) -> Option<Action> {
        let poll = &m["poll"];
        let answers = poll["options"].as_array()?;
        let mut result = None;
        let can_vote =
            !search && !flag(&self.active, "is_dm") && self.retry.is_none() && self.can_post();
        let total = poll["totalVotes"].as_u64().unwrap_or_default();
        let width = ui.available_width().min(443.);
        w::dim(p).inner_margin(12).show(ui, |ui| {
            ui.set_width((width - 24.).max(108.));
            ui.label(bold(s(poll, "question"), 16.));
            let mut label = if flag(poll, "multiVote") {
                "Choose one or more".to_owned()
            } else {
                "Choose one".into()
            };
            if flag(poll, "anonymous") {
                label.push_str("  ·  Anonymous");
            }
            ui.label(R::new(label).size(12.).color(p.secondary));
            ui.add_space(4.);
            for (n, answer) in answers.iter().take(25).enumerate() {
                let votes = poll["votes"][n.to_string()]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let chosen = votes.iter().any(|u| {
                    u["user_id"] == self.identity["id"]
                        && u["user_id"].as_i64().is_some_and(|id| id > 0)
                });
                let ratio = (votes.len() as f32 / total.max(1) as f32).clamp(0., 1.);
                let text = answer.as_str().unwrap_or_default();
                let galley = ui.painter().layout(
                    text.to_owned(),
                    eg::FontId::proportional(14.),
                    p.text,
                    (ui.available_width() - 80.).max(56.),
                );
                let (rect, r) = ui.allocate_exact_size(
                    eg::vec2(ui.available_width(), (galley.size().y + 16.).max(36.)),
                    if can_vote {
                        eg::Sense::click()
                    } else {
                        eg::Sense::hover()
                    },
                );
                ui.painter().rect_filled(
                    rect,
                    7,
                    if r.hovered() && can_vote {
                        p.hover
                    } else {
                        p.input
                    },
                );
                if ratio > 0. {
                    let bar = eg::Rect::from_min_size(
                        rect.min,
                        eg::vec2(rect.width() * ratio, rect.height()),
                    );
                    ui.painter().rect_filled(
                        bar,
                        7,
                        if chosen {
                            p.accent.gamma_multiply(0.25)
                        } else {
                            p.text.gamma_multiply(0.07)
                        },
                    );
                }
                w::icon(
                    ui.painter(),
                    rect.left_center() + eg::vec2(17., 0.),
                    if chosen { i::CIRCLE_CHECK } else { i::CIRCLE },
                    15.,
                    if chosen { p.accent } else { p.muted },
                );
                ui.painter().galley(
                    rect.left_center() + eg::vec2(33., -galley.size().y / 2.),
                    galley,
                    p.text,
                );
                ui.painter().text(
                    rect.right_center() - eg::vec2(10., 0.),
                    eg::Align2::RIGHT_CENTER,
                    votes.len().to_string(),
                    eg::FontId::proportional(13.),
                    p.secondary,
                );
                if can_vote {
                    r.widget_info(|| {
                        eg::WidgetInfo::selected(eg::WidgetType::Button, r.enabled(), chosen, text)
                    });
                    let hint = if chosen { "Remove your vote" } else { "Vote" };
                    if w::hand(r).on_hover_text(hint).clicked() {
                        result = Some(Action::Vote(n, chosen));
                    }
                }
            }
            ui.label(
                R::new(format!("{total} vote{}", if total == 1 { "" } else { "s" }))
                    .size(12.)
                    .color(p.muted),
            );
        });
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_before_posting_and_respects_the_server_limit() {
        let mut poll = Poll::new("Which day?");
        assert!(poll.payload(10).is_err());
        poll.answers = vec!["Mon".into(), " mon ".into()];
        assert!(poll.payload(10).is_err());
        poll.answers = vec!["Mon".into(), "Tue".into(), "Wed".into()];
        assert!(poll.payload(2).is_err());
        poll.anonymous = true;
        assert_eq!(poll.payload(5).unwrap()["anonymous"], true);
    }
}
