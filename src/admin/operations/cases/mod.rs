//! Moderation. Keep only the fields the current view needs. Previous
//! message text is plain text, never parsed for media, plugins or previews.
use super::*;
#[cfg(test)]
mod tests;
mod ui;

#[derive(Default, PartialEq, Clone, Copy)]
enum Page {
    #[default]
    History,
    Appeals,
    Retained,
}
#[derive(Default)]
pub(super) struct Cases {
    page: Page,
    search: String,
    members: Vec<Member>,
    selected: i64,
    history: Option<History>,
    note: String,
    public: bool,
    points: u8,
    appeal: Option<Vec<Appeal>>,
    review: Option<Review>,
    changes: Option<Vec<Log>>,
    kind: usize,
    older: Option<Value>,
    submitted: Option<i64>,
}
#[derive(PartialEq, Debug)]
struct Review {
    action: Action,
    title: String,
    detail: String,
    request: Request,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Action {
    Add,
    Revoke(i64),
    Resolve(i64, bool),
    Keep(i64, bool),
}
struct Member {
    id: i64,
    label: String,
    admin: bool,
    level: i64,
}
struct History {
    member: i64,
    records: Vec<Value>,
    points: u64,
    days: u64,
    add: bool,
    revoke: bool,
}
struct Appeal {
    id: i64,
    name: String,
    why: String,
    appeal: String,
    when: String,
}
struct Log {
    id: i64,
    channel: i64,
    author: String,
    sent: String,
    current: String,
    versions: Vec<(String, String)>,
    deleted: bool,
    kept: bool,
}
impl Member {
    fn read(row: &Value) -> Option<Self> {
        let id = row["id"].as_i64().filter(|id| *id > 0)?;
        let mut level = row["roles"]
            .as_array()
            .map(|roles| {
                roles
                    .iter()
                    .map(|r| r["level"].as_i64().unwrap_or(100))
                    .max()
                    .unwrap_or_default()
            })
            .unwrap_or(100);
        level = level.max(row["effectiveLevel"].as_i64().unwrap_or_default());
        Some(Self {
            id,
            label: format!(
                "{} (@{}) · {id}",
                preview(display(row), 42),
                preview(s(row, "username"), 38)
            ),
            admin: flag(row, "isAdmin") || flag(row, "is_admin"),
            level,
        })
    }
}
impl Log {
    fn read(row: &Value) -> Option<Self> {
        let deleted = row["deleted"].is_object();
        let by = &row["author"];
        let name = by["display"].as_str().unwrap_or_else(|| s(by, "username"));
        Some(Self {
            id: row["id"].as_i64().filter(|n| *n > 0)?,
            channel: row["channel"]["id"].as_i64().filter(|n| *n > 0)?,
            author: preview(name, 64),
            sent: preview(s(row, "sentAt"), 40),
            current: preview(
                if deleted {
                    s(&row["deleted"], "content")
                } else {
                    s(row, "current")
                },
                4000,
            ),
            versions: field(row, "versions")
                .iter()
                .rev()
                .take(20)
                .map(|v| {
                    (
                        preview(s(v, "replacedAt"), 40),
                        preview(s(v, "content"), 2000),
                    )
                })
                .collect(),
            deleted,
            kept: row["preserved"].is_object(),
        })
    }
}
fn may_add(a: &Access) -> bool {
    ["mute_user", "kick_user", "ban_user"]
        .iter()
        .any(|key| a.has(key))
}
impl Cases {
    pub fn dirty(&self) -> bool {
        self.review.is_some() || !self.note.is_empty()
    }
    fn active(&self) -> Option<&Member> {
        self.members.iter().find(|m| m.id == self.selected)
    }
    fn can_act(&self, a: &Access) -> bool {
        self.active()
            .is_some_and(|m| a.target(m.id, m.admin, m.level))
            && self
                .history
                .as_ref()
                .is_some_and(|h| h.member == self.selected)
    }
    fn review(&self, app: &App, action: Action) -> Option<Review> {
        let a = &app.access_rights;
        if !app.can_admin()
            || app.prefs.streamer
            || app.sharing_display()
            || !a.permits(Section::Cases)
        {
            return None;
        }
        let (title, detail, request) = match action {
            Action::Add
                if self.page == Page::History
                    && self.can_act(a)
                    && may_add(a)
                    && self.history.as_ref()?.add =>
            {
                let reason = self.note.trim();
                if reason.is_empty() || reason.encode_utf16().count() > 500 || self.points > 10 {
                    return None;
                }
                let name = &self.active()?.label;
                if self.public {
                    (
                        format!("Warn {name} and add {} points?", self.points),
                        format!("Haven will show the member this message.\n\n{reason}"),
                        Request::new(
                            "warn-user",
                            json!({"userId":self.selected,"reason":reason,"severity":self.points}),
                        ),
                    )
                } else {
                    (
                        format!("Add a staff note about {name}?"),
                        format!(
                            "Only staff with access to the record can read this note.\n\n{reason}"
                        ),
                        Request::new(
                            "add-mod-note",
                            json!({"userId":self.selected,"text":reason}),
                        ),
                    )
                }
            }
            Action::Revoke(id)
                if self.page == Page::History
                    && self.can_act(a)
                    && a.has("ban_user")
                    && self.history.as_ref()?.revoke =>
            {
                let row = self
                    .history
                    .as_ref()?
                    .records
                    .iter()
                    .find(|r| r["id"] == id && !flag(r, "revoked"))?;
                (format!("Revoke record {id} for {}?",self.active()?.label),format!("{}\n\nThe record stays in history. Any separate ban or timeout remains in place.",preview(s(row,"reason"),500)),Request::new("revoke-mod-case",json!({"id":id})))
            }
            Action::Resolve(id, lift)
                if self.page == Page::Appeals && a.has("ban_user") && id != a.id =>
            {
                let appeal = self.appeal.as_ref()?.iter().find(|r| r.id == id)?;
                let (label, event) = if lift {
                    ("Lift the ban and clear the appeal", "unban-user")
                } else {
                    ("Dismiss the appeal and keep the ban", "dismiss-ban-appeal")
                };
                (
                    format!("{label} for {}?", appeal.name),
                    appeal.appeal.clone(),
                    Request::broadcast(event, json!({"userId":id})),
                )
            }
            Action::Keep(id, on)
                if self.page == Page::Retained && a.has("view_audit_log") && (on || a.owner) =>
            {
                let entry = self
                    .changes
                    .as_ref()?
                    .iter()
                    .find(|e| e.id == id && e.kept != on)?;
                let c = room(app, entry.channel)?;
                let effect = if on {
                    "This entry stays beyond normal retention until the server owner releases it."
                } else {
                    "This entry will be subject to normal server cleanup again."
                };
                (
                    format!(
                        "{} record {id} in #{}?",
                        if on { "Preserve" } else { "Release" },
                        s(c, "name")
                    ),
                    effect.into(),
                    Request::new("set-message-log-preserved", json!({"id":id,"preserved":on})),
                )
            }
            _ => return None,
        };
        Some(Review {
            action,
            title,
            detail,
            request,
        })
    }
    fn confirm(&mut self, app: &App) -> Option<Request> {
        let review = self.review.take()?;
        let action = review.action;
        if self.review(app, action)? != review {
            return None;
        }
        self.submitted = match action {
            Action::Resolve(id, _) => Some(id),
            _ => None,
        };
        Some(review.request)
    }
    pub fn response(&mut self, a: &Access, event: &str, data: &Value) -> Result<String, String> {
        match event {
            "get-all-members" if data["members"].is_array() && a.permits(Section::Members) => {
                self.members = field(data, "members")
                    .iter()
                    .filter_map(Member::read)
                    .filter(|m| m.id != a.id)
                    .take(10000)
                    .collect();
                self.history = None;
            }
            "get-mod-history"
                if a.permits(Section::Cases)
                    && data["ok"] == true
                    && data["cases"].is_array()
                    && self.active().is_some() =>
            {
                self.history = Some(History {
                    member: self.selected,
                    records: field(data, "cases").iter().take(500).cloned().collect(),
                    points: data["points"].as_u64().unwrap_or_default(),
                    days: data["pointsDays"].as_u64().unwrap_or_default(),
                    add: flag(data, "canAdd"),
                    revoke: flag(data, "canRevoke"),
                });
            }
            "add-mod-note" | "warn-user" | "revoke-mod-case" if data["ok"] == true => {
                self.history = None;
                self.note.clear();
                self.public = false;
                return Ok(match event {
                    "warn-user" => "Warning sent.",
                    "add-mod-note" => "Staff note saved.",
                    _ => "Record revoked.",
                }
                .into());
            }
            "get-message-logs" if a.has("view_audit_log") && data["entries"].is_array() => {
                let rows = field(data, "entries");
                self.older = rows
                    .last()
                    .map(|r| &r["cursor"])
                    .filter(|c| flag(data, "hasMore") && c["at"].is_string() && c["id"].is_i64())
                    .cloned();
                self.changes = Some(rows.iter().take(30).filter_map(Log::read).collect());
            }
            "set-message-log-preserved" if a.has("view_audit_log") && data["ok"] == true => {
                self.changes = None;
                self.older = None;
                return Ok("Retention updated. Reload to check the latest entries.".into());
            }
            _ => return Err(UNCONFIRMED.into()),
        }
        Ok(String::new())
    }
    pub fn confirmed(
        &mut self,
        a: &Access,
        sent: &str,
        event: &str,
        data: &Value,
    ) -> Option<String> {
        if !a.has("ban_user") || event != "ban-list" {
            return None;
        }
        let rows = data.as_array()?;
        if sent != "get-bans" {
            let target = self.submitted?;
            let still = rows.iter().find(|r| r["user_id"] == target);
            if sent == "unban-user" && still.is_some()
                || sent == "dismiss-ban-appeal" && still.is_none_or(|r| !s(r, "appeal").is_empty())
            {
                return None;
            }
        }
        self.appeal = Some(
            rows.iter()
                .filter(|r| !s(r, "appeal").is_empty())
                .take(1000)
                .filter_map(|r| {
                    Some(Appeal {
                        id: r["user_id"].as_i64().filter(|id| *id > 0)?,
                        name: preview(s(r, "username"), 55),
                        why: preview(s(r, "reason"), 600),
                        appeal: preview(s(r, "appeal"), 4000),
                        when: preview(s(r, "appeal_at"), 40),
                    })
                })
                .collect(),
        );
        self.submitted = None;
        Some(
            match sent {
                "unban-user" => "Ban lifted.",
                "dismiss-ban-appeal" => "Appeal dismissed. The ban remains in place.",
                _ => "",
            }
            .into(),
        )
    }
}
