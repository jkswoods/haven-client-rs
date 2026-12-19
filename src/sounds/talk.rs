//! Only an explicitly registered function key can open a background mic.
//! Key-up shuts the gate directly. Opening it requires a fresh event and
//! continued approval from the UI, the same call and the audio controls.
use super::{
    platform::{Binding, Modifier},
    *,
};
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use std::sync::Weak;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Target {
    number: u8,
    session: u64,
    call: Instant,
}

impl Target {
    pub fn new(app: &App, current: bool) -> Option<Self> {
        if !current
            || !app.connected
            || !app.devices.global_talk()
            || app.devices.devices.listen_only
            || app.retry.is_some()
        {
            return None;
        }
        let call = app.call.as_ref().filter(|c| c.joined())?;
        let number = app.devices.global_key.filter(|n| (1..=11).contains(n))?;
        Some(Self {
            session: app.session_id.0,
            call: call.start,
            number,
        })
    }

    pub fn binding(&self) -> Binding {
        Binding {
            modifier: Modifier::Function,
            key: format!("F{}", self.number),
        }
    }
}

#[derive(Default)]
pub(super) struct Gate {
    id: Option<u32>,
    controls: Weak<Controls>,
    enabled: bool,
    down: Option<Instant>,
    last: Option<Instant>,
    blocked: bool,
}

impl Gate {
    pub fn bind(&mut self, id: u32, controls: &Arc<Controls>) {
        self.clear();
        self.id = Some(id);
        self.controls = Arc::downgrade(controls);
    }
    pub fn clear(&mut self) {
        if let Some(c) = self.controls.upgrade() {
            c.hold(false);
        }
        *self = Self::default();
    }
    pub fn event(&mut self, event: &GlobalHotKeyEvent, now: Instant) -> bool {
        if self.id != Some(event.id) {
            return false;
        }
        match event.state {
            HotKeyState::Pressed => {
                if self.down.is_none() {
                    self.blocked =
                        !self.enabled || self.controls.upgrade().is_none_or(|c| c.silent());
                    self.down = Some(now);
                    self.last = None;
                }
            }
            HotKeyState::Released => {
                if let Some(c) = self.controls.upgrade() {
                    c.hold(false);
                }
                self.down = None;
                self.last = None;
                self.blocked = false;
            }
        }
        true
    }
    pub fn refresh(&mut self, allowed: bool, now: Instant) -> bool {
        let Some(c) = self.controls.upgrade() else {
            return false;
        };
        self.enabled = allowed && !c.silent() && c.push_mode.load(Relaxed);
        // A lost release, asleep UI, dialog or mute ends this press. Neither
        // autorepeat nor closing a dialog can bring the old press back.
        if let Some(pressed) = self.down {
            self.blocked |= !self.enabled
                || now.saturating_duration_since(pressed) >= Duration::from_secs(60)
                || now.saturating_duration_since(self.last.unwrap_or(pressed))
                    >= Duration::from_millis(280);
        }
        let active = self.down.is_some() && self.enabled && !self.blocked;
        self.last = Some(now);
        c.hold(active);
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (Gate, Arc<Controls>, Instant) {
        let controls = Arc::new(Controls::default());
        controls.push_mode.store(true, Relaxed);
        let mut gate = Gate::default();
        gate.bind(8, &controls);
        let now = Instant::now();
        assert!(!gate.refresh(true, now));
        (gate, controls, now)
    }
    fn key(down: bool) -> GlobalHotKeyEvent {
        GlobalHotKeyEvent {
            id: 8,
            state: if down {
                HotKeyState::Pressed
            } else {
                HotKeyState::Released
            },
        }
    }

    #[test]
    fn only_the_registered_key_and_a_current_call_can_transmit() {
        let (mut gate, a, now) = setup();
        assert!(!gate.event(&GlobalHotKeyEvent { id: 5, ..key(true) }, now));
        assert!(!gate.refresh(true, now) && !a.held());
        assert!(gate.event(&key(true), now));
        assert!(!a.held());
        assert!(gate.refresh(true, now) && a.held());
        assert!(gate.event(&key(false), now) && !a.held());
        assert!(gate.event(&key(true), now) && gate.refresh(true, now));
        let b = Arc::new(Controls::default());
        b.push_mode.store(true, Relaxed);
        gate.bind(8, &b);
        assert!(!gate.refresh(true, now) && !a.held() && !b.held());
    }

    #[test]
    fn a_stale_muted_or_interrupted_press_needs_a_new_keydown() {
        let (mut gate, c, mut now) = setup();
        for cause in 0..5 {
            gate.event(&key(true), now);
            if cause != 0 {
                assert!(gate.refresh(true, now));
            }
            match cause {
                0 | 1 => now += Duration::from_millis(320),
                2 => c.mute.store(true, Relaxed),
                3 => c.deaf.store(true, Relaxed),
                _ => {}
            }
            assert!(!gate.refresh(cause != 4, now) && !c.held());
            c.mute.store(false, Relaxed);
            c.deaf.store(false, Relaxed);
            gate.event(&key(true), now);
            assert!(!gate.refresh(true, now) && !c.held());
            gate.event(&key(false), now);
            gate.refresh(true, now);
        }
    }
    #[test]
    fn lost_release_is_bounded_even_if_the_system_repeats_the_key() {
        let (mut gate, c, start) = setup();
        for step in 0..=605 {
            let now = start + Duration::from_millis(step * 100);
            gate.event(&key(true), now);
            assert_eq!(gate.refresh(true, now), step < 600);
        }
        assert!(!c.held());
        gate.clear();
        assert!(!gate.event(&key(true), start));
    }
}
