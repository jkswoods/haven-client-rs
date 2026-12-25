use super::*;
#[derive(Default)]
pub(super) struct Forum {
    drafts: BTreeMap<String, Topic>,
    editor: bool,
    vote: Option<(u64, i64, Instant)>,
    tag: String,
    sort: Sort,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Sort {
    #[default]
    Active,
    New,
    Votes,
}
#[derive(Default)]
struct Topic {
    title: String,
    body: String,
    tags: Vec<String>,
    nsfw: bool,
    posting: Option<Instant>,
    uncertain: bool,
}
impl Forum {
    pub fn leave(&mut self) {
        self.editor = false;
        self.vote = None;
        self.tag.clear();
        self.sort = Sort::default();
    }
    pub fn offline(&mut self) {
        for draft in self.drafts.values_mut() {
            if draft.posting.take().is_some() {
                draft.uncertain = true;
            }
        }
    }
    pub(super) fn rotate_draft(&mut self, old: &str, new: &str) {
        if let Some(mut draft) = self.drafts.remove(old) {
            draft.uncertain |= draft.posting.take().is_some();
            self.drafts.insert(new.into(), draft);
        }
    }
    pub fn prune(&mut self, channels: &[Value]) {
        self.drafts.retain(|code, _| {
            channels
                .iter()
                .any(|ch| ch["code"] == *code && flag(ch, "is_forum") && available(ch))
        });
    }
}
fn tags(ch: &Value) -> Vec<String> {
    let raw = &ch["forum_tags"];
    let list = if let Some(v) = raw.as_str() {
        serde_json::from_str(v).unwrap_or_default()
    } else {
        raw.clone()
    };
    list.as_array()
        .into_iter()
        .flatten()
        .take(100)
        .filter_map(|v| v["name"].as_str().or_else(|| v.as_str()))
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .collect()
}
fn title(m: &Value) -> String {
    let title = s(m, "title");
    if !title.is_empty() {
        return preview(title, 120);
    }
    let text = s(m, "content").lines().next().unwrap_or_default();
    if text.contains("/uploads/") || text.is_empty() {
        "Topic".into()
    } else {
        preview(&crate::rich::excerpt(text), 95)
    }
}
fn body(d: &Topic) -> &str {
    if d.body.trim().is_empty() {
        d.title.trim()
    } else {
        d.body.trim()
    }
}
fn update_votes(m: &mut Value, data: &Value) {
    if !m["votes"].is_object() {
        m["votes"] = json!({})
    }
    for k in ["likes", "dislikes", "mine"] {
        if data[k].is_number() {
            m["votes"][k] = data[k].clone();
        }
    }
}
impl App {
    pub(super) fn forum_event(&mut self, event: &str, data: &Value) {
        if event == "new-message"
            && self.identity["id"].is_number()
            && data["message"]["user_id"] == self.identity["id"]
        {
            let code = s(&self.active, "code");
            let editor = &mut self.discussions.forum;
            let msg = &data["message"];
            if editor.drafts.get(code).is_some_and(|draft| {
                draft.posting.is_some()
                    && s(msg, "content") == body(draft)
                    && (draft.title.trim().is_empty() || s(msg, "title") == draft.title.trim())
            }) {
                editor.drafts.remove(code);
                editor.editor = false;
                self.status = "Topic posted.".into();
            }
            return;
        }
        if event == "forum-read" {
            for m in &mut self.messages {
                set_read(m);
            }
            return;
        }
        if event == "forum-votes-mode" {
            self.active["forum_votes"] = json!(match s(data, "mode") {
                "likes" => 1,
                "both" => 2,
                _ => 0,
            });
            return;
        }
        if !matches!(
            event,
            "topic-muted" | "topic-votes" | "topic-vote-mine" | "topic-updated"
        ) {
            return;
        }
        let Some(id) = data["messageId"]
            .as_i64()
            .or_else(|| data["topicId"].as_i64())
        else {
            return;
        };
        for m in self
            .messages
            .iter_mut()
            .chain(self.discussions.current.iter_mut().map(|r| &mut r.parent))
            .filter(|m| m["id"] == id)
        {
            match event {
                "topic-muted" => {
                    if !m["thread"].is_object() {
                        m["thread"] = json!({})
                    }
                    m["thread"]["muted"] = json!(flag(data, "muted"));
                }
                "topic-votes" => update_votes(m, data),
                "topic-vote-mine" => update_votes(m, &json!({"mine":data["value"]})),
                "topic-updated" => {
                    for key in ["title", "tags", "closed", "nsfw"] {
                        if let Some(v) = data.get(key) {
                            m[key] = v.clone();
                        }
                    }
                    if flag(data, "nsfw") {
                        self.discussions.revealed.remove(&id);
                    }
                }
                _ => {}
            }
        }
    }
    pub(super) fn vote_ack(&mut self, id: u64, value: &Value) -> bool {
        let Some((_, post, _)) = self.discussions.forum.vote.filter(|v| v.0 == id) else {
            return false;
        };
        self.discussions.forum.vote = None;
        if flag(value, "success") && value["messageId"] == post && self.discussion_access() {
            if let Some(m) = self.messages.iter_mut().find(|m| m["id"] == post) {
                update_votes(m, value);
            }
        } else {
            self.status = "The forum did not accept your vote.".into();
        }
        true
    }
    fn vote(&mut self, id: i64, value: i32) {
        let mode = self.active["forum_votes"].as_i64().unwrap_or(0);
        if !self.discussion_access()
            || !flag(&self.active, "is_forum")
            || self.discussions.forum.vote.is_some()
            || mode < 1
            || !matches!(value, -1..=1)
            || value < 0 && mode != 2
            || !self
                .messages
                .iter()
                .any(|m| m["id"] == id && self.can_discuss(m))
        {
            return;
        }
        let request = self.request("vote-topic", json!({"messageId":id,"value":value}));
        self.discussions.forum.vote = Some((request, id, Instant::now()));
    }
    fn publish_topic(&mut self) {
        if !self.writable() || !flag(&self.active, "is_forum") || self.tx.is_none() {
            return;
        }
        let code = s(&self.active, "code");
        let Some(draft) = self.discussions.forum.drafts.get(code) else {
            return;
        };
        if draft.posting.is_some() || draft.uncertain || body(draft).is_empty() {
            return;
        }
        let allowed = tags(&self.active);
        if !draft.tags.iter().all(|v| allowed.contains(v)) || draft.tags.len() > 5 {
            self.status = "Topic tags changed. Review the available tags.".into();
            return;
        }
        let request = json!({"code":code,"title":draft.title.trim(),"content":body(draft),"tags":draft.tags,"nsfw":draft.nsfw});
        if self
            .tx
            .as_ref()
            .is_some_and(|tx| tx.send(("send-message", request)).is_ok())
        {
            self.discussions.forum.drafts.get_mut(code).unwrap().posting = Some(Instant::now());
        }
    }
    pub(crate) fn forum_controls(&mut self, ui: &mut eg::Ui, p: Palette) {
        if !self.discussion_access() {
            return;
        }
        let code = s(&self.active, "code").to_owned();
        let can_post = self.writable();
        let state = &mut self.discussions.forum;
        if let Some((_, _, at)) = state.vote {
            let delay = WAIT.saturating_sub(at.elapsed());
            if delay.is_zero() {
                state.vote = None;
                self.status = "Vote not confirmed. Refresh to check.".into();
            } else {
                ui.ctx().request_repaint_after(delay);
            }
        }
        let mut mark = false;
        ui.horizontal_wrapped(|ui| {
            if can_post {
                let label = if state.drafts.get(&code).is_some_and(|d| !body(d).is_empty()) {
                    "Resume topic"
                } else {
                    "New topic"
                };
                if w::labeled(ui, p, i::PLUS, label, true, 132., 32.).clicked() {
                    state.editor = true;
                }
            }
            mark = w::hand(ui.button("Mark forum read")).clicked();
        });
        if mark {
            self.emit("mark-forum-read", json!({"code":code}));
        }
        self.topic_editor(ui.ctx(), p);
    }
    fn topic_editor(&mut self, ctx: &eg::Context, p: Palette) {
        let can_post = self.writable();
        let forum = &mut self.discussions.forum;
        if !forum.editor || !can_post {
            return;
        }
        let code = s(&self.active, "code").to_owned();
        let draft = forum.drafts.entry(code.clone()).or_default();
        if let Some(at) = draft.posting {
            let delay = WAIT.saturating_sub(at.elapsed());
            if delay.is_zero() {
                draft.posting = None;
                draft.uncertain = true;
            } else {
                ctx.request_repaint_after(delay);
            }
        }
        let mut close = false;
        let mut send = false;
        let allowed = tags(&self.active);
        let result = w::dialog::modal(ctx, eg::Id::new(("new-topic", self.session_id, &code)), p)
            .frame(w::panel(p).inner_margin(16))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 72.).clamp(230., 510.));
                ui.horizontal(|ui| {
                    ui.label(bold("New topic", 19.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::tool(ui, p, i::X, "Close and keep draft", false).clicked();
                    });
                });
                ui.separator();
                let enabled = draft.posting.is_none();
                eg::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 186.).clamp(110., 420.))
                    .show(ui, |ui| {
                        ui.add_enabled_ui(enabled, |ui| {
                            ui.set_width(ui.available_width());
                            ui.edit(
                                eg::TextEdit::singleline(&mut draft.title)
                                    .hint_text("Title")
                                    .char_limit(120)
                                    .desired_width(ui.available_width() - 12.),
                            );
                            ui.edit(
                                eg::TextEdit::multiline(&mut draft.body)
                                    .hint_text("Start a discussion…")
                                    .desired_rows(5)
                                    .desired_width(ui.available_width() - 12.),
                            );
                            draft.tags.retain(|v| allowed.contains(v));
                            if !allowed.is_empty() {
                                ui.label(bold("Tags · up to 5", 13.).color(p.secondary));
                                ui.horizontal_wrapped(|ui| {
                                    for tag in &allowed {
                                        let selected = draft.tags.contains(tag);
                                        ui.add_enabled_ui(selected || draft.tags.len() < 5, |ui| {
                                            if w::hand(ui.selectable_label(selected, tag)).clicked()
                                            {
                                                if selected {
                                                    draft.tags.retain(|t| t != tag);
                                                } else {
                                                    draft.tags.push(tag.clone());
                                                }
                                            }
                                        });
                                    }
                                });
                            }
                            w::dialog::switch(ui, p, &mut draft.nsfw, "Mark as sensitive");
                            if draft.uncertain {
                                ui.colored_label(
                                    p.danger,
                                    "Delivery uncertain. Check the forum before posting again.",
                                );
                                if w::hand(ui.button("I’ve checked")).clicked() {
                                    draft.uncertain = false;
                                }
                            }
                        });
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    if w::hand(ui.button("Keep draft")).clicked() {
                        close = true;
                    }
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        ui.add_enabled_ui(
                            enabled && !draft.uncertain && !body(draft).is_empty(),
                            |ui| {
                                let label = if enabled { "Post topic" } else { "Posting…" };
                                send = w::labeled(ui, p, i::ARROW_UP, label, true, 121., 34.)
                                    .clicked();
                            },
                        );
                    });
                });
            });
        if close || result.should_close() {
            forum.editor = false;
        }
        if send {
            self.publish_topic();
        }
    }

    pub(crate) fn forum_feed(&mut self, ui: &mut eg::Ui, p: Palette) {
        if !self.discussion_access() {
            return;
        }
        let state = &mut self.discussions.forum;
        let mode = self.active["forum_votes"].as_u64().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            w::hand(ui.selectable_value(&mut state.sort, Sort::Active, "Latest activity"));
            w::hand(ui.selectable_value(&mut state.sort, Sort::New, "Newest"));
            if mode > 0 {
                w::hand(ui.selectable_value(&mut state.sort, Sort::Votes, "Most liked"));
            }
            let options = tags(&self.active);
            if !options.contains(&state.tag) {
                state.tag.clear();
            }
            if !options.is_empty() {
                eg::ComboBox::from_id_salt("topic-tag")
                    .selected_text(if state.tag.is_empty() {
                        "All tags"
                    } else {
                        &state.tag
                    })
                    .show_ui(ui, |ui| {
                        w::hand(ui.selectable_value(&mut state.tag, String::new(), "All tags"));
                        for tag in options {
                            w::hand(ui.selectable_value(&mut state.tag, tag.clone(), tag));
                        }
                    });
            }
        });
        let tag = state.tag.clone();
        let sort = state.sort;
        let mut list: Vec<_> = self
            .messages
            .iter()
            .filter(|m| {
                valid_parent(m)
                    && (tag.is_empty()
                        || m["tags"]
                            .as_array()
                            .is_some_and(|v| v.contains(&json!(tag))))
            })
            .collect();
        list.sort_by_cached_key(|m| {
            let id = id_of(m).unwrap_or_default();
            let n = match sort {
                Sort::New => id,
                Sort::Active => m["thread"]["lastReplyId"].as_i64().unwrap_or(id).max(id),
                Sort::Votes => m["votes"]["likes"].as_i64().unwrap_or_default(),
            };
            (
                !flag(m, "pinned"),
                std::cmp::Reverse(n),
                std::cmp::Reverse(id),
            )
        });
        let mut open = None;
        let mut profile = None;
        let mut vote = None;
        let mut mute = None;
        let mut reveal = None;
        let mut older = false;
        eg::ScrollArea::vertical()
            .id_salt(("topics", s(&self.active, "code")))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if list.is_empty() {
                    ui.label(if self.nav.loading {
                        "Loading topics…"
                    } else {
                        "No topics to show here."
                    });
                }
                for m in list {
                    let Some(id) = id_of(m) else { continue };
                    ui.push_id(id, |ui| {
                        w::dialog::group(ui, p, |ui| {
                            if crate::messages::sensitive(m)
                                && !self.discussions.revealed.contains(&id)
                            {
                                if w::hand(ui.button("Sensitive topic · Show")).clicked() {
                                    reveal = Some(id);
                                }
                                return;
                            }
                            let muted = flag(&m["thread"], "muted");
                            ui.horizontal(|ui| {
                                if flag(m, "pinned") {
                                    ui.label(w::glyph(i::PIN, 13., p.accent));
                                }
                                if flag(m, "closed") {
                                    ui.label(w::glyph(i::LOCK_KEYHOLE, 13., p.muted));
                                }
                                let width = (ui.available_width() - 36.).max(52.);
                                let label = eg::Label::new(bold(title(m), 16.).color(p.text))
                                    .selectable(false)
                                    .sense(eg::Sense::click())
                                    .truncate();
                                let response = ui
                                    .allocate_ui_with_layout(
                                        eg::vec2(width, 24.),
                                        eg::Layout::left_to_right(eg::Align::Center),
                                        |ui| {
                                            ui.set_width(width);
                                            ui.add(label)
                                        },
                                    )
                                    .inner;
                                if w::hand(response).on_hover_text(title(m)).clicked() {
                                    open = Some(m.clone());
                                }
                                if w::tool(
                                    ui,
                                    p,
                                    if muted { i::BELL_OFF } else { i::BELL },
                                    if muted { "Unmute topic" } else { "Mute topic" },
                                    muted,
                                )
                                .clicked()
                                {
                                    mute = Some((id, !muted));
                                }
                            });
                            let text = s(m, "content");
                            if !text.contains("/uploads/") && text != title(m) {
                                ui.add(eg::Label::new(crate::rich::excerpt(text)).truncate());
                            }
                            ui.horizontal_wrapped(|ui| {
                                if let Some(person) = self.discussion_author(ui, p, m, 148., 20.) {
                                    profile = Some(person);
                                }
                                if w::hand(ui.link(thread_label(m))).clicked() {
                                    open = Some(m.clone());
                                }
                                for t in m["tags"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(Value::as_str)
                                    .take(5)
                                {
                                    ui.label(R::new(t).size(12.).color(p.accent));
                                }
                                for (value, label, key) in
                                    [(1, "Like", "likes"), (-1, "Dislike", "dislikes")]
                                        .into_iter()
                                        .take(mode.min(2) as usize)
                                {
                                    let n = m["votes"][key].as_u64().unwrap_or(0);
                                    let mine = m["votes"]["mine"] == value;
                                    ui.add_enabled_ui(
                                        self.discussions.forum.vote.is_none(),
                                        |ui| {
                                            if w::hand(
                                                ui.selectable_label(mine, format!("{label} {n}")),
                                            )
                                            .clicked()
                                            {
                                                vote = Some((id, if mine { 0 } else { value }));
                                            }
                                        },
                                    );
                                }
                            });
                        })
                    });
                    ui.add_space(4.);
                }
                if self.nav.older && !self.nav.loading {
                    older = w::hand(ui.button("Older topics")).clicked();
                }
            });
        if older {
            if let Some(id) = self.messages.first().and_then(id_of) {
                self.history(Some(id), None);
            }
        }
        if let Some(id) = reveal {
            self.discussions.revealed.insert(id);
        }
        if let Some((id, rect)) = profile {
            self.profile_at(id, rect);
        }
        if let Some((id, value)) = vote {
            self.vote(id, value);
        }
        if let Some((id, muted)) = mute.filter(|(id, _)| {
            self.messages
                .iter()
                .any(|m| m["id"] == *id && self.can_discuss(m))
        }) {
            self.emit("set-topic-mute", json!({"topicId":id,"muted":muted}));
        }
        if let Some(m) = open {
            self.open_thread(&m, None);
        }
    }
}

