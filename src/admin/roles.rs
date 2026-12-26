//! Only the explicitly held global grants can be delegated. Leave unedited
//! attributes out of the update so gradients, icons and channel links survive.
mod exceptions;
mod templates;
use super::{tools::Action, *};
use crate::widgets::EditMenu as _;
pub(super) use exceptions::permitted as exception_allowed;
use std::collections::BTreeSet;
const RESTRICTED: &[&str] = &[
    "transfer_admin",
    "manage_roles",
    "manage_server",
    "delete_channel",
    "view_all_channels",
];
const GROUPS: &[(&str, &[&str])] = &[
    (
        "Messages",
        &[
            "view_history",
            "edit_own_messages",
            "delete_own_messages",
            "upload_files",
            "pin_message",
            "send_self_destruct",
            "mention_everyone",
            "highlight_messages",
            "use_tts",
            "read_only_override",
        ],
    ),
    (
        "People & moderation",
        &[
            "view_channel_members",
            "view_all_members",
            "invite_users",
            "kick_user",
            "mute_user",
            "ban_user",
            "ban_ip",
            "delete_message",
            "delete_lower_messages",
            "archive_messages",
            "move_messages",
            "manage_display_names",
            "view_audit_log",
        ],
    ),
    (
        "Channels",
        &[
            "create_channel",
            "create_temp_channel",
            "manage_sub_channels",
            "rename_channel",
            "rename_sub_channel",
            "set_channel_topic",
            "manage_channel_settings",
            "delete_channel",
            "view_all_channels",
        ],
    ),
    (
        "Voice & media",
        &[
            "use_voice",
            "manage_music_queue",
            "manage_soundboard",
            "manage_emojis",
            "manage_stickers",
            "manage_tags",
            "manage_badges",
        ],
    ),
    (
        "Server",
        &[
            "use_ferry",
            "manage_bots",
            "manage_webhooks",
            "promote_user",
            "manage_roles",
            "manage_server",
            "transfer_admin",
        ],
    ),
];
pub(super) fn grantable(access: &Access, key: &str) -> bool {
    access.has(key) && (access.owner || !RESTRICTED.contains(&key))
}
fn verbs(role: &Value) -> BTreeSet<String> {
    role["permissions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
fn holds(user: &Value, id: i64) -> bool {
    user["roleIds"]
        .as_array()
        .is_some_and(|roles| roles.iter().any(|v| *v == id))
}
fn rank(user: &Value, roles: &[Value]) -> i64 {
    if flag(user, "isAdmin") {
        return 100;
    }
    let Some(ids) = user["roleIds"].as_array() else {
        return 100;
    };
    let maximum = ids
        .iter()
        .filter_map(|id| roles.iter().find(|r| r["id"] == *id))
        .map(|r| r["level"].as_i64().unwrap_or(100))
        .max()
        .unwrap_or_default();
    maximum.max(user["effectiveLevel"].as_i64().unwrap_or_default())
}
fn editable(a: &Access, role: &Value, roles: &[Value], users: &[Value]) -> bool {
    let Some(id) = role["id"].as_i64().filter(|&i| i > 0) else {
        return false;
    };
    a.permits(Section::Roles)
        && (a.owner
            || (role["level"].as_i64().is_some_and(|l| l > 0 && l < a.level)
                && !users
                    .iter()
                    .any(|u| holds(u, id) && (rank(u, roles) >= a.level || u["id"] == a.id))))
}

#[derive(PartialEq, Clone)]
struct Edit {
    id: Option<i64>,
    name: String,
    level: i64,
    color: String,
    grants: BTreeSet<String>,
    channel: bool,
    upload: Option<i64>,
}
impl Edit {
    fn new(role: &Value, a: &Access) -> Self {
        Self {
            id: role["id"].as_i64(),
            name: s(role, "name").into(),
            level: role["level"].as_i64().unwrap_or(10.min(a.level - 1).max(1)),
            color: s(role, "color").into(),
            grants: verbs(role),
            channel: role["scope"] == "channel",
            upload: role["max_upload_mb"]
                .as_i64()
                .filter(|v| (1..=102400).contains(v)),
        }
    }
    fn action(&self, a: &Access, original: &Edit) -> Option<Action> {
        if !a.permits(Section::Roles)
            || self == original
            || self.id != original.id
            || !(1..a.level).contains(&self.level)
            || self.name.trim().is_empty()
            || self.name.encode_utf16().count() > 30
            || self
                .grants
                .symmetric_difference(&original.grants)
                .any(|v| !grantable(a, v))
        {
            return None;
        }
        let mut body = json!({});
        let event = if let Some(id) = self.id {
            body["roleId"] = json!(id);
            "update-role"
        } else {
            body["scope"] = json!(if self.channel { "channel" } else { "server" });
            "create-role"
        };
        if self.id.is_none() || self.name != original.name {
            body["name"] = json!(self.name.trim());
        }
        if self.id.is_none() || self.level != original.level {
            body["level"] = json!(self.level);
        }
        if self.color != original.color {
            if !self.color.is_empty()
                && !(self.color.len() == 7
                    && self.color.starts_with('#')
                    && self.color[1..].bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return None;
            }
            body["color"] = json!(self.color);
        }
        if self.upload != original.upload {
            if !a.owner || self.upload.is_some_and(|v| !(1..=102400).contains(&v)) {
                return None;
            }
            body["maxUploadMb"] = json!(self.upload);
        }
        if self.grants != original.grants {
            body["permissions"] = json!(self.grants);
        }
        Some(Action::new(event, body).ask(format!(
            "Save “{}” at level {}? This affects everyone with the role.",
            self.name.trim(),
            self.level
        )))
    }
}

#[derive(Default)]
enum Mode {
    #[default]
    List,
    Edit(Edit, Edit),
    People(i64),
    New,
    Exceptions(exceptions::Browser),
}
#[derive(Default)]
pub(super) struct Editor {
    mode: Mode,
    query: String,
    filter: String,
    discard: bool,
    limit: usize,
}
impl Editor {
    pub(super) fn reviewing_member(&self) -> bool {
        matches!(self.mode, Mode::Exceptions(_))
    }
    pub fn dirty(&self) -> bool {
        matches!(&self.mode, Mode::Edit(before,now) if before!=now)
    }
    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, data: &Value) -> Option<Action> {
        let a = &app.access_rights;
        let (Some(roles), Some(users)) = (data["roles"].as_array(), data["users"].as_array())
        else {
            ui.colored_label(p.danger, "Role data is unavailable.");
            return None;
        };
        if !matches!(self.mode, Mode::List) {
            if w::labeled(ui, p, i::ARROW_LEFT, "All roles", false, 117., 32.).clicked() {
                if self.dirty() {
                    self.discard = true;
                } else {
                    *self = Self::default();
                }
            }
            if self.discard {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Discard your changes?");
                    if w::hand(ui.button("Keep editing")).clicked() {
                        self.discard = false;
                    }
                    if w::hand(ui.button("Discard")).clicked() {
                        *self = Self::default();
                    }
                });
                return None;
            }
        }
        let mut action = None;
        match &mut self.mode {
            Mode::List => {
                ui.horizontal_wrapped(|ui| {
                    ui.edit(
                        eg::TextEdit::singleline(&mut self.query)
                            .hint_text("Find a role")
                            .desired_width(168.)
                            .margin(8),
                    );
                    if a.level > 1
                        && w::labeled(ui, p, i::PLUS, "New role", true, 127., 34.).clicked()
                    {
                        self.mode = Mode::New;
                    }
                    if users.iter().any(|u| exceptions::eligible(a, u, roles))
                        && w::hand(ui.button("Member permissions")).clicked()
                    {
                        self.mode = Mode::Exceptions(Default::default());
                    }
                });
                let q = self.query.to_lowercase();
                ui.add_space(7.);
                let mut found = false;
                for role in roles
                    .iter()
                    .filter(|r| s(r, "name").to_lowercase().contains(&q))
                {
                    let Some(id) = role["id"].as_i64() else {
                        continue;
                    };
                    let level = role["level"].as_i64().unwrap_or(100);
                    let edit = editable(a, role, roles, users);
                    let members = users.iter().filter(|u| holds(u, id)).count();
                    if !edit && !(a.has("promote_user") && level < a.level) {
                        continue;
                    }
                    found = true;
                    let server = role["scope"] != "channel";
                    let label = if server {
                        format!("Level {level}  ·  {members} members")
                    } else {
                        format!("Level {level}  ·  Channel role")
                    };
                    ui.push_id(id, |ui| {
                        w::dim(p).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(bold(preview(s(role, "name"), 26), 15.));
                                    ui.label(R::new(label).size(12.).color(p.secondary));
                                });
                                if edit && w::tool(ui, p, i::PENCIL, "Edit role", false).clicked() {
                                    let draft = Edit::new(role, a);
                                    self.mode = Mode::Edit(draft.clone(), draft);
                                }
                                if server
                                    && a.has("promote_user")
                                    && level < a.level
                                    && w::tool(ui, p, i::USERS, "Manage members", false).clicked()
                                {
                                    self.mode = Mode::People(id);
                                    self.filter.clear();
                                    self.limit = 50;
                                }
                            });
                        });
                    });
                }
                if !found {
                    ui.colored_label(p.muted, "No matching roles to manage.");
                }
            }
            Mode::New => {
                if let Some(mode) = templates::picker(ui, p, a) {
                    self.mode = mode;
                }
            }
            Mode::Exceptions(browser) => action = browser.ui(ui, p, a, users, roles),
            Mode::Edit(before, draft) => {
                ui.heading(if draft.id.is_none() {
                    "Create role"
                } else {
                    "Edit role"
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Name");
                    ui.edit(
                        eg::TextEdit::singleline(&mut draft.name)
                            .hint_text("Role name")
                            .char_limit(30)
                            .desired_width(155.)
                            .margin(7),
                    );
                    ui.label("Level");
                    ui.add(eg::DragValue::new(&mut draft.level).range(1..=a.level - 1));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Colour");
                    ui.edit(
                        eg::TextEdit::singleline(&mut draft.color)
                            .hint_text("#3399FF")
                            .char_limit(7)
                            .desired_width(100.)
                            .margin(7),
                    );
                    if draft.id.is_none() {
                        w::hand(ui.checkbox(&mut draft.channel, "Channel role"));
                    }
                });
                ui.add_space(8.);
                if a.owner {
                    ui.horizontal_wrapped(|ui| {
                        let mut on = draft.upload.is_some();
                        if w::hand(ui.checkbox(&mut on, "Server upload limit")).changed() {
                            draft.upload = on.then_some(100);
                        }
                        if let Some(mb) = &mut draft.upload {
                            ui.add(eg::DragValue::new(mb).range(1..=102400).suffix(" MB"));
                        }
                    });
                }
                ui.label(bold("Permissions", 16.));
                ui.edit(
                    eg::TextEdit::singleline(&mut self.filter)
                        .hint_text("Find a permission")
                        .margin(7)
                        .desired_width(f32::INFINITY),
                );
                let q = self.filter.to_lowercase();
                for &(section, keys) in GROUPS {
                    let matches = keys
                        .iter()
                        .filter(|&&key| grantable(a, key) && key.replace('_', " ").contains(&q))
                        .copied()
                        .collect::<Vec<_>>();
                    if matches.is_empty() {
                        continue;
                    }
                    eg::CollapsingHeader::new(format!(
                        "{}   ·   {}/{}",
                        section,
                        matches
                            .iter()
                            .filter(|&&v| draft.grants.contains(v))
                            .count(),
                        matches.len()
                    ))
                    .open((!q.is_empty()).then_some(true))
                    .show(ui, |ui| {
                        for key in matches {
                            let mut checked = draft.grants.contains(key);
                            let mut label = key.replace('_', " ");
                            label[..1].make_ascii_uppercase();
                            if w::hand(ui.checkbox(&mut checked, label)).changed() {
                                if checked {
                                    draft.grants.insert(key.into());
                                } else {
                                    draft.grants.remove(key);
                                }
                            }
                        }
                    });
                }
                let save = draft.action(a, before);
                ui.add_space(8.);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled_ui(save.is_some(), |ui| {
                            w::labeled(ui, p, i::CHECK, "Save role", true, 140., 35.)
                        })
                        .inner
                        .clicked()
                    {
                        action = save;
                    }
                    if let Some(id) = draft.id {
                        if w::hand(ui.button(R::new("Delete role").color(p.danger))).clicked() {
                            action = Some(Action::new("delete-role", json!({"roleId":id})).ask(
                                format!(
                                    "Remove “{}” and its permissions from all members?",
                                    before.name
                                ),
                            ));
                        }
                    }
                });
                if !draft.color.is_empty()
                    && draft.color != before.color
                    && !(draft.color.len() == 7
                        && draft.color.starts_with('#')
                        && draft.color[1..].bytes().all(|b| b.is_ascii_hexdigit()))
                {
                    ui.colored_label(p.danger, "Enter a six-digit hex colour or clear the field.");
                }
            }
            Mode::People(id) => {
                let role_id = *id;
                let role = roles
                    .iter()
                    .find(|r| r["id"] == role_id && r["scope"] != "channel")?;
                if !a.has("promote_user") || role["level"].as_i64().unwrap_or(100) >= a.level {
                    return None;
                }
                let grant = verbs(role).iter().all(|v| grantable(a, v));
                ui.heading(preview(s(role, "name"), 32));
                ui.edit(
                    eg::TextEdit::singleline(&mut self.filter)
                        .hint_text("Find a member")
                        .margin(7)
                        .desired_width(f32::INFINITY),
                );
                let q = self.filter.to_lowercase();
                let mut count = 0;
                for u in users {
                    let id = u["id"].as_i64().unwrap_or_default();
                    let has = holds(u, role_id);
                    let name = format!("{}  @{}", display(u), s(u, "username"));
                    if (!has && !grant)
                        || !a.target(id, flag(u, "isAdmin"), rank(u, roles))
                        || !name.to_lowercase().contains(&q)
                    {
                        continue;
                    }
                    count += 1;
                    if count > self.limit {
                        break;
                    }
                    ui.push_id(id, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(preview(&name, 36));
                            let verb = if has { "Revoke" } else { "Assign" };
                            if w::hand(ui.button(verb)).clicked() {
                                let event = if has { "revoke-role" } else { "assign-role" };
                                action = Some(
                                    Action::new(event, json!({"userId":id,"roleId":role_id}))
                                        .ask(format!("{verb} “{}” for {name}?", s(role, "name"))),
                                );
                            }
                        })
                    });
                }
                if count == 0 {
                    ui.colored_label(p.muted, "No eligible members found.");
                }
                if count > self.limit && w::hand(ui.button("Show more")).clicked() {
                    self.limit += 50;
                }
            }
        }
        action
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editors_preserve_unrelated_attributes_and_protect_higher_ranked_members() {
        let a = Access::from_session(
            &json!({"id":4,"globalPermissions":["manage_roles","manage_server","use_voice"],"effectiveLevel":34}),
        );
        assert!(!grantable(&a, "manage_server"));
        let role =
            json!({"id":3,"name":"Blue","level":9,"permissions":["use_voice","manage_server"]});
        let roles = [role.clone(), json!({"id":5,"level":34})];
        assert!(!editable(
            &a,
            &role,
            &roles,
            &[json!({"id":8,"roleIds":[3,5]})]
        ));
        assert!(editable(
            &a,
            &role,
            &roles,
            &[json!({"id":8,"roleIds":[3]})]
        ));
        let before = Edit::new(&role, &a);
        let mut after = before.clone();
        after.name = "New".into();
        assert_eq!(
            after.action(&a, &before).unwrap().body,
            json!({"roleId":3,"name":"New"})
        );
        after.grants.remove("manage_server");
        assert!(after.action(&a, &before).is_none());
    }
}
