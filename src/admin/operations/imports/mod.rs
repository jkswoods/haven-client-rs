//! One explicit upload or Ferry fetch, then a separately reviewed import.
//! No personal Discord credentials. Poll only a job started in this session.
use super::*;
use client::{discord, identifier, Export, Task};
use std::sync::mpsc;
use zeroize::Zeroizing;
mod client;
#[cfg(test)]
mod tests;
mod ui;

#[derive(PartialEq, Debug, Clone, Copy)]
enum Stage {
    Fetch,
    Execute,
}
impl Stage {
    fn path(self) -> &'static str {
        match self {
            Self::Fetch => "fetch",
            Self::Execute => "execute",
        }
    }
}
#[derive(Clone, Copy)]
enum Step {
    Servers,
    Channels,
    Upload,
    Starting(Stage),
    Progress(Stage),
}
struct Pending {
    step: Step,
    rx: mpsc::Receiver<Result<Value, String>>,
}
struct Progress {
    stage: Stage,
    id: Zeroizing<String>,
    next: Instant,
    stop: Instant,
    label: String,
}
#[derive(Default)]
pub(super) struct Import {
    file: Option<Export>,
    source: Vec<(String, String)>,
    guild: i64,
    stage: Option<Stage>,
    channels: Vec<Channel>,
    import: Option<Zeroizing<String>>,
    review: Option<Value>,
    approved: bool,
    filter: String,
    task: Option<Pending>,
    progress: Option<Progress>,
    notice: String,
    failed: bool,
}
struct Channel {
    source: Value,
    name: String,
    category: String,
    count: Option<u64>,
    allowed: bool,
    selected: bool,
}
impl Channel {
    fn read(v: &Value, fetch: bool) -> Option<Self> {
        let name = s(v, "name");
        if name.trim().is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
            return None;
        }
        let category = preview(s(v, "category"), 64);
        let mut allowed = true;
        let source = if fetch {
            let id = s(v, "id");
            let kind = s(v, "type");
            if !discord(id)
                || !matches!(kind, "text" | "announcement" | "forum" | "media" | "thread")
            {
                return None;
            }
            if kind == "thread" && !discord(s(v, "parentId")) {
                return None;
            }
            let tags = field(v, "tags")
                .iter()
                .take(20)
                .filter_map(|t| t["name"].as_str().or_else(|| t.as_str()))
                .map(|v| preview(v, 30))
                .collect::<Vec<_>>();
            allowed = v["readable"] != false;
            let mut row = json!({"id":id,"name":name,"category":category,"topic":preview(s(v,"topic"),500),"kind":kind,"tags":tags});
            if kind == "thread" {
                row["parentId"] = v["parentId"].clone();
            }
            row
        } else if let Some(id) = v["discordId"].as_str().filter(|id| !id.is_empty()) {
            // Haven matches id OR name. Never send a fallback name when
            // there is an id: reused channel names must not select a sibling.
            if id.len() > 64
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            {
                return None;
            }
            json!({"discordId":id,"name":name})
        } else if v["discordId"].is_null() || v["discordId"] == "" {
            json!({"originalName":name,"name":name})
        } else {
            return None;
        };
        Some(Self {
            source,
            name: name.into(),
            category,
            count: v["messageCount"].as_u64(),
            allowed,
            selected: false,
        })
    }
}
fn eligible(app: &App) -> bool {
    app.can_admin()
        && app.access_rights.owner
        && !app.prefs.streamer
        && !app.sharing_display()
        && !app.token.is_empty()
}
impl Import {
    pub fn dirty(&self) -> bool {
        self.task.is_some()
            || self.progress.is_some()
            || self.review.is_some()
            || self.file.is_some()
            || self.import.is_some()
            || self.channels.iter().any(|c| c.selected)
    }
    fn guild(&self) -> Option<&(String, String)> {
        self.source
            .get(usize::try_from(self.guild).ok()?.checked_sub(1)?)
    }
    fn plan(&self, app: &App) -> Option<Value> {
        if !eligible(app) || self.task.is_some() || self.progress.is_some() {
            return None;
        }
        let rows = self
            .channels
            .iter()
            .filter(|c| c.selected)
            .collect::<Vec<_>>();
        if rows.is_empty() || rows.len() > 500 || rows.iter().any(|r| !r.allowed) {
            return None;
        }
        let selected = rows.iter().map(|c| &c.source).collect::<Vec<_>>();
        let result = match self.stage? {
            Stage::Fetch => {
                let (id, name) = self.guild()?;
                if selected.iter().any(|v| {
                    v["kind"] == "thread" && !selected.iter().any(|p| p["id"] == v["parentId"])
                }) {
                    return None;
                }
                json!({"useFerry":true,"guildId":id,"guildName":name,"channels":selected})
            }
            Stage::Execute => {
                let id = self.import.as_ref()?.as_str();
                if !identifier(id) {
                    return None;
                }
                json!({"importId":id,"selectedChannels":selected,"copyFiles":false})
            }
        };
        (serde_json::to_vec(&result).ok()?.len() < 900_000).then_some(result)
    }
    fn take_review(&mut self, app: &App) -> Option<Task> {
        let plan = self.review.take()?;
        if !self.approved || self.plan(app)? != plan {
            return None;
        }
        self.approved = false;
        Some(Task::Start(self.stage?, plan))
    }
    fn run(&mut self, app: &App, ctx: &eg::Context, task: Task) {
        if !eligible(app) || self.task.is_some() {
            return;
        }
        let step = match &task {
            Task::Upload(_) => Step::Upload,
            Task::Servers => Step::Servers,
            Task::Channels(_) => Step::Channels,
            Task::Start(stage, _) => Step::Starting(*stage),
            Task::Progress(stage, _) => Step::Progress(*stage),
        };
        let (host, token, ctx) = (
            app.host.clone(),
            Zeroizing::new(app.token.clone()),
            ctx.clone(),
        );
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let result = task.send(&host, &token);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.notice.clear();
        self.failed = false;
        self.task = Some(Pending { step, rx });
    }
    fn poll(&mut self, app: &App, ctx: &eg::Context) {
        if let Some(task) = &self.task {
            let step = task.step;
            let result = match task.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(UNCONFIRMED.into()),
                Ok(data) => data,
            };
            self.task = None;
            if let Err(e) = result.and_then(|body| self.accept(step, &body)) {
                self.failed = true;
                self.progress = None;
                self.notice = if matches!(
                    step,
                    Step::Starting(Stage::Execute) | Step::Progress(Stage::Execute)
                ) {
                    self.import = None;
                    self.stage = None;
                    self.channels.clear();
                    format!("{e} Previous batches may have been saved. Check the channel list before starting again.")
                } else {
                    e
                };
            } else if matches!(step, Step::Progress(Stage::Execute)) && self.progress.is_none() {
                app.emit("get-channels", json!({}));
            }
        }
        if let Some(progress) = &self.progress {
            let now = Instant::now();
            if progress.stop <= now {
                self.progress = None;
                self.failed = true;
                self.notice="Stopped checking progress after an hour. The job may still be running on Haven. Check before trying again.".into();
                self.import = None;
                self.stage = None;
                self.channels.clear();
            } else if progress.next <= now {
                self.run(
                    app,
                    ctx,
                    Task::Progress(progress.stage, progress.id.to_string()),
                );
            } else {
                ctx.request_repaint_after(progress.next - now);
            }
        }
    }
    fn stage(&mut self, stage: Stage, body: &Value) -> Result<(), String> {
        let ferry = stage == Stage::Fetch;
        let rows = field(body, "channels");
        if rows.len() + field(body, "threads").len() > 10000 {
            return Err(
                "Choose a smaller export. This preview supports up to 10,000 channels and threads."
                    .into(),
            );
        }
        let mut channels = rows
            .iter()
            .chain(field(body, "threads"))
            .filter_map(|v| Channel::read(v, ferry))
            .collect::<Vec<_>>();
        if channels.is_empty() {
            return Err("No channels available to import.".into());
        }
        let mut names = BTreeMap::new();
        let mut ids = BTreeMap::new();
        for v in rows.iter().chain(field(body, "threads")) {
            *names.entry(s(v, "name")).or_insert(0) += 1;
            *ids.entry(s(v, if ferry { "id" } else { "discordId" }))
                .or_insert(0) += 1;
        }
        for c in &mut channels {
            let id = s(&c.source, if ferry { "id" } else { "discordId" });
            c.allowed &= if id.is_empty() {
                names.get(c.name.as_str()) == Some(&1)
            } else {
                ids.get(id) == Some(&1)
            };
        }
        if !ferry {
            let id = s(body, "importId");
            if !identifier(id) {
                return Err(UNCONFIRMED.into());
            }
            self.import = Some(Zeroizing::new(id.to_owned()));
        }
        self.stage = Some(stage);
        self.progress = None;
        self.channels = channels;
        self.filter.clear();
        self.approved = false;
        self.review = None;
        let skipped = field(body, "skipped").len();
        if skipped > 0 {
            self.notice = format!("Haven skipped {skipped} unreadable channels.");
        }
        Ok(())
    }
    fn accept(&mut self, step: Step, data: &Value) -> Result<(), String> {
        match step {
            Step::Servers if data["ferry"] == true => {
                self.source = field(data, "guilds")
                    .iter()
                    .filter(|g| discord(s(g, "id")))
                    .take(200)
                    .map(|g| (s(g, "id").into(), preview(s(g, "name"), 80)))
                    .collect();
                if self.source.is_empty() {
                    return Err("Ferry has no servers to read.".into());
                }
            }
            Step::Channels => return self.stage(Stage::Fetch, data),
            Step::Upload => return self.stage(Stage::Execute, data),
            Step::Starting(stage) if identifier(s(data, "jobId")) => {
                let now = Instant::now();
                self.progress = Some(Progress {
                    stage,
                    id: Zeroizing::new(s(data, "jobId").to_owned()),
                    next: now + Duration::from_secs(1),
                    stop: now + Duration::from_secs(3600),
                    label: "Starting…".into(),
                });
                self.channels.clear();
                self.import = None;
                self.stage = None;
            }
            Step::Progress(stage) if self.progress.as_ref().is_some_and(|p| p.stage == stage) => {
                if data["state"] == "running" {
                    if let Some(p) = &mut self.progress {
                        p.next = Instant::now() + Duration::from_secs(2);
                        p.label = format!(
                            "{} of {} channels · {} messages",
                            data["channelsDone"].as_u64().unwrap_or(0),
                            data["channelsTotal"].as_u64().unwrap_or(0),
                            data["messagesDone"]
                                .as_u64()
                                .or_else(|| data["messages"].as_u64())
                                .unwrap_or(0)
                        );
                    }
                    return Ok(());
                }
                if data["state"] != "done" {
                    return Err(UNCONFIRMED.into());
                }
                if stage == Stage::Fetch {
                    return self.stage(Stage::Execute, data);
                }
                if data["success"] != true || !data["messagesImported"].is_u64() {
                    return Err(UNCONFIRMED.into());
                }
                *self = Self::default();
                self.notice=format!("Haven imported {} messages. {} channels created, {} reused, {} messages skipped.",data["messagesImported"],data["channelsCreated"].as_u64().unwrap_or(0),data["channelsReused"].as_u64().unwrap_or(0),data["messagesSkipped"].as_u64().unwrap_or(0));
            }
            _ => return Err(UNCONFIRMED.into()),
        }
        Ok(())
    }
}
