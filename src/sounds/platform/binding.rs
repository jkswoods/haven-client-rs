//! Foreground recorder and pass-through mouse bindings for the radial menu.
use super::*;
const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
const SUPER: u8 = 8;
const BUTTONS: [&str; 5] = [
    "Left mouse",
    "Right mouse",
    "Middle mouse",
    "Mouse 4",
    "Mouse 5",
];

/// Keep the old serialized variants so a saved Alt+Q or F9 still works.
#[derive(Clone, Debug, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::sounds) enum Modifier {
    Alt,
    Ctrl,
    AltShift,
    Function,
    Keys(u8),
}
impl Modifier {
    fn mask(self) -> u8 {
        match self {
            Self::Alt => ALT,
            Self::Ctrl => CTRL,
            Self::AltShift => ALT | SHIFT,
            Self::Function => 0,
            Self::Keys(v) => v,
        }
    }
    fn from_input(m: eg::Modifiers) -> Self {
        Self::Keys(flags(m.ctrl, m.alt, m.shift, m.mac_cmd))
    }
    fn mods(self) -> Modifiers {
        let n = self.mask();
        let mut keys = Modifiers::empty();
        for (bit, m) in [
            (CTRL, Modifiers::CONTROL),
            (ALT, Modifiers::ALT),
            (SHIFT, Modifiers::SHIFT),
            (SUPER, Modifiers::META),
        ] {
            if n & bit != 0 {
                keys.insert(m);
            }
        }
        keys
    }
}
fn flags(ctrl: bool, alt: bool, shift: bool, meta: bool) -> u8 {
    (u8::from(ctrl) * CTRL)
        | (u8::from(alt) * ALT)
        | (u8::from(shift) * SHIFT)
        | (u8::from(meta) * SUPER)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::sounds) struct Binding {
    pub modifier: Modifier,
    pub key: String,
}
impl Default for Binding {
    fn default() -> Self {
        Self {
            modifier: Modifier::Alt,
            key: "Q".into(),
        }
    }
}
fn canonical(key: eg::Key) -> String {
    use eg::Key::*;
    match key {
        ArrowDown => "ArrowDown",
        ArrowLeft => "ArrowLeft",
        ArrowRight => "ArrowRight",
        ArrowUp => "ArrowUp",
        Colon | Semicolon => "Semicolon",
        Plus | Equals => "Equal",
        Pipe | Backslash => "Backslash",
        Questionmark | Slash => "Slash",
        Exclamationmark => "1",
        OpenBracket | OpenCurlyBracket => "BracketLeft",
        CloseBracket | CloseCurlyBracket => "BracketRight",
        Backtick => "Backquote",
        _ => key.name(),
    }
    .into()
}
impl Binding {
    pub(in crate::sounds) fn plain_button(&self, name: &str) -> bool {
        self.key == name && self.modifier.mask() == 0 && self.mouse().is_some()
    }
    fn mouse(&self) -> Option<usize> {
        BUTTONS.iter().position(|&v| v == self.key)
    }
    pub(in crate::sounds) fn call_key(&self) -> bool {
        self.valid()
            && !self.passive()
            && (self.modifier.mask() & (CTRL | ALT | SUPER) != 0
                || self
                    .key
                    .strip_prefix('F')
                    .and_then(|v| v.parse::<u8>().ok())
                    .is_some_and(|v| (1..=24).contains(&v)))
    }
    pub fn ordinary_click(&self) -> bool {
        self.mouse().is_some_and(|n| n < 2)
    }
    pub fn conflicts(&self, talk: Option<u8>) -> bool {
        self.modifier.mask() == 0 && talk.is_some_and(|n| self.key == format!("F{n}"))
    }
    pub(super) fn passive(&self) -> bool {
        self.mouse().is_some() || self.key == "Modifiers"
    }
    fn valid(&self) -> bool {
        self.modifier.mask() < 16
            && (self.mouse().is_some()
                || self.key == "Modifiers" && self.modifier.mask() != 0
                || eg::Key::ALL.iter().any(|&key| canonical(key) == self.key)
                    && self.hotkey().is_some())
    }
    pub fn validate(&mut self) {
        if !self.valid() {
            *self = Self::default();
        }
    }
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        let mac = cfg!(target_os = "macos");
        for (bit, key) in [
            (CTRL, "Ctrl"),
            (ALT, if mac { "Option" } else { "Alt" }),
            (SHIFT, "Shift"),
            (SUPER, if mac { "Command" } else { "Super" }),
        ] {
            if self.modifier.mask() & bit != 0 {
                parts.push(key);
            }
        }
        if self.key != "Modifiers" {
            parts.push(match self.key.as_str() {
                "Backquote" => "\u{0060}",
                "Minus" => "-",
                "Equal" => "=",
                "BracketLeft" => "[",
                "BracketRight" => "]",
                "Backslash" => "\\",
                "Semicolon" => ";",
                "Quote" => "'",
                "Comma" => ",",
                "Period" => ".",
                "Slash" => "/",
                other => other,
            });
        }
        parts.join(" + ")
    }
    pub fn hotkey(&self) -> Option<HotKey> {
        let raw = if self.key.len() == 1 && self.key.as_bytes()[0].is_ascii_uppercase() {
            format!("Key{}", self.key)
        } else if self.key.len() == 1 && self.key.as_bytes()[0].is_ascii_digit() {
            format!("Digit{}", self.key)
        } else {
            self.key.clone()
        };
        let key = raw.parse::<Code>().ok()?;
        Some(HotKey::new(Some(self.modifier.mods()), key))
    }
}

