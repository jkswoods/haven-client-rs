use super::*;
use crate::{eg, theme::bold, widgets as w};
use std::time::{Duration, Instant};

pub(super) struct Question {
    key: String,
    title: String,
    message: String,
    start: Instant,
}

fn limited(raw: &str, n: usize) -> String {
    raw.chars()
        .take(n)
        .map(|c| {
            if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                ' '
            } else {
                c
            }
        })
        .collect()
}
impl Question {
    pub(super) fn new(key: &str, request: &Value) -> Self {
        Self {
            key: key.into(),
            title: limited(s(request, "title"), 80),
            message: limited(s(request, "message"), 360),
            start: Instant::now(),
        }
    }
    fn draw(&self, ctx: &eg::Context, p: Palette) -> Option<bool> {
        let mut answer = None;
        let elapsed = self.start.elapsed();
        let timeout = Duration::from_secs(90);
        if elapsed >= timeout {
            return Some(false);
        }
        ctx.request_repaint_after(timeout - elapsed);
        let response = w::dialog::modal(ctx, eg::Id::new(("script-question", self.start)), p)
            .frame(w::panel(p).inner_margin(18))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 82.).clamp(220., 436.));
                ui.label(bold("Plugin request", 18.));
                let name = self.key.rsplit(':').next().unwrap_or("Plugin");
                ui.add(
                    eg::Label::new(eg::RichText::new(limited(name, 80)).color(p.secondary))
                        .truncate(),
                );
                eg::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 220.).clamp(60., 218.))
                    .show(ui, |ui| {
                        w::dialog::group(ui, p, |ui| {
                            ui.label(bold(&self.title, 15.));
                            ui.label(&self.message);
                        });
                    });
                w::dialog::hint(
                    ui,
                    p,
                    "Only your yes or no answer goes back to this plugin.",
                );
                ui.horizontal(|ui| {
                    if w::hand(ui.button("Cancel")).clicked() {
                        answer = Some(false);
                    }
                    if w::hand(ui.button(bold("Confirm", 14.).color(p.accent))).clicked() {
                        answer = Some(true);
                    }
                });
            });
        if response.should_close() {
            Some(false)
        } else {
            answer
        }
    }
}
impl Manager {
    pub(crate) fn same_room(&self, active: &Value) -> bool {
        self.room.as_ref().is_some_and(|(id, code)| {
            active["id"] == *id && active["code"] == *code && !crate::chat::restricted(active)
        })
    }
    pub(super) fn invalidate(&mut self) {
        self.scope = self.scope.wrapping_add(1);
        self.room = None;
        self.question = None;
        self.draft.clear();
        self.draft_source.clear();
        for proc in self.scripts.values_mut() {
            proc.actions.clear();
            proc.badges = Value::Null;
        }
    }
    pub(super) fn forget_script(&mut self, key: &str) {
        self.scripts.remove(key);
        if self.question.as_ref().is_some_and(|q| q.key == key) {
            self.question = None;
        }
        if self.draft_source == key {
            self.draft.clear();
            self.draft_source.clear();
        }
    }
    pub(super) fn ask_plugin(&mut self, ctx: &eg::Context) {
        let Some(q) = &self.question else {
            return;
        };
        if self.room.is_none() || self.prefs.safe || self.dirty {
            self.question = None;
            return;
        }
        let Some(proc) = self.scripts.get(&q.key) else {
            self.question = None;
            return;
        };
        if let Some(answer) = q.draw(ctx, self.palette) {
            if !proc.send(json!({"scope":self.scope,"answer":answer})) {
                self.notice = "The plugin is busy. Please retry the action.".into();
            }
            self.question = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use w::dialog::harness::Dialog;
    #[test]
    fn an_action_prompt_identifies_its_source_and_escape_declines() {
        for size in [eg::vec2(520., 480.), eg::vec2(1280., 800.)] {
            let question = Question::new(
                "local:Notes.plugin.js",
                &json!({"title":"Replace my note?","message":"x".repeat(600)}),
            );
            let mut screen = Dialog::new((question, None), size, |(q, out), ctx, p| {
                if out.is_none() {
                    *out = q.draw(ctx, p);
                }
            });
            assert!(screen.visible("Notes.plugin.js"));
            assert!(screen.visible("Confirm"));
            screen.key(eg::Key::Escape, eg::Modifiers::NONE);
            assert_eq!(screen.item.1, Some(false));
        }
    }
}
