//! Bot accounts and incoming webhooks. Only retain list fields needed for
//! management. A user-requested credential has a separate, short lifetime.
use super::*;
use zeroize::Zeroizing;
#[cfg(test)]
mod tests;
mod ui;

#[derive(Default)]
pub(super) struct Integrations {
    loaded: bool,
    requested: bool,
    can_create: bool,
    items: Vec<Item>,
    search: String,
    draft: Option<Draft>,
    review: Option<Review>,
    sent: Option<Review>,
    secret: Option<Secret>,
    typed: String,
}
struct Item {
    id: i64,
    name: String,
    enabled: bool,
    kind: Kind,
}
enum Kind {
    Account {
        full: bool,
        posted: bool,
        delete: bool,
        creators: Vec<(i64, String)>,
    },
    Hook {
        room: i64,
        creator: i64,
        callback: bool,
        privileged: bool,
    },
}
#[derive(Default)]
struct Draft {
    id: i64,
    name: String,
    original: String,
    channel: i64,
    creator: i64,
}
#[derive(Debug, PartialEq, Clone, Copy)]
enum Action {
    Save,
    Toggle,
    Regenerate,
    Delete,
    Access(i64, bool),
    Show,
}
#[derive(Debug, PartialEq)]
struct Review {
    action: Action,
    heading: String,
    detail: String,
    required: String,
    job: Request,
}
struct Secret {
    value: Zeroizing<String>,
    channel: Option<i64>,
    until: Instant,
    show: bool,
    copied: bool,
}
impl Secret {
    fn new(token: &str, channel: Option<i64>) -> Option<Self> {
        if channel.is_some() {
            if token.len() != 64 || !token.bytes().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
        } else if !(16..=4096).contains(&token.len())
            || !token
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
        {
            return None;
        }
        Some(Self {
            value: Zeroizing::new(token.into()),
            channel,
            until: Instant::now() + Duration::from_secs(120),
            show: false,
            copied: false,
        })
    }
}
fn clean(name: &str, hook: bool) -> bool {
    if hook {
        !name.is_empty()&&name.chars().count()<=32&&!name.chars().any(|ch|ch.is_control()||matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200e}'|'\u{200f}'))
    } else {
        (3..=20).contains(&name.len())
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    }
}
fn valid_id(row: &Value) -> Option<i64> {
    row["id"].as_i64().filter(|id| *id > 0)
}
impl Item {
    fn account(row: &Value) -> Option<Self> {
        Some(Self {
            id: valid_id(row)?,
            name: preview(s(row, "name"), 60),
            enabled: !flag(row, "disabled"),
            kind: Kind::Account {
                full: flag(row, "editCreators"),
                posted: flag(row, "hasMessages"),
                delete: flag(row, "canDelete"),
                creators: field(row, "creators")
                    .iter()
                    .take(500)
                    .filter_map(|v| Some((valid_id(v)?, preview(s(v, "name"), 70))))
                    .collect(),
            },
        })
    }
    fn webhook(a: &Access, row: &Value) -> Option<Self> {
        let creator = row["created_by"].as_i64().unwrap_or_default();
        if !a.has("manage_webhooks") || !a.owner && creator != a.id {
            return None;
        }
        Some(Self {
            id: valid_id(row)?,
            name: preview(s(row, "name"), 60),
            enabled: flag(row, "is_active"),
            kind: Kind::Hook {
                creator,
                room: row["channel_id"].as_i64().filter(|n| *n > 0)?,
                callback: !s(row, "callback_url").is_empty(),
                privileged: flag(row, "can_use_voice") || flag(row, "can_moderate"),
            },
        })
    }
    fn channel(&self) -> i64 {
        match self.kind {
            Kind::Hook { room, .. } => room,
            _ => 0,
        }
    }
    fn allowed(&self, app: &App, page: Section) -> bool {
        let a = &app.access_rights;
        match self.kind {
            Kind::Account { .. } => page == Section::Bots && a.permits(page),
            Kind::Hook {
                room: id, creator, ..
            } => {
                page == Section::Webhooks
                    && a.has("manage_webhooks")
                    && (a.owner || creator == a.id)
                    && room(app, id).is_some()
            }
        }
    }
}
impl Integrations {
    pub fn dirty(&self) -> bool {
        self.review.is_some()
            || self
                .secret
                .as_ref()
                .is_some_and(|v| v.until > Instant::now() && !v.copied)
            || self.draft.as_ref().is_some_and(|d| {
                d.name != d.original
                    || d.creator != 0
                    || d.channel != self.find(d.id).map_or(0, Item::channel)
            })
    }
    fn find(&self, id: i64) -> Option<&Item> {
        self.items.iter().find(|v| v.id == id)
    }
    fn reset(&mut self) {
        self.items.clear();
        self.draft = None;
        self.loaded = false;
        self.review = None;
        self.sent = None;
        self.typed.clear();
        self.requested = false;
    }
    pub fn bot_update(&mut self) {
        if self
            .items
            .iter()
            .any(|v| matches!(v.kind, Kind::Account { .. }))
        {
            self.reset();
        }
    }
    pub fn invalidate(&mut self) {
        self.reset();
        self.secret = None;
    }
    fn create_allowed(&self, a: &Access, page: Section) -> bool {
        page == Section::Bots && a.has("manage_bots") && self.can_create
            || page == Section::Webhooks && a.has("manage_webhooks")
    }
    fn review(&self, app: &App, page: Section, action: Action) -> Option<Review> {
        let a = &app.access_rights;
        if !self.loaded
            || !app.can_admin()
            || !a.permits(page)
            || app.prefs.streamer
            || app.sharing_display()
        {
            return None;
        }
        let hook = page == Section::Webhooks;
        let d = self.draft.as_ref()?;
        let name = d.name.trim();
        let id = d.id;
        let mut required = String::new();
        let (heading, detail, job) = if id == 0 {
            if action != Action::Save || !self.create_allowed(a, page) || !clean(name, hook) {
                return None;
            }
            if hook {
                let ch = room(app, d.channel)?;
                if !crate::chat::public_channel(ch, &app.channels) {
                    return None;
                }
                (
                    format!("Create {name} in #{}?", s(ch, "name")),
                    "Anyone with the URL can post in this channel. Keep it private.".into(),
                    Request::broadcast(
                        "create-webhook",
                        json!({"name":name,"channelCode":ch["code"]}),
                    ),
                )
            } else {
                (format!("Create bot {name}?"),"The bot receives this server’s default roles and channels. Save its new token in a secure location.".into(),Request::new("create-bot",json!({"name":name})))
            }
        } else {
            let item = self
                .find(id)
                .filter(|item| item.allowed(app, page) && d.original == item.name)?;
            let title = &item.name;
            match action {
                Action::Save if clean(name, hook) => {
                    let mut detail = String::new();
                    let job = match &item.kind {
                        Kind::Account { .. } if name != title => {
                            Request::new("rename-bot", json!({"botId":id,"name":name}))
                        }
                        Kind::Hook {
                            room: old,
                            callback,
                            privileged,
                            ..
                        } => {
                            let mut body = json!({"id":id});
                            if name != title {
                                body["name"] = json!(name);
                            }
                            if d.channel != *old {
                                let new = room(app, d.channel)?;
                                if *callback
                                    || *privileged && !a.owner
                                    || !crate::chat::public_channel(new, &app.channels)
                                {
                                    return None;
                                }
                                detail=format!("New posts will move from #{} to #{}. Anyone with the URL will be able to post there.",s(room(app,*old)?,"name"),s(new,"name"));
                                body["channel_id"] = json!(d.channel);
                            } else if name == title {
                                return None;
                            }
                            Request::broadcast("update-webhook", body)
                        }
                        _ => return None,
                    };
                    (format!("Save {title} as {name}?"), detail, job)
                }
                Action::Save => return None,
                Action::Toggle => {
                    let job = if hook {
                        Request::broadcast("toggle-webhook", json!({"webhookId":id}))
                    } else {
                        Request::new(
                            "set-bot-disabled",
                            json!({"botId":id,"disabled":item.enabled}),
                        )
                    };
                    (
                        format!(
                            "{} {title}?",
                            if item.enabled { "Disable" } else { "Enable" }
                        ),
                        if item.enabled {
                            "Its current access will stop.".into()
                        } else {
                            "Its existing credential will work again.".into()
                        },
                        job,
                    )
                }
                Action::Show if hook => (
                    format!("Get the URL for {title}?"),
                    "Keep this address private. Anyone who knows it can post here.".into(),
                    Request::broadcast("get-webhooks", json!({})),
                ),
                Action::Regenerate if !hook => {
                    required = title.clone();
                    (
                        format!("Replace the token for {title}?"),
                        "Haven signs out this bot and invalidates the current token immediately."
                            .into(),
                        Request::new("regenerate-bot-token", json!({"botId":id})),
                    )
                }
                Action::Delete => {
                    let job = match item.kind {
                        Kind::Account {
                            delete: true,
                            posted,
                            ..
                        } if a.owner || !posted && a.has("manage_bots") => {
                            Request::new("delete-bot", json!({"botId":id}))
                        }
                        Kind::Hook { .. } => {
                            Request::broadcast("delete-webhook", json!({"webhookId":id}))
                        }
                        _ => return None,
                    };
                    required = title.clone();
                    (
                        format!("Delete {title}?"),
                        if hook {
                            "This URL will stop working permanently."
                        } else {
                            "The bot account and its messages will be deleted permanently."
                        }
                        .into(),
                        job,
                    )
                }
                Action::Access(user, add) if a.has("manage_bots") && user > 0 => {
                    let Kind::Account {
                        full: true,
                        creators,
                        ..
                    } = &item.kind
                    else {
                        return None;
                    };
                    if creators.iter().any(|(n, _)| *n == user) == add {
                        return None;
                    }
                    let who = if add {
                        let row = app.people.iter().find(|v| {
                            v["id"] == user
                                && !flag(v, "is_bot")
                                && !flag(v, "bot")
                                && !flag(v, "isBot")
                        })?;
                        format!("{}  ·  {user}", display(row))
                    } else {
                        format!(
                            "{}  ·  {user}",
                            creators.iter().find(|(n, _)| *n == user)?.1
                        )
                    };
                    (format!("{} {who} {} {title}?",if add{"Add"}else{"Remove"},if add{"to"}else{"from"}),if add{"This member can rename the bot and replace its token."}else{"Removing creator access does not invalidate any existing token. Rotate it separately if needed."}.into(),Request::new(if add{"add-bot-creator"}else{"remove-bot-creator"},json!({"botId":id,"userId":user})))
                }
                _ => return None,
            }
        };
        Some(Review {
            action,
            heading,
            detail,
            required,
            job,
        })
    }
    fn confirm(&mut self, app: &App, page: Section) -> Option<Request> {
        let plan = self.review.take()?;
        if (!plan.required.is_empty() && plan.required != self.typed)
            || self.review(app, page, plan.action)? != plan
        {
            return None;
        }
        self.typed.clear();
        let job = Request {
            event: plan.job.event,
            body: plan.job.body.clone(),
            acknowledged: plan.job.acknowledged,
        };
        self.sent = Some(plan);
        Some(job)
    }
}

