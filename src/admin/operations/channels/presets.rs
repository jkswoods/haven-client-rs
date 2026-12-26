use super::*;
const FEATURES: [(&str, &str); 8] = [
    ("text", "Text"),
    ("media", "Media"),
    ("reactions", "Reactions"),
    ("read_only", "Read only"),
    ("voice", "Voice"),
    ("streams", "Streams"),
    ("music", "Music"),
    ("soundboard", "Soundboard"),
];

#[derive(Default, PartialEq, Clone, Copy)]
enum Mode {
    #[default]
    Apply,
    Create,
    Edit,
    Delete,
}
#[derive(Default)]
pub(super) struct Types {
    ready: bool,
    list: Vec<Value>,
    mode: Mode,
    selected: i64,
    channel: i64,
    original: Value,
    name: String,
    icon: String,
    settings: [bool; 8],
}

fn details(settings: &Value) -> Vec<String> {
    let mut rows = Vec::new();
    for (key, name) in FEATURES {
        rows.push(format!(
            "{name}  ·  {}",
            if flag(settings, key) { "on" } else { "off" }
        ));
    }
    if !flag(settings, "voice") {
        rows.push("Turning off voice will end any active call in affected channels.".into());
    }
    rows
}
impl Types {
    pub(super) fn load(&mut self, data: &Value) {
        self.list = field(data, "types")
            .iter()
            .filter(|v| {
                v["id"].as_i64().is_some_and(|n| n > 0)
                    && v["functions"].is_object()
                    && !s(v, "name").is_empty()
            })
            .take(50)
            .cloned()
            .collect();
        self.ready = true;
    }
    fn current(&self) -> Option<&Value> {
        self.list.iter().find(|t| t["id"] == self.selected)
    }
    pub(super) fn dirty(&self) -> bool {
        self.mode == Mode::Create && !self.name.is_empty()
            || self.mode == Mode::Edit && self.changed()
    }
    fn changed(&self) -> bool {
        !self.original.is_null()
            && (self.name != s(&self.original, "name")
                || self.icon != s(&self.original, "icon")
                || FEATURES
                    .iter()
                    .enumerate()
                    .any(|(i, (k, _))| self.settings[i] != flag(&self.original["functions"], k)))
    }
    fn pick(&mut self) {
        self.original = self.current().cloned().unwrap_or_default();
        self.name = s(&self.original, "name").into();
        self.icon = s(&self.original, "icon").into();
        self.settings = FEATURES.map(|(k, _)| flag(&self.original["functions"], k));
        if self.mode == Mode::Create {
            self.icon = "💬".into();
            self.settings = [true, true, true, false, false, false, false, false];
        }
    }
    pub(super) fn propose(&self, app: &App) -> Option<Proposal> {
        if !self.ready {
            return None;
        }
        let a = &app.access_rights;
        if self.mode == Mode::Apply {
            let ch = room(app, self.channel)?;
            if !a.has("manage_channel_settings")
                || !has(app, ch, "manage_channel_settings")
                || ch["type_id"] == self.selected
            {
                return None;
            }
            let (id, name, mut lines) = if self.selected == 0 {
                if !ch["type_id"].is_number() {
                    return None;
                }
                (
                    Value::Null,
                    "Unlink type",
                    vec!["Current functions will stay in place.".into()],
                )
            } else {
                let t = self.current()?;
                (t["id"].clone(), s(t, "name"), details(&t["functions"]))
            };
            if self.selected != 0 {
                lines.push("The channel will also follow future edits to this type.".into());
            }
            return Some(Proposal::new(
                Request::new("set-channel-type", json!({"code":ch["code"],"typeId":id})),
                format!("{} · {name}", label(ch)),
                lines,
            ));
        }
        if !a.server() {
            return None;
        }
        if self.mode == Mode::Delete {
            let t = self.current()?;
            return Some(Proposal::new(Request::new("delete-channel-type",json!({"id":self.selected})),format!("Delete {}?",s(t,"name")),vec!["All channels using this type keep their current functions and lose the link.".into()]).typed(t));
        }
        let name = self.name.trim();
        let icon = self.icon.trim();
        if name.is_empty()
            || icon.is_empty()
            || icon.chars().count() > 12
            || name.chars().count() > 32
            || name.chars().chain(icon.chars()).any(char::is_control)
        {
            return None;
        }
        let mut functions = json!({});
        for (n, (key, _)) in FEATURES.iter().enumerate() {
            functions[key] = json!(u8::from(self.settings[n] && (n < 5 || self.settings[4])));
        }
        let mut body = json!({"name":name,"icon":icon,"functions":functions});
        let mut lines = details(&functions);
        if self.mode == Mode::Edit {
            if self.current()? != &self.original || !self.changed() {
                return None;
            }
            body["id"] = json!(self.selected);
            let n = app
                .channels
                .iter()
                .filter(|ch| ch["type_id"] == self.selected)
                .count();
            lines.insert(
                0,
                format!(
                    "This changes every channel linked to {}. You can see {n} linked channels.",
                    s(&self.original, "name")
                ),
            );
        } else if self.list.len() >= 50 {
            return None;
        }
        Some(Proposal::new(
            Request::new("save-channel-type", body),
            format!("Save type {icon} {name}?"),
            lines,
        ))
    }
    pub(super) fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App) -> Option<Request> {
        let a = &app.access_rights;
        if !self.ready {
            ui.label("A type groups the features that a channel offers. Changes to a type apply to all linked channels.");
            return click(ui, "Load types", true)
                .then(|| Request::new("get-channel-types", json!({})));
        }
        if !a.has("manage_channel_settings") && self.mode == Mode::Apply {
            self.mode = Mode::Create;
            self.pick();
        }
        let was = self.mode;
        ui.horizontal_wrapped(|ui| {
            if a.has("manage_channel_settings") {
                w::dialog::tab(ui, p, &mut self.mode, Mode::Apply, "Assign");
            }
            if a.server() {
                for (m, name) in [
                    (Mode::Create, "New"),
                    (Mode::Edit, "Edit"),
                    (Mode::Delete, "Delete"),
                ] {
                    w::dialog::tab(ui, p, &mut self.mode, m, name);
                }
            }
        });
        if was != self.mode {
            self.selected = 0;
            self.channel = 0;
            self.pick();
        }
        if self.mode == Mode::Apply {
            let old = self.channel;
            choices(
                ui,
                "channel",
                &mut self.channel,
                "Choose a channel",
                app.channels
                    .iter()
                    .filter(|c| valid_channel(c) && has(app, c, "manage_channel_settings"))
                    .map(channel_option),
            );
            let ch = room(app, self.channel)?;
            if old != self.channel {
                self.selected = ch["type_id"].as_i64().unwrap_or_default();
            }
        }
        if self.mode != Mode::Create {
            let was = self.selected;
            choices(
                ui,
                "type",
                &mut self.selected,
                if self.mode == Mode::Apply {
                    "No linked type"
                } else {
                    "Choose a type"
                },
                self.list.iter().map(|v| {
                    (
                        v["id"].as_i64().unwrap_or_default(),
                        format!("{} {}", s(v, "icon"), s(v, "name")),
                    )
                }),
            );
            if was != self.selected {
                self.pick();
            }
        }
        if self.mode == Mode::Edit && self.current()? != &self.original {
            ui.label("This type changed. Choose it again to see the latest settings.");
            return None;
        }
        if matches!(self.mode, Mode::Edit | Mode::Create) {
            input(ui, &mut self.name, "Type name", 32);
            input(ui, &mut self.icon, "Icon or short name", 12);
            ui.horizontal_wrapped(|ui| {
                for (i, (_, label)) in FEATURES.iter().enumerate() {
                    let enabled = i < 5 || self.settings[4];
                    if !enabled {
                        self.settings[i] = false;
                    }
                    w::hand(
                        ui.add_enabled(enabled, eg::Checkbox::new(&mut self.settings[i], *label)),
                    );
                }
            });
        }
        None
    }
}

