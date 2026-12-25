//! Two opt-in global toggles. A hotkey is registered only for the joined
//! call and fires once per physical press. Rebinding drains the old queue.
use super::{
    platform::{self, Binding, Recorder, Shortcuts},
    *,
};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, HotKeyState};
use std::{fs, sync::Mutex};

const LABELS: [&str; 2] = ["Toggle microphone", "Toggle deafen"];
type Slots = [Option<Binding>; 2];
fn path() -> std::path::PathBuf {
    crate::configuration().join("call-shortcuts.json")
}
fn allowed(binding: &Binding, other: Option<&Binding>, app: &App) -> bool {
    binding.call_key()
        && binding.hotkey().is_some_and(|key| {
            key != platform::screenshot_key()
                && other.and_then(Binding::hotkey) != Some(key)
                && (!app.board.enabled() || app.board.prefs.shortcut.hotkey() != Some(key))
                && (!app.devices.global_talk() || !binding.conflicts(app.devices.global_key))
        })
}
#[derive(PartialEq)]
struct Target {
    session: u64,
    call: Instant,
    keys: [Option<HotKey>; 2],
}
#[derive(Default)]
pub(super) struct Gate {
    keys: [Option<u32>; 2],
    down: [bool; 2],
    // An action queued during an earlier call can never enter a new one.
    presses: std::collections::VecDeque<(usize, Instant)>,
}
impl Gate {
    pub(super) fn event(&mut self, event: &GlobalHotKeyEvent, now: Instant) -> bool {
        let Some(slot) = self.keys.iter().position(|k| *k == Some(event.id)) else {
            return false;
        };
        match event.state {
            HotKeyState::Pressed if !self.down[slot] => {
                self.down[slot] = true;
                if self.presses.len() < 4 {
                    self.presses.push_back((slot, now));
                }
            }
            HotKeyState::Released => self.down[slot] = false,
            _ => {}
        }
        true
    }
    pub(super) fn bind(&mut self, keys: [Option<HotKey>; 2]) {
        *self = Self {
            keys: keys.map(|k| k.map(|v| v.id())),
            ..Default::default()
        };
    }
    pub(super) fn next(&mut self, now: Instant) -> Option<usize> {
        while let Some((slot, t)) = self.presses.pop_front() {
            if now.saturating_duration_since(t) <= Duration::from_millis(650) {
                return Some(slot);
            }
        }
        None
    }
}
pub(super) type Input = Arc<Mutex<Gate>>;
pub(crate) struct Toggles {
    bindings: Slots,
    target: Option<Target>,
    recorder: Recorder,
    editing: Option<usize>,
    error: String,
    failed: bool,
}
impl Default for Toggles {
    fn default() -> Self {
        let mut bindings = fs::read(path())
            .ok()
            .and_then(|b| serde_json::from_slice::<Slots>(&b).ok())
            .unwrap_or_default();
        for item in &mut bindings {
            if !item.as_ref().is_some_and(Binding::call_key) {
                *item = None;
            }
        }
        Self {
            bindings,
            target: None,
            recorder: Recorder::default(),
            editing: None,
            error: String::new(),
            failed: false,
        }
    }
}
impl Toggles {
    pub fn clear(&mut self) {
        self.recorder = Default::default();
        self.editing = None;
    }
    pub fn recording(&self) -> bool {
        self.editing.is_some()
    }
    pub fn input(&mut self, input: &mut eg::RawInput) {
        self.recorder.input(input);
    }
    fn save(&mut self) {
        let root = crate::configuration();
        let tmp = root.join("call-shortcuts.json.tmp");
        self.failed = fs::create_dir_all(&root)
            .and_then(|_| fs::write(&tmp, serde_json::to_vec(&self.bindings)?))
            .and_then(|_| fs::rename(&tmp, path()))
            .is_err();
    }
    pub fn page(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        w::caption(ui, p, "Global call shortcuts");
        w::dialog::group(ui, p, |ui| {
            w::dialog::hint(ui,p,"Available during calls, including in games. Record a function key or a keyboard combination.");
            for (slot, label) in LABELS.iter().enumerate() {
                ui.push_id(slot, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(bold(*label, 14.).color(p.text));
                        if self.editing == Some(slot) {
                            if let Some(key) = self.recorder.command_candidate() {
                                w::keycap(ui, p, &key.label());
                                if allowed(key, self.bindings[1 - slot].as_ref(), app) {
                                    if w::hand(ui.button("Use")).clicked() {
                                        self.bindings[slot] = Some(key.clone());
                                        self.save();
                                        self.clear();
                                    }
                                } else {
                                    ui.colored_label(p.danger, "Unavailable or already assigned.");
                                }
                            } else if self.recorder.active() {
                                ui.colored_label(p.accent, "Press keys…");
                            } else {
                                self.clear();
                            }
                            if self.recording() && self.recorder.cancel_command(ui) {
                                self.clear();
                            }
                        } else {
                            if let Some(key) = &self.bindings[slot] {
                                w::keycap(ui, p, &key.label());
                            }
                            if w::hand(ui.add_enabled(!self.recording(), eg::Button::new("Record")))
                                .clicked()
                            {
                                self.editing = Some(slot);
                                self.recorder.begin_command();
                            }
                            if self.bindings[slot].is_some()
                                && w::hand(ui.button("Clear")).clicked()
                            {
                                self.bindings[slot] = None;
                                self.save();
                            }
                        }
                    });
                });
            }
            if !self.error.is_empty() {
                ui.colored_label(p.danger, &self.error);
            }
            if self.failed {
                ui.colored_label(p.danger, "Couldn’t save these shortcuts on this device.");
            }
            w::dialog::hint(
                ui,
                p,
                "Set hold-to-talk and push-to-mute under Voice → Input mode.",
            );
        });
    }
    pub(super) fn update(
        &mut self,
        ctx: &eg::Context,
        app: &mut App,
        keys: &mut Option<Shortcuts>,
        rebind: bool,
    ) {
        let mut conflict = false;
        let next = app
            .call
            .as_ref()
            .filter(|v| {
                v.joined()
                    && app.connected
                    && app.retry.is_none()
                    && !app.board.recorder.active()
                    && !self.recording()
            })
            .and_then(|call| {
                let shortcuts = std::array::from_fn(|slot| {
                    let b = self.bindings[slot].as_ref()?;
                    if !allowed(b, self.bindings[1 - slot].as_ref(), app) {
                        conflict = true;
                        return None;
                    }
                    b.hotkey()
                });
                shortcuts.iter().any(Option::is_some).then_some(Target {
                    session: app.session_id.0,
                    call: call.start,
                    keys: shortcuts,
                })
            });
        if self.target != next || rebind {
            self.target = next;
            self.error.clear();
            if let Some(manager) = keys.as_mut() {
                manager.clear_toggles();
            }
            if let Some(target) = &self.target {
                if keys.is_none() {
                    match Shortcuts::new(ctx) {
                        Ok(m) => *keys = Some(m),
                        Err(e) => {
                            self.error = e;
                            return;
                        }
                    }
                }
                if let Some(manager) = keys {
                    if let Err(index) = manager.bind_toggles(target.keys) {
                        self.error = format!(
                            "{} is unavailable on this desktop. Try another combination.",
                            LABELS[index]
                        );
                    }
                }
            }
        }
        if conflict {
            self.error = "A voice shortcut conflicts with another Haven control.".into();
        }
        if self.target.is_none() {
            return;
        }
        let (Some(manager), Some(call)) = (keys, app.call.as_ref()) else {
            return;
        };
        let now = Instant::now();
        let next = || manager.toggles.lock().ok().and_then(|mut g| g.next(now));
        while let Some(slot) = next() {
            if call.audio.private() {
                continue;
            }
            match slot {
                0 if !call.audio.deaf.load(Relaxed) => call.mute(!call.audio.mute.load(Relaxed)),
                1 => call.deafen(!call.audio.deaf.load(Relaxed)),
                _ => {}
            }
        }
    }
}