impl Integrations {
    pub fn response(&mut self, a: &Access, event: &str, data: &Value) -> Result<String, String> {
        if !a.permits(Section::Bots) {
            return Err(UNCONFIRMED.into());
        }
        if event == "get-bots" && data["bots"].is_array() {
            self.items = field(data, "bots")
                .iter()
                .take(1000)
                .filter_map(Item::account)
                .collect();
            self.loaded = true;
            self.can_create = flag(data, "canCreate") && a.has("manage_bots");
            return Ok(String::new());
        }
        let Some(review) = self.sent.take().filter(|v| v.job.event == event) else {
            return Err(UNCONFIRMED.into());
        };
        if matches!(event, "create-bot" | "regenerate-bot-token") {
            if event == "create-bot"
                && (!a.has("manage_bots") || s(&data["bot"], "name") != s(&review.job.body, "name"))
            {
                return Err(UNCONFIRMED.into());
            }
            self.secret = Secret::new(s(data, "token"), None);
            self.reset();
            return if self.secret.is_some() {
                Ok("The new bot token is ready.".into())
            } else {
                Err(UNCONFIRMED.into())
            };
        }
        if data["success"] != true {
            return Err(UNCONFIRMED.into());
        }
        self.reset();
        Ok("Bot account updated.".into())
    }
    pub fn confirmed(
        &mut self,
        a: &Access,
        sent: &str,
        event: &str,
        data: &Value,
    ) -> Option<String> {
        if !a.has("manage_webhooks") {
            return None;
        }
        let plan = self.sent.as_ref().filter(|v| v.job.event == sent);
        let message = match (sent, event) {
            ("create-webhook", "webhook-created") => {
                let body = &plan?.job.body;
                let channel = self.draft.as_ref()?.channel;
                if valid_id(data).is_none()
                    || data["channel_id"] != channel
                    || data["channel_code"] != body["channelCode"]
                    || data["name"] != body["name"]
                {
                    return None;
                }
                self.secret = Some(Secret::new(s(data, "token"), Some(channel))?);
                "The new webhook URL is ready."
            }
            ("toggle-webhook", "webhook-toggled") => {
                if data["webhookId"] != plan?.job.body["webhookId"] {
                    return None;
                }
                if flag(data, "is_active") {
                    "Webhook enabled."
                } else {
                    "Webhook disabled."
                }
            }
            ("delete-webhook", "webhook-deleted")
                if data["webhookId"] == plan?.job.body["webhookId"] =>
            {
                "Webhook deleted."
            }
            ("get-webhooks" | "update-webhook", "webhooks-list")
                if data.get("channelCode").is_none() =>
            {
                let rows = data["webhooks"].as_array()?;
                let mut message = "";
                if let Some(plan) = plan {
                    let d = self.draft.as_ref()?;
                    let row = rows.iter().find(|v| v["id"] == d.id)?;
                    let item = Item::webhook(a, row)?;
                    match plan.action {
                        Action::Show => {
                            if d.original != item.name
                                || self.find(d.id)?.channel() != item.channel()
                            {
                                return None;
                            }
                            self.secret = Some(Secret::new(s(row, "token"), Some(item.channel()))?);
                            message = "Webhook URL retrieved.";
                        }
                        Action::Save => {
                            if d.name.trim() != item.name || item.channel() != d.channel {
                                return None;
                            }
                            message = "Webhook updated.";
                        }
                        _ => return None,
                    }
                } else if sent == "update-webhook" {
                    return None;
                }
                self.reset();
                self.loaded = true;
                self.items = rows
                    .iter()
                    .filter_map(|r| Item::webhook(a, r))
                    .take(1000)
                    .collect();
                return Some(message.into());
            }
            _ => return None,
        };
        self.reset();
        Some(message.into())
    }
    fn load(&mut self, page: Section) -> Request {
        self.reset();
        self.requested = true;
        if page == Section::Bots {
            Request::new("get-bots", json!({}))
        } else {
            Request::broadcast("get-webhooks", json!({}))
        }
    }
}
