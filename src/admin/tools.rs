//! Settings that operate on lists instead of single key/value pairs.
//! Correlate RPC replies. Plain events are accepted only for the open list.
use super::*;
use crate::widgets::EditMenu as _;
use Section::*;

pub(super) struct Action {
    event: &'static str,
    pub body: Value,
    confirm: Option<String>,
}
impl Action {
    pub fn new(event: &'static str, body: Value) -> Self {
        Self {
            event,
            body,
            confirm: None,
        }
    }
    pub fn ask(mut self, q: String) -> Self {
        self.confirm = Some(q);
        self
    }
    fn allowed(&self, access: &Access, section: Section, data: &Value) -> bool {
        if !access.permits(section) {
            return false;
        }
        match (section, self.event) {
            (Roles, "assign-role" | "revoke-role") => access.has("promote_user"),
            (Roles, "set-user-server-perm" | "reset-user-server-perms") => {
                roles::exception_allowed(access, data, self.event, &self.body)
            }
            (Roles, "create-role" | "delete-role" | "update-role") => true,
            (Members, "ban-user" | "unban-user") => access.has("ban_user"),
            (Members, "kick-user") => access.has("kick_user"),
            (Invites, "create-invite-code" | "update-invite-code" | "delete-invite-code")
            | (Allowlist, "whitelist-add" | "whitelist-remove")
            | (Automatic, "add-automod-domain" | "remove-automod-domain")
            | (Tags, "admin-create-tag" | "admin-delete-tag" | "admin-set-tag-role")
            | (Badges, "create-badge" | "delete-badge" | "update-badge") => true,
            _ => false,
        }
    }
}

struct List {
    request: &'static str,
    event: Option<&'static str>,
    key: &'static str,
}
fn api(page: Section) -> Option<List> {
    let (request, event, key) = match page {
        Invites => ("get-invite-codes", Some("invite-codes-list"), "invites"),
        Allowlist => ("get-whitelist", Some("whitelist-list"), "names"),
        Automatic => (
            "get-automod-domains",
            Some("automod-domain-list"),
            "domains",
        ),
        Roles => ("get-perm-panel", None, "roles"),
        Members => ("get-all-members", None, "members"),
        Tags => ("admin-list-tags", None, "tags"),
        Badges => ("get-badges", None, "badges"),
        Audit => ("get-audit-log", None, "rows"),
        _ => return None,
    };
    Some(List {
        request,
        event,
        key,
    })
}
fn project(row: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .filter_map(|&key| Some((key.to_string(), row.get(key)?.clone())))
            .collect(),
    )
}

