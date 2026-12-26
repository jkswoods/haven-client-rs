//! Haven bot controls. Only send a response to a component still present on
//! the live message. Never route a DM interaction through the cleartext path.
mod form;
#[cfg(test)]
mod tests;
mod ui;
use crate::{
    chat::preview,
    dm, eg, flag, icons as i, messages, s,
    theme::{bold, Palette},
    widgets::{self as w, EditMenu as _},
    App, Value,
};
use serde_json::json;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(12);
#[derive(Default)]
pub(crate) struct Bots {
    last: Option<Click>,
    form: Option<form::Form>,
}
struct Click {
    id: i64,
    room: String,
    bot: Option<i64>,
    at: Instant,
    key: Option<[u8; 32]>,
    pending: Option<u64>,
}
pub(crate) struct Interaction {
    id: String,
    answer: Value,
}
fn list<'a>(v: &'a Value, key: &str, limit: usize) -> &'a [Value] {
    v[key]
        .as_array()
        .filter(|a| a.len() <= limit)
        .map_or(&[], Vec::as_slice)
}
fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.encode_utf16().count() <= 100 && !id.chars().any(char::is_control)
}
fn small(v: &Value, key: &str, n: usize) -> String {
    preview(s(v, key), n)
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .collect()
}
fn usable(m: &Value, direct: bool) -> bool {
    m["id"]
        .as_i64()
        .is_some_and(|id| id > 0 || (id < 0 && flag(m, "ephemeral")))
        && !dm::protected(m)
        && !flag(m, "_unverified")
        && !flag(m, "deleted")
        && if direct {
            flag(m, "bot") && flag(m, "_opened") && flag(m, "_bot_parts")
        } else {
            flag(m, "bot") || flag(m, "is_webhook")
        }
}
/// Only called on plaintext returned by Haven's normal message decryption.
/// Wire fields outside that envelope must never become encrypted controls.
pub(crate) fn unpack(m: &mut Value) {
    if !flag(m, "_opened") || !flag(m, "bot") || flag(m, "_unverified") || flag(m, "_bot_parts") {
        return;
    }
    let raw = s(m, "content");
    let sealed = if raw.starts_with('{') && raw.len() <= 96 * 1024 {
        serde_json::from_str::<Value>(raw)
            .ok()
            .filter(|v| v["haven"] == "bot-message")
    } else {
        None
    };
    let text = sealed.as_ref().map_or(raw, |v| s(v, "content"));
    let clean = text
        .lines()
        .map(|line| {
            let t = line.trim();
            let t = t.strip_prefix("spoiler-img:").unwrap_or(t);
            if t.contains("/uploads/") && !files_encrypted(t) {
                "Unencrypted bot attachment hidden"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    m["content"] = json!(clean);
    m["embeds"] = Value::Null;
    m["components"] = Value::Null;
    if let Some(v) = sealed {
        m["embeds"] = json!(list(&v, "embeds", 10));
        m["components"] = json!(list(&v, "components", 5));
        m["_bot_parts"] = json!(true);
    }
}
fn files_encrypted(line: &str) -> bool {
    crate::files::parse_at(line, "").is_some_and(|f| f.encrypted)
}
fn controls(m: &Value) -> impl Iterator<Item = &Value> {
    list(m, "components", 5)
        .iter()
        .flat_map(|row| list(row, "components", 5))
        .chain(
            list(m, "embeds", 10)
                .iter()
                .flat_map(|e| list(e, "widgets", 10)),
        )
}
fn slider(widget: &Value) -> Option<(i64, i64, i64, i64)> {
    let min = widget["min"].as_i64().unwrap_or(0);
    let max = widget["max"].as_i64().unwrap_or(100);
    let step = widget["step"].as_i64().unwrap_or(1);
    let value = widget["value"].as_i64().unwrap_or(min);
    (min >= -1_000_000_000
        && max <= 1_000_000_000
        && min < max
        && step > 0
        && step <= 1_000_000_000
        && (min..=max).contains(&value)
        && (value - min) % step == 0)
        .then_some((min, max, step, value))
}
fn range(c: &Value) -> Option<std::ops::RangeInclusive<usize>> {
    let n = list(c, "options", 25).len();
    let min = c["min_values"].as_u64().unwrap_or(1) as usize;
    let max = c["max_values"].as_u64().unwrap_or(1) as usize;
    if c["type"] == "radio" {
        return (n > 0).then_some(1..=1);
    }
    (min <= max && max > 0 && max <= n).then_some(min..=max)
}
fn response(m: &Value, tap: &Interaction) -> Option<Value> {
    if !valid_id(&tap.id) {
        return None;
    }
    let mut matches = controls(m).filter(|v| v["custom_id"] == tap.id);
    let c = matches.next()?;
    if matches.next().is_some() || flag(c, "disabled") {
        return None;
    }
    let mut data = json!({"custom_id":tap.id});
    let a = &tap.answer;
    match &c["type"] {
        ty if *ty == 2 && c["style"] != 5 && a.is_null() => {}
        ty if *ty == 3 || *ty == "radio" => {
            let values = a.as_array()?;
            let mut seen = HashSet::new();
            if !range(c)?.contains(&values.len())
                || !values.iter().all(|v| {
                    v.as_str().is_some_and(valid_id)
                        && seen.insert(v)
                        && list(c, "options", 25).iter().any(|o| o["value"] == *v)
                })
            {
                return None;
            }
            data["values"] = a.clone();
        }
        ty if *ty == "toggle" && a.is_boolean() => data["value"] = a.clone(),
        ty if *ty == "slider" => {
            let (min, max, step, _) = slider(c)?;
            let v = a.as_i64()?;
            if !(min..=max).contains(&v) || (v - min) % step != 0 {
                return None;
            }
            data["value"] = a.clone();
        }
        _ => return None,
    }
    Some(data)
}
pub(crate) fn replace_parts(m: &mut Value, data: &Value) {
    if m["id"] == data["messageId"] && usable(m, false) {
        for (field, n) in [("embeds", 10), ("components", 5)] {
            if data[field].is_array() {
                m[field] = json!(list(data, field, n));
            }
        }
    }
}

impl App {
    fn bot_allowed(&self, code: &str) -> bool {
        self.connected
            && !self.prefs.streamer
            && self.retry.is_none()
            && self.tx.is_some()
            && !code.is_empty()
            && self.active["code"] == code
            && self.channels.iter().any(|ch| {
                ch["code"] == code
                    && ch["id"] == self.active["id"]
                    && flag(ch, "is_dm") == flag(&self.active, "is_dm")
                    && (!flag(ch, "is_nsfw") || self.nav.nsfw)
            })
    }
    pub(crate) fn bot_click(&mut self, m: &Value, tap: Interaction) {
        let code = s(&self.active, "code");
        let direct = flag(&self.active, "is_dm");
        if !self.bot_allowed(code)
            || !usable(m, direct)
            || self.bots.form.is_some()
            || self
                .bots
                .last
                .as_ref()
                .is_some_and(|c| c.pending.is_some() && c.at.elapsed() < WAIT)
        {
            return;
        }
        let Some(id) = m["id"].as_i64() else { return };
        let current = self
            .messages
            .iter()
            .find(|v| v["id"] == id)
            .or_else(|| self.nav.pins.iter().flatten().find(|v| v["id"] == id));
        let Some(live) = current.or_else(|| m["thread_id"].is_i64().then_some(m)) else {
            return;
        };
        if live["user_id"] != m["user_id"]
            || !usable(live, direct)
            || messages::burn_hidden(live, &self.identity["id"])
        {
            return;
        }
        let Some(mut data) = response(live, &tap) else {
            return;
        };
        let bot = live["user_id"].as_i64();
        let mut key = None;
        let payload = if direct {
            let Some(cipher) = bot.and_then(|id| self.dm.bot_cipher(&self.active, id)) else {
                self.status = "Verify the bot’s direct message key first.".into();
                return;
            };
            let Ok(sealed) = cipher.encrypt(&data.to_string()) else {
                self.status = "Couldn’t encrypt this response.".into();
                return;
            };
            key = Some(cipher.id());
            json!({"messageId":id,"sealed":sealed})
        } else {
            data.as_object_mut().unwrap().remove("custom_id");
            data["messageId"] = json!(id);
            data["customId"] = json!(tap.id);
            data
        };
        self.bots.last = Some(Click {
            id,
            room: code.to_owned(),
            bot,
            key,
            at: Instant::now(),
            pending: Some(self.request("bot-interaction", payload)),
        });
    }
    pub(crate) fn bot_event(&mut self, event: &str, data: &Value) {
        match event {
            "bot-modal" => self.accept_bot_form(data),
            "message-bot-parts"
                if self.active["code"] == data["channelCode"] && !flag(&self.active, "is_dm") =>
            {
                for m in self
                    .messages
                    .iter_mut()
                    .chain(self.nav.pins.iter_mut().flatten())
                {
                    replace_parts(m, data);
                }
                self.feed.changed();
            }
            "message-deleted" | "message-burned"
                if self.bots.last.as_ref().is_some_and(|l| {
                    data["messageId"] == l.id && data["channelCode"] == l.room
                }) =>
            {
                self.bots = Default::default()
            }
            "channels-list"
                if self.bots.last.as_ref().is_some_and(|l| {
                    !data
                        .as_array()
                        .is_some_and(|channels| channels.iter().any(|c| c["code"] == l.room))
                }) =>
            {
                self.bots = Default::default()
            }
            _ => {}
        }
    }
    pub(crate) fn bot_reply(&mut self, id: u64, data: &Value) -> bool {
        if self
            .bots
            .last
            .as_ref()
            .is_some_and(|c| c.pending == Some(id))
        {
            if flag(data, "ok") {
                if let Some(last) = &mut self.bots.last {
                    last.pending = None;
                }
            } else {
                self.bots = Default::default();
                self.status = "The bot did not accept that action.".into();
            }
            return true;
        }
        let Some(form) = self
            .bots
            .form
            .as_mut()
            .filter(|f| f.sending.is_some_and(|(request, _)| request == id))
        else {
            return false;
        };
        if flag(data, "ok") {
            self.bots = Default::default();
            self.status = "Sent to the bot.".into();
        } else {
            form.sending = None;
            form.problem = "The bot declined this form. Review your answers or cancel.".into();
        }
        true
    }
}
