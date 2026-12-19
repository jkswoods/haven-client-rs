//! An adjustment belongs to one specific stream, never the output device.
//! Restore what we changed, only if the app or user has left that change alone.
use std::collections::{HashMap, HashSet};

pub(super) struct Stream {
    pub id: String,
    pub active: bool,
    pub levels: Vec<f32>,
}
pub(super) trait Mixer {
    fn streams(&mut self, refresh: bool) -> Option<Vec<Stream>>;
    /// Return the values actually requested from the OS, including rounding.
    fn write(&self, id: &str, levels: &[f32]) -> Option<Vec<f32>>;
}

struct Adjustment {
    original: Vec<f32>,
    applied: Vec<f32>,
    percent: u8,
}
pub(super) struct Guard<M: Mixer> {
    backend: M,
    changed: HashMap<String, Adjustment>,
    manual: HashSet<String>,
}
impl<M: Mixer> Guard<M> {
    pub fn new(backend: M) -> Self {
        Self {
            backend,
            changed: HashMap::new(),
            manual: HashSet::new(),
        }
    }
    pub fn active(&self) -> bool {
        !self.changed.is_empty() || !self.manual.is_empty()
    }
    pub fn update(&mut self, percent: u8, refresh: bool) -> bool {
        let Some(streams) = self.backend.streams(refresh) else {
            return false;
        };
        let mut success = true;
        let mut live = HashSet::new();
        for Stream { id, active, levels } in streams {
            live.insert(id.clone());
            if self.manual.contains(&id) {
                continue;
            }
            let old = self.changed.get(&id);
            if let Some(old) = old {
                if old.applied.len() != levels.len()
                    || old
                        .applied
                        .iter()
                        .zip(&levels)
                        .any(|(a, b)| (a - b).abs() > 0.00001)
                {
                    self.changed.remove(&id);
                    self.manual.insert(id);
                    continue;
                }
            }
            let next = if active { percent.min(90) } else { 0 };
            if old.map_or(0, |a| a.percent) == next
                || levels.iter().any(|v| !v.is_finite() || *v < 0.)
            {
                continue;
            }
            let original = old.map_or(levels, |a| a.original.clone());
            if !original.iter().any(|v| *v > 0.) {
                continue;
            }
            let scale = f32::from(100 - next) / 100.;
            let desired: Vec<_> = original.iter().map(|v| v * scale).collect();
            let Some(applied) = self.backend.write(&id, &desired) else {
                // Keep the last successful values for the next restore attempt.
                success = false;
                continue;
            };
            if next == 0 {
                self.changed.remove(&id);
            } else {
                self.changed.insert(
                    id,
                    Adjustment {
                        original,
                        applied,
                        percent: next,
                    },
                );
            }
        }
        if refresh {
            // Session IDs are unique per instance. A closed stream no longer
            // owns a volume control and must never be mistaken for a new one.
            self.changed.retain(|id, _| live.contains(id));
        }
        if percent == 0 {
            self.manual.clear();
        }
        success
    }
}
impl<M: Mixer> Drop for Guard<M> {
    fn drop(&mut self) {
        // Includes leaving a call during speech and unexpected worker exit.
        for _ in 0..2 {
            if self.changed.is_empty() {
                break;
            }
            self.update(0, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    #[derive(Clone, Default)]
    struct Fake {
        apps: Rc<RefCell<HashMap<String, Vec<f32>>>>,
        writes: Rc<Cell<usize>>,
        fail: Rc<Cell<bool>>,
        paused: Rc<Cell<bool>>,
    }
    impl Mixer for Fake {
        fn streams(&mut self, _: bool) -> Option<Vec<Stream>> {
            Some(
                self.apps
                    .borrow()
                    .iter()
                    .map(|(id, levels)| Stream {
                        id: id.clone(),
                        active: !self.paused.get(),
                        levels: levels.clone(),
                    })
                    .collect(),
            )
        }
        fn write(&self, id: &str, levels: &[f32]) -> Option<Vec<f32>> {
            if self.fail.get() {
                return None;
            }
            self.writes.set(self.writes.get() + 1);
            self.apps
                .borrow_mut()
                .insert(id.to_owned(), levels.to_vec());
            Some(levels.to_vec())
        }
    }
    #[test]
    fn restores_on_silence_on_pause_and_on_exit_without_stacking() {
        let mixer = Fake::default();
        mixer.apps.borrow_mut().insert("Game".into(), vec![1., 0.5]);
        let mut guard = Guard::new(mixer.clone());
        assert!(!guard.active());
        for _ in 0..4 {
            assert!(guard.update(50, true));
        }
        assert_eq!(mixer.writes.get(), 1);
        assert_eq!(mixer.apps.borrow()["Game"], [0.5, 0.25]);
        guard.update(75, false);
        assert_eq!(mixer.apps.borrow()["Game"], [0.25, 0.125]);
        mixer.paused.set(true);
        guard.update(75, true);
        assert_eq!(mixer.apps.borrow()["Game"], [1., 0.5]);
        mixer.paused.set(false);
        guard.update(50, true);
        mixer.fail.set(true);
        assert!(!guard.update(0, true));
        assert!(guard.active());
        mixer.fail.set(false);
        assert!(guard.update(0, true));
        assert!(!guard.active());
        assert_eq!(mixer.apps.borrow()["Game"], [1., 0.5]);
        guard.update(75, true);
        drop(guard);
        assert_eq!(mixer.apps.borrow()["Game"], [1., 0.5]);
    }
    #[test]
    fn manual_override_wins_even_on_exit_and_new_apps_are_discovered() {
        let mixer = Fake::default();
        mixer.apps.borrow_mut().insert("A".into(), vec![0.75]);
        let mut guard = Guard::new(mixer.clone());
        guard.update(50, true);
        mixer.apps.borrow_mut().insert("A".into(), vec![0.33]);
        mixer.apps.borrow_mut().insert("B".into(), vec![0.5]);
        guard.update(75, true);
        guard.update(25, true);
        assert_eq!(mixer.apps.borrow()["A"], [0.33]);
        assert_eq!(mixer.apps.borrow()["B"], [0.375]);
        guard.update(0, true);
        assert_eq!(mixer.apps.borrow()["B"], [0.5]);
        assert_eq!(mixer.apps.borrow()["A"], [0.33]);
        guard.update(50, true);
        mixer.apps.borrow_mut().insert("A".into(), vec![0.65]);
        drop(guard);
        assert_eq!(mixer.apps.borrow()["A"], [0.65]);
        assert_eq!(mixer.apps.borrow()["B"], [0.5]);
    }
}
