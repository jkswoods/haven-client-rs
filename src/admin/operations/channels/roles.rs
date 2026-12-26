use super::*;
const LABELS: [&str; 20] = [
    "🔴", "🟢", "🔵", "🟡", "🟣", "🟠", "⚪", "⚫", "🟤", "⭐", "🎮", "🎨", "🎧", "⚽", "📚", "🎲",
    "🌎", "🌙", "☀️", "☕",
];

#[derive(Default)]
pub(super) struct Roles {
    pub(super) ready: bool,
    pub(super) items: Vec<Value>,
    gate_channel: i64,
    original: Value,
    gate: BTreeSet<i64>,
    all: bool,
    menu_channel: i64,
    menu: BTreeMap<i64, String>,
    title: String,
    limit: usize,
}

fn parse(raw: &Value) -> Option<(bool, BTreeSet<i64>)> {
    if raw.is_null() {
        return Some((false, BTreeSet::new()));
    }
    let data = match raw.as_str() {
        Some(v) => serde_json::from_str::<Value>(v).ok()?,
        None => raw.clone(),
    };
    let roles = field(&data, "roles")
        .iter()
        .map(|n| n.as_i64().filter(|id| *id > 0))
        .collect::<Option<BTreeSet<_>>>()?;
    if roles.is_empty() || roles.len() > 50 {
        return None;
    }
    Some((data["mode"] == "all", roles))
}

fn may_post(app: &App, ch: &Value) -> bool {
    visible(app, ch)
        && !flag(ch, "is_calendar")
        && !flag(ch, "is_forum")
        && ch["text_enabled"] != 0
        && ch["text_enabled"] != false
        && (!flag(ch, "read_only") || has(app, ch, "read_only_override"))
}
fn may_gate(app: &App, ch: &Value) -> bool {
    valid_channel(ch)
        && has(app, ch, "manage_channel_settings")
        && (app.access_rights.owner || {
            // An existing gate is itself sensitive to public views. Only the
            // room's own gate may be disregarded while configuring that gate.
            let mut test = ch.clone();
            test["role_gate"] = Value::Null;
            public_channel(&test, &app.channels)
        })
}
fn offer(a: &Access, r: &Value) -> bool {
    // Self-service menus should never be a shortcut to staff privileges.
    // The server also checks the poster's current grants every time a member picks.
    r["level"].as_i64().is_some_and(|v| v >= 0 && v < a.level)
        && r["permissions"].as_array().is_some_and(|perms| {
            perms.iter().all(|key| {
                key.as_str().is_some_and(|key| {
                    a.has(key)
                        && matches!(
                            key,
                            "view_history"
                                | "view_channel_members"
                                | "use_voice"
                                | "upload_files"
                                | "send_self_destruct"
                                | "edit_own_messages"
                                | "delete_own_messages"
                                | "use_tts"
                        )
                })
            })
        })
}