#[derive(Default)]
pub(super) struct Tools {
    page: Option<Section>,
    pending: Option<Pending>,
    confirm: Option<Action>,
    data: Value,
    error: String,
    query: String,
    name: String,
    extra: String,
    uses: u32,
    expires: u32,
    selected: Vec<i64>,
    reason: String,
    deny: bool,
    limit: usize,
    before: Vec<i64>,
    tag: Option<(i64, Option<i64>)>,
    roles: roles::Editor,
    library: library::Library,
}
struct Pending {
    id: Option<u64>,
    at: Instant,
    change: bool,
}
impl Tools {
    pub fn waiting(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.change) || self.library.saving()
    }
    pub fn dirty(&self) -> bool {
        self.roles.dirty() || self.library.dirty()
    }
    fn reset_inputs(&mut self) {
        self.name.clear();
        self.extra.clear();
        self.reason.clear();
        self.confirm = None;
        self.selected.clear();
        self.tag = None;
        self.roles = Default::default();
    }
    fn issue(&mut self, app: &App, page: Section, action: Option<Action>) {
        let Some(list) = api(page) else { return };
        if !app.can_admin()
            || !app.access_rights.permits(page)
            || self.page != Some(page)
            || self.pending.is_some()
        {
            return;
        }
        self.error.clear();
        let change = action.is_some();
        let id = if let Some(item) = action {
            if !item.allowed(&app.access_rights, page, &self.data) {
                return;
            }
            if list.event.is_some() {
                app.emit(item.event, item.body);
                None
            } else if matches!(item.event, "kick-user" | "unban-user") {
                app.emit(item.event, item.body);
                // These operations have no callback. Refresh membership from the server.
                Some(app.request(list.request, json!({})))
            } else {
                Some(app.request(item.event, item.body))
            }
        } else if list.event.is_some() {
            app.emit(list.request, json!({}));
            None
        } else {
            Some(app.request(
                list.request,
                if page == Audit {
                    json!({"limit":50,"beforeId":self.before.last()})
                } else {
                    json!({})
                },
            ))
        };
        self.pending = Some(Pending {
            id,
            at: Instant::now(),
            change,
        });
    }
    pub fn response(&mut self, access: &Access, id: u64, mut data: Value) {
        let Some(page) = self.page.filter(|&p| access.permits(p)) else {
            return;
        };
        let Some(list) = api(page) else { return };
        if self.pending.as_ref().and_then(|p| p.id) != Some(id) {
            return;
        }
        let Some(req) = self.pending.take() else {
            return;
        };
        if !data["error"].is_null() || data["ok"] == false || data["success"] == false {
            self.error = if let Some(e) = data["error"].as_str() {
                preview(e, 200)
            } else {
                "Haven declined this change.".into()
            };
            return;
        }
        if req.change {
            if !data.is_object() {
                self.error =
                    "Haven did not confirm that change. Refresh before trying again.".into();
                return;
            }
            if page == Roles && self.roles.reviewing_member() {
                if !flag(&data, "success") {
                    self.error =
                        "Haven did not confirm the permission change. Refresh to check it.".into();
                    return;
                }
                self.confirm = None;
            } else {
                self.reset_inputs();
            }
            // Reload after an acknowledged write. Never replay the write itself.
            self.data = Value::Null;
            return;
        }
        if !data[list.key].is_array() {
            self.error = "This list is unavailable on the server.".into();
            return;
        }
        if page == Members {
            // The full response can include channel join codes and storage
            // summaries. Member moderation only needs membership IDs.
            if let Some(obj) = data.as_object_mut() {
                obj.retain(|k, _| matches!(k.as_str(), "members" | "callerPerms"));
            }
            if let Some(rows) = data["members"].as_array_mut() {
                for row in rows {
                    if let Some(u) = row.as_object_mut() {
                        u.remove("storage");
                    }
                    if let Some(channels) = row["channelList"].as_array_mut() {
                        for ch in channels {
                            *ch = project(ch, &["id"]);
                        }
                    }
                }
            }
        }
        if page == Audit {
            if let Some(rows) = data["rows"].as_array_mut() {
                for row in rows {
                    *row = project(
                        row,
                        &[
                            "id",
                            "created_at",
                            "action",
                            "target_name",
                            "actor_username",
                            "actor_name",
                        ],
                    );
                }
            }
        }
        self.data = data;
    }
    pub fn packet(&mut self, access: &Access, event: &str, data: &Value) {
        let Some(page) = self.page.filter(|&p| access.permits(p)) else {
            return;
        };
        let Some(list) = api(page) else { return };
        if list.event != Some(event) {
            return;
        }
        let Some(rows) = data.as_array().or_else(|| data[list.key].as_array()) else {
            return;
        };
        let mut kept = Vec::new();
        for row in rows.iter().take(10000) {
            let keys: &[&str] = match page {
                Invites if access.server() || row["created_by"] == access.id => &[
                    "id",
                    "code",
                    "label",
                    "created_by",
                    "max_uses",
                    "use_count",
                    "enabled",
                    "is_expired",
                    "expires_at",
                ],
                Allowlist => &["id", "username"],
                Automatic => &["domain", "mode", "include_subdomains"],
                _ => continue,
            };
            kept.push(project(row, keys));
        }
        self.data = json!({(list.key):kept});
        self.confirm = None;
        if self.pending.take().is_some_and(|p| p.change) {
            self.reset_inputs();
        }
        self.error.clear();
    }
    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, page: Section, invite_limit: u32) {
        if self.page != Some(page) {
            *self = Self {
                page: Some(page),
                uses: 1,
                expires: 24,
                limit: 50,
                ..Default::default()
            };
        }
        if matches!(page, Emoji | Stickers) {
            self.library.ui(ui, p, app, page == Stickers);
            return;
        }
        let Some(list) = api(page) else {
            return;
        };
        if page == Automatic {
            ui.add_space(12.);
            ui.label(bold("Domain rules", 17.));
        }
        if self.data.is_null() && self.pending.is_none() && self.error.is_empty() {
            self.issue(app, page, None);
        }
        if let Some(pending) = &self.pending {
            if pending.at.elapsed() < Duration::from_secs(10) {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if pending.change {
                        "Applying change…"
                    } else {
                        "Loading…"
                    });
                });
                ui.ctx().request_repaint_after(Duration::from_millis(200));
                return;
            }
            self.pending = None;
            self.error = "No reply received. Refresh to check the latest server state.".into();
        }
        if !self.error.is_empty() {
            ui.colored_label(p.danger, &self.error);
            ui.horizontal(|ui| {
                if w::hand(ui.button("Refresh")).clicked() {
                    self.issue(app, page, None);
                }
                if !self.data.is_null() && w::hand(ui.button("Dismiss")).clicked() {
                    self.error.clear();
                }
            });
            return;
        }
        if let Some(mut item) = self.confirm.take() {
            if !item.allowed(&app.access_rights, page, &self.data) {
                return;
            }
            let mut keep = true;
            let mut apply = false;
            w::dim(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(bold(
                    item.confirm.as_deref().unwrap_or("Apply this change?"),
                    16.,
                ));
                if matches!(item.event, "ban-user" | "kick-user") {
                    ui.edit(
                        eg::TextEdit::singleline(&mut self.reason)
                            .hint_text("Reason (optional)")
                            .char_limit(200)
                            .desired_width(f32::INFINITY)
                            .margin(7),
                    );
                    item.body["reason"] = json!(self.reason.trim());
                }
                ui.horizontal_wrapped(|ui| {
                    if w::hand(ui.button("Cancel")).clicked() {
                        keep = false;
                        self.reason.clear();
                    }
                    apply = w::labeled(ui, p, i::CHECK, "Confirm", true, 120., 34.).clicked();
                });
            });
            if apply {
                self.issue(app, page, Some(item));
            } else if keep {
                self.confirm = Some(item);
            }
            return;
        }
        let data = std::mem::take(&mut self.data);
        let mut action = None;
        let mut refresh = false;
        if page == Roles {
            action = self.roles.ui(ui, p, app, &data);
        } else {
            if let Some(create) = self.create_ui(ui, p, app, page, &data, invite_limit) {
                action = Some(create);
            }
            let rows = data[list.key]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            ui.add_space(7.);
            ui.horizontal(|ui| {
                if ui
                    .edit(
                        eg::TextEdit::singleline(&mut self.query)
                            .desired_width((ui.available_width() - 62.).max(110.))
                            .margin(8)
                            .hint_text(if page == Audit {
                                "Filter these entries"
                            } else {
                                "Search"
                            }),
                    )
                    .changed()
                {
                    self.limit = 50;
                }
                refresh = w::tool(ui, p, i::REFRESH_CW, "Refresh list", false).clicked();
            });
            let q = self.query.trim().to_lowercase();
            let mut shown = 0;
            for (index, row) in rows.iter().enumerate() {
                let (title, sub) = describe(page, row);
                if !q.is_empty()
                    && !title.to_lowercase().contains(&q)
                    && !sub.to_lowercase().contains(&q)
                {
                    continue;
                }
                shown += 1;
                if shown > self.limit {
                    break;
                }
                let response = ui.push_id(index, |ui| {
                    self.row(ui, p, app, &data, page, row, (&title, &sub))
                });
                if let Some(op) = response.inner {
                    action = Some(op);
                }
            }
            if shown == 0 {
                ui.colored_label(p.muted, "No matching entries.");
            }
            if shown > self.limit && w::hand(ui.button("Show more")).clicked() {
                self.limit += 50;
            }
            if page == Audit {
                ui.horizontal_wrapped(|ui| {
                    if !self.before.is_empty() && w::hand(ui.button("Newer")).clicked() {
                        self.before.pop();
                        refresh = true;
                    }
                    if let Some(id) = rows
                        .last()
                        .and_then(|r| r["id"].as_i64())
                        .filter(|_| flag(&data, "hasMore"))
                    {
                        if w::hand(ui.button("Older")).clicked() {
                            self.before.push(id);
                            refresh = true;
                        }
                    }
                });
            }
        }
        self.data = data;
        if let Some(item) = action {
            if item.confirm.is_some() {
                self.confirm = Some(item);
                ui.scroll_to_rect(
                    eg::Rect::from_min_size(ui.min_rect().min, eg::Vec2::splat(24.)),
                    Some(eg::Align::Min),
                );
            } else {
                self.issue(app, page, Some(item));
            }
        } else if refresh {
            self.issue(app, page, None);
            ui.scroll_to_rect(
                eg::Rect::from_min_size(ui.min_rect().min, eg::Vec2::splat(24.)),
                Some(eg::Align::Min),
            );
        }
    }
    fn create_ui(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
        page: Section,
        data: &Value,
        cap: u32,
    ) -> Option<Action> {
        let (hint, max) = match page {
            Invites => ("Label (optional)", 60),
            Allowlist => ("Username", 20),
            Automatic => ("example.org", 253),
            Tags => ("Tag name", 32),
            Badges => ("Badge name", 32),
            _ => return None,
        };
        let mut action = None;
        ui.push_id("new",|ui|{
            w::dim(p).show(ui,|ui|{
                ui.set_width(ui.available_width());
                ui.edit(eg::TextEdit::singleline(&mut self.name).hint_text(hint).char_limit(max).margin(8).desired_width(f32::INFINITY));
                let name=self.name.trim();
                let mut label="Add";
                let mut valid=!name.is_empty();
                let (event,params)=match page {
                    Invites=>{
                        label="Create invite";
                        valid=true;
                        let limited=!app.access_rights.server()&&cap>0;
                        let max=if limited{cap}else{100_000};
                        self.uses=self.uses.clamp(u32::from(limited),max);
                        ui.horizontal_wrapped(|ui|{
                            ui.label("Max uses");
                            ui.add(eg::DragValue::new(&mut self.uses).range(u32::from(limited)..=max));
                            if self.uses==0{ui.colored_label(p.muted,"Unlimited");}
                            ui.label("Expires");
                            let times=[(1,"1 hour"),(6,"6 hours"),(24,"1 day"),(168,"7 days"),(720,"30 days"),(0,"Never")];
                            eg::ComboBox::from_id_salt("expiry").selected_text(times.iter().find(|t|t.0==self.expires).map_or("",|t|t.1)).show_ui(ui,|ui|{
                                for (hours,text) in times{w::hand(ui.selectable_value(&mut self.expires,hours,text));}
                            });
                        });
                        if !limited&&self.uses>0{ui.label(R::new("Set uses to zero for an unlimited link.").size(12.).color(p.muted));}
                        self.selected.retain(|&id|app.channels.iter().any(|c|c["id"]==id && !flag(c,"is_dm")&&!flag(c,"is_private")));
                        let caption=if self.selected.is_empty(){"All public channels".into()}else{format!("{} channels selected",self.selected.len())};
                        ui.collapsing(caption,|ui|{
                            for ch in app.channels.iter().filter(|c|!flag(c,"is_dm")&&!flag(c,"is_private")){
                                if let Some(id)=ch["id"].as_i64().filter(|&i|i>0){
                                    let mut selected=self.selected.contains(&id);
                                    if w::hand(ui.checkbox(&mut selected,crate::title(ch))).changed(){
                                        if selected{self.selected.push(id);}else{self.selected.retain(|&x|x!=id);}
                                    }
                                }
                            }
                        });
                        ("create-invite-code",json!({"label":name,"maxUses":self.uses,"expiresInHours":self.expires,"channels":self.selected}))
                    }
                    Allowlist=>{
                        valid=(3..=20).contains(&name.len())&&name.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_');
                        ("whitelist-add",json!({"username":name}))
                    }
                    Automatic=>{
                        ui.horizontal_wrapped(|ui|{
                            w::hand(ui.selectable_value(&mut self.deny,false,"Allow"));
                            w::hand(ui.selectable_value(&mut self.deny,true,"Block"));
                            ui.label(R::new("Includes subdomains").color(p.muted).size(12.));
                        });
                        valid=name.contains('.') && name.bytes().all(|b| b.is_ascii_alphanumeric()||matches!(b,b'-'|b'.'));
                        ("add-automod-domain",json!({"domain":name,"mode":if self.deny{"deny"}else{"allow"},"includeSubdomains":true}))
                    }
                    Tags=>("admin-create-tag",json!({"name":name})),
                    Badges=>{
                        let choices=data["builtinIcons"].as_array().into_iter().flatten().filter_map(Value::as_str)
                            .filter(|&name| !data["badges"].as_array().into_iter().flatten().any(|b|b["iconType"]=="builtin"&&b["icon"]==name)).collect::<Vec<_>>();
                        if self.extra.is_empty(){self.extra=choices.first().copied().unwrap_or("").to_owned();}
                        valid&=choices.contains(&self.extra.as_str());
                        ui.horizontal_wrapped(|ui|{
                            ui.label("Manual badge");
                            eg::ComboBox::from_id_salt("icon").selected_text(if self.extra.is_empty(){"No unused icons"}else{&self.extra}).show_ui(ui,|ui|{
                                for &v in &choices{w::hand(ui.selectable_value(&mut self.extra,v.to_owned(),v));}
                            });
                        });
                        ("create-badge",json!({"name":name,"iconType":"builtin","icon":self.extra,"kind":"manual","enabled":true}))
                    }
                    _=>return,
                };
                if ui.add_enabled_ui(valid,|ui|w::labeled(ui,p,i::PLUS,label,true,145.,33.)).inner.clicked(){
                    let item=Action::new(event,params);
                    action=Some(if page==Automatic{item.ask(format!("Apply this domain rule to {name} and its subdomains?"))}else{item});
                }
            });
        });
        action
    }
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
        data: &Value,
        page: Section,
        row: &Value,
        text: (&str, &str),
    ) -> Option<Action> {
        let (title, sub) = text;
        let id = row["id"].as_i64().unwrap_or_default();
        let a = &app.access_rights;
        let mut action = None;
        ui.separator();
        if page == Members {
            return member_row(ui, p, app, &data["callerPerms"], row, title, sub);
        }
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - 180.).max(140.));
                ui.label(bold(preview(title, 58), 14.));
                if !sub.is_empty() {
                    ui.label(R::new(preview(sub, 124)).size(12.).color(p.secondary));
                }
            });
            let remove = |ui: &mut eg::Ui| {
                w::tool_at(ui, p, i::TRASH_2, "Remove", false, 30., 16., p.danger).clicked()
            };
            match page {
                Invites if id > 0 => {
                    let enabled = flag(row, "enabled");
                    let code = s(row, "code");
                    let expired = flag(row, "is_expired")
                        || row["max_uses"].as_u64().is_some_and(|max| {
                            max > 0 && row["use_count"].as_u64().unwrap_or_default() >= max
                        });
                    if !expired {
                        if enabled
                            && !code.is_empty()
                            && code
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                            && w::tool(ui, p, i::COPY, "Copy invite link", false).clicked()
                        {
                            ui.ctx().copy_text(format!(
                                "{}/?invite={code}",
                                app.host.trim_end_matches('/')
                            ));
                        }
                        if w::hand(ui.button(if enabled { "Pause" } else { "Resume" })).clicked() {
                            action = Some(Action::new(
                                "update-invite-code",
                                json!({"id":id,"enabled":!enabled}),
                            ));
                        }
                    }
                    if remove(ui) {
                        action = Some(Action::new("delete-invite-code", json!({"id":id})).ask(
                            format!(
                                "Revoke the invite “{title}”? Existing copies will stop working."
                            ),
                        ));
                    }
                }
                Allowlist => {
                    if remove(ui) {
                        action = Some(
                            Action::new("whitelist-remove", json!({"username":s(row,"username")}))
                                .ask(format!("Remove {title} from the registration list?")),
                        );
                    }
                }
                Automatic => {
                    if remove(ui) {
                        action = Some(
                            Action::new("remove-automod-domain", json!({"domain":s(row,"domain")}))
                                .ask(format!("Remove the rule for {title}?")),
                        );
                    }
                }
                Tags if id > 0 => {
                    if w::tool(ui, p, i::SHIELD_CHECK, "Who can use this tag?", false).clicked() {
                        self.tag = Some((
                            id,
                            row["role_id"].as_i64().or_else(|| row["roleId"].as_i64()),
                        ));
                    }
                    if remove(ui) {
                        action = Some(
                            Action::new("admin-delete-tag", json!({"tagId":id}))
                                .ask(format!("Remove the tag “{title}” from everyone’s files?")),
                        );
                    }
                }
                Badges if id > 0 => {
                    let allowed = a.owner
                        || row["roleId"].is_null()
                        || data["roles"].as_array().is_some_and(|roles| {
                            roles.iter().any(|r| {
                                r["id"] == row["roleId"]
                                    && r["level"].as_i64().unwrap_or(100) < a.level
                            })
                        });
                    if !allowed {
                        return;
                    }
                    let enabled = flag(row, "enabled");
                    if w::hand(ui.button(if enabled { "Disable" } else { "Enable" })).clicked() {
                        action = Some(Action::new(
                            "update-badge",
                            json!({"badgeId":id,"enabled":!enabled}),
                        ));
                    }
                    if remove(ui) {
                        action = Some(
                            Action::new("delete-badge", json!({"badgeId":id}))
                                .ask(format!("Remove the badge “{title}” from everyone?")),
                        );
                    }
                }
                _ => {}
            }
        });
        if let Some((_, choice)) = self
            .tag
            .as_mut()
            .filter(|(target, _)| page == Tags && *target == id)
        {
            let roles = data["roles"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                let caption = roles
                    .iter()
                    .find(|r| r["id"].as_i64() == *choice)
                    .map_or("Anyone", |r| s(r, "name"));
                eg::ComboBox::from_id_salt("tag-role")
                    .selected_text(caption)
                    .show_ui(ui, |ui| {
                        w::hand(ui.selectable_value(choice, None, "Anyone"));
                        for role in roles {
                            w::hand(ui.selectable_value(
                                choice,
                                role["id"].as_i64(),
                                s(role, "name"),
                            ));
                        }
                    });
                if w::hand(ui.button("Apply")).clicked() {
                    action = Some(
                        Action::new("admin-set-tag-role", json!({"tagId":id,"roleId":choice}))
                            .ask(format!("Change who can use “{title}”?")),
                    );
                }
            });
        }
        action
    }
}
fn member_row(
    ui: &mut eg::Ui,
    p: Palette,
    app: &App,
    perms: &Value,
    row: &Value,
    title: &str,
    sub: &str,
) -> Option<Action> {
    let id = row["id"].as_i64()?;
    let a = &app.access_rights;
    let rank = row["roles"]
        .as_array()
        .map(|roles| {
            roles
                .iter()
                .map(|r| r["level"].as_i64().unwrap_or(100))
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(100);
    let banned = flag(row, "banned");
    let kick = !banned
        && flag(perms, "canKick")
        && a.has("kick_user")
        && !flag(&app.active, "is_dm")
        && app.active["id"].is_i64()
        && row["channelList"]
            .as_array()
            .is_some_and(|l| l.iter().any(|c| c["id"] == app.active["id"]));
    let ban = flag(perms, "canBan") && a.has("ban_user");
    let menu = ui.make_persistent_id(("member-actions", id));
    let mut action = None;
    ui.horizontal(|ui| {
        let (avatar, _) = ui.allocate_exact_size(eg::Vec2::splat(35.), eg::Sense::hover());
        app.avatar_at(ui, p, row, avatar, p.card, true);
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 48.).max(105.));
            ui.spacing_mut().item_spacing.y = 2.;
            ui.add(eg::Label::new(bold(title, 14.)).truncate())
                .on_hover_text(title);
            ui.add(eg::Label::new(R::new(sub).size(13.).color(p.secondary)).truncate())
                .on_hover_text(sub);
        });
        if (!ban && !kick) || !a.target(id, flag(row, "isAdmin"), rank) {
            return;
        }
        let more = w::tool(
            ui,
            p,
            i::ELLIPSIS,
            "Member actions",
            eg::Popup::is_id_open(ui.ctx(), menu),
        );
        if more.clicked() {
            eg::Popup::toggle_id(ui.ctx(), menu);
        }
        let side = if more.rect.bottom() + 104. > ui.ctx().content_rect().bottom() {
            eg::RectAlign::TOP_START
        } else {
            eg::RectAlign::BOTTOM_START
        };
        eg::Popup::from_response(&more)
            .id(menu)
            .open_memory(None)
            .align(side)
            .layout(eg::Layout::top_down_justified(eg::Align::Min))
            .close_behavior(eg::PopupCloseBehavior::CloseOnClick)
            .show(|ui| {
                ui.set_width(202.);
                if kick
                    && w::hand(ui.button(format!("Remove from {}", crate::title(&app.active))))
                        .clicked()
                {
                    action = Some(Action::new("kick-user", json!({"userId":id})).ask(format!(
                        "Remove {title} from {}?",
                        crate::title(&app.active)
                    )));
                }
                if ban {
                    let verb = if banned { "Unban" } else { "Ban" };
                    if w::hand(ui.button(R::new(format!("{verb} on this server")).color(p.danger)))
                        .clicked()
                    {
                        action = Some(
                            Action::new(
                                if banned { "unban-user" } else { "ban-user" },
                                json!({"userId":id}),
                            )
                            .ask(format!("{verb} {title} on this server?")),
                        );
                    }
                }
            });
    });
    action
}