#[test]
#[ignore = "creates a temporary channel type on an ephemeral server, links it, edits, unlinks and removes it"]
fn channel_type_round_trip() {
    use super::super::tests::run;
    use super::tests::apply;
    use crate::loopback::{create_scratch_room, feature_room, scratch_room, until};
    let name = scratch_room("type");
    let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let ch = create_scratch_room(&mut app, "book-club", false);
    let read = |a: &mut App| {
        run(
            a,
            Section::Layout,
            Request::new("get-channel-types", json!({})),
        );
        a.admin
            .ops
            .as_ref()
            .unwrap()
            .channels
            .types
            .list
            .iter()
            .find(|t| t["name"] == name)
            .and_then(|v| v["id"].as_i64())
    };
    assert!(read(&mut app).is_none());
    apply(&mut app, Page::Types, |e| {
        e.types.mode = Mode::Create;
        e.types.name.clone_from(&name);
        e.types.icon = "📚".into();
        e.types.settings = [true, true, true, false, false, false, false, false];
    });
    let type_id = read(&mut app).expect("saved type");
    apply(&mut app, Page::Types, |e| {
        e.types.mode = Mode::Apply;
        e.types.selected = type_id;
        e.types.channel = ch;
    });
    until(&mut app, "channel type applied", |a| {
        room(a, ch).is_some_and(|c| c["type_id"] == type_id && c["voice_enabled"] == 0)
    });
    assert_eq!(read(&mut app), Some(type_id));
    apply(&mut app, Page::Types, |e| {
        e.types.mode = Mode::Edit;
        e.types.selected = type_id;
        e.types.pick();
        e.types.settings[4] = true;
    });
    until(&mut app, "type edits propagate", |a| {
        room(a, ch).is_some_and(|c| c["type_id"] == type_id && c["voice_enabled"] == 1)
    });
    assert_eq!(read(&mut app), Some(type_id));
    apply(&mut app, Page::Types, |e| {
        e.types.mode = Mode::Apply;
        e.types.selected = 0;
        e.types.channel = ch;
    });
    until(&mut app, "unlink type", |a| {
        room(a, ch).is_some_and(|c| c["type_id"].is_null() && c["voice_enabled"] == 1)
    });
    assert_eq!(read(&mut app), Some(type_id));
    apply(&mut app, Page::Types, |e| {
        e.types.mode = Mode::Delete;
        e.types.selected = type_id;
    });
    assert!(read(&mut app).is_none());
}
