use super::*;
use crate::chat::public_channel;
mod layout;
mod members;
mod presets;
mod roles;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Page {
    #[default]
    Layout,
    Types,
    Gate,
    Menu,
    Members,
    Temp,
    Rotate,
    Merge,
}
impl Page {
    const PAGES: [(Self, &'static str); 8] = [
        (Self::Layout, "Organise"),
        (Self::Types, "Types"),
        (Self::Gate, "Access"),
        (Self::Menu, "Role menu"),
        (Self::Members, "Member roles"),
        (Self::Temp, "Temporary"),
        (Self::Rotate, "Join code"),
        (Self::Merge, "Merge"),
    ];
    fn allowed(self, a: &Access) -> bool {
        match self {
            Self::Layout => a.has("create_channel") || a.has("manage_sub_channels"),
            Self::Types => a.has("manage_channel_settings") || a.server(),
            Self::Gate => a.has("manage_channel_settings"),
            Self::Menu => a.has("manage_roles") || a.has("promote_user"),
            Self::Members => a.has("manage_roles") && a.has("promote_user"),
            Self::Temp => a.has("create_temp_channel"),
            Self::Rotate | Self::Merge => a.owner,
        }
    }
}

// A review describes both the exact wire action and what the person saw.
// Regenerate it at confirmation. A refreshed list, changed parent or grant
// must not silently redirect an approved action.
#[derive(PartialEq, Debug)]
struct Proposal {
    request: Request,
    title: String,
    detail: Vec<String>,
    required: String,
}
impl Proposal {
    fn new(request: Request, title: impl Into<String>, detail: Vec<String>) -> Self {
        Self {
            request,
            title: title.into(),
            detail,
            required: String::new(),
        }
    }
    fn typed(mut self, ch: &Value) -> Self {
        self.required = s(ch, "name").to_owned();
        self
    }
}

#[derive(Default)]
pub(super) struct Editor {
    page: Page,
    layout: layout::Layout,
    types: presets::Types,
    roles: roles::Roles,
    members: members::Members,
    temp: String,
    source: i64,
    target: i64,
    stats: Option<(Value, Value)>,
    review: Option<Proposal>,
    typed: String,
}

fn visible(app: &App, ch: &Value) -> bool {
    valid_channel(ch) && public_channel(ch, &app.channels)
}
fn has(app: &App, ch: &Value, grant: &str) -> bool {
    app.access_rights.owner
        || ch["permissions"].as_array().map_or_else(
            || app.access_rights.has(grant),
            |grants| grants.iter().any(|k| k == grant || k == "*"),
        )
}
fn label(ch: &Value) -> String {
    channel_option(ch).1
}

fn mergeable(app: &App, ch: &Value) -> bool {
    visible(app, ch) && !flag(ch, "is_calendar") && ch["expires_at"].is_null()
}
impl Editor {
    pub fn dirty(&self) -> bool {
        self.review.is_some()
            || !self.temp.is_empty()
            || self.layout.dirty()
            || self.roles.dirty()
            || self.types.dirty()
    }
    pub fn packet(&mut self, event: &str, data: &Value) {
        match event {
            "channel-types" => self.types.load(data),
            "roles-updated" => {
                self.roles.invalidate();
                self.members.invalidate();
            }
            "channel-members" | "member-removed" | "channel-removed" => self.members.invalidate(),
            _ => {}
        }
    }
    fn merged(&self, app: &App) -> Option<(Value, String, String)> {
        let from = room(app, self.source)?;
        let to = room(app, self.target)?;
        if !app.access_rights.owner
            || self.source == self.target
            || !mergeable(app, from)
            || !mergeable(app, to)
            || flag(from, "is_forum") != flag(to, "is_forum")
            || to["text_enabled"] == 0
            || to["text_enabled"] == false
        {
            return None;
        }
        Some((
            json!({"fromCode":from["code"],"toCode":to["code"]}),
            label(from),
            label(to),
        ))
    }
    fn propose(&self, app: &App) -> Option<Proposal> {
        if !app.can_admin() || app.prefs.streamer || !self.page.allowed(&app.access_rights) {
            return None;
        }
        match self.page {
            Page::Layout => self.layout.propose(app),
            Page::Types => self.types.propose(app),
            Page::Menu | Page::Gate => self.roles.propose(app, self.page),
            Page::Members => self.members.propose(app, &self.roles),
            Page::Temp => {
                let name = self.temp.trim();
                if name.is_empty()
                    || name.encode_utf16().count() > 50
                    || name.chars().any(char::is_control)
                {
                    return None;
                }
                Some(Proposal::new(Request::broadcast("create-temp-channel",json!({"name":name})),
                    format!("Create #{name} for 24 hours?"),vec!["Everyone on this server will join the channel. Joining voice is a separate choice.".into()]))
            }
            Page::Rotate => {
                let ch = room(app, self.source)?;
                if s(ch, "name").is_empty() {
                    return None;
                }
                Some(
                    Proposal::new(
                        Request::broadcast("rotate-channel-code", json!({"channelId":self.source})),
                        format!("Replace the join code for {}?", label(ch)),
                        vec![format!(
                            "The current code {} and links that use it will stop working.",
                            s(ch, "code")
                        )],
                    )
                    .typed(ch),
                )
            }
            Page::Merge => {
                let (body, from, to) = self.merged(app)?;
                let (_, stats) = self
                    .stats
                    .as_ref()
                    .filter(|(pair, counts)| *pair == body && counts.is_object())?;
                let ch = room(app, self.source)?;
                if s(ch, "name").is_empty() {
                    return None;
                }
                Some(Proposal::new(Request::new("merge-channels",body),
                    format!("Merge {from} into {to}?"),vec![
                        format!("{} messages in the source, including {} exact duplicates. Similar reposts will be kept.",stats["messages"],stats["duplicates"]),
                        format!("{} webhooks · {} scheduled posts · {} role menus · {} Ferry links",stats["webhooks"],stats["scheduled"],stats["roleMenus"],stats["ferryLinks"]),
                        "Haven deletes the source. Members and history move to the destination. People there can read the combined history. This cannot be undone.".into()
                    ]).typed(ch))
            }
        }
    }
    fn confirm(&mut self, app: &App) -> Option<Request> {
        let plan = self.review.as_ref()?;
        if !self.matches(app, plan) {
            return None;
        }
        self.typed.clear();
        self.review.take().map(|v| v.request)
    }
    fn matches(&self, app: &App, plan: &Proposal) -> bool {
        (plan.required.is_empty() || self.typed == plan.required)
            && self.propose(app).as_ref() == Some(plan)
    }
    pub fn response(&mut self, event: &str, data: &Value) -> Result<String, String> {
        match event {
            "get-channel-types" if data["types"].is_array() => {
                self.types.load(data);
                return Ok(String::new());
            }
            "get-roles" if data["roles"].is_array() => {
                self.roles.load(data);
                return Ok(String::new());
            }
            "get-channel-member-roles" => return self.members.load(data),
            "merge-channels-preview" => {
                if let Some((_pair, counts)) = &mut self.stats {
                    let src = &data["counts"];
                    if [
                        "messages",
                        "duplicates",
                        "roleMenus",
                        "webhooks",
                        "scheduled",
                        "ferryLinks",
                    ]
                    .iter()
                    .all(|k| src[k].is_u64())
                    {
                        *counts = src.clone();
                        return Ok(String::new());
                    }
                }
            }
            _ if data["success"] == true || data["ok"] == true => {
                let message = match event {
                    "assign-role" | "revoke-role" => {
                        self.members.invalidate();
                        "Channel role updated. Reload members to review assignments."
                    }
                    "apply-channel-layout" => {
                        self.layout = Default::default();
                        "Channel layout saved."
                    }
                    "save-channel-type" | "set-channel-type" | "delete-channel-type" => {
                        self.types = Default::default();
                        "Channel types updated."
                    }
                    "set-channel-role-gate" | "create-role-menu" => {
                        self.roles = Default::default();
                        if event == "set-channel-role-gate" {
                            "Access updated."
                        } else {
                            "Role menu posted."
                        }
                    }
                    "merge-channels" => {
                        self.source = 0;
                        self.target = 0;
                        self.stats = None;
                        "Channels merged."
                    }
                    _ => return Err(UNCONFIRMED.into()),
                };
                return Ok(message.into());
            }
            _ => {}
        }
        if event == "merge-channels-preview" {
            self.stats = None;
        }
        Err(UNCONFIRMED.into())
    }
    pub fn confirmed(
        &mut self,
        access: &Access,
        sent: &str,
        event: &str,
        data: &Value,
    ) -> Option<String> {
        match (sent, event) {
            ("create-temp-channel", "temp-channel-created")
                if access.has("create_temp_channel")
                    && data["created_by"] == access.id
                    && s(data, "name") == self.temp.trim()
                    && valid_channel(data) =>
            {
                self.temp.clear();
                Some("Temporary channel created.".into())
            }
            ("rotate-channel-code", "channel-code-rotated")
                if access.owner
                    && data["channelId"] == self.source
                    && data["newCode"].is_string()
                    && data["newCode"] != data["oldCode"] =>
            {
                self.source = 0;
                Some("Join code replaced.".into())
            }
            _ => None,
        }
    }
    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) -> Option<Request> {
        if let Some(plan) = &self.review {
            ui.label(bold(&plan.title, 16.));
            for line in &plan.detail {
                ui.label(line);
            }
            let same = self.propose(app).as_ref() == Some(plan);
            if !same {
                ui.colored_label(
                    p.danger,
                    "The selection or permissions changed. Check your choices again.",
                );
            } else if !plan.required.is_empty() {
                ui.label(format!("Type {} to confirm.", plan.required));
                input(ui, &mut self.typed, "Channel name", 100);
            }
            let allowed = same && (plan.required.is_empty() || self.typed == plan.required);
            return ui
                .horizontal_wrapped(|ui| {
                    if click(ui, "Back", true) {
                        self.review = None;
                        self.typed.clear();
                    }
                    if click(ui, "Confirm", allowed) {
                        return self.confirm(app);
                    }
                    None
                })
                .inner;
        }
        let access = &app.access_rights;
        if !self.page.allowed(access) {
            self.page = Page::PAGES.iter().find(|(k, _)| k.allowed(access))?.0;
        }
        ui.horizontal_wrapped(|ui| {
            for (tab, name) in Page::PAGES {
                if tab.allowed(access) && w::dialog::tab(ui, p, &mut self.page, tab, name) {
                    self.stats = None;
                }
            }
        });
        ui.add_space(6.);
        let start = match self.page {
            Page::Layout => {
                self.layout.ui(ui, p, app);
                None
            }
            Page::Types => self.types.ui(ui, p, app),
            Page::Menu | Page::Gate => self.roles.ui(ui, p, app, self.page),
            Page::Members => self.members.ui(ui, p, app, &self.roles),
            Page::Temp => {
                ui.label("Create a public voice channel that expires after 24 hours.");
                input(ui, &mut self.temp, "Channel name", 50);
                None
            }
            Page::Rotate => {
                ui.label("Replace a channel’s join code and retire the old links.");
                choices(
                    ui,
                    "rotate",
                    &mut self.source,
                    "Choose a channel",
                    app.channels
                        .iter()
                        .filter(|ch| valid_channel(ch))
                        .map(channel_option),
                );
                None
            }
            Page::Merge => {
                ui.label("Combine the histories and members of two public channels.");
                choices(
                    ui,
                    "from",
                    &mut self.source,
                    "Source to remove",
                    app.channels
                        .iter()
                        .filter(|ch| mergeable(app, ch))
                        .map(channel_option),
                );
                let from = room(app, self.source);
                choices(
                    ui,
                    "to",
                    &mut self.target,
                    "Destination to keep",
                    app.channels
                        .iter()
                        .filter(|ch| {
                            mergeable(app, ch)
                                && ch["id"] != self.source
                                && from.is_some_and(|v| flag(ch, "is_forum") == flag(v, "is_forum"))
                        })
                        .map(channel_option),
                );
                let (body, _, _) = self.merged(app)?;
                if !self
                    .stats
                    .as_ref()
                    .is_some_and(|(pair, stats)| *pair == body && stats.is_object())
                {
                    self.stats = None;
                    if click(ui, "Preview merge", true) {
                        self.stats = Some((body.clone(), Value::Null));
                        return Some(Request::new("merge-channels-preview", body));
                    }
                    return None;
                }
                None
            }
        };
        if start.is_some() {
            return start;
        }
        let proposal = self.propose(app);
        ui.add_space(6.);
        if click(ui, "Review changes", proposal.is_some()) {
            self.typed.clear();
            self.review = proposal;
        }
        None
    }
}
