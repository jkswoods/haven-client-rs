//! Member-side role buttons. The server sends each reader their own held
//! roles. Reaction counts include a seeded reaction and cannot prove membership.
use super::*;
use std::time::Instant;
pub(crate) struct Choice {
    request: u64,
    message: i64,
    role: i64,
    until: Instant,
}
fn roles(menu: &Value) -> &[Value] {
    menu["roles"].as_array().map_or(&[], Vec::as_slice)
}
fn held(menu: &Value, id: i64) -> bool {
    menu["held"]
        .as_array()
        .is_some_and(|list| list.iter().any(|v| v == id))
}
pub(super) fn seeded(m: &Value, emoji: &str) -> bool {
    roles(&m["roleMenu"])
        .iter()
        .take(20)
        .any(|r| r["emoji"] == emoji)
}
fn set(menu: &mut Value, id: i64, on: bool) -> bool {
    if !roles(menu).iter().any(|r| r["id"] == id) {
        return false;
    }
    let Some(list) = menu["held"].as_array_mut() else {
        return false;
    };
    if on == list.iter().any(|e| e == id) {
        return false;
    }
    if on {
        list.push(json!(id));
    } else {
        list.retain(|v| v != id);
    }
    true
}
impl App {
    fn role_available(&self, post: &Value, id: i64) -> bool {
        let menu = &post["roleMenu"];
        if id <= 0
            || !self.connected
            || self.retry.is_some()
            || self.tx.is_none()
            || self.prefs.streamer
            || self.guest()
            || flag(&self.active, "is_dm")
            || self.role_choice.is_some()
            || post["id"].as_i64().is_none_or(|id| id <= 0)
            || temporary(post)
            || !self.channels.iter().any(|c| {
                c["id"] == self.active["id"]
                    && c["code"] == self.active["code"]
                    && !flag(c, "is_dm")
            })
            || !roles(menu).iter().take(20).any(|v| v["id"] == id)
        {
            return false;
        }
        let Some(list) = menu["held"].as_array() else {
            return false;
        };
        let max = menu["maxPicks"].as_u64().unwrap_or_default();
        held(menu, id)
            || ((post["user_id"] != self.identity["id"] || self.access_rights.owner)
                && (max <= 1 || list.len() < (max as usize)))
    }
    pub(super) fn role_buttons(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        m: &Value,
        search: bool,
    ) -> Option<Action> {
        let menu = &m["roleMenu"];
        if roles(menu).is_empty() || flag(&self.active, "is_dm") {
            return None;
        }
        let title = s(menu, "title");
        ui.label(bold(
            if title.is_empty() {
                "Pick your roles"
            } else {
                title
            },
            15.,
        ));
        if let Some(max) = menu["maxPicks"].as_u64().filter(|&n| n > 0) {
            ui.label(
                R::new(if max == 1 {
                    "Choose one · a new pick replaces your current role".into()
                } else {
                    format!("Pick up to {max} · select a role again to remove it")
                })
                .size(12.)
                .color(p.secondary),
            );
        }
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            for role in roles(menu).iter().take(20) {
                let Some(id) = role["id"].as_i64().filter(|&n| n > 0) else {
                    continue;
                };
                let on = held(menu, id);
                let picking = self
                    .role_choice
                    .as_ref()
                    .is_some_and(|q| m["id"] == q.message && q.role == id);
                let label = format!(
                    "{}  {}{}",
                    preview(s(role, "emoji"), 18),
                    preview(s(role, "name"), 40),
                    if picking {
                        " …"
                    } else if on {
                        " ✓"
                    } else {
                        ""
                    }
                );
                let enabled = !search && self.role_available(m, id);
                let b = w::hand(ui.add_enabled(enabled, eg::Button::new(label).selected(on)));
                let info = &menu["pickers"][id.to_string()];
                let names = info["names"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(20)
                    .filter_map(Value::as_str)
                    .map(|s| preview(s, 38))
                    .collect::<Vec<_>>();
                if b.on_hover_ui(|ui| {
                    ui.label(if on {
                        "Remove this role"
                    } else {
                        "Take this role"
                    });
                    if !self.prefs.streamer && !names.is_empty() {
                        ui.label(format!(
                            "{} picked this role",
                            info["total"].as_u64().unwrap_or(names.len() as u64)
                        ));
                        ui.label(names.join(", "));
                    }
                })
                .clicked()
                {
                    action = Some(Action::SelfRole(id, !on));
                }
            }
        });
        action
    }
    #[cfg(test)]
    pub(crate) fn pick_test_role(&mut self, role: i64, on: bool) {
        let post = self
            .messages
            .iter()
            .find(|m| roles(&m["roleMenu"]).iter().any(|v| v["id"] == role))
            .cloned()
            .unwrap();
        self.pick_role(&post, role, on);
        assert!(self.role_choice.is_some());
    }
    pub(super) fn pick_role(&mut self, m: &Value, role: i64, on: bool) {
        let Some(post) = self
            .messages
            .iter()
            .find(|row| row["id"] == m["id"] && row["roleMenu"] == m["roleMenu"])
        else {
            return;
        };
        if !self.role_available(post, role) || held(&post["roleMenu"], role) == on {
            return;
        }
        let Some(message) = m["id"].as_i64() else {
            return;
        };
        let request = self.request(
            "toggle-self-role",
            json!({"messageId":message,"roleId":role,"held":on}),
        );
        self.role_choice = Some(Choice {
            message,
            role,
            request,
            until: Instant::now() + Duration::from_secs(12),
        });
    }
    pub(crate) fn check_role_choice(&mut self, ctx: &eg::Context) {
        if let Some(q) = &self.role_choice {
            if let Some(t) = q.until.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(t);
            } else {
                self.role_choice = None;
                self.status =
                    "No confirmation from Haven. Check your roles before trying again.".into();
            }
        }
    }
    fn role_sync(&mut self, id: i64, on: bool) {
        for row in &mut self.messages {
            if row["roleMenu"].is_object() && set(&mut row["roleMenu"], id, on) {
                self.feed.changed();
            }
        }
    }
    pub(crate) fn role_result(&mut self, id: u64, v: &Value) -> bool {
        let Some(q) = self.role_choice.as_ref().filter(|req| req.request == id) else {
            return false;
        };
        if v["success"] == true && v["held"].is_boolean() {
            self.role_sync(q.role, v["held"] == true);
        } else {
            self.status = preview(
                v["error"]
                    .as_str()
                    .unwrap_or("Haven could not update this role."),
                160,
            );
        }
        self.role_choice = None;
        true
    }
    pub(crate) fn role_event(&mut self, event: &str, data: &Value) {
        if event == "self-role-updated" {
            if let (Some(role), Some(on)) = (data["roleId"].as_i64(), data["held"].as_bool()) {
                self.role_sync(role, on);
            }
        } else if matches!(event, "role-menu-updated" | "role-menu-pickers")
            && self.active["code"].is_string()
            && data["channelCode"] == self.active["code"]
            && !flag(&self.active, "is_dm")
        {
            if let Some(m) = self
                .messages
                .iter_mut()
                .find(|m| m["id"] == data["messageId"] && m["roleMenu"].is_object())
            {
                if event == "role-menu-updated" {
                    m["roleMenu"] = data["roleMenu"].clone();
                } else {
                    m["roleMenu"]["pickers"] = data["pickers"].clone();
                }
                self.feed.changed();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_click_requests_an_explicit_state_and_uses_the_servers_answer() {
        let (tx, mut rx) = crate::protocol::commands();
        let room = json!({"id":7,"code":"abcddcba"});
        let m = json!({"id":20,"user_id":3,"roleMenu":{"roles":[{"id":11,"emoji":"🔵","name":"Blue"},{"id":12,"emoji":"🟢","name":"Green"}],"held":[12],"maxPicks":1}});
        let mut app = App {
            identity: json!({"id":2}),
            connected: true,
            tx: Some(tx),
            active: room.clone(),
            channels: vec![room],
            messages: vec![m.clone()],
            ..Default::default()
        };
        app.pick_role(&m, 11, true);
        app.pick_role(&m, 11, true);
        let (_, req) = rx.try_recv().unwrap();
        assert_eq!(req[1], "toggle-self-role");
        assert_eq!(req[2], json!({"messageId":20,"roleId":11,"held":true}));
        assert!(rx.try_recv().is_err());
        assert!(!held(&app.messages[0]["roleMenu"], 11));
        app.packet(
            "self-role-updated",
            &json!({"messageId":20,"roleId":12,"held":false}),
        );
        assert!(app.role_result(
            req[0].as_u64().unwrap(),
            &json!({"success":true,"held":true})
        ));
        assert_eq!(app.messages[0]["roleMenu"]["held"], json!([11]));
        app.pick_role(&m, 11, true);
        assert!(rx.try_recv().is_err());
        app.packet(
            "role-menu-pickers",
            &json!({"channelCode":"other","messageId":20,"pickers":{"11":{"names":["Example"]}}}),
        );
        assert!(app.messages[0]["roleMenu"]["pickers"].is_null());
        app.prefs.streamer = true;
        app.pick_role(&app.messages[0].clone(), 11, false);
        assert!(rx.try_recv().is_err());
    }
}
