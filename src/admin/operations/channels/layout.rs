use super::*;
#[derive(Default)]
pub(super) struct Layout {
    pub(super) selected: BTreeSet<i64>,
    search: String,
    pub(super) moving: bool,
    pub(super) parent: i64,
    pub(super) tagging: bool,
    pub(super) tag: String,
}
fn parent(ch: &Value) -> i64 {
    ch["parent_channel_id"].as_i64().unwrap_or_default()
}
fn manager(app: &App, id: i64) -> bool {
    id == 0 || room(app, id).is_some_and(|p| has(app, p, "manage_sub_channels"))
}
fn destination(app: &App, ch: &Value) -> bool {
    parent(ch) == 0 && visible(app, ch) && has(app, ch, "manage_sub_channels")
}
fn eligible(app: &App, ch: &Value) -> bool {
    valid_channel(ch)
        && (app.access_rights.has("create_channel") || parent(ch) > 0 && manager(app, parent(ch)))
}
impl Layout {
    pub(super) fn dirty(&self) -> bool {
        !self.selected.is_empty() || !self.tag.is_empty()
    }
    pub(super) fn propose(&self, app: &App) -> Option<Proposal> {
        let count = self.selected.len();
        if !(1..=500).contains(&count) || (!self.moving && !self.tagging) {
            return None;
        }
        let tag = self.tag.trim();
        if self.tagging && (tag.encode_utf16().count() > 30 || tag.chars().any(char::is_control)) {
            return None;
        }
        let dest = if self.moving && self.parent != 0 {
            let ch = room(app, self.parent)?;
            if !destination(app, ch) || self.selected.contains(&self.parent) {
                return None;
            }
            Some(ch)
        } else {
            None
        };
        let children: BTreeSet<_> = app.channels.iter().map(parent).collect();
        let mut rows = vec![];
        let mut detail = vec![];
        let mut seen = BTreeSet::new();
        for ch in &app.channels {
            let Some(id) = ch["id"].as_i64().filter(|id| self.selected.contains(id)) else {
                continue;
            };
            if !eligible(app, ch) || !seen.insert(id) {
                return None;
            }
            let old = parent(ch);
            let new = if self.moving { self.parent } else { old };
            let mut change = json!({"code":ch["code"]});
            let mut notes = vec![];
            if old != new {
                if !visible(app, ch)
                    || !manager(app, old)
                    || !manager(app, new)
                    || (old == 0 || new == 0) && !app.access_rights.has("create_channel")
                    || old == 0 && !has(app, ch, "delete_channel")
                    || new != 0 && children.contains(&id)
                {
                    return None;
                }
                let from = if old > 0 {
                    label(room(app, old)?)
                } else {
                    "Top level".into()
                };
                let to = dest.map_or_else(|| "Top level".into(), label);
                change["parentCode"] = dest.map_or(Value::Null, |p| p["code"].clone());
                notes.push(format!("{from} → {to}"));
                if !self.tagging && !s(ch, "category").is_empty() {
                    notes.push(format!("remove tag {}", s(ch, "category")));
                }
            }
            if self.tagging && s(ch, "category") != tag
                || self.tagging && old != new && !tag.is_empty()
            {
                if !app.access_rights.has("create_channel") && (new == 0 || !manager(app, new)) {
                    return None;
                }
                change["category"] = if tag.is_empty() {
                    Value::Null
                } else {
                    json!(tag)
                };
                let before = s(ch, "category");
                notes.push(format!(
                    "tag {} → {}",
                    if before.is_empty() { "none" } else { before },
                    if tag.is_empty() { "none" } else { tag }
                ));
            }
            if !notes.is_empty() {
                rows.push(change);
                detail.push(format!("{}   {}", label(ch), notes.join(" · ")));
            }
        }
        if rows.is_empty() || seen != self.selected {
            return None;
        }
        if self.moving && dest.is_some() {
            detail.push("Managers of the new parent can delete its subchannels.".into());
        }
        let title = format!("Apply {} channel changes together?", rows.len());
        Some(Proposal::new(
            Request::new("apply-channel-layout", json!({"changes":rows})),
            title,
            detail,
        ))
    }
    pub(super) fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold(format!("{} selected", self.selected.len()), 15.));
            if click(ui, "Clear selection", !self.selected.is_empty()) {
                self.selected.clear();
            }
        });
        w::dialog::search(
            ui,
            p,
            &mut self.search,
            ui.available_width() - 20.,
            "Find channels",
        );
        let q = self.search.trim().to_lowercase();
        eg::ScrollArea::vertical()
            .id_salt("layout_rooms")
            .max_height(175.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut found = false;
                for ch in &app.channels {
                    if !eligible(app, ch)
                        || !q.is_empty()
                            && !s(ch, "name").to_lowercase().contains(&q)
                            && !s(ch, "category").to_lowercase().contains(&q)
                    {
                        continue;
                    }
                    found = true;
                    let id = ch["id"].as_i64().unwrap_or_default();
                    let mut tick = self.selected.contains(&id);
                    let txt = format!(
                        "{}{}   {}",
                        if parent(ch) > 0 { "   ↳  " } else { "" },
                        label(ch),
                        preview(s(ch, "category"), 30)
                    );
                    if w::hand(ui.add_enabled(
                        tick || self.selected.len() < 500,
                        eg::Checkbox::new(&mut tick, txt),
                    ))
                    .changed()
                    {
                        if tick {
                            self.selected.insert(id);
                        } else {
                            self.selected.remove(&id);
                        }
                    }
                }
                if !found {
                    ui.label("No matching channels.");
                }
            });
        w::hand(ui.checkbox(&mut self.tagging, "Set a shared tag"));
        if self.tagging {
            input(ui, &mut self.tag, "Tag · leave blank to remove", 30);
        }
        if app.access_rights.has("manage_sub_channels") {
            w::hand(ui.checkbox(&mut self.moving, "Move public channels"));
            if self.moving {
                choices(
                    ui,
                    "target",
                    &mut self.parent,
                    "Top level",
                    app.channels
                        .iter()
                        .filter(|c| {
                            destination(app, c)
                                && !self
                                    .selected
                                    .contains(&c["id"].as_i64().unwrap_or_default())
                        })
                        .map(channel_option),
                );
                ui.label(R::new("Only leaf channels can move under a parent. A move clears its old tag unless you set a new one.").color(p.secondary).small());
            }
        }
        if self.dirty() && (self.moving || self.tagging) && self.propose(app).is_none() {
            ui.label("Choose an allowed destination or a tag that changes the selected channels.");
        }
    }
}