impl Roles {
    pub(super) fn invalidate(&mut self) {
        self.ready = false;
        self.items.clear();
    }
    pub(super) fn load(&mut self, data: &Value) {
        self.items = field(data, "roles")
            .iter()
            .filter(|v| v["id"].as_i64().is_some_and(|n| n > 0) && !s(v, "name").is_empty())
            .take(500)
            .cloned()
            .collect();
        self.ready = true;
    }
    pub(super) fn dirty(&self) -> bool {
        !self.title.is_empty()
            || !self.menu.is_empty()
            || parse(&self.original).is_some_and(|(all, ids)| ids != self.gate || all != self.all)
    }
    fn role(&self, id: i64) -> Option<&Value> {
        self.items.iter().find(|v| v["id"] == id)
    }
    pub(super) fn propose(&self, app: &App, page: Page) -> Option<Proposal> {
        if !self.ready || !page.allowed(&app.access_rights) {
            return None;
        }
        match page {
            Page::Gate => {
                let ch = room(app, self.gate_channel)?;
                if !may_gate(app, ch) || self.original != ch["role_gate"] || self.gate.len() > 50 {
                    return None;
                }
                let (mode, ids) = parse(&self.original)?;
                if ids == self.gate && (mode == self.all || ids.is_empty()) {
                    return None;
                }
                let mut rows = vec![];
                for &id in &self.gate {
                    rows.push(format!("{}  ·  {id}", s(self.role(id)?, "name")));
                }
                let operation = if rows.is_empty() {
                    rows.push("Members admitted by the old gate will stay in the channel.".into());
                    "Remove the role requirement"
                } else {
                    rows.push("Haven adds everyone who qualifies. People who no longer qualify lose access immediately.".into());
                    if self.all {
                        "Require all these roles"
                    } else {
                        "Require any of these roles"
                    }
                };
                let request = Request::new(
                    "set-channel-role-gate",
                    json!({"code":ch["code"],"mode":if self.all{"all"}else{"any"},"roles":self.gate}),
                );
                let proposal =
                    Proposal::new(request, format!("{operation} for {}?", label(ch)), rows);
                Some(
                    if flag(ch, "is_private") || ch["code_visibility"] == "private" {
                        proposal.typed(ch)
                    } else {
                        proposal
                    },
                )
            }
            Page::Menu => {
                let ch = room(app, self.menu_channel)?;
                let title = self.title.trim();
                if !may_post(app, ch)
                    || self.menu.is_empty()
                    || self.menu.len() > 20
                    || self.limit > self.menu.len()
                    || title.encode_utf16().count() > 120
                {
                    return None;
                }
                let mut seen = BTreeSet::new();
                let mut roles = vec![];
                let mut detail = vec![format!(
                    "Members can choose up to {} of these roles and gain access to their channels.",
                    if self.limit == 0 {
                        self.menu.len()
                    } else {
                        self.limit
                    }
                )];
                for (&id, emoji) in &self.menu {
                    let value = emoji.trim();
                    let role = self.role(id)?;
                    if !offer(&app.access_rights, role)
                        || !seen.insert(value)
                        || value.is_empty()
                        || value.encode_utf16().count() > 70
                    {
                        return None;
                    }
                    roles.push(json!({"roleId":id,"emoji":value}));
                    let permissions = field(role, "permissions")
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ");
                    detail.push(format!("{value}  {}  {permissions}", s(role, "name")));
                }
                Some(Proposal::new(
                    Request::new(
                        "create-role-menu",
                        json!({"code":ch["code"],"title":title,"roles":roles,"maxPicks":self.limit}),
                    ),
                    format!("Post a role menu in {}?", label(ch)),
                    detail,
                ))
            }
            _ => None,
        }
    }
    pub(super) fn ui(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
        page: Page,
    ) -> Option<Request> {
        if !self.ready {
            ui.label(if page == Page::Gate {
                "Set which roles can open a channel."
            } else {
                "Post buttons that let members choose their own roles."
            });
            return click(ui, "Load roles", true).then(|| Request::new("get-roles", json!({})));
        }
        let menu = page == Page::Menu;
        if menu {
            choices(
                ui,
                "menuRoom",
                &mut self.menu_channel,
                "Choose a public channel",
                app.channels
                    .iter()
                    .filter(|ch| may_post(app, ch))
                    .map(channel_option),
            );
            input(ui, &mut self.title, "Title · optional", 120);
            ui.label(
                R::new("Choose up to 20 non-staff roles. Each needs its own emoji.")
                    .color(p.secondary)
                    .small(),
            );
        } else {
            let old = self.gate_channel;
            choices(
                ui,
                "gateRoom",
                &mut self.gate_channel,
                "Choose a channel",
                app.channels
                    .iter()
                    .filter(|ch| may_gate(app, ch))
                    .map(channel_option),
            );
            let ch = room(app, self.gate_channel)?;
            if old != self.gate_channel {
                self.original = ch["role_gate"].clone();
                if let Some((mode, roles)) = parse(&self.original) {
                    self.gate = roles;
                    self.all = mode;
                }
            }
            if parse(&self.original).is_none()
                || self.original != ch["role_gate"]
                || self.gate.iter().any(|id| self.role(*id).is_none())
            {
                ui.colored_label(p.danger,"The gate changed or uses an unavailable role. Reopen this channel with a fresh role list.");
                return None;
            }
            ui.horizontal_wrapped(|ui| {
                w::dialog::tab(ui, p, &mut self.all, false, "Any role");
                w::dialog::tab(ui, p, &mut self.all, true, "All roles");
                if click(ui, "Clear requirement", !self.gate.is_empty()) {
                    self.gate.clear();
                    self.all = false;
                }
            });
        }
        eg::ScrollArea::vertical()
            .id_salt(("roles", menu))
            .max_height(200.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut available = 0;
                for role in &self.items {
                    if menu && !offer(&app.access_rights, role) {
                        continue;
                    }
                    available += 1;
                    let id = role["id"].as_i64().unwrap_or_default();
                    let mut selected = if menu {
                        self.menu.contains_key(&id)
                    } else {
                        self.gate.contains(&id)
                    };
                    let room_left = if menu {
                        self.menu.len() < 20
                    } else {
                        self.gate.len() < 50
                    };
                    ui.push_id(id, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if w::hand(ui.add_enabled(
                                selected || room_left,
                                eg::Checkbox::new(&mut selected, preview(s(role, "name"), 36)),
                            ))
                            .changed()
                            {
                                match (menu, selected) {
                                    (true, true) => {
                                        let next = LABELS
                                            .iter()
                                            .copied()
                                            .find(|label| !self.menu.values().any(|v| v == label))
                                            .unwrap_or_default();
                                        self.menu.insert(id, next.into());
                                    }
                                    (true, false) => {
                                        self.menu.remove(&id);
                                    }
                                    (false, true) => {
                                        self.gate.insert(id);
                                    }
                                    (false, false) => {
                                        self.gate.remove(&id);
                                    }
                                }
                            }
                            if menu {
                                if let Some(emoji) = self.menu.get_mut(&id) {
                                    ui.edit(
                                        eg::TextEdit::singleline(emoji)
                                            .desired_width(72.)
                                            .char_limit(70)
                                            .hint_text("Emoji"),
                                    );
                                }
                            }
                        })
                    });
                }
                if available == 0 {
                    ui.label("No eligible roles.");
                }
            });
        if menu {
            self.limit = self.limit.min(self.menu.len());
            ui.horizontal_wrapped(|ui| {
                ui.label("Pick limit · 0 for all");
                ui.add(eg::DragValue::new(&mut self.limit).range(0..=self.menu.len()));
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::tests::owner;
    use super::*;
    #[test]
    fn never_offer_staff_privileges_and_confirm_live_gates() {
        let (mut app, _) = owner();
        let mut roles = Roles {
            menu_channel: 1,
            gate_channel: 1,
            ..Default::default()
        };
        roles.load(&json!({"roles":[{"id":1,"name":"Workshop","permissions":[],"level":2},{"id":2,"name":"Staff","permissions":["manage_roles"],"level":10}]}));
        roles.menu.insert(1, "🎲".into());
        let menu = roles.propose(&app, Page::Menu).unwrap();
        assert_eq!(
            menu.request.body["roles"],
            json!([{"roleId":1,"emoji":"🎲"}])
        );
        roles.menu.insert(2, "🔴".into());
        assert!(roles.propose(&app, Page::Menu).is_none());
        roles.gate.insert(2);
        assert_eq!(
            roles.propose(&app, Page::Gate).unwrap().request.body["roles"],
            json!([2])
        );
        app.channels[0]["role_gate"] = json!("{\"mode\":\"all\",\"roles\":[1]}");
        assert!(roles.propose(&app, Page::Gate).is_none());
        assert_eq!(
            parse(&app.channels[0]["role_gate"]),
            Some((true, BTreeSet::from([1])))
        );
        roles.invalidate();
        assert!(roles.propose(&app, Page::Gate).is_none());
    }
}

#[test]
#[ignore = "creates a gated room, member role and role menu on a disposable server, then checks membership from a second client"]
fn role_menu_and_gate_round_trip() {
    use super::super::tests::run;
    use super::tests::apply;
    use crate::loopback::{
        create_scratch_room, feature_request, feature_room, scratch_room, until,
    };
    let name = scratch_room("welcome");
    let mut owner = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let gate = create_scratch_room(&mut owner, "opt-in", false);
    let menu = create_scratch_room(&mut owner, "welcome", true);
    let mut reader = feature_room("HAVEN_TEST_SECOND", &name);
    let joined = |a: &App| a.channels.iter().any(|c| c["id"] == gate);
    assert!(!joined(&reader));
    let role=feature_request(&mut owner,"create-role",json!({
        "name":scratch_room("reader"), "level":7, "scope":"server","permissions":["view_history"]
    }))["roleId"].as_i64().unwrap();
    let read = |a: &mut App| run(a, Section::Layout, Request::new("get-roles", json!({})));
    let access = |a: &mut App, add: bool| {
        read(a);
        let original = room(a, gate).unwrap()["role_gate"].clone();
        apply(a, Page::Gate, |e| {
            e.roles.original = original;
            e.roles.gate_channel = gate;
            e.roles.gate.clear();
            if add {
                e.roles.gate.insert(role);
            }
        });
        until(a, "room access requirement", |a| {
            room(a, gate).is_some_and(|ch| {
                parse(&ch["role_gate"]).is_some_and(|(_, ids)| ids.contains(&role) == add)
            })
        });
    };
    access(&mut owner, true);
    read(&mut owner);
    apply(&mut owner, Page::Menu, |e| {
        e.roles.menu_channel = menu;
        e.roles.menu = BTreeMap::from([(role, "📚".into())]);
        e.roles.title = "Join the book club".into();
        e.roles.limit = 1;
    });
    until(&mut reader, "visible role menu", |a| {
        a.messages.iter().any(|m| m["roleMenu"].is_object())
    });
    for held in [true, false] {
        reader.pick_test_role(role, held);
        until(&mut reader, "role choice echoed and access changed", |a| {
            a.role_choice.is_none() && joined(a) == held
        });
        assert_eq!(
            reader
                .messages
                .iter()
                .find_map(|m| m["roleMenu"]["held"].as_array())
                .unwrap()
                .iter()
                .any(|v| v == role),
            held
        );
    }
    access(&mut owner, false);
    feature_request(&mut owner, "delete-role", json!({"roleId":role}));
}