fn describe(page: Section, row: &Value) -> (String, String) {
    let name = s(row, "name").to_string();
    match page {
        Invites => {
            let max = row["max_uses"].as_u64().unwrap_or_default();
            let used = row["use_count"].as_u64().unwrap_or_default();
            let status = if flag(row, "is_expired") {
                "Expired"
            } else if max > 0 && used >= max {
                "Used up"
            } else if flag(row, "enabled") {
                "Active"
            } else {
                "Paused"
            };
            let count = if max > 0 {
                format!("{used} / {max} uses")
            } else {
                format!("{used} uses")
            };
            let code = s(row, "code");
            let label = s(row, "label");
            (
                if label.is_empty() {
                    code.into()
                } else {
                    format!("{label}  ·  {code}")
                },
                format!("{status}  ·  {count}"),
            )
        }
        Automatic => (
            s(row, "domain").into(),
            format!(
                "{}{}",
                if row["mode"] == "deny" {
                    "Blocked"
                } else {
                    "Allowed"
                },
                if flag(row, "include_subdomains") {
                    "  ·  Includes subdomains"
                } else {
                    ""
                }
            ),
        ),
        Allowlist => (s(row, "username").into(), String::new()),
        Members => {
            let role = row["roles"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| s(r, "name"))
                .take(4)
                .collect::<Vec<_>>()
                .join(", ");
            let state = if flag(row, "banned") {
                "Banned"
            } else if !flag(row, "online") {
                "Offline"
            } else {
                match s(row, "status") {
                    "invisible" => "Invisible",
                    "away" | "idle" => "Away",
                    "dnd" => "Do not disturb",
                    _ => "Online",
                }
            };
            let login = s(row, "username");
            let display = display(row);
            let name = if login == display || login.is_empty() {
                display.to_owned()
            } else {
                format!("{display}   @{login}")
            };
            let role = if flag(row, "isAdmin") { "Admin" } else { &role };
            (
                name,
                if role.is_empty() {
                    state.into()
                } else {
                    format!("{state}  ·  {role}")
                },
            )
        }
        Badges => (
            name,
            format!(
                "{}  ·  {} holders",
                s(row, "kind").replace('_', " "),
                row["holders"].as_u64().unwrap_or_default()
            ),
        ),
        Tags => (name, s(row, "role_name").into()),
        Audit => (
            s(row, "action").replace('_', " "),
            [
                s(row, "actor_username"),
                s(row, "target_name"),
                s(row, "created_at"),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  "),
        ),
        _ => (name, String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn delegate() -> Access {
        Access::from_session(
            &json!({"id":9,"globalPermissions":["invite_users","manage_webhooks","view_audit_log"]}),
        )
    }
    #[test]
    fn enforce_invite_ownership_before_caching() {
        let mut t = Tools {
            page: Some(Invites),
            ..Default::default()
        };
        t.packet(
            &delegate(),
            "invite-codes-list",
            &json!([{"id":42,"created_by":1},{"id":3,"created_by":9}]),
        );
        assert_eq!(t.data, json!({"invites":[{"id":3,"created_by":9}]}));
    }
    #[test]
    fn late_and_revoked_replies_cannot_populate_another_page() {
        let mut t = Tools {
            page: Some(Audit),
            pending: Some(Pending {
                id: Some(5),
                at: Instant::now(),
                change: false,
            }),
            ..Default::default()
        };
        let reply = json!({"rows":[{"action":"demo","details":"redacted"}]});
        t.response(&Access::default(), 5, reply.clone());
        t.response(&delegate(), 4, reply.clone());
        assert!(t.data.is_null());
        t.response(&delegate(), 5, reply);
        assert_eq!(t.data, json!({"rows":[{"action":"demo"}]}));
        let op = Action::new("ban-user", json!({"userId":10}));
        assert!(!op.allowed(&delegate(), Members, &Value::Null));
        assert!(!op.allowed(&delegate(), Invites, &Value::Null));
    }
}

#[cfg(test)]
mod loopback_tests {
    use super::*;
    use crate::loopback::{desktop_fixture, reserve_sockets, until};

    fn run(app: &mut App, page: Section, action: Option<Action>) {
        let mut tools = Tools {
            page: Some(page),
            ..Default::default()
        };
        tools.issue(app, page, action);
        assert!(tools.pending.is_some(), "request refused for {page:?}");
        app.admin.tools = tools;
        until(app, page.info().0, |a| a.admin.tools.pending.is_none());
        let result = &app.admin.tools;
        assert!(result.error.is_empty(), "{page:?} {}", result.error);
    }
    fn change(app: &mut App, page: Section, event: &'static str, body: Value) {
        run(app, page, Some(Action::new(event, body)));
    }
    #[test]
    #[ignore = "creates a temporary role and invite on a disposable loopback server with an admin and a member"]
    fn alpha5_live_permissions_and_admin_lists() {
        assert_eq!(std::env::var("HAVEN_TEST_ADMIN").as_deref(), Ok("1"));
        reserve_sockets(2);
        let mut admin = desktop_fixture("HAVEN_TEST_LOGIN");
        let mut member = desktop_fixture("HAVEN_TEST_SECOND");
        until(&mut admin, "admin sign-in", |a| {
            a.can_admin() && a.access_rights.owner
        });
        until(&mut member, "member sign-in", |a| {
            a.connected && a.access_rights.id > 0
        });
        assert!(!member.can_admin());
        for &page in Section::ALL {
            if let Some(list) = api(page) {
                run(&mut admin, page, None);
                assert!(admin.admin.tools.data[list.key].is_array(), "{page:?}");
            }
        }
        let label = format!("Native fixture {}", std::process::id());
        change(
            &mut admin,
            Roles,
            "create-role",
            json!({"name":label,"level":15,"permissions":["invite_users"],"scope":"server"}),
        );
        run(&mut admin, Roles, None);
        let role = admin.admin.tools.data["roles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == label)
            .unwrap();
        let role_id = role["id"].as_i64().unwrap();
        let grant = json!({"userId":member.access_rights.id,"roleId":role_id});
        change(&mut admin, Roles, "assign-role", grant.clone());
        until(&mut member, "new invite permission", |a| a.can_admin());
        assert_eq!(
            Section::ALL
                .iter()
                .copied()
                .filter(|s| member.access_rights.permits(*s))
                .collect::<Vec<_>>(),
            vec![Invites]
        );
        change(
            &mut member,
            Invites,
            "create-invite-code",
            json!({"label":label,"maxUses":1,"expiresInHours":1,"channels":[]}),
        );
        let links = member.admin.tools.data["invites"].as_array().unwrap();
        assert!(links
            .iter()
            .all(|r| r["created_by"] == member.access_rights.id));
        let link = links.iter().find(|r| r["label"] == label).unwrap();
        let link_id = link["id"].as_i64().unwrap();
        change(
            &mut member,
            Invites,
            "delete-invite-code",
            json!({"id":link_id}),
        );
        assert!(member.admin.tools.data["invites"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["id"] != link_id));
        change(&mut admin, Roles, "revoke-role", grant);
        until(&mut member, "revoked permissions", |a| !a.can_admin());
        assert!(member.admin.tools.page.is_none() && member.admin.tools.data.is_null());
        change(&mut admin, Roles, "delete-role", json!({"roleId":role_id}));
        run(&mut admin, Roles, None);
        assert!(admin.admin.tools.data["roles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["id"] != role_id));
    }
}

#[cfg(test)]
mod member_permissions_tests {
    use super::*;
    use crate::widgets::dialog::harness::Dialog;
    fn draw(app: &mut App, ctx: &eg::Context, p: Palette) {
        eg::Window::new("Roles")
            .default_width(354.)
            .max_height(320.)
            .show(ctx, |ui| {
                eg::ScrollArea::vertical().show(ui, |ui| app.admin_page(ui, p, Roles, ""));
            });
    }
    #[test]
    fn member_grant_is_reviewed_once_at_both_dialog_sizes() {
        for size in [eg::vec2(520., 480.), eg::vec2(1180., 760.)] {
            let (tx, mut rx) = crate::protocol::commands();
            let mut app = App {
                connected: true,
                tx: Some(tx),
                ..Default::default()
            };
            app.packet("session-info", &json!({"id":42,"isAdmin":true}));
            app.admin.tools.page = Some(Roles);
            app.admin.tools.data = json!({"users":[{"id":7,"isAdmin":false,"username":"River","roleIds":[],"permissions":[],"exceptions":{}}],"roles":[]});
            crate::protocol::drain(&mut rx).for_each(drop);
            let mut ui = Dialog::new(app, size, draw);
            ui.click("Member permissions");
            ui.click("@River");
            ui.click("View history");
            assert!(rx.try_recv().is_err());
            ui.click("Confirm");
            let (name, body) = rx.try_recv().unwrap();
            assert_eq!(name, "__request");
            assert_eq!(body[1], "set-user-server-perm");
            assert_eq!(
                body[2],
                json!({"userId":7,"permission":"view_history","allowed":true})
            );
            assert!(rx.try_recv().is_err());
        }
    }
    #[test]
    #[ignore = "requires a disposable owner and a member with no server permission exceptions"]
    fn permission_exception_round_trip() {
        use crate::loopback::{desktop_fixture, reserve_sockets, until};
        assert_eq!(std::env::var("HAVEN_TEST_ADMIN").as_deref(), Ok("1"));
        assert_eq!(std::env::var("HAVEN_TEST_FEATURES").as_deref(), Ok("1"));
        reserve_sockets(2);
        let mut owner = desktop_fixture("HAVEN_TEST_LOGIN");
        let mut member = desktop_fixture("HAVEN_TEST_SECOND");
        until(&mut owner, "owner", |a| {
            a.can_admin() && a.access_rights.owner
        });
        until(&mut member, "member", |a| {
            a.connected && a.access_rights.id > 0
        });
        let target = member.access_rights.id;
        let fetch = |app: &mut App, action: Option<Action>| {
            let mut tools = std::mem::take(&mut app.admin.tools);
            tools.page = Some(Roles);
            tools.issue(app, Roles, action);
            assert!(tools.pending.is_some());
            app.admin.tools = tools;
            until(app, "permission update", |a| {
                a.admin.tools.pending.is_none()
            });
            assert!(app.admin.tools.error.is_empty());
        };
        let person = |a: &App| {
            a.admin.tools.data["users"]
                .as_array()
                .unwrap()
                .iter()
                .find(|u| u["id"] == target)
                .unwrap()
                .clone()
        };
        fetch(&mut owner, None);
        let before = person(&owner);
        assert_eq!(before["exceptions"], json!({}));
        let grant = !before["permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("use_voice"));
        fetch(
            &mut owner,
            Some(Action::new(
                "set-user-server-perm",
                json!({"userId":target,"permission":"use_voice","allowed":grant}),
            )),
        );
        fetch(&mut owner, None);
        let after = person(&owner);
        assert_eq!(after["exceptions"], json!({"use_voice":grant}));
        assert_eq!(
            after["permissions"]
                .as_array()
                .unwrap()
                .contains(&json!("use_voice")),
            grant
        );
        fetch(
            &mut owner,
            Some(Action::new(
                "reset-user-server-perms",
                json!({"userId":target}),
            )),
        );
        fetch(&mut owner, None);
        let reset = person(&owner);
        assert_eq!(reset["exceptions"], json!({}));
        assert_eq!(reset["permissions"], before["permissions"]);
    }
}
