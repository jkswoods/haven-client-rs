//! Personal, hands-free soundboard shortcuts. Only the profile that owns
//! this call may listen, and matches use normal clip playback and levels.
use super::{editor::Scope, *};
use crate::voice::{
    recording::Recording,
    words::{Listener, Sensitivity, Take, Word, MAX_TAKES, TAKES},
};
use std::path::PathBuf;
mod panel;
mod store;
#[cfg(test)]
mod tests;
use store::{Book, Rule};

const LIMIT: usize = 8;
const NAME_LIMIT: usize = 48;
const COOLDOWN: Duration = Duration::from_millis(2500);
const ECHO_TAIL: Duration = Duration::from_millis(450);

#[derive(Default)]
struct Draft {
    editing: Option<usize>,
    name: String,
    path: String,
    filter: String,
    takes: Vec<Take>,
    sensitivity: Sensitivity,
    candidate: Option<Take>,
}

struct Live {
    listener: Listener,
    // Indices into the profile, never the server's display order.
    rules: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Triggers {
    book: Book,
    file: Option<PathBuf>,
    live: Option<Live>,
    until: Option<Instant>,
    pub(super) automatic: Option<usize>,
    preload: bool,
    draft: Option<Draft>,
    remove: Option<usize>,
    recording: Option<Recording>,
    testing: bool,
    note: String,
    problem: Option<&'static str>,
}
impl Triggers {
    pub(super) fn load(scope: &str) -> Self {
        let path = crate::configuration()
            .join("profiles")
            .join(format!("{scope}-triggers.json"));
        match Book::read(&path) {
            Ok(book) => Self {
                book,
                file: Some(path),
                ..Default::default()
            },
            Err(_) => Self {
                problem: Some("Couldn’t load your voice triggers. They’re off."),
                ..Default::default()
            },
        }
    }
    fn save(&mut self, book: Book) -> bool {
        self.live = None;
        let Some(path) = self.file.as_ref() else {
            return false;
        };
        if book.write(path).is_err() {
            self.problem = Some(
                "Couldn’t save triggers. They’re off for now. Check disk space and try again.",
            );
            return false;
        }
        self.problem = None;
        self.book = book;
        self.close();
        true
    }
    pub(super) fn recording(&self) -> bool {
        self.recording.is_some()
    }
    pub(super) fn cancel(&mut self) {
        self.recording = None;
        self.testing = false;
    }
    pub(super) fn close(&mut self) {
        self.cancel();
        self.draft = None;
        self.remove = None;
        self.note.clear();
    }
    pub(super) fn detach(&mut self) {
        self.live = None;
        self.automatic = None;
        self.preload = false;
    }
    pub(super) fn interrupt(&mut self) {
        self.live = None;
        self.automatic = None;
        let end = Instant::now() + ECHO_TAIL;
        self.until = Some(self.until.map_or(end, |old| old.max(end)));
    }
    fn enabled(&self) -> bool {
        self.problem.is_none() && !self.book.paused && self.book.rules.iter().any(|r| r.enabled)
    }
    fn cooling(&self) -> bool {
        self.until.is_some_and(|t| t > Instant::now())
    }
    pub(super) fn replace(&mut self, old: &str, new: &str) {
        if old != new && valid(new) && self.book.rules.iter().any(|r| r.path == old) {
            let mut book = self.book.clone();
            for rule in &mut book.rules {
                if rule.path == old {
                    rule.path = new.to_owned();
                }
            }
            self.save(book);
        }
    }
    fn edit(&mut self, index: Option<usize>, selected: Option<&Clip>) {
        self.live = None;
        self.close();
        let mut draft = Draft::default();
        if let Some(rule) = index.and_then(|n| self.book.rules.get(n)) {
            draft.editing = index;
            draft.name = rule.name.clone();
            draft.path = rule.path.clone();
            draft.takes = rule.word.takes().cloned().collect();
            draft.sensitivity = rule.word.sensitivity;
        } else if let Some(clip) = selected {
            draft.path = clip.path.clone();
        }
        self.draft = Some(draft);
    }
    fn finish_take(&mut self, result: Result<Vec<f32>, String>) -> bool {
        self.recording = None;
        let testing = std::mem::take(&mut self.testing);
        let Some(draft) = &mut self.draft else {
            return false;
        };
        draft.candidate = None;
        let take = match result.and_then(|samples| Take::learn(&samples).map_err(String::from)) {
            Ok(take) => take,
            Err(e) => {
                self.note = e;
                return false;
            }
        };
        if testing {
            let Some(word) = Word::trained(&draft.takes, draft.sensitivity) else {
                return false;
            };
            let matched = word.matches(&take);
            if word.can_learn(&take) {
                draft.candidate = Some(take);
            }
            if matched {
                self.note = "Matched! Playing privately.".into();
                return true;
            }
            self.note = if draft.candidate.is_some() {
                "Nearly matched. Keep this example to teach Haven how you said it."
            } else if draft.sensitivity != Sensitivity::More {
                "No match. Try More sensitivity or record the phrase again."
            } else {
                "No match. Record the examples again at your usual speaking pace."
            }
            .into();
        } else if draft.takes.iter().any(|prev| !prev.consistent(&take)) {
            self.note = "That sounded different. Try the same phrase and pace.".into();
        } else if draft.takes.len() < TAKES {
            draft.takes.push(take);
            self.note.clear();
        }
        false
    }

