//! Assign a single, non-exclusive game button. No global listener runs
//! during setup. Only the active call polls the saved button.
use super::*;

impl CallSettings {
    pub(crate) fn capture_mute(&mut self, input: &mut eg::RawInput) {
        if !self.record_mute {
            return;
        }
        if !input.focused
            || !self.open
            || self.tab != 1
            || self.devices.input.push
            || self.soundcheck.is_some()
        {
            self.record_mute = false;
            return;
        }
        let mut chosen = None;
        input.events.retain(|e| match e {
            eg::Event::Key {
                key: eg::Key::Escape,
                pressed: true,
                ..
            } => {
                self.record_mute = false;
                chosen = None;
                false
            }
            eg::Event::Key {
                key,
                physical_key,
                modifiers,
                pressed: true,
                repeat: false,
                ..
            } => {
                let key = if cfg!(target_os = "macos") {
                    physical_key.unwrap_or(*key)
                } else {
                    *key
                };
                if modifiers.is_none()
                    && crate::voice::push_mute::valid(key.name())
                    && chosen.is_none()
                {
                    chosen = Some(key.name())
                }
                false
            }
            eg::Event::Key { .. }
            | eg::Event::Text(_)
            | eg::Event::Paste(_)
            | eg::Event::Copy
            | eg::Event::Cut => false,
            eg::Event::PointerButton {
                button,
                pressed: true,
                modifiers,
                ..
            } if modifiers.is_none() => {
                let name = match button {
                    eg::PointerButton::Middle => "Mouse 3",
                    eg::PointerButton::Extra1 => "Mouse 4",
                    eg::PointerButton::Extra2 => "Mouse 5",
                    _ => return true,
                };
                chosen.get_or_insert(name);
                false
            }
            _ => true,
        });
        if let Some(key) = chosen.filter(|_| self.record_mute) {
            self.devices.mute_key = Some(key.into());
            self.record_mute = false;
            self.dirty = true;
        }
    }
    pub(super) fn mute_options(&mut self, ui: &mut eg::Ui, p: Palette, call: Option<&Voice>) {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold("Push to mute", 13.).color(p.text));
            if self.record_mute {
                if w::hand(ui.button("Cancel")).clicked() {
                    self.record_mute = false;
                }
            } else {
                let key = self.devices.mute_key.as_deref();
                if w::hand(ui.button(key.unwrap_or("Set key")))
                    .on_hover_text("Record a single key or mouse button")
                    .clicked()
                {
                    self.record_mute = true;
                }
                if key.is_some() && w::hand(ui.button("Clear")).clicked() {
                    self.devices.mute_key = None;
                }
            }
        });
        let message = if self.record_mute {
            "Press A–Z, 0–9, F1–F12, Space, or a middle or side mouse button. Esc cancels."
        } else {
            "Hold your game’s chat key to temporarily mute Haven, even in the background."
        };
        ui.label(R::new(message).size(12.).color(p.muted));
        if call.is_some_and(|v| v.push_mute.failed) {
            ui.colored_label(p.danger,"Push to mute unavailable. Check system permissions or try another button. Your mic was muted for safety.");
        } else if let Some(c) = call.filter(|_| self.devices.mute_key.is_some()) {
            ui.colored_label(
                p.accent,
                if c.audio.push_mute.held() {
                    "Held · mic muted"
                } else {
                    "Released · hold to test"
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn keyboard(key: eg::Key) -> eg::Event {
        eg::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: eg::Modifiers::NONE,
        }
    }
    #[test]
    fn recording_uses_one_press_only_while_active_and_preserves_the_previous_key_on_cancel() {
        let mut prefs = CallSettings {
            open: true,
            tab: 1,
            record_mute: true,
            ..Default::default()
        };
        prefs.devices.input.push = false;
        let mut input = eg::RawInput {
            focused: true,
            events: vec![keyboard(eg::Key::K), eg::Event::Text("k".into())],
            ..Default::default()
        };
        prefs.capture_mute(&mut input);
        assert_eq!(prefs.devices.mute_key.as_deref(), Some("K"));
        assert!(input.events.is_empty() && !prefs.record_mute && prefs.dirty);
        prefs.record_mute = true;
        input.events = vec![keyboard(eg::Key::Escape)];
        prefs.capture_mute(&mut input);
        assert!(input.events.is_empty() && !prefs.record_mute);
        prefs.record_mute = true;
        input.events = vec![keyboard(eg::Key::Z)];
        input.focused = false;
        prefs.capture_mute(&mut input);
        assert!(!prefs.record_mute && !input.events.is_empty());
        assert_eq!(prefs.devices.mute_key.as_deref(), Some("K"));
        input.focused = true;
        prefs.record_mute = true;
        input.events = vec![eg::Event::PointerButton {
            pos: eg::Pos2::ZERO,
            button: eg::PointerButton::Extra1,
            pressed: true,
            modifiers: eg::Modifiers::NONE,
        }];
        prefs.capture_mute(&mut input);
        assert_eq!(prefs.devices.mute_key.as_deref(), Some("Mouse 4"));
    }
}
