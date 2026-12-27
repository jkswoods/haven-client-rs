pub mod catalog;
mod prompts;
pub mod runtime;
mod themes;
mod ui;
use crate::{configuration, s, theme::Palette, App};
use catalog::{Item, Kind, Layout, Origin};
use runtime::Process;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    sync::mpsc,
};

fn digest(b: &str) -> String {
    Sha256::digest(b.as_bytes())
        .iter()
        .map(|n| format!("{n:02x}"))
        .collect()
}
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Preferences {
    theme: String,
    layout: String,
    hidden_wheel: bool,
    safe: bool,
    enabled: BTreeMap<String, String>,
    data: BTreeMap<String, Value>,
}
enum Loaded {
    List(Result<Vec<Item>, String>),
    Source(String, Result<String, String>, bool),
}
#[derive(Default)]
pub struct Manager {
    pub palette: Palette,
    pub layout: Layout,
    pub open: bool,
    pub plugins: bool,
    pub search: String,
    filter: themes::Filter,
    prefs: Preferences,
    host: String,
    path: PathBuf,
    items: Vec<Item>,
    tx: Option<mpsc::Sender<Loaded>>,
    rx: Option<mpsc::Receiver<Loaded>>,
    loading: BTreeSet<String>,
    loading_theme: Option<String>,
    scripts: BTreeMap<String, Process>,
    sleeping: Option<BTreeSet<String>>,
    pub notice: String,
    pub draft: String,
    draft_source: String,
    room: Option<(i64, String)>,
    scope: u64,
    question: Option<prompts::Question>,
    ask: Option<String>,
    snapshot: Value,
    pub wake: crate::connection::Wake,
    pub dirty: bool,
    review: bool,
}
impl Manager {
    pub fn start(&mut self, host: &str, user: &str) {
        self.host = host.into();
        self.path = configuration()
            .join("profiles")
            .join(format!("{}.json", digest(&format!("{host}\0{user}"))));
        self.prefs = fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if std::env::args().any(|a| a == "--safe-mode") {
            self.prefs.safe = true;
        }
        self.refresh();
    }
    fn refresh(&mut self) {
        self.scripts.clear();
        self.invalidate();
        self.snapshot = Value::Null;
        self.ask = None;
        self.layout = Layout::Standard;
        self.palette = Palette::default();
        self.loading.clear();
        self.loading_theme = None;
        self.notice.clear();
        self.dirty = true;
        self.items = catalog::local_items();
        let local = self.items.iter().map(|i| i.key.clone()).collect::<Vec<_>>();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.tx = Some(tx.clone());
        for key in local {
            self.restore(&key);
        }
        for themes in [true, false] {
            let host = self.host.clone();
            let tx = tx.clone();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Loaded::List(catalog::server_items(&host, themes)));
                wake.request();
            });
        }
    }
    fn restore(&mut self, key: &str) {
        if self.prefs.safe {
            return;
        }
        if self.prefs.theme == key && self.loading_theme.is_none()
            || self.prefs.layout == key
            || self.prefs.enabled.contains_key(key)
        {
            self.choose(key, true);
        }
    }
    fn save(&mut self) {
        if let Some(dir) = self.path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let Ok(data) = serde_json::to_vec(&self.prefs) else {
            return;
        };
        if data.len() > 1_048_576 || fs::write(&self.path, data).is_err() {
            self.notice = "Could not save these preferences locally.".into();
        }
    }
    pub fn wheel(&self) -> bool {
        !self.prefs.hidden_wheel && !self.prefs.safe
    }
    /// Only scripts own worker processes. The current theme, layout and
    /// native soundboard stay live. Restore through the normal approval path.
    pub(crate) fn pause_for_game(&mut self, paused: bool) {
        if paused && self.sleeping.is_none() {
            self.sleeping = Some(self.scripts.keys().cloned().collect());
            self.scripts.clear();
            self.invalidate();
            self.snapshot = Value::Null;
            self.dirty = true;
        } else if !paused {
            if let Some(keys) = self.sleeping.take() {
                for key in keys {
                    self.restore(&key);
                }
            }
        }
    }
    fn choose(&mut self, key: &str, restoring: bool) {
        let Some(item) = self.items.iter().find(|i| i.key == key) else {
            return;
        };
        if item.blocked || self.prefs.safe {
            return;
        }
        if item.kind == Kind::Theme {
            self.loading_theme = item.source.is_none().then(|| key.to_owned());
        }
        if item.kind == Kind::Wheel {
            self.prefs.hidden_wheel = !self.prefs.hidden_wheel;
            self.save();
            return;
        }
        if let Kind::Layout(kind) = item.kind {
            self.layout = kind;
            self.prefs.layout = key.into();
            self.save();
            return;
        }
        if let Some(code) = item.source.as_ref() {
            if item.kind == Kind::Theme {
                match if code.is_empty() && item.origin == Origin::BuiltIn {
                    Ok(Palette::default())
                } else {
                    Palette::from_css(code)
                } {
                    Ok(p) => {
                        self.palette = p;
                        if let Some(item) = self.items.iter_mut().find(|it| it.key == key) {
                            item.preview = p;
                        }
                        self.prefs.theme = key.into();
                        self.save();
                    }
                    Err(e) => self.notice = e,
                }
            } else if restoring {
                if self.prefs.enabled.get(key) == Some(&digest(code)) {
                    self.activate(key)
                } else {
                    self.prefs.enabled.remove(key);
                    self.notice =
                        format!("{} changed. Review it before enabling it again.", item.name);
                    self.save();
                }
            } else {
                self.ask = Some(key.into());
                self.review = false;
            }
        } else if let Some(tx) = self.tx.clone() {
            if !self.loading.insert(key.into()) {
                return;
            }
            let file = item.file.clone();
            let host = self.host.clone();
            let key = key.to_owned();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Loaded::Source(
                    key,
                    catalog::download(&host, &file),
                    restoring,
                ));
                wake.request();
            });
        }
    }
    fn activate(&mut self, key: &str) {
        if self.prefs.safe {
            return;
        }
        if let Some(sleeping) = &mut self.sleeping {
            sleeping.insert(key.to_owned());
            return;
        }
        if self.scripts.len() >= 8 {
            self.notice = "Disable another plugin first. Up to eight scripts can be active.".into();
            return;
        }
        let Some(item) = self.items.iter().find(|it| it.key == key) else {
            return;
        };
        let Some(source) = item.source.as_ref() else {
            return;
        };
        let hash = digest(source);
        let first = json!({"name":item.file.trim_end_matches(".plugin.js"),"source":source,
        "snapshot":self.snapshot,"scope":self.scope,"data":self.prefs.data.get(key)});
        match Process::start(first, self.wake.clone()) {
            Ok(proc) => {
                self.scripts.insert(key.into(), proc);
                if self.prefs.enabled.get(key) != Some(&hash) {
                    self.prefs.enabled.insert(key.into(), hash);
                    self.save();
                }
                self.dirty = true;
                self.notice.clear();
            }
            Err(err) => self.notice = err,
        }
    }
    pub fn badge(&self, id: &Value) -> String {
        if self.scripts.is_empty() {
            return String::new();
        }
        let key = id.to_string();
        self.scripts
            .values()
            .filter_map(|p| p.badges.get(&key).and_then(Value::as_str))
            .take(4)
            .collect::<Vec<_>>()
            .join("  ·  ")
    }
    pub fn update(&mut self) {
        while let Some(load) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match load {
                Loaded::List(Ok(items)) => {
                    for item in items {
                        let key = item.key.clone();
                        if !self.items.iter().any(|v| v.key == key) {
                            self.items.push(item);
                            self.restore(&key)
                        }
                    }
                }
                Loaded::List(Err(msg)) => {
                    self.notice = format!("Server catalogue unavailable. {msg}")
                }
                Loaded::Source(key, source, restore) => {
                    self.loading.remove(&key);
                    if self
                        .items
                        .iter()
                        .any(|it| it.key == key && it.kind == Kind::Theme)
                    {
                        // An earlier server choice must never replace the palette
                        // the user picked while waiting for this download.
                        if self.loading_theme.as_ref() != Some(&key) {
                            continue;
                        }
                        self.loading_theme = None;
                    }
                    match source {
                        Ok(code) => {
                            if restore
                                && !self.prefs.enabled.contains_key(&key)
                                && self.prefs.theme != key
                            {
                                continue;
                            }
                            if let Some(it) = self.items.iter_mut().find(|it| it.key == key) {
                                it.source = Some(code)
                            }
                            self.choose(&key, restore)
                        }
                        Err(e) => self.notice = e,
                    }
                }
            }
        }
        let mut broken = vec![];
        let mut changed = false;
        for (key, proc) in &mut self.scripts {
            loop {
                match proc.rx.try_recv() {
                    Ok(reply) => {
                        let result = reply.value;
                        if result["data"].is_object() && result["data"].to_string().len() <= 65536 {
                            self.prefs.data.insert(key.clone(), result["data"].clone());
                            changed = true;
                        }
                        if reply.scope != self.scope {
                            continue;
                        }
                        if reply.action && result["question"].is_object() {
                            if self.question.is_none() && self.room.is_some() {
                                self.question =
                                    Some(prompts::Question::new(key, &result["question"]));
                            } else {
                                proc.send(json!({"scope":self.scope,"answer":false}));
                            }
                        }
                        proc.badges = result["badges"].clone();
                        proc.actions = result["actions"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .take(12)
                            .map(|a| a.chars().take(48).collect())
                            .collect();
                        if !s(&result, "notice").is_empty() {
                            self.notice = format!(
                                "{} · {}",
                                key.split(':').next_back().unwrap_or("Plugin"),
                                s(&result, "notice").chars().take(240).collect::<String>()
                            );
                        }
                        if self.room.is_some() && !s(&result, "draft").is_empty() {
                            self.draft_source = key.clone();
                            self.draft = s(&result, "draft").chars().take(2000).collect();
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        broken.push(key.clone());
                        break;
                    }
                }
            }
        }
        for key in broken {
            self.forget_script(&key);
            self.prefs.enabled.remove(&key);
            changed = true;
            self.notice=format!("{} stopped. It uses an unsupported API, exceeded a runtime limit, or failed to load.",key.split(':').next_back().unwrap_or("Plugin"));
        }
        if changed {
            self.save()
        }
    }
    pub fn enabled(&self) -> bool {
        !self.scripts.is_empty()
    }
}
fn channel(c: &Value) -> Value {
    json!({"id":c["id"],"name":c["name"],"topic":c["topic"]})
}
fn visible(c: &Value, channels: &[Value]) -> bool {
    c["code"].is_string() && crate::chat::public_channel(c, channels)
}
fn message(m: &Value) -> Value {
    json!({"id":m["id"],"username":s(m,"username").chars().take(80).collect::<String>(),"content":s(m,"content").chars().take(4000).collect::<String>(),"created_at":crate::time_ui::iso(s(m,"created_at")),"pinned":crate::flag(m,"pinned"),"reactions":reactions(m)})
}
// An extension can retain the payload after the server removes the post.
// Never pass a timed post, including through an edit or history refresh.
fn reactions(m: &Value) -> BTreeMap<&str, usize> {
    let mut counts = BTreeMap::new();
    for reaction in m["reactions"].as_array().into_iter().flatten().take(4096) {
        let emoji = s(reaction, "emoji");
        if !emoji.is_empty()
            && emoji.len() <= 48
            && (counts.len() < 24 || counts.contains_key(emoji))
        {
            *counts.entry(emoji).or_default() += 1;
        }
    }
    counts
}
fn shareable(m: &Value) -> bool {
    m["id"].as_i64().is_some_and(|id| id > 0)
        && !["nsfw", "is_nsfw", "_unverified", "spoiler"]
            .iter()
            .any(|k| crate::flag(m, k))
        && !crate::flag(&m["thread"], "nsfw")
        && !crate::messages::temporary(m)
        && !crate::dm::protected(m)
}
impl App {
    pub fn extension_event(&mut self, event: &str, data: &Value) {
        if self.game_mode.active() {
            self.addons.dirty = true;
            return;
        }
        if !self.addons.enabled() {
            return;
        }
        if event == "message-nsfw" && data["channelCode"] == self.active["code"] {
            self.addons.invalidate();
            self.addons.snapshot = Value::Null;
            self.addons.dirty = true;
            return;
        }
        if !matches!(
            event,
            "channels-list"
                | "message-pinned"
                | "message-unpinned"
                | "message-history"
                | "new-message"
                | "message-edited"
                | "message-deleted"
                | "reactions-updated"
        ) {
            return;
        }
        self.addons.dirty = true;
        if self.prefs.streamer
            || !self.public_plugin_room()
            || data["channelCode"] != self.active["code"]
            || !self.addons.same_room(&self.active)
        {
            return;
        }
        let body = match event {
            "new-message" if shareable(&data["message"]) => {
                json!({"message":message(&data["message"])})
            }
            "message-edited" | "message-pinned" | "message-unpinned" | "reactions-updated"
                if self
                    .messages
                    .iter()
                    .rev()
                    .any(|m| m["id"] == data["messageId"] && shareable(m)) =>
            {
                match event {
                    "reactions-updated" => {
                        json!({"messageId":data["messageId"],"reactions":reactions(data)})
                    }
                    "message-edited" => {
                        json!({"messageId":data["messageId"],"content":s(data,"content").chars().take(4000).collect::<String>()})
                    }
                    _ => json!({"messageId":data["messageId"]}),
                }
            }
            "message-deleted" => json!({"messageId":data["messageId"]}),
            _ => return,
        };
        for proc in self.addons.scripts.values() {
            proc.send(json!({"scope":self.addons.scope,"event":event,"payload":body}));
        }
    }
    fn public_plugin_room(&self) -> bool {
        visible(&self.active, &self.channels)
            && self.active["id"].as_i64().is_some_and(|v| v > 0)
            && self.channels.iter().any(|c| {
                c["id"] == self.active["id"]
                    && c["code"] == self.active["code"]
                    && visible(c, &self.channels)
            })
    }
    pub fn sync_extensions(&mut self) {
        if self.addons.dirty || self.addons.room.is_some() && self.prefs.streamer {
            let current = (!self.prefs.streamer && self.public_plugin_room()).then(|| {
                (
                    self.active["id"].as_i64().unwrap(),
                    s(&self.active, "code").to_owned(),
                )
            });
            if current != self.addons.room {
                self.addons.invalidate();
                self.addons.room = current;
                self.addons.dirty = true;
            }
        }
        if self.addons.dirty
            && (self.addons.open || self.addons.enabled() || !self.addons.prefs.enabled.is_empty())
        {
            self.addons.dirty = false;
            let public = self.addons.room.is_some();
            let rows = if public {
                self.messages
                    .iter()
                    .skip(self.messages.len().saturating_sub(100))
                    .filter(|m| shareable(m))
                    .map(message)
                    .collect::<Vec<_>>()
            } else {
                vec![]
            };
            let channels = self
                .channels
                .iter()
                .filter(|c| visible(c, &self.channels))
                .take(150)
                .map(channel)
                .collect::<Vec<_>>();
            let snapshot = json!({"messages":rows,"channel":if public{channel(&self.active)}else{Value::Null},"channels":channels,"user":{"id":self.identity["id"],"username":self.identity["username"]}});
            for proc in self.addons.scripts.values_mut() {
                proc.badges = Value::Null;
                if !proc.send(json!({"scope":self.addons.scope,"snapshot":snapshot,"event":"message-history","payload":{"messages":snapshot["messages"]}})) {self.addons.dirty=true;}
            }
            self.addons.snapshot = snapshot;
        } else if self.addons.dirty {
            // Keep dirty set. Opening the library or restoring a script will
            // build a fresh snapshot before it needs to read the channel.
            self.addons.snapshot = Value::Null;
        }
        self.addons.update();
    }
}

