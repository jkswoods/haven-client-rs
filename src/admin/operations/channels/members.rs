//! Assign the exact channel, role and member tuple. Never omit channelId,
//! even when the user holds a similarly named server-wide role.
use super::*;
use crate::admin::roles::grantable;

#[derive(Default)]
pub(super) struct Members {
    channel: i64,
    code: String,
    people: Option<Vec<Value>>,
    person: i64,
    role: i64,
    query: String,
}

fn allowed(a: &Access, user: &Value) -> bool {
    let Some(id) = user["id"].as_i64() else {
        return false;
    };
    let Some(held) = user["roles"].as_array() else {
        return false;
    };
    let rank = held
        .iter()
        .map(|r| r["level"].as_i64().unwrap_or(100))
        .max()
        .unwrap_or_default();
    user["isAdmin"] == false && a.target(id, false, rank)
}
fn channel_role(a: &Access, role: &Value) -> bool {
    role["scope"] == "channel"
        && role["level"].as_i64().is_some_and(|l| l > 0 && l < a.level)
        && role["permissions"].as_array().is_some_and(|perms| {
            perms
                .iter()
                .all(|k| k.as_str().is_some_and(|key| grantable(a, key)))
        })
}
fn name(user: &Value) -> String {
    let login = s(user, "loginName");
    let full = s(user, "displayName");
    if login.is_empty() || full == login {
        full.into()
    } else {
        format!("{full}  @{login}")
    }
}
fn held(user: &Value, id: i64) -> bool {
    field(user, "roles")
        .iter()
        .any(|r| r["scope"] == "channel" && r["roleId"] == id)
}
impl Members {
    pub(super) fn invalidate(&mut self) {
        self.people = None;
        self.person = 0;
        self.role = 0;
        self.query.clear();
        self.code.clear();
    }
    fn fetch(&mut self, ch: &Value) -> Request {
        self.invalidate();
        self.code = s(ch, "code").into();
        Request::new("get-channel-member-roles", json!({"code":self.code}))
    }
    pub(super) fn load(&mut self, data: &Value) -> Result<String, String> {
        if self.channel <= 0
            || self.code.is_empty()
            || data["channelId"] != self.channel
            || !data["members"].is_array()
        {
            self.invalidate();
            return Err("The member list changed. Load the channel again.".into());
        }
        self.people=Some(field(data,"members").iter().take(10000).map(|u|{
            json!({"id":u["id"],"isAdmin":u["isAdmin"],"loginName":u["loginName"],"displayName":u["displayName"],"roles":u["roles"]})
        }).collect());
        Ok(String::new())
    }
    pub(super) fn propose(&self, app: &App, roles: &roles::Roles) -> Option<Proposal> {
        let a = &app.access_rights;
        if !Page::Members.allowed(a) || app.sharing_display() || !roles.ready {
            return None;
        }
        let ch = room(app, self.channel).filter(|c| c["code"] == self.code)?;
        let person = self
            .people
            .as_ref()?
            .iter()
            .find(|u| u["id"] == self.person && allowed(a, u))?;
        let role = roles
            .items
            .iter()
            .find(|r| r["id"] == self.role && channel_role(a, r))?;
        let (verb, event) = if held(person, self.role) {
            ("Revoke", "revoke-role")
        } else {
            ("Assign", "assign-role")
        };
        let details = field(role, "permissions")
            .iter()
            .filter_map(Value::as_str)
            .map(|k| k.replace('_', " "))
            .collect::<Vec<_>>();
        Some(Proposal::new(Request::new(event,json!({"channelId":self.channel,"roleId":self.role,"userId":self.person})),
            format!("{verb} “{}” for {} in {}?",s(role,"name"),name(person),label(ch)),
            vec![format!("Level {} · {} permissions",role["level"],details.len()),details.join(", "),
                "This changes the channel assignment. Any automatic channel access rules linked to the role still apply.".into()]))
    }
    pub(super) fn ui(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
        roles: &roles::Roles,
    ) -> Option<Request> {
        if app.sharing_display() {
            self.invalidate();
            ui.colored_label(p.muted, "Stop sharing to manage members.");
            return None;
        }
        if !roles.ready {
            ui.label("Manage a member’s role in one channel.");
            return click(ui, "Load roles", true).then(|| Request::new("get-roles", json!({})));
        }
        let a = &app.access_rights;
        if !roles.items.iter().any(|r| channel_role(a, r)) {
            ui.label("Create a channel role under Roles to assign it here.");
            return None;
        }
        choices(
            ui,
            "membership-room",
            &mut self.channel,
            "Choose a channel",
            app.channels
                .iter()
                .filter(|c| valid_channel(c))
                .map(channel_option),
        );
        let ch = room(app, self.channel)?;
        if ch["code"] != self.code {
            self.invalidate();
        }
        if click(
            ui,
            if self.people.is_some() {
                "Refresh members"
            } else {
                "Load members"
            },
            true,
        ) {
            return Some(self.fetch(ch));
        }
        let users = self.people.as_ref()?;
        ui.label("Member");
        input(ui, &mut self.query, "Filter by name", 80);
        let q = self.query.to_lowercase();
        let matching = |u: &&Value| allowed(a, u) && name(u).to_lowercase().contains(&q);
        if !users
            .iter()
            .filter(matching)
            .take(100)
            .any(|u| u["id"] == self.person)
        {
            self.person = 0;
        }
        let old = self.person;
        choices(
            ui,
            "membership-person",
            &mut self.person,
            "Choose a member",
            users
                .iter()
                .filter(matching)
                .take(100)
                .filter_map(|u| Some((u["id"].as_i64()?, name(u)))),
        );
        if self.person != old {
            self.role = 0;
        }
        let user = users
            .iter()
            .find(|u| u["id"] == self.person && allowed(a, u))?;
        ui.label("Channel role");
        choices(
            ui,
            "membership-role",
            &mut self.role,
            "Choose a role",
            roles
                .items
                .iter()
                .filter(|r| channel_role(a, r))
                .filter_map(|r| {
                    let id = r["id"].as_i64()?;
                    let verb = if held(user, id) { "Revoke" } else { "Assign" };
                    Some((id, format!("{verb} · {}", s(r, "name"))))
                }),
        );
        None
    }
}

