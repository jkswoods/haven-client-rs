//! Ferry is operated by the Haven server. A public room and an explicit
//! direction are required to send anything to Discord. Never relay a DM.
use super::*;
use zeroize::{Zeroize, Zeroizing};
#[cfg(test)]
mod tests;
mod ui;

#[derive(Default, PartialEq, Clone, Copy)]
enum Page {
    #[default]
    Links,
    Pair,
    Options,
    Roles,
}
#[derive(Default)]
pub(super) struct Ferry {
    config: Option<Config>,
    page: Page,
    token: Zeroizing<String>,
    guild: i64,
    channel: i64,
    discord: i64,
    direction: usize,
    all: bool,
    review: Option<Review>,
    sent: Option<Action>,
    consent: bool,
    token_verified: bool,
}
struct Config {
    enabled: bool,
    connected: bool,
    ready: bool,
    bot: String,
    links: Vec<Link>,
    roles: Vec<(i64, String, bool)>,
    guilds: Vec<Guild>,
    options: [bool; 5],
}
struct Link {
    id: i64,
    room: i64,
    to: String,
    caption: String,
    direction: usize,
    all: bool,
    active: bool,
}
struct Guild {
    id: String,
    name: String,
    targets: Vec<(String, String, bool)>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Pair,
    Activate(i64, bool),
    Remove(i64),
    SetRole(i64, bool),
    Enabled(bool),
    Option(usize, bool),
    Token,
    Clear,
}
#[derive(PartialEq)]
struct Review {
    action: Action,
    title: String,
    detail: String,
    event: &'static str,
    body: Value,
}
const DIRECTIONS: [(&str, &str); 3] = [
    ("to_haven", "Discord → Haven"),
    ("to_discord", "Haven → Discord"),
    ("both", "Both ways"),
];
const OPTIONS: [(&str, &str, &str); 5] = [
    ("ferry_copy_files", "copyFiles", "Copy shared files"),
    ("ferry_allow_mentions", "allowMentions", "Relay mentions"),
    ("ferry_allow_personas", "allowPersonas", "Allow personas"),
    ("ferry_relay_bots", "relayBots", "Relay bot messages"),
    ("ferry_allow_dms", "allowDms", "Direct messages"),
];
fn snowflake(id: &str) -> bool {
    (15..=25).contains(&id.len()) && id.bytes().all(|v| v.is_ascii_digit())
}
fn pick<T>(list: &[T], id: i64) -> Option<&T> {
    list.get(usize::try_from(id).ok()?.checked_sub(1)?)
}
fn open(app: &App, ch: &Value) -> bool {
    valid_channel(ch)
        && crate::chat::public_channel(ch, &app.channels)
        && !flag(ch, "is_calendar")
        && ch["expires_at"].is_null()
        && ch["text_enabled"] != 0
        && ch["text_enabled"] != false
}
fn caption(ch: &Value) -> String {
    format!("#{}  ·  {}", preview(s(ch, "name"), 45), ch["id"])
}
impl Config {
    fn read(v: &Value) -> Option<Self> {
        let status = &v["state"];
        if !status["enabled"].is_boolean()
            || !status["hasToken"].is_boolean()
            || !v["links"].is_array()
        {
            return None;
        }
        let links = field(v, "links")
            .iter()
            .take(2000)
            .filter_map(|c| {
                Some(Link {
                    id: c["id"].as_i64().filter(|n| *n > 0)?,
                    room: c["channel_id"].as_i64().filter(|n| *n > 0)?,
                    to: s(c, "discord_channel_id").into(),
                    caption: format!(
                        "{} / #{}",
                        preview(s(c, "guild_name"), 40),
                        preview(s(c, "discord_channel_name"), 40)
                    ),
                    direction: DIRECTIONS
                        .iter()
                        .position(|(name, _)| *name == s(c, "direction"))?,
                    all: c["out_mode"] == "all",
                    active: flag(c, "is_active"),
                })
            })
            .collect::<Vec<_>>();
        if links.len() != field(v, "links").len() {
            return None;
        }
        let roles = field(v, "roles")
            .iter()
            .take(500)
            .filter_map(|r| {
                Some((
                    r["id"].as_i64().filter(|n| *n > 0)?,
                    preview(s(r, "name"), 60),
                    flag(r, "can_ferry"),
                ))
            })
            .collect();
        let guilds = field(v, "guilds")
            .iter()
            .take(200)
            .filter(|g| snowflake(s(g, "id")))
            .map(|g| Guild {
                id: s(g, "id").into(),
                name: preview(s(g, "name"), 72),
                targets: field(g, "channels")
                    .iter()
                    .take(2000)
                    .filter(|c| snowflake(s(c, "id")) && !flag(c, "hidden"))
                    .map(|c| {
                        (
                            s(c, "id").to_owned(),
                            preview(s(c, "name"), 72),
                            flag(c, "forum") || matches!(c["type"].as_i64(), Some(15 | 16)),
                        )
                    })
                    .collect(),
            })
            .collect();
        Some(Self {
            enabled: flag(status, "enabled"),
            ready: flag(status, "hasToken"),
            connected: flag(status, "connected"),
            bot: preview(s(&status["bot"], "username"), 60),
            links,
            roles,
            guilds,
            options: OPTIONS.map(|(_, key, _)| flag(status, key)),
        })
    }
    fn valid(&self, app: &App) -> bool {
        self.links
            .iter()
            .filter(|l| l.active)
            .all(|l| room(app, l.room).is_some_and(|r| open(app, r)))
    }
    fn link(&self, id: i64) -> Option<&Link> {
        self.links.iter().find(|v| v.id == id)
    }
}
impl Ferry {
    pub fn dirty(&self) -> bool {
        self.review.is_some() || !self.token.is_empty() || self.channel != 0
    }
    fn plan(&self, app: &App, action: Action) -> Option<Review> {
        if !app.can_admin()
            || !app.access_rights.owner
            || app.prefs.streamer
            || app.sharing_display()
        {
            return None;
        }
        let cfg = self.config.as_ref()?;
        let (title, detail, event, body) = match action {
            Action::Pair => {
                let ch = room(app, self.channel)?;
                let g = pick(&cfg.guilds, self.guild)?;
                let (id, channel, forum) = pick(&g.targets, self.discord)?;
                if !open(app, ch)
                    || *forum != flag(ch, "is_forum")
                    || !cfg.connected
                    || cfg
                        .links
                        .iter()
                        .any(|l| l.room == self.channel && &l.to == id)
                {
                    return None;
                }
                let (key, label) = DIRECTIONS.get(self.direction)?;
                let all = *forum || self.all;
                let mode = if self.direction == 0 {
                    "Messages from Discord can appear on Haven."
                } else if all {
                    "Every eligible post and reply can leave Haven."
                } else {
                    "Only messages sent by command leave Haven."
                };
                (
                    format!("Pair {} with {} / #{channel}?", caption(ch), g.name),
                    format!(
                        "{label}. {mode} People on the other server can read relayed messages."
                    ),
                    "ferry:create-link",
                    json!({"channelCode":ch["code"],"guildId":g.id,"discordChannelId":id,"direction":key,"outMode":if all{"all"}else{"command"}}),
                )
            }
            Action::Activate(id, on) => {
                let link = cfg.link(id)?;
                if on == link.active || on && !room(app, link.room).is_some_and(|c| open(app, c)) {
                    return None;
                }
                let from =
                    room(app, link.room).map_or_else(|| "Unavailable channel".to_string(), caption);
                (
                    format!(
                        "{} {from} and {}?",
                        if on { "Resume" } else { "Pause" },
                        link.caption
                    ),
                    format!(
                        "{} · {}",
                        DIRECTIONS[link.direction].1,
                        if link.all {
                            "Every eligible message"
                        } else {
                            "Outgoing messages by command"
                        }
                    ),
                    "ferry:update-link",
                    json!({"id":id,"isActive":on}),
                )
            }
            Action::Remove(id) => {
                let link = cfg.link(id)?;
                (format!("Remove the link to {}?",link.caption),"This stops delivery and removes forum thread mappings. The webhook on Discord remains.".into(),"ferry:delete-link",json!({"id":id}))
            }
            Action::SetRole(id, allow) => {
                let (_, name, _) = cfg
                    .roles
                    .iter()
                    .find(|(n, _, on)| *n == id && *on != allow)?;
                (
                    format!(
                        "{} Ferry access for {name}?",
                        if allow { "Allow" } else { "Remove" }
                    ),
                    "This changes the role’s server-wide permission to send through Ferry.".into(),
                    "ferry:set-role-permission",
                    json!({"roleId":id,"allowed":allow}),
                )
            }
            Action::Enabled(on) => {
                if on == cfg.enabled || on && (!cfg.ready || !cfg.valid(app)) {
                    return None;
                }
                (
                    format!("{} Ferry?", if on { "Enable" } else { "Pause" }),
                    format!(
                        "This affects all {} active channel pairings on the server.",
                        cfg.links.iter().filter(|r| r.active).count()
                    ),
                    "ferry:set-option",
                    json!({"key":"ferry_enabled","value":on}),
                )
            }
            Action::Option(n, on) => {
                let (key, _, name) = OPTIONS.get(n)?;
                if cfg.options[n] == on || on && (*key == "ferry_allow_dms" || !cfg.valid(app)) {
                    return None;
                }
                (
                    format!("{} · {}?", name, if on { "Enable" } else { "Disable" }),
                    "This changes how the server handles messages for every pairing.".into(),
                    "ferry:set-option",
                    json!({"key":key,"value":on}),
                )
            }
            Action::Token => {
                let value = self.token.trim();
                if !(50..=120).contains(&value.len())
                    || value.chars().any(char::is_whitespace)
                    || value.contains("://")
                    || cfg.enabled
                {
                    return None;
                }
                ("Save this Discord bot token on Haven?".into(),"The Haven server will verify the bot with Discord and store this credential. Use a bot token from a server you manage.".into(),"ferry:set-token",Value::Null)
            }
            Action::Clear if cfg.ready => (
                "Remove Ferry’s bot token?".into(),
                "Ferry will stop for everyone. Existing pairings stay configured.".into(),
                "ferry:clear-token",
                json!({}),
            ),
            _ => return None,
        };
        Some(Review {
            action,
            title,
            detail,
            event,
            body,
        })
    }
    fn confirm(&mut self, app: &App) -> Option<Request> {
        let mut review = self.review.take()?;
        if !self.consent || self.plan(app, review.action)? != review {
            return None;
        }
        self.consent = false;
        if review.action == Action::Token {
            review.body = json!({"token":self.token.trim()});
            self.token.zeroize();
        }
        self.sent = Some(review.action);
        self.token_verified = false;
        Some(Request::broadcast(review.event, review.body))
    }
    pub fn confirmed(&mut self, event: &str, v: &Value) -> Option<String> {
        if event == "ferry:token-ok" && self.sent == Some(Action::Token) {
            self.token_verified = true;
            return None;
        }
        if event != "ferry:config" {
            return None;
        }
        let cfg = Config::read(v)?;
        let changed = match self.sent {
            None => true,
            Some(Action::Pair) => {
                let g = pick(&self.config.as_ref()?.guilds, self.guild)?;
                let target = pick(&g.targets, self.discord)?;
                cfg.links.iter().any(|l| {
                    l.room == self.channel && l.to == target.0 && l.direction == self.direction
                })
            }
            Some(Action::Activate(id, on)) => cfg.link(id).is_some_and(|l| l.active == on),
            Some(Action::Remove(id)) => cfg.link(id).is_none(),
            Some(Action::SetRole(id, on)) => cfg.roles.iter().any(|(n, _, v)| *n == id && *v == on),
            Some(Action::Enabled(on)) => cfg.enabled == on,
            Some(Action::Option(n, on)) => cfg.options.get(n) == Some(&on),
            Some(Action::Token) => self.token_verified && cfg.ready,
            Some(Action::Clear) => !cfg.ready && !cfg.enabled,
        };
        if !changed {
            return None;
        }
        let changed = self.sent.is_some();
        let page = if self.sent == Some(Action::Pair) {
            Page::Links
        } else {
            self.page
        };
        *self = Self {
            page,
            config: Some(cfg),
            ..Default::default()
        };
        Some(
            if changed {
                "Ferry configuration updated."
            } else {
                ""
            }
            .into(),
        )
    }
}