    fn commit(&mut self, clips: &[Clip]) -> Result<(), &'static str> {
        let draft = self.draft.as_ref().ok_or("Choose a trigger.")?;
        self.book.validate_name(&draft.name, draft.editing)?;
        if !clips.iter().any(|c| c.path == draft.path && valid(&c.path)) {
            return Err("Choose an available sound.");
        }
        let word =
            Word::trained(&draft.takes, draft.sensitivity).ok_or("Record three examples first.")?;
        if !word.valid() {
            return Err("Try recording the phrase again at a steady pace.");
        }
        if self
            .book
            .rules
            .iter()
            .enumerate()
            .any(|(i, r)| Some(i) != draft.editing && word.overlaps(&r.word))
        {
            return Err("This sounds too much like an existing trigger. Try a different phrase.");
        }
        let mut book = self.book.clone();
        let mut rule = Rule {
            name: draft.name.trim().to_owned(),
            path: draft.path.clone(),
            enabled: true,
            word,
        };
        match draft.editing {
            Some(n) if n < book.rules.len() => {
                rule.enabled = book.rules[n].enabled;
                book.rules[n] = rule;
            }
            None if book.rules.len() < LIMIT => book.rules.push(rule),
            _ => return Err("Remove a trigger before adding another."),
        }
        if self.save(book) {
            Ok(())
        } else {
            Err("Your examples are still here. Try saving again.")
        }
    }
}

impl Board {
    pub(crate) fn trigger_pause_option(&self) -> Option<bool> {
        let t = &self.triggers;
        (t.problem.is_none() && t.draft.is_none() && t.book.rules.iter().any(|r| r.enabled))
            .then_some(!t.book.paused)
    }
    pub(crate) fn pause_triggers(&mut self, pause: bool, call: Option<&Voice>) {
        if pause && self.triggers.automatic.is_some() {
            self.stop(call);
        }
        let mut book = self.triggers.book.clone();
        book.paused = pause;
        self.triggers.save(book);
        self.prepared = false;
    }
    pub(super) fn trigger_cache(&mut self, allowed: bool) -> bool {
        let live = allowed && self.triggers.enabled();
        if !live {
            self.triggers.live = None;
        }
        let preload = live || self.open && self.tab == Tab::Triggers;
        if preload != self.triggers.preload {
            self.prepared = false;
            self.triggers.preload = preload;
        }
        live
    }
    pub(super) fn trigger_sounds(&self) -> impl Iterator<Item = usize> + '_ {
        let triggers = &self.triggers;
        triggers
            .book
            .rules
            .iter()
            .filter(|r| triggers.preload && r.enabled && !triggers.book.paused)
            .map(|r| &r.path)
            .chain(triggers.draft.iter().map(|d| &d.path))
            .filter_map(|path| self.list.iter().position(|c| &c.path == path))
    }
    pub(super) fn pump_triggers(&mut self, ctx: &eg::Context, call: &Voice) {
        if let Some(end) = self.triggers.until {
            if let Some(wait) = end.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(wait);
            } else {
                self.triggers.until = None;
            }
        }
        if call.audio.silent()
            || self.triggers.cooling()
            || self.prefs.level == 0
            || self.manual_pending()
            || self.playback.is_some()
            || self.editor.audition.is_some()
            || self.triggers.draft.is_some()
            || self.triggers.recording()
            || self.open && matches!(self.tab, Tab::Game | Tab::Add)
        {
            self.triggers.live = None;
            return;
        }
        let t = &mut self.triggers;
        let ready = |path: &str| {
            matches!(self.cache.get(path), Some(Sample::Ready(_)))
                && self.prefs.edits.get(path).is_none_or(|e| e.level > 0)
                && self.list.iter().any(|c| c.path == path && c.level > 0.)
        };
        let active = || {
            t.book
                .rules
                .iter()
                .enumerate()
                .filter(|(_, r)| r.enabled && ready(&r.path))
                .map(|(i, _)| i)
        };
        if t.live.as_ref().is_none_or(|l| {
            !l.listener.belongs_to(&call.audio) || !active().eq(l.rules.iter().copied())
        }) {
            t.live = None;
            let rules = active().collect::<Vec<_>>();
            if rules.is_empty() {
                return;
            }
            let words = rules
                .iter()
                .map(|&i| t.book.rules[i].word.clone())
                .collect();
            match Listener::start(&call.audio, words, ctx) {
                Ok(listener) => t.live = Some(Live { listener, rules }),
                Err(e) => t.problem = Some(e),
            }
            return;
        }
        let Some(live) = &t.live else { return };
        let Some(index) = live.listener.poll(&call.audio) else {
            return;
        };
        let Some(&rule_id) = live.rules.get(index) else {
            return;
        };
        let Some(rule) = t.book.rules.get(rule_id) else {
            return;
        };
        let Some(id) = self.list.iter().position(|c| c.path == rule.path) else {
            return;
        };
        // Never queue a voice match for a network download. The manual
        // path applies local trim, server gain and normal speech ducking.
        t.live = None;
        if let Err(error) = self.play(id, Some(call), "", false) {
            self.triggers.note = error;
        } else {
            self.triggers.automatic = Some(rule_id);
            self.triggers.until = Some(Instant::now() + COOLDOWN);
        }
    }
}