#[test]
fn snapshots_hide_private_fields() {
    let mut ch = json!({"code":"secret","name":"Group","id":3,"is_dm":1});
    assert!(!visible(&ch, &[]));
    ch["is_dm"] = json!(0);
    ch["is_private"] = json!(true);
    assert!(!visible(&ch, &[]));
    ch["is_private"] = json!(false);
    assert!(visible(&ch, &[]));
    assert!(channel(&ch)["code"].is_null());
    assert!(message(&json!({"content":"hi","token":"secret"}))["token"].is_null());
}

#[test]
fn plugins_see_neither_expiring_nor_burn_after_reading_text() {
    let mut app = App {
        active: json!({"code":"room","id":1}),
        channels: vec![json!({"code":"room","id":1})],
        messages: vec![
            json!({"id":1,"content":"ordinary","burn_seconds":0}),
            json!({"id":2,"content":"timed","destruct_at":"2026-11-10T12:13:14Z"}),
            json!({"id":3,"content":"private","burn_seconds":10}),
        ],
        ..Default::default()
    };
    app.addons.dirty = true;
    app.addons.open = true;
    app.sync_extensions();
    let posts = app.addons.snapshot["messages"].as_array().unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["content"], "ordinary");
}

#[test]
fn permissions_and_room_changes_drop_suggestions_and_hidden_forum_posts() {
    let ch = json!({"code":"publiczz","id":17});
    let mut a = App {
        active: ch.clone(),
        channels: vec![ch],
        messages: vec![
            json!({"id":1,"content":"visible","reactions":[{"emoji":"yes","user_id":10},{"emoji":"yes","user_id":12}]}),
            json!({"id":2,"content":"hidden","nsfw":1}),
            json!({"id":3,"thread":{"nsfw":true}}),
            json!({"id":-4,"content":"ephemeral"}),
        ],
        ..Default::default()
    };
    a.addons.open = true;
    a.addons.dirty = true;
    a.sync_extensions();
    let scope = a.addons.scope;
    let rows = a.addons.snapshot["messages"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["reactions"], json!({"yes":2}));
    a.addons.draft = "suggestion".into();
    a.channels[0]["role_gate"] = json!({"roles":[5]});
    a.addons.dirty = true;
    a.sync_extensions();
    assert_ne!(a.addons.scope, scope);
    assert!(a.addons.draft.is_empty());
    assert!(a.addons.snapshot["channel"].is_null());
    assert!(a.addons.snapshot["messages"].as_array().unwrap().is_empty());
}