#[derive(Default)]
pub(in crate::sounds) struct Recorder {
    listening: bool,
    candidate: Option<Binding>,
    modifiers: u8,
    cancel: Option<eg::Rect>,
    invalid: bool,
}
impl Recorder {
    pub fn active(&self) -> bool {
        self.listening || self.candidate.is_some()
    }
    pub(in crate::sounds) fn begin_command(&mut self) {
        self.start();
    }
    pub(in crate::sounds) fn command_candidate(&self) -> Option<&Binding> {
        self.candidate.as_ref()
    }
    pub(in crate::sounds) fn cancel_command(&mut self, ui: &mut eg::Ui) -> bool {
        let r = w::hand(ui.button("Cancel"));
        self.cancel = Some(r.rect);
        r.clicked()
    }
    fn start(&mut self) {
        *self = Self {
            listening: true,
            ..Self::default()
        };
    }
    fn take(&mut self, b: Binding) {
        self.invalid = !b.valid();
        if self.invalid {
            return;
        }
        self.listening = false;
        self.candidate = Some(b);
    }
    pub fn input(&mut self, input: &mut eg::RawInput) {
        if !self.listening {
            return;
        }
        if !input.focused {
            *self = Self::default();
            return;
        }
        use eg::Event::*;
        let frame_mods = Modifier::from_input(input.modifiers);
        input.events.retain(|event| {
            match event {
                Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    modifiers,
                    ..
                } => {
                    if self.listening && *pressed && !*repeat {
                        if *key == eg::Key::Escape && modifiers.is_none() {
                            *self = Self::default();
                        } else {
                            self.take(Binding {
                                modifier: Modifier::from_input(*modifiers),
                                key: canonical(physical_key.unwrap_or(*key)),
                            });
                        }
                    }
                    false
                }
                PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    if self.cancel.is_some_and(|r| r.contains(*pos))
                        && *button == eg::PointerButton::Primary
                    {
                        return true;
                    }
                    if self.listening && *pressed {
                        self.take(Binding {
                            modifier: Modifier::from_input(*modifiers),
                            key: BUTTONS[*button as usize].into(),
                        });
                    }
                    false
                }
                // Winit translates clipboard shortcuts before egui gets
                // their key events. Never read the clipboard contents here.
                Paste(_) | Cut | Copy => {
                    if self.listening {
                        if input.modifiers.command {
                            let key = match event {
                                Paste(_) => "V",
                                Cut => "X",
                                _ => "C",
                            };
                            self.take(Binding {
                                modifier: frame_mods,
                                key: key.into(),
                            });
                        } else {
                            self.invalid = true;
                        }
                    }
                    false
                }
                Text(_) | Ime(_) => false,
                _ => true,
            }
        });
        if self.listening {
            let mask = frame_mods.mask();
            if mask != 0 {
                if mask.count_ones() >= self.modifiers.count_ones() {
                    self.modifiers = mask;
                }
            } else if self.modifiers != 0 {
                let held = std::mem::take(&mut self.modifiers);
                if !self.invalid {
                    self.take(Binding {
                        modifier: Modifier::Keys(held),
                        key: "Modifiers".into(),
                    });
                }
            }
        }
    }
    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, current: &mut Binding, talk: Option<u8>) {
        let mut accept = false;
        let mut reset = false;
        let mut record = false;
        let mut cancel = false;
        let candidate = self.candidate.as_ref().unwrap_or(current).clone();
        let conflict = candidate.conflicts(talk);
        ui.horizontal_wrapped(|ui| {
            if self.listening {
                ui.label(bold("Press a key or mouse button…", 14.).color(p.accent));
            } else {
                w::keycap(ui, p, &candidate.label());
                if self.candidate.is_some() && !conflict {
                    accept = w::labeled(ui, p, i::CHECK, "Use", true, 82., 31.).clicked();
                }
                record = w::hand(ui.button(if self.candidate.is_some() {
                    "Record again"
                } else {
                    "Record shortcut"
                }))
                .clicked();
            }
            if self.active() {
                let response = w::hand(ui.button("Cancel"));
                self.cancel = Some(response.rect);
                cancel = response.clicked();
            } else if current != &Binding::default() {
                reset = w::hand(ui.button("Reset")).clicked();
            }
        });
        let hint = if self.invalid {
            "That key is unavailable. Try another key."
        } else if self.listening {
            "Hold any modifiers first. Press Esc to cancel."
        } else if conflict {
            "Push to talk uses this key. Record a different shortcut."
        } else if candidate.ordinary_click() {
            "Only works outside Haven. Your game also receives this click."
        } else if candidate.mouse().is_some() {
            "Mouse clicks also reach your game. Use a spare button to avoid conflicts."
        } else if candidate.key == "Modifiers" {
            "These modifiers also reach your game. Hold them together to open the wheel."
        } else if candidate.modifier.mask() == 0 {
            "This key is reserved during calls. Use a combination to keep it available in other apps."
        } else {
            "Hold this shortcut to open the wheel. You can also bind a mouse button."
        };
        ui.label(
            R::new(hint)
                .size(12.)
                .color(if !self.listening && conflict {
                    p.danger
                } else {
                    p.secondary
                }),
        );
        if record {
            self.start();
        }
        if reset {
            *current = Binding::default();
        }
        if accept {
            if let Some(binding) = self.candidate.take() {
                *current = binding;
            }
            *self = Self::default();
        }
        if cancel {
            *self = Self::default();
        }
    }
}
/// Poll the configured button while the wheel can actually be used. Releasing
/// a modifier early cannot restart the gesture until the button is lifted.
pub(super) struct Passive {
    button: Option<usize>,
    modifier: Modifier,
    held: bool,
    started: bool,
    #[cfg(target_os = "linux")]
    device: u16,
}
impl Passive {
    pub fn new(key: &Binding, pointer: &Pointer) -> Result<Self, String> {
        let mut p = Self {
            button: key.mouse(),
            modifier: key.modifier,
            held: false,
            started: false,
            #[cfg(target_os = "linux")]
            device: {
                use x11rb::protocol::xinput::{ConnectionExt, DeviceType};
                pointer
                    .conn
                    .xinput_xi_query_version(2, 0)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .ok_or("Mouse shortcuts require XInput 2.")?;
                pointer
                    .conn
                    .xinput_xi_query_device(1u16)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .and_then(|d| {
                        d.infos
                            .into_iter()
                            .find(|v| v.enabled && v.type_ == DeviceType::MASTER_POINTER)
                    })
                    .map(|d| d.deviceid)
                    .ok_or("No X11 mouse is available.")?
            },
        };
        let (pressed, mods) = p
            .state(pointer)
            .ok_or("That button is unavailable on this desktop.")?;
        p.held = p.down(pressed, mods);
        Ok(p)
    }
    pub fn mods(&self) -> Modifiers {
        self.modifier.mods()
    }
    fn down(&self, pressed: bool, mods: u8) -> bool {
        if self.button.is_some() {
            pressed
        } else {
            mods & self.modifier.mask() == self.modifier.mask()
        }
    }
    fn step(&mut self, sample: Option<(bool, u8)>) -> Option<Gesture> {
        let Some((pressed, mods)) = sample else {
            self.held = true;
            return std::mem::take(&mut self.started).then_some(Gesture::Cancel);
        };
        let held = self.down(pressed, mods);
        let begin = held && !self.held && mods == self.modifier.mask();
        self.held = held;
        if begin {
            self.started = true;
            return Some(Gesture::Begin);
        }
        if self.started && (!held || mods & self.modifier.mask() != self.modifier.mask()) {
            self.started = false;
            return Some(Gesture::Release);
        }
        None
    }
    pub fn poll(&mut self, pointer: &Pointer) -> Option<Gesture> {
        self.step(self.state(pointer))
    }

