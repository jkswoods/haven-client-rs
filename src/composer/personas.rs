//! Picking a persona edits this draft only. Haven's ordinary send handler
//! resolves the visible ::Name: prefix to one of the sender's own personas.
use super::*;
use crate::{
    files, flag,
    protocol::{
        self,
        api::{self, Change},
    },
    Value,
};
use std::{path::PathBuf, sync::mpsc};

#[derive(Default, Clone)]
struct Draft {
    id: Option<i64>,
    name: String,
    bio: String,
    avatar: Option<String>,
    photo: Option<PathBuf>,
}
fn usable(name: &str) -> bool {
    !name.trim().is_empty()
        && name.trim().encode_utf16().count() <= 32
        && !name.chars().any(|c| {
            c == ':'
                || c.is_control()
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
}
impl Draft {
    fn from(person: &Value) -> Option<Self> {
        let name = s(person, "name");
        if !usable(name) {
            return None;
        }
        Some(Self {
            id: Some(person["id"].as_i64().filter(|id| *id > 0)?),
            name: name.trim().into(),
            bio: s(person, "bio").chars().take(190).collect(),
            avatar: person["avatar"]
                .as_str()
                .filter(|p| files::valid(p))
                .map(str::to_owned),
            photo: None,
        })
    }
}
enum Action {
    Load,
    Save(Draft),
    Remove(i64),
}
enum Done {
    List(Vec<Draft>),
    Saved(Draft),
    Removed(i64),
}
impl Action {
    fn run(self, host: &str, token: &str) -> Result<Done, String> {
        let api = "/api/personas";
        match self {
            Self::Load => {
                let data = protocol::get_json(host, api, Some(token))?;
                let items = data["personas"]
                    .as_array()
                    .ok_or("Haven didn’t return a list of personas.")?;
                Ok(Done::List(
                    items.iter().take(25).filter_map(Draft::from).collect(),
                ))
            }
            Self::Save(mut d) if usable(&d.name) => {
                if let Some(path) = d.photo {
                    let bytes = files::read(&path)?;
                    d.avatar = Some(files::profile_upload(
                        host,
                        token,
                        "persona-avatar",
                        &bytes,
                    )?);
                }
                let value = json!({"name":d.name.trim(),"bio":d.bio,"avatar":d.avatar});
                let response = match d.id {
                    Some(id) if id > 0 => {
                        api::change(host, token, &format!("{api}/{id}"), Change::Patch(value))
                    }
                    None => api::change(host, token, api, Change::Post(value)),
                    _ => return Err("Invalid persona.".into()),
                }?;
                let item = Draft::from(&response["persona"])
                    .filter(|p| d.id.is_none() || d.id == p.id)
                    .ok_or("Refresh to check the saved persona.")?;
                Ok(Done::Saved(item))
            }
            Self::Remove(id) if id > 0 => {
                if api::change(host, token, &format!("{api}/{id}"), Change::Delete)?["ok"] == true {
                    Ok(Done::Removed(id))
                } else {
                    Err("Refresh to check whether this persona was deleted.".into())
                }
            }
            _ => Err("Check the persona name.".into()),
        }
    }
}
#[derive(Default)]
pub(super) struct Personas {
    list: Vec<Draft>,
    edit: Option<Draft>,
    remove: bool,
    job: Option<mpsc::Receiver<Result<Done, String>>>,
    note: String,
    channel: String,
    user: i64,
    loaded: bool,
}
impl App {
    pub(super) fn persona_allowed(&self) -> bool {
        self.identity["id"].as_i64().is_some_and(|id| id > 0)
            && self.connected
            && self.retry.is_none()
            && !self.prefs.streamer
            && !flag(&self.identity, "isGuest")
            && self.can_post()
            && self.text_post()
            && !flag(&self.active, "is_dm")
    }
}
impl Personas {
    pub fn open(app: &App) -> Self {
        let mut page = Self {
            channel: s(&app.active, "code").into(),
            user: app.identity["id"].as_i64().unwrap_or(0),
            ..Self::default()
        };
        page.start(app, Action::Load);
        page
    }
    fn allowed(&self, app: &App) -> bool {
        app.persona_allowed()
            && app.identity["id"] == self.user
            && app.active["code"] == self.channel
    }
    fn start(&mut self, app: &App, action: Action) {
        if !self.allowed(app) || self.job.is_some() {
            return;
        }
        self.note.clear();
        let host = app.host.clone();
        let token = app.token.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        self.job = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(action.run(&host, &token));
        });
    }
    fn poll(&mut self) {
        let Some(rx) = &self.job else { return };
        let result = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Interrupted. Refresh to check for changes.".into()),
        };
        self.job = None;
        self.remove = false;
        match result {
            Ok(Done::List(list)) => {
                self.list = list;
                self.loaded = true;
            }
            Ok(Done::Saved(item)) => {
                self.list.retain(|p| p.id != item.id);
                self.list.insert(0, item);
                self.edit = None;
            }
            Ok(Done::Removed(id)) => {
                self.list.retain(|p| p.id != Some(id));
                self.edit = None;
            }
            Err(e) => self.note = e,
        }
    }
    fn prefix(&self, body: &str) -> usize {
        let Some(tail) = body.strip_prefix("::") else {
            return 0;
        };
        let Some((name, rest)) = tail.split_once(':') else {
            return 0;
        };
        if self.list.iter().any(|p| p.name.eq_ignore_ascii_case(name)) {
            body.chars().count() - rest.strip_prefix(' ').unwrap_or(rest).chars().count()
        } else {
            0
        }
    }
    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &mut App) -> bool {
        if !self.allowed(app) {
            return true;
        }
        self.poll();
        if self.job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Waiting for Haven…");
            });
            return false;
        }
        if !self.note.is_empty() {
            ui.colored_label(p.secondary, &self.note);
        }
        if self.edit.is_some() {
            self.editor(ui, p, app);
            return false;
        }
        ui.weak("Use a different name for this draft. People can still open your account profile.");
        let mut choice = None;
        let prefix = self.prefix(&app.draft);
        ui.horizontal_wrapped(|ui| {
            if self.loaded && self.list.len() < 25 && w::hand(ui.button("New persona")).clicked() {
                self.edit = Some(Default::default());
            }
            if w::hand(ui.button("Refresh")).clicked() {
                self.start(app, Action::Load);
            }
            if prefix > 0 && w::hand(ui.button("Use my profile")).clicked() {
                choice = Some(String::new());
            }
        });
        if self.loaded && self.list.is_empty() {
            ui.label("No personas on this server yet.");
        }
        for item in &self.list {
            ui.push_id(item.id, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(eg::Vec2::splat(31.), eg::Sense::hover());
                    if let Some(tex) = item
                        .avatar
                        .as_ref()
                        .and_then(|a| app.profile_picture(ui.ctx(), a, 72))
                    {
                        w::picture(ui.painter(), rect, &tex, 15);
                    } else {
                        w::icon(ui.painter(), rect.center(), i::USER_ROUND, 19., p.muted);
                    }
                    let width = (ui.available_width() - 54.).max(75.);
                    if w::hand(ui.add_sized(
                        [width, 32.],
                        eg::Button::new(format!("Use {}", item.name)).truncate(),
                    ))
                    .on_hover_text(&item.bio)
                    .clicked()
                    {
                        choice = Some(format!("::{}: ", item.name));
                    }
                    if w::hand(ui.button("Edit")).clicked() {
                        self.edit = Some(item.clone());
                    }
                });
            });
        }
        if let Some(value) = choice {
            let id = app.composer_id();
            insert(ui.ctx(), id, &mut app.draft, 0..prefix, &value);
            app.nav.composer_focus = true;
            return true;
        }
        false
    }
    fn editor(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) {
        let Some(d) = &mut self.edit else { return };
        if self.remove {
            if let Some(id) = d.id {
                ui.label(format!("Delete {} from this account?", d.name));
                ui.weak("You won’t be able to post with this persona again.");
                if w::hand(ui.button("Keep persona")).clicked() {
                    self.remove = false;
                }
                if w::hand(ui.button("Confirm deletion")).clicked() {
                    self.start(app, Action::Remove(id));
                }
                return;
            }
        }
        w::caption(ui, p, "Persona name");
        let width = ui.available_width() - 16.;
        ui.edit(
            eg::TextEdit::singleline(&mut d.name)
                .char_limit(32)
                .desired_width(width)
                .margin(7),
        );
        ui.edit(
            eg::TextEdit::multiline(&mut d.bio)
                .char_limit(190)
                .desired_rows(2)
                .desired_width(width)
                .hint_text("Short bio")
                .margin(7),
        );
        ui.horizontal_wrapped(|ui| {
            if w::hand(ui.button("Choose picture…")).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Picture", &["png", "jpg", "jpeg", "gif", "webp"])
                    .pick_file()
                {
                    d.photo = Some(path);
                }
            }
            if (d.avatar.is_some() || d.photo.is_some())
                && w::hand(ui.button("Remove picture")).clicked()
            {
                d.avatar = None;
                d.photo = None;
            }
        });
        if d.photo.is_some() {
            ui.weak("Saving uploads the original picture, including any metadata.");
        }
        if !usable(&d.name) {
            ui.weak("Choose a unique name up to 32 characters without a colon.");
        }
        let mut cancel = false;
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            save =
                w::hand(ui.add_enabled(usable(&d.name), eg::Button::new("Save persona"))).clicked();
            cancel = w::hand(ui.button("Back")).clicked();
            if d.id.is_some() && w::hand(ui.button("Delete…")).clicked() {
                self.remove = true;
            }
        });
        if save {
            let edit = d.clone();
            self.start(app, Action::Save(edit));
        } else if cancel {
            self.edit = None;
            self.note.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::dialog::harness::Dialog;
    #[test]
    #[ignore = "requires a fresh local Haven server with personas, uploads and public chat"]
    fn persona_round_trip() {
        use crate::loopback::{feature_room, scratch_room, until};
        fn finish(picker: &mut Personas, app: &mut App) {
            assert!(picker.job.is_some());
            until(app, "persona update", |_| {
                picker.poll();
                picker.job.is_none()
            });
            assert!(picker.note.is_empty(), "Persona operation failed");
        }
        let name = scratch_room("persona");
        let mut writer = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
        let mut reader = feature_room("HAVEN_TEST_SECOND", "clubhouse");
        let mut picker = Personas::open(&writer);
        finish(&mut picker, &mut writer);
        assert!(picker.loaded && picker.list.is_empty());
        picker.start(
            &writer,
            Action::Save(Draft {
                photo: Some(PathBuf::from("assets/icon.png")),
                name: name.clone(),
                ..Default::default()
            }),
        );
        finish(&mut picker, &mut writer);
        let mut saved = picker.list[0].clone();
        let id = saved.id.unwrap();
        assert!(saved.avatar.is_some());
        saved.bio = "Project announcer".into();
        picker.start(&writer, Action::Save(saved));
        finish(&mut picker, &mut writer);
        picker.start(&writer, Action::Load);
        finish(&mut picker, &mut writer);
        assert_eq!(picker.list[0].bio, "Project announcer");
        writer.draft = format!("::{name}: Hello from the team");
        writer.submit();
        until(&mut reader, "named message", |a| {
            a.messages.iter().any(|m| {
                m["persona_id"] == id
                    && m["user_id"] == writer.identity["id"]
                    && m["username"] == name
                    && m["content"] == "Hello from the team"
                    && m["avatar"] == picker.list[0].avatar.as_deref().unwrap()
            })
        });
        picker.start(&writer, Action::Remove(id));
        finish(&mut picker, &mut writer);
        picker.start(&writer, Action::Load);
        finish(&mut picker, &mut writer);
        assert!(picker.list.is_empty());
    }
    #[test]
    fn selection_only_edits_the_current_channel_draft_and_is_never_anonymous() {
        for size in [eg::vec2(520., 480.), eg::vec2(1200., 900.)] {
            let (tx, mut rx) = crate::protocol::commands();
            let mut app = App {
                connected: true,
                active: json!({"code":"room"}),
                identity: json!({"id":2}),
                tx: Some(tx),
                draft: "::Echo: Welcome 👋".into(),
                ..App::default()
            };
            let items = [
                json!({"id":8,"name":"Echo"}),
                json!({"id":9,"name":"Echo North"}),
            ];
            let picker = || {
                Sheet::Personas(Box::new(Personas {
                    list: items.iter().filter_map(Draft::from).collect(),
                    loaded: true,
                    user: 2,
                    channel: "room".into(),
                    ..Default::default()
                }))
            };
            app.options.sheet = Some(picker());
            let mut ui = Dialog::new(app, size, App::composer_dialog);
            ui.click("Use Echo North");
            assert_eq!(ui.item.draft, "::Echo North: Welcome 👋");
            ui.item.options.sheet = Some(picker());
            ui.click("Use my profile");
            assert_eq!(ui.item.draft, "Welcome 👋");
            assert!(rx.try_recv().is_err());
            ui.item.options.sheet = Some(picker());
            ui.item.active["is_dm"] = json!(true);
            assert!(!ui.item.persona_allowed());
            assert!(!ui.visible("Use Echo"));
        }
    }
}