#[test]
fn membership_change_never_falls_back_to_a_server_assignment() {
    let (mut app, _) = super::super::tests::owner();
    let mut e = Editor {
        page: Page::Members,
        ..Default::default()
    };
    e.roles.load(&json!({"roles":[{"id":9,"name":"Helper","scope":"channel","level":10,"permissions":["pin_message"]}]}));
    e.members.channel = 1;
    e.members.fetch(&app.channels[0]);
    e.members.load(&json!({"channelId":1,"members":[{"id":17,"isAdmin":false,"roles":[{"roleId":9,"scope":"server","level":10}]}]})).unwrap();
    e.members.person = 17;
    e.members.role = 9;
    let grant = e.propose(&app).unwrap();
    assert_eq!(grant.request.event, "assign-role");
    assert_eq!(
        grant.request.body,
        json!({"userId":17,"roleId":9,"channelId":1})
    );
    e.review = Some(grant);
    e.members.people.as_mut().unwrap()[0]["roles"][0]["scope"] = json!("channel");
    assert!(e.confirm(&app).is_none());
    assert_eq!(e.propose(&app).unwrap().request.event, "revoke-role");
    app.channels[0]["code"] = json!("12345678");
    assert!(e.propose(&app).is_none());
}

#[test]
#[ignore = "creates and removes a channel role for a disposable member in clubhouse, with tactics as a control"]
fn scoped_channel_role_round_trip() {
    use super::super::tests::run;
    use crate::loopback::{feature_request, feature_room};
    assert_eq!(std::env::var("HAVEN_TEST_ADMIN").as_deref(), Ok("1"));
    let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let member = feature_room("HAVEN_TEST_SECOND", "clubhouse");
    assert!(app.access_rights.owner && !member.access_rights.owner);
    let base = app
        .channels
        .iter()
        .find(|c| c["name"] == "clubhouse")
        .unwrap()
        .clone();
    let control = app
        .channels
        .iter()
        .find(|c| c["name"] == "tactics")
        .unwrap()
        .clone();
    let user_id = member.access_rights.id;
    let role = feature_request(
        &mut app,
        "create-role",
        json!({
            "name":format!("Channel fixture {}",std::process::id()), "level":10, "scope":"channel", "permissions":["pin_message"]
        }),
    );
    let role_id = role["roleId"].as_i64().unwrap();
    let review = |app: &mut App, ch: &Value| {
        run(app, Section::Layout, Request::new("get-roles", json!({})));
        let e = &mut app.admin.ops.as_mut().unwrap().channels;
        e.page = Page::Members;
        e.members.channel = ch["id"].as_i64().unwrap();
        let fetch = e.members.fetch(ch);
        run(app, Section::Layout, fetch);
        let mut ops = app.admin.ops.take().unwrap();
        let e = &mut ops.channels;
        e.members.person = user_id;
        e.members.role = role_id;
        e.review = Some(e.propose(app).expect("Assignable fixture role"));
        let request = e.confirm(app).expect("Unchanged proposal");
        assert_eq!(request.body["channelId"], ch["id"]);
        app.admin.ops = Some(ops);
        request
    };
    let grant = review(&mut app, &base);
    assert_eq!(grant.event, "assign-role");
    run(&mut app, Section::Layout, grant);
    assert_eq!(review(&mut app, &control).event, "assign-role");
    let revoke = review(&mut app, &base);
    assert_eq!(revoke.event, "revoke-role");
    run(&mut app, Section::Layout, revoke);
    assert_eq!(review(&mut app, &base).event, "assign-role");
    feature_request(&mut app, "delete-role", json!({"roleId":role_id}));
}
