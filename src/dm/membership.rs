//! Group membership controls. Key verification and roster changes continue
//! through dm::group. No private keys or ciphertext enter the member picker.
use crate::{
    chat::preview,
    eg, flag, icons as i,
    people::display,
    s,
    theme::{bold, Palette},
    widgets::{self as w, EditMenu as _},
    App, Value, R,
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
#[derive(Default)]
pub(crate) struct Groups {
    invites: BTreeMap<String, Invite>,
    panel: Option<Panel>,
}
struct Invite {
    label: String,
    who: String,
    others: String,
}
struct Panel {
    code: Option<String>,
    tab: Tab,
    query: String,
    name: String,
    people: BTreeMap<i64, String>,
    sorted: Vec<(i64, String)>,
    picked: BTreeSet<i64>,
    request: Option<(u64, Instant)>,
    confirm: Option<Change>,
    waiting: Option<(Change, Instant)>,
    notice: String,
}
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Invite,
    Members,
    Incoming,
}
#[derive(Clone, PartialEq)]
enum Change {
    Create,
    Invite,
    Leave,
    Remove(i64),
    Respond(String, bool),
}
const WAIT: Duration = Duration::from_secs(12);
fn group(ch: &Value) -> bool {
    flag(ch, "is_group") && flag(ch, "is_dm") && !s(ch, "code").is_empty()
}
fn entries<'a>(ch: &'a Value, key: &str) -> impl Iterator<Item = (i64, String)> + 'a {
    ch[key].as_array().into_iter().flatten().filter_map(person)
}
fn person(v: &Value) -> Option<(i64, String)> {
    let id = v["id"].as_i64().filter(|n| *n > 0)?;
    let name = display(v);
    (!name.is_empty()
        && ![
            "is_bot",
            "bot_account",
            "isBot",
            "botAccount",
            "is_guest",
            "isGuest",
        ]
        .iter()
        .any(|key| flag(v, key)))
    .then(|| (id, preview(name, 50)))
}
impl Groups {
    pub fn close(&mut self) {
        self.panel = None;
    }
    // Other people's membership changes can already be in flight when
    // Leave is pressed. Do not request another key for a departing member.
    pub(super) fn leaving(&self, code: &str) -> bool {
        self.panel.as_ref().is_some_and(|p| {
            p.code.as_deref() == Some(code)
                && matches!(&p.waiting, Some((Change::Leave,at)) if at.elapsed()<WAIT)
        })
    }
    pub fn count(&self) -> usize {
        self.invites.len()
    }
    fn incoming(&mut self, v: &Value) {
        let code = s(v, "code");
        if code.is_empty() || self.invites.len() >= 100 {
            return;
        }
        let others = entries(v, "members")
            .chain(entries(v, "pending"))
            .take(50)
            .map(|v| v.1)
            .collect::<Vec<_>>()
            .join(", ");
        self.invites.insert(
            code.into(),
            Invite {
                label: preview(s(v, "name"), 50),
                who: preview(display(&v["invitedBy"]), 50),
                others: preview(&others, 152),
            },
        );
    }
    pub fn response(&mut self, id: u64, v: &Value) -> bool {
        let Some(menu) = self
            .panel
            .as_mut()
            .filter(|p| p.request.is_some_and(|r| r.0 == id))
        else {
            return false;
        };
        menu.request = None;
        menu.sorted.clear();
        if let Some(members) = v["members"].as_array() {
            for (id, name) in members.iter().take(10000).filter_map(person) {
                menu.people.entry(id).or_insert(name);
            }
        }
        true
    }
}
impl App {
    pub(crate) fn group_enabled(&self) -> bool {
        self.connected
            && self.retry.is_none()
            && !self.prefs.streamer
            && self.identity["id"].is_number()
            && !self.guest()
    }
    pub(crate) fn group_menu_event(&mut self, event: &str, v: &Value) {
        if self.prefs.streamer {
            return;
        }
        match event {
            "error-msg" | "new-account-wait" => {
                let message = if event == "new-account-wait" {
                    s(v, "message")
                } else {
                    v.as_str().unwrap_or_default()
                };
                let group_error = message.to_ascii_lowercase().contains("group");
                if let Some(p) =
                    self.groups.panel.as_mut().filter(|p| {
                        p.waiting.is_some() && (group_error || event == "new-account-wait")
                    })
                {
                    p.waiting = None;
                    p.notice = if message.ends_with("no encryption key published yet") {
                        format!("Everyone needs group signing. {}", preview(message, 180))
                    } else {
                        preview(message, 180)
                    };
                }
            }
            "group-dm-invite" => self.groups.incoming(v),
            "group-dm-invites" => {
                self.groups.invites.clear();
                for invite in v["invites"].as_array().into_iter().flatten() {
                    self.groups.incoming(invite);
                }
            }
            "group-dm-opened" | "group-dm-declined" | "group-dm-left" | "group-dm-deleted" => {
                self.groups.invites.remove(s(v, "code"));
                if event != "group-dm-declined" {
                    if self.groups.panel.as_ref().is_some_and(|p| {
                        event == "group-dm-opened" || p.code.as_deref() == Some(s(v, "code"))
                    }) {
                        self.groups.close();
                    }
                } else if let Some(panel) = &mut self.groups.panel {
                    if panel
                        .waiting
                        .as_ref()
                        .is_some_and(|(a, _)| a == &Change::Respond(s(v, "code").into(), false))
                    {
                        panel.waiting = None;
                    }
                }
            }
            "group-dm-member-removed" | "group-dm-updated" | "group-dm-member-left" => {
                if let Some(panel) = self
                    .groups
                    .panel
                    .as_mut()
                    .filter(|p| p.code.as_deref() == Some(s(v, "code")))
                {
                    let done = panel.waiting.as_ref().is_some_and(|(a, _)| match a {
                        Change::Remove(id) => v["user"]["id"] == *id,
                        Change::Invite => event == "group-dm-updated",
                        _ => false,
                    });
                    if done {
                        panel.waiting = None;
                        panel.picked.clear();
                        panel.tab = Tab::Members;
                        panel.notice = "Group updated.".into();
                    }
                }
            }
            _ => {}
        }
    }
    pub(crate) fn open_group_menu(&mut self, manage: bool, incoming: bool) {
        if !self.group_enabled() || manage && !group(&self.active) {
            return;
        }
        let code = manage.then(|| s(&self.active, "code").to_owned());
        // Haven tells the invitee about a decline privately. Refresh a
        // pending list on open so it does not block a later invitation.
        if manage && entries(&self.active, "group_pending").next().is_some() {
            self.emit("get-channels", json!({}));
        }
        let mut people = BTreeMap::new();
        for v in self.people.iter().chain(&self.nav.mentions).chain(
            self.channels
                .iter()
                .filter(|v| flag(v, "is_dm") && !flag(v, "is_group"))
                .map(|ch| &ch["dm_target"]),
        ) {
            if let Some((id, name)) = person(v) {
                people.insert(id, name);
            }
        }
        let request = if incoming {
            None
        } else {
            let home = self
                .channels
                .iter()
                .find(|ch| !flag(ch, "is_dm") && ch["code"] == self.active["code"])
                .or_else(|| self.channels.iter().find(|ch| !flag(ch, "is_dm")));
            let allowed = self.access_rights.owner
                || ["view_all_members", "kick_user", "ban_user"]
                    .iter()
                    .any(|p| self.access_rights.has(p))
                || home.is_some_and(|ch| {
                    self.access_rights.has("view_channel_members")
                        || ch["permissions"].as_array().is_some_and(|list| {
                            list.iter().any(|v| v == "view_channel_members" || v == "*")
                        })
                });
            allowed.then(|| {
                (
                    self.request(
                        "get-all-members",
                        home.map_or_else(|| json!({}), |ch| json!({"channelCode":ch["code"]})),
                    ),
                    Instant::now(),
                )
            })
        };
        let tab = if incoming {
            Tab::Incoming
        } else if manage {
            Tab::Members
        } else {
            Tab::Invite
        };
        self.groups.panel = Some(Panel {
            code,
            tab,
            query: String::new(),
            name: String::new(),
            people,
            sorted: vec![],
            picked: BTreeSet::new(),
            request,
            confirm: None,
            waiting: None,
            notice: String::new(),
        });
        self.nav.narrow = false;
    }
    pub(crate) fn group_button(&mut self, ui: &mut eg::Ui, p: Palette) {
        if !self.group_enabled() {
            return;
        }
        let n = self.groups.count();
        if n > 0
            && w::hand(ui.link(bold(format!("Group invitations · {n}"), 13.).color(p.accent)))
                .clicked()
        {
            self.open_group_menu(false, true);
        }
    }
    pub(crate) fn manage_group(&mut self, ui: &mut eg::Ui) -> bool {
        if !self.group_enabled() || !group(&self.active) {
            return false;
        }
        if w::hand(ui.button("Manage group…")).clicked() {
            self.open_group_menu(true, false);
            return true;
        }
        false
    }
    pub(crate) fn group_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        if self.dm.open {
            return;
        }
        let Some(mut panel) = self.groups.panel.take() else {
            return;
        };
        if !self.group_enabled() || panel.code.is_some() && panel.room(self).is_none() {
            return;
        }
        if !panel.draw(ctx, p, self) {
            self.groups.panel = Some(panel);
        }
    }
}
impl Panel {
    fn room<'a>(&self, app: &'a App) -> Option<&'a Value> {
        let code = self.code.as_deref()?;
        app.channels.iter().find(|c| {
            group(c)
                && c["code"] == code
                && app.active["code"] == code
                && app.active["id"] == c["id"]
        })
    }
    fn eligible(&self, app: &App) -> BTreeSet<i64> {
        let Some(me) = app.identity["id"].as_i64() else {
            return BTreeSet::new();
        };
        let mut unavailable = BTreeSet::from([me]);
        if let Some(room) = self.room(app) {
            unavailable.extend(
                entries(room, "group_members")
                    .chain(entries(room, "group_pending"))
                    .map(|v| v.0),
            );
        }
        self.people
            .keys()
            .filter(|id| !unavailable.contains(id))
            .copied()
            .collect()
    }
    fn limit(&self, app: &App) -> usize {
        self.room(app).map_or(49, |room| {
            50_usize.saturating_sub(
                entries(room, "group_members").count().max(1)
                    + entries(room, "group_pending").count(),
            )
        })
    }
    fn allowed(&self, app: &App, a: &Change) -> bool {
        if !app.group_enabled() || self.waiting.is_some() {
            return false;
        }
        let room = self.room(app);
        match a {
            Change::Respond(code, _) => app.groups.invites.contains_key(code),
            Change::Remove(id) => room.is_some_and(|r| {
                r["created_by"] == app.identity["id"]
                    && app.identity["id"] != *id
                    && entries(r, "group_members").any(|v| v.0 == *id)
            }),
            Change::Leave => room.is_some(),
            Change::Create | Change::Invite => {
                let create = matches!(a, Change::Create);
                (if create {
                    self.code.is_none() && self.picked.len() >= 2
                } else {
                    room.is_some() && !self.picked.is_empty()
                }) && self.picked.len() <= self.limit(app)
                    && self.picked.is_subset(&self.eligible(app))
            }
        }
    }
    fn commit(&mut self, app: &App, a: Change) {
        if !self.allowed(app, &a) {
            return;
        }
        let (name, data) = match &a {
            Change::Create => (
                "start-group-dm",
                json!({"userIds":self.picked,"name":self.name.trim()}),
            ),
            Change::Invite => (
                "invite-group-dm",
                json!({"code":self.code,"userIds":self.picked}),
            ),
            Change::Remove(id) => ("remove-group-member", json!({"code":self.code,"userId":id})),
            Change::Leave => ("leave-group-dm", json!({"code":self.code})),
            Change::Respond(code, yes) => (
                if *yes {
                    "accept-group-dm"
                } else {
                    "decline-group-dm"
                },
                json!({"code":code}),
            ),
        };
        app.emit(name, data);
        self.waiting = Some((a, Instant::now()));
        self.confirm = None;
        self.notice.clear();
    }

    fn confirmation(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
        what: Change,
    ) -> Option<Change> {
        let (prompt, label) = match what {
            Change::Leave => (
                "Leave this group? You may need another invitation to return.".to_owned(),
                "Leave group",
            ),
            Change::Remove(id) => {
                let name = self
                    .room(app)
                    .and_then(|r| entries(r, "group_members").find(|p| p.0 == id))
                    .map_or_else(|| "this member".to_owned(), |v| v.1);
                (format!("Remove {name} from this group?"), "Remove member")
            }
            _ => return None,
        };
        ui.label(prompt);
        ui.horizontal_wrapped(|ui| {
            if w::hand(ui.button("Cancel")).clicked() {
                self.confirm = None;
            }
            let button = eg::Button::new(R::new(label).color(p.danger));
            w::hand(ui.add_enabled(self.allowed(app, &what), button))
                .clicked()
                .then_some(what)
        })
        .inner
    }

    fn invitations(&self, ui: &mut eg::Ui, p: Palette, app: &App) -> Option<Change> {
        let mut action = None;
        if app.groups.invites.is_empty() {
            ui.label("No pending invitations.");
        }
        for (code, invite) in &app.groups.invites {
            ui.push_id(code, |ui| {
                w::dialog::group(ui, p, |ui| {
                    ui.label(bold(&invite.label, 15.));
                    if !invite.who.is_empty() {
                        ui.label(format!("Invited by {}", invite.who));
                    }
                    ui.label(R::new(&invite.others).color(p.muted).size(12.));
                    ui.horizontal(|ui| {
                        for (accepted, label) in [(true, "Accept"), (false, "Decline")] {
                            let value = Change::Respond(code.clone(), accepted);
                            if w::hand(
                                ui.add_enabled(self.allowed(app, &value), eg::Button::new(label)),
                            )
                            .clicked()
                            {
                                action = Some(value);
                            }
                        }
                    });
                })
            });
        }
        action
    }

    fn members(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, ch: &Value) {
        for (id, name) in entries(ch, "group_members") {
            ui.horizontal(|ui| {
                let label = eg::Label::new(name).truncate();
                ui.add_sized(
                    [ui.available_width() - 105., 25.],
                    label.halign(eg::Align::Min),
                );
                if ch["created_by"] == id {
                    ui.colored_label(p.secondary, "Creator");
                } else if self.allowed(app, &Change::Remove(id))
                    && w::hand(ui.button("Remove…")).clicked()
                {
                    self.confirm = Some(Change::Remove(id));
                }
            });
        }
        for (_, name) in entries(ch, "group_pending") {
            ui.colored_label(p.muted, format!("{name} · Invited"));
        }
    }

    fn picker(&mut self, ui: &mut eg::Ui, height: f32, eligible: &BTreeSet<i64>, limit: usize) {
        let query = self.query.trim().to_lowercase();
        if self.sorted.is_empty() && !self.people.is_empty() {
            self.sorted = self
                .people
                .iter()
                .map(|(id, name)| (*id, name.to_lowercase()))
                .collect();
            self.sorted
                .sort_unstable_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        }
        let ids = self
            .sorted
            .iter()
            .filter(|(id, name)| eligible.contains(id) && name.contains(&query))
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        if ids.is_empty() {
            ui.label(if self.request.is_some() {
                "Loading people…"
            } else {
                "No matching members. Try a channel where you can see the member list."
            });
            return;
        }
        let row = ui.spacing().interact_size.y.max(27.);
        eg::ScrollArea::vertical()
            .id_salt(("invite-people", &query))
            .max_height(height)
            .auto_shrink([false, true])
            .show_rows(ui, row, ids.len(), |ui, range| {
                for &id in &ids[range] {
                    let selected = self.picked.contains(&id);
                    let can = self.waiting.is_none() && (selected || self.picked.len() < limit);
                    let button = eg::Button::selectable(selected, &self.people[&id]).truncate();
                    let response = ui
                        .push_id(id, |ui| {
                            ui.add_enabled_ui(can, |ui| {
                                ui.add_sized([ui.available_width(), row], button)
                            })
                            .inner
                        })
                        .inner;
                    if w::hand(response).clicked() && !self.picked.remove(&id) {
                        self.picked.insert(id);
                    }
                }
            });
    }

    fn draw(&mut self, ctx: &eg::Context, p: Palette, app: &mut App) -> bool {
        let mut close = false;
        let mut action = None;
        for (at, is_directory) in [
            (self.request.map(|r| r.1), true),
            (self.waiting.as_ref().map(|v| v.1), false),
        ] {
            if let Some(at) = at {
                let left = WAIT.saturating_sub(at.elapsed());
                if !left.is_zero() {
                    ctx.request_repaint_after(left);
                } else if is_directory {
                    self.request = None;
                } else {
                    self.waiting = None;
                    self.notice =
                        "No confirmation yet. Check the group before trying again.".into();
                }
            }
        }
        let eligible = self.eligible(app);
        self.picked.retain(|id| eligible.contains(id));
        let room = self.room(app);
        let limit = self.limit(app);
        let idle = self.waiting.is_none();
        let mut setup = false;
        let result = w::dialog::modal(ctx, eg::Id::new(("group-members", app.session_id)), p)
            .frame(w::panel(p).inner_margin(16))
            .show(ctx, |ui| {
                let width = (ctx.content_rect().width() - 70.).clamp(230., 444.);
                ui.set_width(width);
                ui.horizontal(|ui| {
                    let title = if self.tab == Tab::Incoming {
                        "Group invitations"
                    } else if room.is_some() {
                        "Manage group"
                    } else {
                        "New group message"
                    };
                    ui.label(bold(title, 18.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::tool(ui, p, i::X, "Close", false).clicked();
                        if !app.dm.group_signing_ready() {
                            setup = w::hand(ui.button("Encryption")).clicked();
                        }
                    });
                });
                if let Some(ch) = room {
                    ui.add(eg::Label::new(R::new(s(ch, "name")).color(p.muted)).truncate());
                    ui.horizontal(|ui| {
                        for (tab, name) in [(Tab::Members, "Members"), (Tab::Invite, "Invite")] {
                            if w::dialog::tab(ui, p, &mut self.tab, tab, name) {
                                self.confirm = None;
                            }
                        }
                    });
                }
                ui.separator();
                if let Some(what) = self.confirm.clone() {
                    action = self.confirmation(ui, p, app, what);
                    return;
                }
                let reserved = match self.tab {
                    Tab::Incoming => 152.,
                    Tab::Members => 224.,
                    Tab::Invite if room.is_some() => 324.,
                    Tab::Invite => 290.,
                };
                let extra = if self.notice.is_empty() && idle {
                    0.
                } else {
                    58.
                };
                let height = (ctx.content_rect().height() - reserved - extra).clamp(72., 336.);
                if self.tab == Tab::Invite {
                    if self.code.is_none() {
                        ui.edit(
                            eg::TextEdit::singleline(&mut self.name)
                                .desired_width(width - 12.)
                                .char_limit(50)
                                .hint_text("Group name (optional)"),
                        );
                    }
                    w::dialog::search(ui, p, &mut self.query, width, "Find people");
                    self.picker(ui, height, &eligible, limit);
                } else {
                    eg::ScrollArea::vertical()
                        .id_salt(("member-pick", self.tab as u8))
                        .max_height(height)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if self.tab == Tab::Incoming {
                                action = self.invitations(ui, p, app);
                            } else if let Some(ch) = room {
                                self.members(ui, p, app, ch);
                            }
                        });
                }
                if !self.notice.is_empty() {
                    ui.add(eg::Label::new(R::new(&self.notice).color(p.secondary)).truncate())
                        .on_hover_text(&self.notice);
                }
                if !idle {
                    ui.label("Waiting for Haven…");
                }
                if self.tab == Tab::Invite {
                    let text = if room.is_none() && self.picked.len() < 2 {
                        "Pick at least two people to start a group.".into()
                    } else {
                        format!("{} selected · up to {limit}", self.picked.len())
                    };
                    ui.label(R::new(text).color(p.secondary).size(12.));
                    let (change, label) = if room.is_some() {
                        (Change::Invite, "Send invitations")
                    } else {
                        (Change::Create, "Create group")
                    };
                    ui.add_enabled_ui(self.allowed(app, &change), |ui| {
                        if w::labeled(ui, p, i::USERS, label, true, ui.available_width(), 34.)
                            .clicked()
                        {
                            action = Some(change);
                        }
                    });
                } else if self.tab == Tab::Members
                    && w::hand(ui.add_enabled(
                        idle,
                        eg::Button::new(R::new("Leave group…").color(p.danger)),
                    ))
                    .clicked()
                {
                    self.confirm = Some(Change::Leave);
                }
            });
        if setup {
            app.dm.show(&Value::Null);
        }
        if let Some(a) = action {
            self.commit(app, a);
        }
        close || result.should_close()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        protocol::{commands, drain},
        widgets::dialog::harness::Dialog,
    };
    #[test]
    #[ignore = "requires a fresh three-account Haven fixture with full member visibility"]
    fn group_management_round_trip() {
        use crate::loopback::{feature_room, scratch_room, until};
        let name = scratch_room("group");
        let mut a = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
        let mut b = feature_room("HAVEN_TEST_SECOND", "clubhouse");
        let mut c = feature_room("HAVEN_TEST_THIRD", "clubhouse");
        for a in [&mut a, &mut b, &mut c] {
            until(a, "encryption and signing keys", |c| {
                c.dm.fixture_key() && c.fixture_signer()
            });
        }
        let second = b.identity["id"].as_i64().unwrap();
        let third = c.identity["id"].as_i64().unwrap();
        fn act(app: &mut App, change: Change, members: &[i64], name: &str) {
            let mut menu = app.groups.panel.take().unwrap();
            menu.name = name.into();
            menu.picked = members.iter().copied().collect();
            assert!(menu.allowed(app, &change));
            menu.commit(app, change);
            assert!(menu.waiting.is_some());
            app.groups.panel = Some(menu);
        }
        fn answer(app: &mut App, code: &str, accept: bool) {
            until(app, "invitation", |a| a.groups.invites.contains_key(code));
            app.open_group_menu(false, true);
            act(app, Change::Respond(code.into(), accept), &[], "");
            until(app, "response", |a| {
                !a.groups.invites.contains_key(code) && (a.active["code"] == code) == accept
            });
        }
        let listed = |a: &App, id: i64| entries(&a.active, "group_members").any(|m| m.0 == id);
        a.open_group_menu(false, false);
        until(&mut a, "member picker", |a| {
            let menu = a.groups.panel.as_ref().unwrap();
            [second, third]
                .iter()
                .all(|id| menu.eligible(a).contains(id))
        });
        act(&mut a, Change::Create, &[second, third], &name);
        until(&mut a, "created", |a| {
            group(&a.active) && a.active["name"] == name
        });
        assert!(a.groups.panel.is_none());
        let code = s(&a.active, "code").to_owned();
        answer(&mut b, &code, true);
        until(&mut a, "joined", |a| {
            listed(a, second) && entries(&a.active, "group_pending").any(|m| m.0 == third)
        });
        answer(&mut c, &code, false);
        a.open_group_menu(true, false);
        until(&mut a, "refresh after decline", |a| {
            a.groups
                .panel
                .as_ref()
                .is_some_and(|menu| menu.eligible(a).contains(&third))
        });
        act(&mut a, Change::Invite, &[third], "");
        answer(&mut c, &code, true);
        until(&mut a, "reinvited", |a| {
            listed(a, third) && a.groups.panel.as_ref().is_some_and(|p| p.waiting.is_none())
        });
        b.open_group_menu(true, false);
        assert!(!b
            .groups
            .panel
            .as_ref()
            .unwrap()
            .allowed(&b, &Change::Remove(third)));
        act(&mut a, Change::Remove(third), &[], "");
        until(&mut c, "lost access", |a| {
            a.active["code"] != code && !a.channels.iter().any(|ch| ch["code"] == code)
        });
        until(&mut a, "removal", |a| {
            !listed(a, third) && a.groups.panel.as_ref().is_some_and(|p| p.waiting.is_none())
        });
        act(&mut b, Change::Leave, &[], "");
        until(&mut b, "left", |b| {
            b.active["code"] != code
                && b.groups.panel.is_none()
                && !b.channels.iter().any(|ch| ch["code"] == code)
        });
        until(&mut a, "remaining member", |a| {
            !listed(a, second) && group(&a.active)
        });
    }

    fn fixture() -> App {
        let users = json!([{"id":1,"username":"Maya"},{"id":2,"username":"Ellis"},{"id":3,"username":"Toni"}]);
        let ch = json!({"code":"team","is_dm":true,"is_group":true,"id":11,"created_by":1,"name":"Team","group_members":users});
        App {
            active: ch.clone(),
            channels: vec![ch],
            people: users.as_array().unwrap().clone(),
            connected: true,
            identity: json!({"id":1}),
            ..Default::default()
        }
    }
    #[test]
    fn own_departure_ignores_membership_changes_in_flight() {
        let mut app = fixture();
        let (tx, mut rx) = commands();
        app.tx = Some(tx);
        app.open_group_menu(true, false);
        let mut menu = app.groups.panel.take().unwrap();
        menu.commit(&app, Change::Leave);
        app.groups.panel = Some(menu);
        app.crypt_packet("group-dm-member-joined", &json!({"code":"team"}));
        app.crypt_packet("group-dm-left", &json!({"code":"team"}));
        assert!(app.active.is_null());
        let sent = drain(&mut rx).map(|v| v.0).collect::<Vec<_>>();
        assert!(sent.contains(&"leave-group-dm"));
        assert!(!sent
            .iter()
            .any(|name| matches!(*name, "get-group-keys" | "get-group-roster")));
    }

    #[test]
    fn only_the_creator_can_remove_a_current_member_and_the_server_decides_membership() {
        let mut app = fixture();
        let (tx, mut rx) = commands();
        app.tx = Some(tx);
        app.open_group_menu(true, false);
        let mut menu = app.groups.panel.take().unwrap();
        assert!(menu.allowed(&app, &Change::Remove(3)));
        assert!(!menu.allowed(&app, &Change::Remove(1)));
        app.channels[0]["created_by"] = json!(3);
        menu.commit(&app, Change::Remove(3));
        assert!(drain(&mut rx).next().is_none());
        app.group_menu_event("group-dm-invite", &json!({"code":"shared","name":"Co-op"}));
        app.open_group_menu(false, true);
        let mut menu = app.groups.panel.take().unwrap();
        for _ in 0..2 {
            menu.commit(&app, Change::Respond("shared".into(), true));
        }
        assert_eq!(
            drain(&mut rx).collect::<Vec<_>>(),
            vec![("accept-group-dm", json!({"code":"shared"}))]
        );
        assert_eq!(app.groups.count(), 1);
        app.group_menu_event("group-dm-opened", &json!({"code":"shared"}));
        assert_eq!(app.groups.count(), 0);
    }
    #[test]
    fn encryption_setup_keeps_the_draft_and_never_sends_an_invite() {
        for size in [eg::vec2(520., 480.), eg::vec2(1190., 810.)] {
            let (tx, mut rx) = commands();
            let mut app = fixture();
            app.tx = Some(tx);
            app.open_group_menu(false, false);
            let mut screen = Dialog::new(app, size, |a, ctx, p| {
                a.group_dialog(ctx, p);
                a.encryption_dialog(ctx, p);
            });
            screen.click("Ellis");
            screen.click("Encryption");
            assert!(screen.visible("Encrypted messages"));
            screen.click("Done");
            assert!(screen.visible("Create group"));
            assert!(screen
                .item
                .groups
                .panel
                .as_ref()
                .unwrap()
                .picked
                .contains(&2));
            assert!(drain(&mut rx).next().is_none());
        }
    }
    #[test]
    fn create_group_requires_two_real_people_and_an_explicit_click() {
        let (tx, mut rx) = commands();
        let mut app = fixture();
        app.tx = Some(tx);
        app.open_group_menu(false, false);
        let mut screen = Dialog::new(app, eg::vec2(520., 480.), |a, ctx, p| {
            a.group_dialog(ctx, p)
        });
        screen.click("Ellis");
        screen.click("Create group");
        assert!(drain(&mut rx).next().is_none());
        screen.click("Toni");
        screen.click("Create group");
        assert_eq!(
            drain(&mut rx).next().unwrap(),
            ("start-group-dm", json!({"name":"","userIds":[2,3]}))
        );
    }
}
