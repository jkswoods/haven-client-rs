//! Haven restarts the entire voice relay after a configuration change.
//! Send the four related fields together and wait for the service result.
//! A settings broadcast alone confirms storage but says nothing about startup.
use super::*;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Relay {
    pub pending: Option<(u64, bool)>,
    checking: Option<Instant>,
    status: Option<(String, bool)>,
}
impl Relay {
    pub fn received(&mut self, value: &Value) {
        self.checking = None;
        let count = |key: &str| value[key].as_u64().unwrap_or(0).min(1_000_000);
        let (text, problem) = match s(value, "state") {
            "running" => (
                format!(
                    "Running · {} {} · {} {}",
                    count("calls"),
                    if count("calls") == 1 { "call" } else { "calls" },
                    count("people"),
                    if count("people") == 1 {
                        "person"
                    } else {
                        "people"
                    }
                ),
                false,
            ),
            "starting" => ("Starting…".into(), false),
            "unavailable" if value["available"] == false => (
                "Relay unavailable. Install the media engine in Haven’s server setup.".into(),
                true,
            ),
            "error" => (
                "Relay failed to start. Check the server logs and port.".into(),
                true,
            ),
            "stopped" if value["mode"] == "off" => ("Relay is off".into(), false),
            "stopped" => ("Stopped. Check relay settings before joining.".into(), true),
            _ => ("Relay status unavailable".into(), true),
        };
        // Never retain environment details, addresses or untrusted log text.
        self.status = Some((text, problem));
    }
    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        if !app.can_admin() || !app.access_rights.owner || app.prefs.streamer {
            return;
        }
        if self
            .checking
            .is_some_and(|start| start.elapsed() > Duration::from_secs(6))
        {
            self.checking = None;
            self.status = Some(("No response from the relay service".into(), true));
        }
        let mut request = self.status.is_none() && self.checking.is_none();
        ui.horizontal_wrapped(|ui| {
            if self.checking.is_some() {
                ui.spinner();
                ui.label("Checking relay…");
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            } else if let Some((text, problem)) = &self.status {
                ui.label(R::new(text).size(13.).color(if *problem {
                    p.danger
                } else {
                    p.secondary
                }));
                request |= w::hand(ui.small_button("Refresh status")).clicked();
            }
        });
        if request {
            self.checking = Some(Instant::now());
            app.emit("voice-relay-status", json!({}));
            ui.ctx().request_repaint();
        }
    }
}

impl Form {
    pub(super) fn relay_command(
        &self,
        app: &App,
        changes: &[(&str, String)],
    ) -> Result<Option<Value>, String> {
        if !changes
            .iter()
            .any(|(key, _)| key.starts_with("voice_relay_"))
        {
            return Ok(None);
        }
        if !app.access_rights.owner || app.prefs.streamer || !app.can_admin() {
            return Err("Only the server owner can change relay settings.".into());
        }
        let mut data = json!({});
        for name in [
            "voice_relay_mode",
            "voice_relay_port",
            "voice_relay_workers",
            "voice_relay_address",
        ] {
            let field = fields::get(name).ok_or("Unknown relay field.")?;
            let value = changes
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, v)| v)
                .or_else(|| self.values.get(name))
                .ok_or("Reload relay settings.")?;
            data[name.trim_start_matches("voice_relay_")] =
                json!(field.validate(value, &app.access_rights)?);
        }
        Ok(Some(data))
    }
    pub(in crate::admin) fn relay_response(
        &mut self,
        access: &Access,
        id: u64,
        data: &Value,
    ) -> bool {
        let Some((_, enabled)) = self.relay.pending.filter(|(token, _)| *token == id) else {
            return false;
        };
        self.relay.pending = None;
        if !access.owner {
            self.discard();
            self.relay = Default::default();
            return true;
        }
        if data["ok"] != true {
            self.pending
                .retain(|name| !name.starts_with("voice_relay_"));
            self.fail("Relay change declined. Check the installation and review your settings.");
        } else {
            let status = &data["status"];
            self.relay.received(status);
            if enabled && status["state"] != "running" {
                self.fail("Settings saved, but the relay did not start. Check the server logs.");
            } else if !enabled && status["mode"] != "off" {
                self.fail("Haven didn’t confirm the relay stopped. Refresh its status.");
            }
        }
        self.finish_save();
        true
    }
}
