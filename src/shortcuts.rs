//! Global keys are registered only from local settings. The page learns whether
//! push-to-talk is enabled, never the keys or the contents of other windows.
use crate::{
    client::{Client, Reply},
    desktop, session,
    store::Preferences,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Hold {
    #[default]
    Off,
    Talk,
    Mute,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Bindings {
    pub mute: String,
    pub deafen: String,
    pub focus: String,
    pub hold: String,
    pub mode: Hold,
}

impl Default for Bindings {
    fn default() -> Self {
        Self {
            mute: "Ctrl+Alt+M".into(),
            deafen: "Ctrl+Alt+D".into(),
            focus: "Ctrl+Alt+H".into(),
            hold: "Ctrl+Alt+Space".into(),
            mode: Hold::Off,
        }
    }
}

impl Bindings {
    fn keys(&self) -> [(&str, &'static str); 4] {
        [
            (&self.mute, "mute"),
            (&self.deafen, "deafen"),
            (&self.focus, "active"),
            (&self.hold, "hold"),
        ]
    }
    pub fn validate(&self) -> Reply<()> {
        let mut ids = HashSet::new();
        for (value, _) in self.keys() {
            let invalid = "Choose a function key or a letter, digit or Space with Ctrl or Alt.";
            if value.is_empty() || value.len() > 32 {
                return Err(invalid.into());
            }
            let mut parts = value.split('+');
            let key = parts.next_back().unwrap_or_default();
            let mut modifiers = HashSet::new();
            for part in parts {
                if !matches!(part, "Ctrl" | "Alt" | "Shift") || !modifiers.insert(part) {
                    return Err(invalid.into());
                }
            }
            let function = key
                .strip_prefix('F')
                .and_then(|n| n.parse::<u8>().ok())
                .is_some_and(|n| (1..=20).contains(&n));
            let regular =
                key == "Space" || (key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric());
            if !function && (!regular || !(modifiers.contains("Ctrl") || modifiers.contains("Alt")))
            {
                return Err(invalid.into());
            }
            let shortcut = value.parse::<Shortcut>().map_err(|_| invalid)?;
            if !ids.insert(shortcut.id()) {
                return Err("Choose a different shortcut for each action.".into());
            }
        }
        Ok(())
    }
}

pub fn mode(app: &AppHandle) -> Hold {
    let client = app.state::<Client>();
    let state = client.state();
    if state.keys_ready {
        state.store.data.preferences.bindings.mode
    } else {
        Hold::Off
    }
}

fn send(app: &AppHandle, label: &str, held: bool) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.eval(format!(
            "window.dispatchEvent(new CustomEvent('haven-client-hold',{{detail:{held}}}))"
        ));
    }
}

fn hold_key(app: &AppHandle, pressed: bool) {
    // A key-up always goes to the window that received the key-down, even
    // when the user changed windows or opened another server while talking.
    let client = app.state::<Client>();
    let target = if pressed {
        let Some(window) = session::active(app) else {
            return;
        };
        let mut held = client.held.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_some() {
            return;
        }
        let label = window.label().to_owned();
        *held = Some(label.clone());
        Some(label)
    } else {
        client.held.lock().unwrap_or_else(|e| e.into_inner()).take()
    };
    if let Some(label) = target {
        send(app, &label, pressed);
    }
}

pub fn apply(app: &AppHandle, prefs: &Preferences) -> Reply<()> {
    prefs.bindings.validate()?;
    hold_key(app, false);
    let keys = app.global_shortcut();
    keys.unregister_all()
        .map_err(|_| "Couldn’t release system shortcuts.")?;
    if !prefs.shortcuts {
        return Ok(());
    }
    for (key, action) in prefs.bindings.keys() {
        if action == "hold" && prefs.bindings.mode == Hold::Off {
            continue;
        }
        if keys
            .on_shortcut(key, move |app, _, event| {
                let pressed = event.state == ShortcutState::Pressed;
                if action == "hold" {
                    hold_key(app, pressed);
                } else if pressed {
                    desktop::command(app, action);
                }
            })
            .is_err()
        {
            let _ = keys.unregister_all();
            return Err(format!("Couldn’t register {key}. Try another key combination or check your system’s shortcut support."));
        }
    }
    Ok(())
}

pub fn broadcast(app: &AppHandle) {
    let status = serde_json::to_string(&mode(app)).expect("static enum");
    for (label, view) in app.webview_windows() {
        if label.starts_with("session-") {
            let _ = view.eval(format!("window.dispatchEvent(new CustomEvent('haven-client-hold-mode',{{detail:{status}}}))"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcuts_are_distinct_and_deliberate() {
        let mut keys = Bindings::default();
        assert!(keys.validate().is_ok());
        for invalid in [
            "",
            "Q",
            "Shift+C",
            "Alt+Ctrl+M",
            "Ctrl+Ctrl+K",
            "F21",
            "Ctrl+Esc",
            "Alt+Shift+Q+R",
        ] {
            keys.hold = invalid.to_owned();
            assert!(keys.validate().is_err(), "accepted {invalid}");
        }
        for valid in ["F6", "Ctrl+9", "Alt+Shift+K", "Ctrl+Space"] {
            keys.hold = valid.to_owned();
            assert!(keys.validate().is_ok(), "rejected {valid}");
        }
    }
}