#[test]
fn held_keys_repeat_once_and_old_or_late_events_never_toggle_a_new_call() {
    use global_hotkey::hotkey::Code;
    let mut g = Gate::default();
    let key = HotKey::new(None, Code::F7);
    g.bind([Some(key), None]);
    let now = Instant::now();
    let press = GlobalHotKeyEvent {
        id: key.id(),
        state: HotKeyState::Pressed,
    };
    let release = GlobalHotKeyEvent {
        id: key.id(),
        state: HotKeyState::Released,
    };
    for _ in 0..4 {
        assert!(g.event(&press, now));
    }
    assert_eq!(g.next(now), Some(0));
    assert_eq!(g.next(now), None);
    g.event(&release, now);
    g.event(&press, now);
    assert_eq!(g.next(now + Duration::from_secs(2)), None);
    g.event(&release, now);
    g.event(&press, now);
    g.bind([None, Some(key)]);
    assert_eq!(g.next(now), None);
    g.event(&press, now);
    assert_eq!(g.next(now), Some(1));
}
#[test]
fn reject_typing_and_duplicate_shortcuts() {
    let app = App::default();
    let mut key = Binding {
        modifier: platform::Modifier::Function,
        key: "Y".into(),
    };
    assert!(!allowed(&key, None, &app));
    key.key = "F7".into();
    assert!(allowed(&key, None, &app));
    assert!(!allowed(&key, Some(&key), &app));
}
