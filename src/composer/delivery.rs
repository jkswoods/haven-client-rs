//! Delivery options are part of a draft. Keep them with the room, file upload
//! and outbox entry until a send succeeds or the author removes them.
use super::*;
use crate::{flag, Value, R};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Delivery {
    pub disappear: u32,
    pub burn: u32,
    pub silent: bool,
    pub highlight: bool,
}
impl Delivery {
    pub fn from_payload(v: &Value) -> Self {
        let seconds = |k: &str| {
            v[k].as_u64()
                .map(|s| s.min(u32::MAX as u64) as u32)
                .unwrap_or_default()
        };
        Self {
            disappear: seconds("destructSeconds"),
            burn: seconds("burnSeconds"),
            silent: flag(v, "silent"),
            highlight: flag(v, "highlight"),
        }
    }
    pub fn plain(self) -> bool {
        self == Self::default()
    }
    pub fn check(self, app: &App, file: bool) -> Result<(), String> {
        if !app.can_post() {
            return Err("You can no longer post here.".into());
        }
        if file && !app.can_upload() {
            return Err("File uploads aren’t available here.".into());
        }
        if self.burn != 0 && (self.burn > 300 || !flag(&app.active, "is_dm")) {
            return Err("Burn after reading is only available in DMs for up to 5 minutes.".into());
        }
        if self.disappear != 0
            && (self.disappear > 86400 || !app.channel_permission("send_self_destruct"))
        {
            return Err(
                "Disappearing messages aren’t available here. Review the timer before sending."
                    .into(),
            );
        }
        if self.highlight && !app.channel_permission("highlight_messages") {
            return Err("You no longer have permission to post official messages here.".into());
        }
        Ok(())
    }
    pub fn apply(self, payload: &mut Value) {
        if self.silent {
            payload["silent"] = json!(true);
        }
        if self.highlight {
            payload["highlight"] = json!(true);
        }
        if self.disappear != 0 {
            payload["destructSeconds"] = json!(self.disappear);
        }
        if self.burn != 0 {
            payload["burnSeconds"] = json!(self.burn);
        }
    }
    pub fn merge(self, next: Self) -> Self {
        let least = |a: u32, b: u32| if a == 0 || b == 0 { a.max(b) } else { a.min(b) };
        Self {
            disappear: least(self.disappear, next.disappear),
            burn: least(self.burn, next.burn),
            silent: self.silent || next.silent,
            highlight: self.highlight || next.highlight,
        }
    }
}
pub(super) fn length(seconds: u32) -> String {
    if seconds.is_multiple_of(3600) {
        format!("{}h", seconds / 3600)
    } else if seconds.is_multiple_of(60) {
        format!("{}m", seconds / 60)
    } else {
        format!("{seconds}s")
    }
}

impl App {
    pub(crate) fn text_post(&self) -> bool {
        self.active["text_enabled"] != 0 && self.active["text_enabled"] != false
    }
    pub(crate) fn can_upload(&self) -> bool {
        self.active["media_enabled"] != 0
            && self.active["media_enabled"] != false
            && (self.access_rights.has("upload_files")
                || self.identity.get("globalPermissions").is_none())
    }
    pub(crate) fn channel_permission(&self, key: &str) -> bool {
        if flag(&self.active, "is_dm") {
            return false;
        }
        if self.access_rights.owner {
            return true;
        }
        if let Some(keys) = self.active["permissions"].as_array() {
            return keys.iter().any(|k| k == key || k == "*");
        }
        self.access_rights.has(key)
    }
    pub fn restore_delivery(&mut self, code: &str, delivery: Delivery) {
        if delivery.plain() {
            return;
        }
        if self.active["code"] == code {
            self.options.delivery = self.options.delivery.merge(delivery);
        } else {
            let entry = self.options.saved.entry(code.to_owned()).or_default();
            *entry = entry.merge(delivery);
        }
    }
    pub(super) fn delivery_chips(&mut self, ui: &mut eg::Ui, p: Palette) {
        let d = &mut self.options.delivery;
        if d.plain() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let mut chip = |text: String| {
                let r = ui.add(
                    eg::Button::new(R::new(format!("{text}   ×")).size(13.).color(p.accent))
                        .fill(p.active)
                        .corner_radius(7),
                );
                w::hand(r)
                    .on_hover_text("Remove from this message")
                    .clicked()
            };
            if d.disappear != 0 && chip(format!("Disappears in {}", length(d.disappear))) {
                d.disappear = 0;
            }
            if d.burn != 0 && chip(format!("{} after opening", length(d.burn))) {
                d.burn = 0;
            }
            if d.silent && chip("Silent".into()) {
                d.silent = false;
            }
            if d.highlight && chip("Official".into()) {
                d.highlight = false;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuse_to_cross_privacy_modes_or_drop_a_timer_on_role_change() {
        let mut app = App::default();
        app.packet(
            "session-info",
            &json!({"id":9,"globalPermissions":["send_self_destruct","highlight_messages"]}),
        );
        app.select(json!({"code":"abc"}));
        let choice = Delivery {
            disappear: 120,
            silent: true,
            highlight: true,
            ..Default::default()
        };
        assert!(choice.check(&app, false).is_ok());
        let mut payload = json!({});
        choice.apply(&mut payload);
        assert_eq!(Delivery::from_payload(&payload), choice);
        assert_eq!(
            payload,
            json!({"destructSeconds":120,"silent":true,"highlight":true})
        );
        app.options.delivery = choice;
        app.draft = "Hello".into();
        app.select(json!({"code":"def"}));
        assert!(app.options.delivery.plain());
        app.select(json!({"code":"abc"}));
        assert_eq!(app.options.delivery, choice);
        app.packet("roles-updated", &json!({"globalPermissions":[]}));
        app.submit();
        assert_eq!(app.draft, "Hello");
        assert_eq!(app.options.delivery, choice);
        assert!(!app.outbox.has_work());
        assert!(Delivery {
            burn: 10,
            ..Default::default()
        }
        .check(&app, false)
        .is_err());
    }
}
