//! Only a live, server-wide grant permits server administration. Never
//! derive it from the bookmark, a role name, its colour or a channel grant.
use super::Section;
use crate::{flag, App, Value};
use std::collections::BTreeSet;

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Access {
    pub id: i64,
    pub owner: bool,
    pub level: i64,
    pub bot_creator: bool,
    grants: BTreeSet<String>,
}
impl Access {
    pub fn from_session(data: &Value) -> Self {
        let Some(id) = data["id"].as_i64().filter(|id| *id > 0) else {
            return Self::default();
        };
        let mut a = Self {
            id,
            owner: flag(data, "isAdmin"),
            bot_creator: flag(data, "botCreator"),
            ..Self::default()
        };
        a.apply(data);
        a
    }
    pub fn apply(&mut self, data: &Value) {
        if self.id == 0 {
            return;
        }
        if data.get("isAdmin").is_some() {
            self.owner = flag(data, "isAdmin");
        }
        if data.get("botCreator").is_some() {
            self.bot_creator = flag(data, "botCreator");
        }
        self.grants = data["globalPermissions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| s.len() <= 80)
            .take(400)
            .map(str::to_owned)
            .collect();
        self.level = if self.owner {
            100
        } else {
            data["effectiveLevel"]
                .as_i64()
                .unwrap_or_default()
                .clamp(0, 100)
        };
    }
    pub fn has(&self, key: &str) -> bool {
        self.id > 0 && (self.owner || self.grants.contains(key) || self.grants.contains("*"))
    }
    pub fn server(&self) -> bool {
        self.has("manage_server")
    }
    pub fn permits(&self, section: Section) -> bool {
        use Section::*;
        match section {
            Branding | Community | Uploads | Automatic | Storage | Allowlist => self.server(),
            Registration | Network | Logging | Extensions | Import | Bridge => self.owner,
            Invites => self.server() || self.has("invite_users"),
            Layout => [
                "create_channel",
                "manage_sub_channels",
                "manage_channel_settings",
                "create_temp_channel",
                "manage_roles",
                "promote_user",
                "manage_server",
            ]
            .iter()
            .any(|k| self.has(k)),
            Roles => self.has("manage_roles"),
            Members => ["view_all_members", "kick_user", "ban_user"]
                .iter()
                .any(|p| self.has(p)),
            Cases => ["view_audit_log", "mute_user", "ban_user", "kick_user"]
                .iter()
                .any(|k| self.has(k)),
            Audit => self.has("view_audit_log"),
            Sounds => self.has("manage_soundboard"),
            Emoji => self.has("manage_emojis"),
            Stickers => self.has("manage_stickers") || self.has("manage_emojis"),
            Tags => self.has("manage_tags"),
            Badges => self.has("manage_badges"),
            Webhooks => self.has("manage_webhooks"),
            Bots => self.has("manage_bots") || self.bot_creator,
        }
    }
    pub fn any(&self) -> bool {
        Section::ALL.iter().any(|&s| self.permits(s))
    }
    pub(super) fn target(&self, id: i64, admin: bool, level: i64) -> bool {
        id > 0 && id != self.id && !admin && (self.owner || (0..self.level).contains(&level))
    }
}

impl App {
    pub fn can_admin(&self) -> bool {
        self.connected && self.retry.is_none() && self.tx.is_some() && self.access_rights.any()
    }
    pub(super) fn refresh_authority(&mut self, event: &str, data: &Value) {
        match event {
            "session-info" => {
                // A cached sign-in may still contain yesterday's admin bit.
                // Clear it, including the legacy spelling, before merging.
                if let Some(v) = self.identity.as_object_mut() {
                    for k in [
                        "isAdmin",
                        "is_admin",
                        "permissions",
                        "globalPermissions",
                        "roles",
                        "effectiveLevel",
                    ] {
                        v.remove(k);
                    }
                }
                let same = self.identity["id"].is_null() || data["id"] == self.identity["id"];
                self.access_rights = if same {
                    Access::from_session(data)
                } else {
                    Access::default()
                };
                self.admin = Default::default();
            }
            "roles-updated" if data.is_object() => {
                if data
                    .get("userId")
                    .is_some_and(|id| id != self.access_rights.id)
                {
                    return;
                }
                let old = self.access_rights.clone();
                self.access_rights.apply(data);
                if let Some(u) = self.identity.as_object_mut() {
                    for k in [
                        "globalPermissions",
                        "permissions",
                        "roles",
                        "effectiveLevel",
                    ] {
                        u.insert(k.into(), data[k].clone());
                    }
                    u.insert("isAdmin".into(), Value::Bool(self.access_rights.owner));
                    u.remove("is_admin");
                }
                if old != self.access_rights {
                    self.admin = Default::default();
                    if self.connected && self.access_rights.any() {
                        self.emit("get-server-settings", serde_json::json!({}));
                    }
                }
            }
            "renamed"
                if data["user"]["id"] == self.access_rights.id
                    && data["user"]["isAdmin"].is_boolean() =>
            {
                let user = &data["user"];
                self.access_rights = Access::from_session(user);
                self.admin = Default::default();
                if let Some(fields) = user.as_object() {
                    for (k, v) in fields {
                        self.identity[k] = v.clone();
                    }
                }
                if self.access_rights.any() {
                    self.emit("get-server-settings", serde_json::json!({}));
                }
            }
            _ => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn ordinary_users_channel_moderators_and_cached_admins_get_no_server_controls() {
        for person in [
            json!({"id":9,"effectiveLevel":99,"roles":[{"name":"Admin"}],"permissions":["manage_server","manage_roles","*"]}),
            json!({"id":9,"globalPermissions":["use_soundboard","send_self_destruct"]}),
            json!({"id":9,"isAdmin":"true","globalPermissions":"*"}),
            json!({"isAdmin":true}),
        ] {
            assert!(!Access::from_session(&person).any());
        }
        let mut app = App {
            identity: json!({"id":9,"isAdmin":true,"is_admin":1,"globalPermissions":["*"]}),
            ..Default::default()
        };
        app.packet("session-info", &json!({"id":9,"username":"Member"}));
        assert!(!app.access_rights.any());
        assert!(!flag(&app.identity, "isAdmin") && !flag(&app.identity, "is_admin"));
    }
    #[test]
    fn per_user_grants_are_independent_and_can_be_revoked_mid_session() {
        let mut app = App::default();
        app.packet(
            "session-info",
            &json!({"id":2,"globalPermissions":["invite_users"]}),
        );
        assert_eq!(
            Section::ALL
                .iter()
                .copied()
                .filter(|s| app.access_rights.permits(*s))
                .collect::<Vec<_>>(),
            vec![Section::Invites]
        );
        app.packet("roles-updated", &Value::Null);
        assert!(app.access_rights.permits(Section::Invites));
        app.packet(
            "roles-updated",
            &json!({"globalPermissions":["manage_server"],"effectiveLevel":22}),
        );
        assert!(app.access_rights.permits(Section::Branding));
        assert!(!app.access_rights.permits(Section::Roles));
        assert!(!app.access_rights.permits(Section::Network));
        assert!(!app.access_rights.permits(Section::Logging));
        assert!(!app.access_rights.permits(Section::Audit));
        app.packet(
            "roles-updated",
            &json!({"roles":[],"permissions":["manage_server"]}),
        );
        assert!(!app.access_rights.any());
    }
}