#[test]
#[ignore = "disposable Haven 4.33 forum and two accounts with HAVEN_TEST_FEATURES=1"]
fn forum_and_thread_round_trip() {
    use crate::loopback::{feature_room, until};
    let mut author = feature_room("HAVEN_TEST_LOGIN", "posts");
    let mut voter = feature_room("HAVEN_TEST_SECOND", "posts");
    let name = format!("Game night {}", std::process::id());
    let room = s(&author.active, "code").to_string();
    let forum = &mut author.discussions.forum;
    forum.drafts.insert(
        room.clone(),
        Topic {
            title: name.clone(),
            body: "Choose a time".into(),
            tags: vec!["Co-op".into()],
            ..Default::default()
        },
    );
    author.publish_topic();
    until(&mut voter, "forum post", |app| {
        app.messages.iter().any(|m| m["title"] == name)
    });
    until(&mut author, "post delivered", |app| {
        !app.discussions.forum.drafts.contains_key(&room)
    });
    let post = voter
        .messages
        .iter()
        .find(|m| m["title"] == name)
        .unwrap()
        .clone();
    let id = id_of(&post).unwrap();
    voter.vote(id, 1);
    until(&mut voter, "vote", |app| {
        app.messages
            .iter()
            .any(|m| m["id"] == id && m["votes"]["mine"] == 1)
    });
    voter.open_thread(&post, None);
    until(&mut voter, "thread history", |app| {
        app.discussions.current.as_ref().is_some_and(|r| r.ready)
    });
    let reader = voter.discussions.current.take().unwrap();
    let key = reader.key.clone();
    voter
        .discussions
        .drafts
        .entry(key.clone())
        .or_default()
        .text = "Seven works".into();
    voter.send_reply(&reader);
    voter.discussions.current = Some(reader);
    until(&mut voter, "confirmed reply", |app| {
        app.discussions
            .drafts
            .get(&key)
            .is_none_or(|d| d.text.is_empty())
    });
    let post = author
        .messages
        .iter()
        .find(|m| m["id"] == id)
        .unwrap()
        .clone();
    author.open_thread(&post, None);
    until(&mut author, "thread reply", |app| {
        app.discussions
            .current
            .as_ref()
            .is_some_and(|r| r.ready && r.replies.iter().any(|m| m["content"] == "Seven works"))
    });

    let original = author.active.clone();
    let other = author
        .channels
        .iter()
        .find(|c| c["name"] == "clubhouse")
        .unwrap()
        .clone();
    author.select(other);
    until(&mut author, "leave the forum", |a| {
        a.active["name"] == "clubhouse" && !a.nav.loading
    });
    author.revisit(original, Some(id));
    until(&mut author, "reopen the original topic", |a| {
        a.discussions.current.as_ref().is_some_and(|r| {
            r.ready && r.key.1 == id && r.replies.iter().any(|m| m["content"] == "Seven works")
        })
    });
}
