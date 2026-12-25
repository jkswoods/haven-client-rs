use super::*;
use crate::time_ui::local;
impl Cases {
    pub(in crate::admin::operations) fn ui(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        app: &App,
    ) -> Option<Request> {
        let a = &app.access_rights;
        if app.sharing_display() {
            self.changes = None;
            self.review = None;
            self.history = None;
            self.appeal = None;
            w::dialog::hint(
                ui,
                p,
                "Stop sharing your screen to open moderation records.",
            );
            return None;
        }
        if let Some(review) = &self.review {
            ui.label(bold(&review.title, 16.));
            ui.label(&review.detail);
            let available = self.review(app, review.action).as_ref() == Some(review);
            if !available {
                ui.colored_label(p.danger, "The record or your access changed.");
            }
            return ui
                .horizontal_wrapped(|ui| {
                    if click(ui, "Back", true) {
                        self.review = None;
                    }
                    if click(ui, "Confirm", available) {
                        return self.confirm(app);
                    }
                    None
                })
                .inner;
        }
        ui.horizontal_wrapped(|ui| {
            w::dialog::tab(ui, p, &mut self.page, Page::History, "Member history");
            if a.has("ban_user") {
                w::dialog::tab(ui, p, &mut self.page, Page::Appeals, "Ban appeals");
            }
            if a.has("view_audit_log") {
                w::dialog::tab(ui, p, &mut self.page, Page::Retained, "Message log");
            }
        });
        ui.add_space(6.);
        match self.page {
            Page::History => self.history_ui(ui, p, app),
            Page::Appeals if a.has("ban_user") => self.appeals(ui, p, app),
            Page::Retained if a.has("view_audit_log") => self.log_ui(ui, p, app),
            _ => None,
        }
    }
    fn history_ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) -> Option<Request> {
        let a = &app.access_rights;
        let all = a.permits(Section::Members);
        if self.selected == 0 || self.active().is_none() {
            if all {
                if click(
                    ui,
                    if self.members.is_empty() {
                        "Load members"
                    } else {
                        "Refresh members"
                    },
                    true,
                ) {
                    return Some(Request::new("get-all-members", json!({})));
                }
            } else {
                w::dialog::hint(ui, p, "Choose a member visible in the current channel.");
                self.members = app
                    .people
                    .iter()
                    .filter_map(Member::read)
                    .filter(|m| m.id != a.id)
                    .take(1000)
                    .collect();
            }
            if self.members.is_empty() {
                return None;
            }
            w::dialog::search(
                ui,
                p,
                &mut self.search,
                ui.available_width() - 18.,
                "Find a member",
            );
            let q = self.search.trim().to_lowercase();
            let mut pick = None;
            for m in self
                .members
                .iter()
                .filter(|m| q.is_empty() || m.label.to_lowercase().contains(&q))
                .take(80)
            {
                if w::hand(ui.selectable_label(false, &m.label)).clicked() {
                    pick = Some(m.id);
                }
            }
            self.selected = pick?;
            self.points = 1;
            self.history = None;
            return Some(Request::new(
                "get-mod-history",
                json!({"userId":self.selected}),
            ));
        }
        ui.label(bold(&self.active()?.label, 16.));
        let mut reload = false;
        ui.horizontal_wrapped(|ui| {
            if click(ui, "Change member", self.note.is_empty()) {
                self.selected = 0;
                self.history = None;
                self.public = false;
            }
            reload = click(ui, "Load history", self.selected > 0);
        });
        if reload {
            return Some(Request::new(
                "get-mod-history",
                json!({"userId":self.selected}),
            ));
        }
        let h = self
            .history
            .as_ref()
            .filter(|h| h.member == self.selected)?;
        ui.label(format!(
            "{} active warning points in the last {} days",
            h.points, h.days
        ));
        let can_act = self.can_act(a);
        let mut action = None;
        if can_act && h.add && may_add(a) {
            w::dialog::group(ui, p, |ui| {
                ui.horizontal_wrapped(|ui| {
                    w::dialog::tab(ui, p, &mut self.public, false, "Staff note");
                    w::dialog::tab(ui, p, &mut self.public, true, "Warning");
                });
                if self.public {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Warning points");
                        ui.add(eg::DragValue::new(&mut self.points).range(0..=10));
                    });
                }
                ui.edit(
                    eg::TextEdit::multiline(&mut self.note)
                        .hint_text(if self.public {
                            "Reason the member will see"
                        } else {
                            "Private to server staff"
                        })
                        .desired_rows(3)
                        .char_limit(500)
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal_wrapped(|ui| {
                    if click(
                        ui,
                        if self.public {
                            "Review warning"
                        } else {
                            "Review note"
                        },
                        !self.note.trim().is_empty() && self.note.encode_utf16().count() <= 500,
                    ) {
                        action = Some(Action::Add);
                    }
                    if click(ui, "Clear", !self.note.is_empty()) {
                        self.note.clear();
                    }
                });
            });
        }
        if h.records.is_empty() {
            ui.label("No records for this member.");
        }
        for row in &h.records {
            let Some(id) = row["id"].as_i64().filter(|n| *n > 0) else {
                continue;
            };
            let revoked = flag(row, "revoked");
            ui.push_id(id, |ui| {
                ui.separator();
                ui.label(bold(
                    format!(
                        "{}  ·  {}",
                        preview(s(row, "type"), 34),
                        local(s(row, "createdAt"))
                    ),
                    14.,
                ));
                ui.label(preview(s(row, "reason"), 500));
                ui.label(
                    R::new(format!(
                        "#{}  ·  {}  ·  {} points",
                        id,
                        preview(s(row, "actor"), 52),
                        row["severity"].as_i64().unwrap_or_default()
                    ))
                    .small()
                    .color(p.secondary),
                );
                if revoked {
                    ui.label(format!("Revoked by {}", s(row, "revokedBy")));
                } else if can_act
                    && h.revoke
                    && a.has("ban_user")
                    && click(ui, "Revoke record…", true)
                {
                    action = Some(Action::Revoke(id));
                }
            });
        }
        if let Some(action) = action {
            self.review = self.review(app, action);
        }
        None
    }
    fn appeals(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) -> Option<Request> {
        if click(ui, "Load appeals", true) {
            return Some(Request::broadcast("get-bans", json!({})));
        }
        let rows = self.appeal.as_ref()?;
        if rows.is_empty() {
            ui.label("No pending appeals.");
        }
        let mut action = None;
        for row in rows {
            ui.push_id(row.id, |ui| {
                w::dialog::group(ui, p, |ui| {
                    ui.label(bold(format!("{}  ·  {}", row.name, local(&row.when)), 15.));
                    ui.label(R::new(format!("Ban reason · {}", row.why)).color(p.secondary));
                    ui.label(&row.appeal);
                    ui.horizontal_wrapped(|ui| {
                        if click(ui, "Lift ban…", row.id != app.access_rights.id) {
                            action = Some(Action::Resolve(row.id, true));
                        }
                        if click(ui, "Dismiss appeal…", row.id != app.access_rights.id) {
                            action = Some(Action::Resolve(row.id, false));
                        }
                    });
                })
            });
        }
        if let Some(action) = action {
            self.review = self.review(app, action);
        }
        None
    }
    fn log_ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) -> Option<Request> {
        const KINDS: [&str; 3] = ["all", "deleted", "edited"];
        ui.horizontal_wrapped(|ui| {
            for (i, name) in ["All entries", "Deleted", "Edited"].iter().enumerate() {
                if w::dialog::tab(ui, p, &mut self.kind, i, name) {
                    self.changes = None;
                    self.older = None;
                }
            }
        });
        w::dialog::hint(ui,p,"Only retained entries in accessible channels appear here. Attachments stay closed. Long versions are shortened.");
        if click(ui, "Load latest", true) {
            return Some(Request::new(
                "get-message-logs",
                json!({"kind":KINDS[self.kind]}),
            ));
        }
        let rows = self.changes.as_mut()?;
        rows.retain(|r| room(app, r.channel).is_some());
        if rows.is_empty() {
            ui.label("No matching retained entries.");
        }
        let mut action = None;
        for entry in rows {
            let Some(ch) = room(app, entry.channel) else {
                continue;
            };
            ui.push_id(entry.id, |ui| {
                let title = format!(
                    "{}  ·  {} in #{}  ·  {}",
                    if entry.deleted { "Deleted" } else { "Edited" },
                    entry.author,
                    preview(s(ch, "name"), 42),
                    local(&entry.sent)
                );
                ui.collapsing(title, |ui| {
                    ui.label(if entry.deleted {
                        "At deletion"
                    } else {
                        "Current version"
                    });
                    ui.label(&entry.current);
                    for (when, content) in &entry.versions {
                        ui.separator();
                        ui.label(R::new(format!("Replaced {}", local(when))).color(p.secondary));
                        ui.label(content);
                    }
                    if entry.kept {
                        ui.label("Preserved");
                    }
                    if (!entry.kept || app.access_rights.owner)
                        && click(
                            ui,
                            if entry.kept {
                                "Release…"
                            } else {
                                "Preserve…"
                            },
                            true,
                        )
                    {
                        action = Some(Action::Keep(entry.id, !entry.kept));
                    }
                });
            });
        }
        if let Some(action) = action {
            self.review = self.review(app, action);
        }
        if let Some(before) = &self.older {
            if click(ui, "Older entries", true) {
                return Some(Request::new(
                    "get-message-logs",
                    json!({"kind":KINDS[self.kind],"before":before}),
                ));
            }
        }
        None
    }
}
