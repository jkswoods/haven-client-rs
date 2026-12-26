//! Haven 4.33 supports a single server permission change. Don't replace a
//! member's full permission list — that would turn inherited grants into
//! exceptions and a future role edit wouldn't apply to them.
use super::*;

#[derive(Default)]
pub(super) struct Browser {
    person: Option<i64>,
    query: String,
    filter: String,
    limit: usize,
    only_changes: bool,
}

pub(super) fn eligible(a: &Access, u: &Value, roles: &[Value]) -> bool {
    a.permits(Section::Roles)
        && u["isAdmin"] == false
        && a.target(u["id"].as_i64().unwrap_or_default(), false, rank(u, roles))
        && u["permissions"].is_array()
        && u["exceptions"].is_object()
}

fn known(a: &Access, k: &str) -> bool {
    GROUPS.iter().any(|(_, keys)| keys.contains(&k)) && grantable(a, k)
}
fn changes(a: &Access, u: &Value) -> usize {
    u["exceptions"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.keys())
        .filter(|k| known(a, k))
        .count()
}
pub(in crate::admin) fn permitted(a: &Access, data: &Value, event: &str, body: &Value) -> bool {
    let (Some(roles), Some(users)) = (data["roles"].as_array(), data["users"].as_array()) else {
        return false;
    };
    let Some(person) = users
        .iter()
        .find(|u| u["id"] == body["userId"] && eligible(a, u, roles))
    else {
        return false;
    };
    match event {
        "reset-user-server-perms" => changes(a, person) > 0,
        "set-user-server-perm" => {
            let key = s(body, "permission");
            known(a, key)
                && body["allowed"]
                    .as_bool()
                    .is_some_and(|allow| allow != verbs(person).contains(key))
        }
        _ => false,
    }
}

fn label(user: &Value) -> String {
    let display = display(user);
    let login = s(user, "username");
    if display.is_empty() || display == login {
        format!("@{login}")
    } else {
        format!("{display}  @{login}")
    }
}

impl Browser {
    fn people(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        a: &Access,
        users: &[Value],
        roles: &[Value],
    ) {
        ui.heading("Member permissions");
        ui.colored_label(
            p.muted,
            "Make an exception for one member across the server.",
        );
        ui.edit(
            eg::TextEdit::singleline(&mut self.query)
                .hint_text("Find a member")
                .margin(7)
                .desired_width(f32::INFINITY),
        );
        let needle = self.query.to_lowercase();
        let members = users
            .iter()
            .filter(|u| eligible(a, u, roles) && label(u).to_lowercase().contains(&needle));
        let mut count = 0;
        for user in members.take(self.limit + 41) {
            count += 1;
            if count > self.limit + 40 {
                break;
            }
            ui.push_id(user["id"].as_i64(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    if w::hand(ui.button(preview(&label(user), 42))).clicked() {
                        self.person = user["id"].as_i64();
                        self.filter.clear();
                        self.only_changes = false;
                        ui.scroll_to_cursor(Some(eg::Align::Min));
                    }
                    let n = changes(a, user);
                    if n > 0 {
                        ui.colored_label(p.secondary, format!("{n} custom"));
                    }
                })
            });
        }
        if count == 0 {
            ui.colored_label(p.muted, "No matching members.");
        }
        if count > self.limit + 40 && w::hand(ui.button("Show more")).clicked() {
            self.limit += 40;
        }
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        a: &Access,
        users: &[Value],
        roles: &[Value],
    ) -> Option<Action> {
        let Some(id) = self.person else {
            self.people(ui, p, a, users, roles);
            return None;
        };
        if w::hand(ui.button("All members")).clicked() {
            self.person = None;
            return None;
        }
        let Some(user) = users
            .iter()
            .find(|u| u["id"] == id && eligible(a, u, roles))
        else {
            ui.colored_label(p.muted, "This member is no longer available to manage.");
            return None;
        };
        let name = preview(&label(user), 50);
        ui.heading(&name);
        ui.colored_label(p.muted,"Each change applies immediately after confirmation. Matching the role removes the exception.");
        let grants = verbs(user);
        let n = changes(a, user);
        if n == 0 {
            self.only_changes = false;
        }
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            ui.edit(eg::TextEdit::singleline(&mut self.filter).hint_text("Find permission").desired_width(155.).margin(7));
            if n>0 {
                w::hand(ui.checkbox(&mut self.only_changes,"Custom only"));
                if w::hand(ui.button("Reset to roles")).clicked() {
                    action=Some(Action::new("reset-user-server-perms",json!({"userId":id}))
                        .ask(format!("Remove all server permission exceptions you can manage for {name}? Roles will decide those permissions again.")));
                }
            }
        });
        let q = self.filter.trim().to_lowercase();
        for &(group, keys) in GROUPS {
            let mut heading = false;
            for &key in keys {
                let custom = user["exceptions"][key].is_boolean();
                if !grantable(a, key)
                    || self.only_changes && !custom
                    || !key.replace('_', " ").contains(&q)
                {
                    continue;
                }
                if !heading {
                    ui.add_space(6.);
                    ui.label(bold(group, 15.));
                    heading = true;
                }
                let mut checked = grants.contains(key);
                let mut title = key.replace('_', " ");
                title[..1].make_ascii_uppercase();
                ui.horizontal_wrapped(|ui|{
                    if w::hand(ui.checkbox(&mut checked,&title)).changed(){
                        let verb=if checked {"Allow"}else{"Deny"};
                        action=Some(Action::new("set-user-server-perm",json!({"userId":id,"permission":key,"allowed":checked}))
                            .ask(format!("{verb} “{title}” for {name} across this server? Other permissions stay unchanged.")));
                    }
                    if custom {ui.colored_label(p.accent,"Custom");}
                });
            }
        }
        action
    }
}

#[test]
fn one_permission_never_overrides_peers_higher_roles_or_delegation() {
    let a = Access::from_session(
        &json!({"id":2,"globalPermissions":["manage_roles","use_voice","manage_server"],"effectiveLevel":30}),
    );
    let mut data = json!({"roles":[{"id":3,"level":3},{"id":4,"level":32}],"users":[
        {"id":7,"isAdmin":false,"roleIds":[3],"permissions":["use_voice"],"exceptions":{}}
    ]});
    let event = "set-user-server-perm";
    let deny = json!({"userId":7,"permission":"use_voice","allowed":false});
    assert!(permitted(&a, &data, event, &deny));
    for key in ["manage_server", "ban_user", "*", "other"] {
        assert!(!permitted(
            &a,
            &data,
            event,
            &json!({"userId":7,"permission":key,"allowed":true})
        ));
    }
    assert!(!permitted(&a, &data, "set-user-server-perms", &deny));
    let reset = json!({"userId":7});
    assert!(!permitted(&a, &data, "reset-user-server-perms", &reset));
    data["users"][0]["exceptions"] = json!({"use_voice":true});
    assert!(permitted(&a, &data, "reset-user-server-perms", &reset));
    data["users"][0]["roleIds"] = json!([4]);
    assert!(!permitted(&a, &data, event, &deny));
    data["users"][0]["roleIds"] = json!([3]);
    data["users"][0]["isAdmin"] = json!(true);
    assert!(!permitted(&a, &data, event, &deny));
    data["users"][0]["isAdmin"] = json!(false);
    data["users"][0]["id"] = json!(2);
    assert!(!permitted(
        &a,
        &data,
        event,
        &json!({"userId":2,"permission":"use_voice","allowed":false})
    ));
}