#[test]
fn game_mode_discards_stale_scope_and_rechecks_script_approval_on_return() {
    let key = "sample.plugin.js";
    let mut m = Manager {
        room: Some((1, "garden".into())),
        snapshot: json!({"messages":[{"content":"Previous public room"}]}),
        items: vec![Item {
            key: key.into(),
            file: key.into(),
            name: "Sample".into(),
            detail: String::new(),
            author: String::new(),
            kind: Kind::Script,
            origin: Origin::Local,
            source: Some("approved".into()),
            preview: Palette::default(),
            blocked: false,
        }],
        ..Default::default()
    };
    m.prefs.enabled.insert(key.into(), digest("approved"));
    let old_scope = m.scope;
    m.pause_for_game(true);
    m.restore(key);
    assert!(m.sleeping.as_ref().unwrap().contains(key));
    assert!(m.scripts.is_empty() && m.room.is_none() && m.snapshot.is_null());
    assert!(m.wheel() && m.dirty);
    assert_ne!(m.scope, old_scope);
    let scope = m.scope;
    m.pause_for_game(true);
    assert_eq!(scope, m.scope);
    m.items[0].source = Some("changed".into());
    m.pause_for_game(false);
    assert!(m.sleeping.is_none() && m.scripts.is_empty());
    assert!(!m.prefs.enabled.contains_key(key));
    m.prefs.safe = true;
    m.prefs.enabled.insert(key.into(), digest("changed"));
    m.sleeping = Some(BTreeSet::from([key.into()]));
    m.pause_for_game(false);
    assert!(m.scripts.is_empty() && !m.wheel());
}