    #[cfg(target_os = "macos")]
    fn state(&self, _: &Pointer) -> Option<(bool, u8)> {
        use objc2_app_kit::{NSEvent, NSEventModifierFlags as F};
        let m = NSEvent::modifierFlags_class();
        let down = self
            .button
            .is_some_and(|n| NSEvent::pressedMouseButtons() & (1 << n) != 0);
        Some((
            down,
            flags(
                m.contains(F::Control),
                m.contains(F::Option),
                m.contains(F::Shift),
                m.contains(F::Command),
            ),
        ))
    }
    #[cfg(target_os = "windows")]
    fn state(&self, _: &Pointer) -> Option<(bool, u8)> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        let pressed = |key: u16| {
            // SAFETY: The Win32 API has no pointer arguments. Read only
            // the down bit of the selected button and the modifiers.
            unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
        };
        let down = self.button.is_some_and(|n| {
            pressed([VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2][n])
        });
        Some((
            down,
            flags(
                pressed(VK_CONTROL),
                pressed(VK_MENU),
                pressed(VK_SHIFT),
                pressed(VK_LWIN) || pressed(VK_RWIN),
            ),
        ))
    }
    #[cfg(target_os = "linux")]
    fn state(&self, pointer: &Pointer) -> Option<(bool, u8)> {
        use x11rb::protocol::xinput::ConnectionExt;
        let reply = pointer
            .conn
            .xinput_xi_query_pointer(pointer.root, self.device)
            .ok()?
            .reply()
            .ok()?;
        let m = reply.mods.effective;
        let down = self.button.is_some_and(|n| {
            reply
                .buttons
                .first()
                .is_some_and(|mask| mask & (1u32 << [1, 3, 2, 8, 9][n]) != 0)
        });
        Some((down, flags(m & 4 != 0, m & 8 != 0, m & 1 != 0, m & 64 != 0)))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    fn state(&self, _: &Pointer) -> Option<(bool, u8)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_shortcuts_and_captured_chords_roundtrip() {
        for json in [
            r#"{"modifier":"Alt","key":"Q"}"#,
            r#"{"modifier":"Function","key":"F8"}"#,
        ] {
            let b: Binding = serde_json::from_str(json).unwrap();
            assert!(b.valid() && b.hotkey().is_some());
        }
        for key in [
            eg::Key::K,
            eg::Key::Comma,
            eg::Key::ArrowLeft,
            eg::Key::Num3,
            eg::Key::Backtick,
            eg::Key::F12,
        ] {
            let mut recorder = Recorder::default();
            recorder.start();
            let mut raw = eg::RawInput {
                focused: true,
                ..Default::default()
            };
            raw.events.push(eg::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers: eg::Modifiers::CTRL | eg::Modifiers::SHIFT,
            });
            recorder.input(&mut raw);
            assert!(raw.events.is_empty());
            let b = recorder.candidate.unwrap();
            assert!(b.valid());
            assert_eq!(
                b.hotkey().unwrap().mods,
                Modifiers::CONTROL | Modifiers::SHIFT
            );
            assert_eq!(
                serde_json::from_value::<Binding>(serde_json::to_value(&b).unwrap()).unwrap(),
                b
            );
        }
    }
    #[test]
    fn extra_mouse_buttons_are_captured_only_during_explicit_recording() {
        let mut r = Recorder::default();
        let mut raw = eg::RawInput {
            focused: true,
            ..Default::default()
        };
        raw.events.push(eg::Event::PointerButton {
            pos: eg::pos2(9., 11.),
            button: eg::PointerButton::Extra1,
            pressed: true,
            modifiers: eg::Modifiers::CTRL,
        });
        r.input(&mut raw);
        assert_eq!(raw.events.len(), 1);
        r.start();
        r.input(&mut raw);
        assert!(raw.events.is_empty());
        assert_eq!(r.candidate.as_ref().unwrap().label(), "Ctrl + Mouse 4");
        r.start();
        raw.focused = false;
        r.input(&mut raw);
        assert!(!r.active());
    }
    #[test]
    fn recorder_distinguishes_five_buttons_bare_modifiers_and_push_to_talk() {
        let mut r = Recorder::default();
        let mut raw = eg::RawInput {
            focused: true,
            ..Default::default()
        };
        for (n, button) in [
            eg::PointerButton::Primary,
            eg::PointerButton::Secondary,
            eg::PointerButton::Middle,
            eg::PointerButton::Extra1,
            eg::PointerButton::Extra2,
        ]
        .into_iter()
        .enumerate()
        {
            r.start();
            raw.events.push(eg::Event::PointerButton {
                pos: eg::pos2(33., 44.),
                button,
                pressed: true,
                modifiers: eg::Modifiers::SHIFT,
            });
            r.input(&mut raw);
            let b = r.candidate.take().unwrap();
            assert!(b.passive() && b.valid());
            assert_eq!(b.mouse(), Some(n));
            assert_eq!(b.ordinary_click(), n < 2);
            assert_eq!(b.modifier.mask(), SHIFT);
            assert!(raw.events.is_empty());
        }
        r.start();
        for m in [
            eg::Modifiers::CTRL,
            eg::Modifiers::CTRL | eg::Modifiers::ALT,
            eg::Modifiers::ALT,
            eg::Modifiers::NONE,
        ] {
            raw.modifiers = m;
            r.input(&mut raw);
        }
        let b = r.candidate.take().unwrap();
        assert_eq!(b.key, "Modifiers");
        assert_eq!(b.modifier.mask(), CTRL | ALT);
        assert!(b.passive() && b.valid());
        let mut wheel = Binding {
            modifier: Modifier::Keys(0),
            key: "F8".into(),
        };
        assert!(wheel.conflicts(Some(8)));
        assert!(!wheel.conflicts(None) && !wheel.conflicts(Some(7)));
        wheel.modifier = Modifier::Alt;
        assert!(!wheel.conflicts(Some(8)));
    }
    #[test]
    fn held_button_cannot_trigger_twice_or_play_on_input_loss() {
        let mut p = Passive {
            button: Some(4),
            modifier: Modifier::Ctrl,
            held: true,
            started: false,
            #[cfg(target_os = "linux")]
            device: 2,
        };
        assert!(p.step(Some((true, CTRL))).is_none());
        assert!(p.step(Some((false, CTRL))).is_none());
        assert!(matches!(p.step(Some((true, CTRL))), Some(Gesture::Begin)));
        assert!(p.step(Some((true, CTRL))).is_none());
        assert!(matches!(p.step(Some((true, 0))), Some(Gesture::Release)));
        assert!(p.step(Some((true, CTRL))).is_none());
        assert!(p.step(Some((false, 0))).is_none());
        assert!(matches!(p.step(Some((true, CTRL))), Some(Gesture::Begin)));
        assert!(matches!(p.step(None), Some(Gesture::Cancel)));
        assert!(p.step(Some((false, CTRL))).is_none());
    }
}

#[test]
fn side_buttons_reserved_only_for_the_matching_wheel_gesture() {
    let mut binding = Binding {
        key: "Mouse 4".into(),
        modifier: Modifier::Function,
    };
    assert!(binding.plain_button("Mouse 4"));
    assert!(!binding.plain_button("Mouse 5"));
    binding.modifier = Modifier::Ctrl;
    assert!(!binding.plain_button("Mouse 4"));
}
