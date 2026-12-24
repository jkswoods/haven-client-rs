//! Server names describe a tree. Personal moves only change this device's
//! index. Every audio operation still uses the server's original clip path.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod panel;
mod wheel;
pub(super) use wheel::Page;

const SEP: &str = " - ";
const PIN: &str = "folder:";
const MAX_PATH: usize = 160;

pub(super) fn leaf(path: &str) -> &str {
    path.rsplit_once(SEP).map_or(path, |(_, name)| name)
}
fn parent(path: &str) -> &str {
    path.rsplit_once(SEP).map_or("", |(parent, _)| parent)
}
fn child(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.into()
    } else {
        format!("{path}{SEP}{name}")
    }
}
fn parts(text: &str) -> Option<String> {
    let mut path = String::new();
    for part in text.split(SEP) {
        let name = part.trim();
        if name.is_empty()
            || name == "-"
            || name.starts_with("- ")
            || name.ends_with(" -")
            || name.chars().any(char::is_control)
        {
            return None;
        }
        if !path.is_empty() {
            path.push_str(SEP);
        }
        path.push_str(name);
    }
    (path.chars().count() <= MAX_PATH).then_some(path)
}
fn split(name: &str) -> (String, String) {
    if name.contains(SEP) {
        if let Some(path) = parts(name) {
            return (parent(&path).into(), leaf(&path).into());
        }
    }
    (String::new(), name.to_owned())
}
fn valid_folder(path: &str) -> bool {
    !path.is_empty() && path.len() <= 4 * MAX_PATH && parts(path).as_deref() == Some(path)
}
pub(super) fn pinned(key: &str) -> Option<&str> {
    key.strip_prefix(PIN).filter(|path| valid_folder(path))
}

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(super) struct Locations {
    created: BTreeSet<String>,
    // An empty string explicitly puts a named sound at the top level.
    moves: BTreeMap<String, String>,
}
impl Locations {
    pub fn validate(&mut self) {
        self.created.retain(|folder| valid_folder(folder));
        self.moves
            .retain(|key, folder| valid(key) && (folder.is_empty() || valid_folder(folder)));
    }
    pub fn replace(&mut self, old: &str, new: &str) {
        if let Some(path) = self.moves.remove(old) {
            self.moves.insert(new.into(), path);
        }
    }
    fn remember(&mut self, folder: &str) {
        let mut path = folder;
        while !path.is_empty() {
            self.created.insert(path.to_owned());
            path = parent(path);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Sound(usize),
    Folder(String),
    Back,
    More,
}
impl Item {
    pub fn sound(&self) -> Option<usize> {
        if let Self::Sound(id) = self {
            Some(*id)
        } else {
            None
        }
    }
    pub fn title<'a>(&'a self, board: &'a Board) -> &'a str {
        match self {
            Self::Folder(path) => leaf(path),
            Self::Sound(id) => board.sound_title(*id),
            Self::Back => "Back",
            Self::More => "Next page",
        }
    }
}

#[derive(Default)]
struct Directory {
    children: Vec<Item>,
    count: usize,
}
struct Label {
    title: String,
    folder: String,
    searchable: String,
}
#[derive(Default)]
pub(super) struct Tree {
    dirs: BTreeMap<String, Directory>,
    labels: Vec<Label>,
}
impl Tree {
    fn build(list: &[Clip], prefs: &Locations) -> Self {
        let mut dirs = BTreeMap::<String, Directory>::new();
        dirs.insert(String::new(), Directory::default());
        let mut labels = Vec::with_capacity(list.len());
        for folder in &prefs.created {
            let mut path = folder.as_str();
            while !path.is_empty() {
                dirs.entry(path.into()).or_default();
                path = parent(path);
            }
        }
        for clip in list {
            let (auto, title) = split(&clip.name);
            let folder = prefs.moves.get(&clip.path).cloned().unwrap_or(auto);
            let mut path = folder.as_str();
            loop {
                dirs.entry(path.into()).or_default().count += 1;
                if path.is_empty() {
                    break;
                }
                path = parent(path);
            }
            let searchable = format!("{} {}", child(&folder, &title), clip.name).to_lowercase();
            labels.push(Label {
                title,
                folder,
                searchable,
            });
        }
        // Folder rows come first. Keep the server's order within the sounds.
        for path in dirs
            .keys()
            .filter(|k| !k.is_empty())
            .cloned()
            .collect::<Vec<_>>()
        {
            dirs.get_mut(parent(&path))
                .unwrap()
                .children
                .push(Item::Folder(path));
        }
        for (id, entry) in labels.iter().enumerate() {
            dirs.get_mut(&entry.folder)
                .unwrap()
                .children
                .push(Item::Sound(id));
        }
        Self { dirs, labels }
    }
    fn entries(&self, path: &str) -> &[Item] {
        self.dirs.get(path).map_or(&[], |d| d.children.as_slice())
    }
    fn rows(&self, path: &str, query: &str) -> Vec<Item> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.entries(path).to_vec();
        }
        let matches = self
            .dirs
            .keys()
            .filter(|s| !s.is_empty() && leaf(s).to_lowercase().contains(&q))
            .cloned()
            .map(Item::Folder);
        matches
            .chain(
                self.labels
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| l.searchable.contains(&q))
                    .map(|(id, _)| Item::Sound(id)),
            )
            .collect()
    }
    fn nearest(&self, mut path: String) -> String {
        while !path.is_empty() && !self.dirs.contains_key(&path) {
            path.truncate(parent(&path).len());
        }
        path
    }
}

#[derive(Default)]
pub(super) struct Browser {
    tree: Tree,
    path: String,
    rows: Option<(String, String, Arc<[Item]>)>,
    dialog: Option<panel::Organizer>,
    pub pin: Option<String>,
    pub page: Page,
    pub game: [Option<usize>; COUNT],
}
impl Browser {
    fn rows(&mut self, query: &str) -> Arc<[Item]> {
        if let Some((path, last, items)) = &self.rows {
            if path == &self.path && last == query {
                return items.clone();
            }
        }
        let items: Arc<[Item]> = self.tree.rows(&self.path, query).into();
        self.rows = Some((self.path.clone(), query.to_owned(), items.clone()));
        items
    }
    pub fn reset(&mut self) {
        self.dialog = None;
        self.pin = None;
        self.page = Page::default();
    }
    pub fn organizing(&self) -> bool {
        self.dialog.is_some()
    }
    pub fn cancel(&mut self) -> bool {
        self.dialog.take().is_some()
    }
    pub fn clear(&mut self) {
        self.reset();
        self.rows = None;
        self.tree = Tree::default();
        self.game = [None; COUNT];
    }
}

impl Board {
    pub(super) fn ensure_folders(&mut self) {
        if self.folders.tree.dirs.is_empty() || self.folders.tree.labels.len() != self.list.len() {
            self.index_folders();
        }
    }
    pub(super) fn index_folders(&mut self) {
        let view = &mut self.folders;
        view.rows = None;
        view.tree = Tree::build(&self.list, &self.prefs.folders);
        view.path = view.tree.nearest(std::mem::take(&mut view.path));
        view.page = Page::default();
        view.game = [None; COUNT];
        self.prepared = false;
    }
    pub(super) fn sound_title(&self, id: usize) -> &str {
        self.folders
            .tree
            .labels
            .get(id)
            .map(|a| a.title.as_str())
            .or_else(|| self.list.get(id).map(|clip| clip.name.as_str()))
            .unwrap_or("")
    }
    fn browse(&mut self, path: String) {
        self.deselect();
        self.query.clear();
        self.assigning = false;
        self.folders.reset();
        self.folders.path = self.folders.tree.nearest(path);
        self.visible_sounds(Vec::new());
    }
    fn create_folder(&mut self, text: &str) -> Result<String, &'static str> {
        let name = parts(text).ok_or("Give each folder a name. Use up to 160 characters.")?;
        let path = child(&self.folders.path, &name);
        if !valid_folder(&path) {
            return Err("Shorten this folder path to 160 characters.");
        }
        if self.folders.tree.dirs.contains_key(&path) {
            return Err("That folder already exists here.");
        }
        self.prefs.folders.remember(&path);
        self.index_folders();
        self.changed();
        Ok(path)
    }
    fn move_clips(&mut self, paths: &BTreeSet<String>, target: &str) {
        if !target.is_empty() && !self.folders.tree.dirs.contains_key(target) {
            return;
        }
        for c in self.list.iter().filter(|c| paths.contains(&c.path)) {
            if target == split(&c.name).0 {
                self.prefs.folders.moves.remove(&c.path);
            } else {
                self.prefs
                    .folders
                    .moves
                    .insert(c.path.clone(), target.into());
            }
        }
        self.index_folders();
        self.changed();
        self.browse(target.to_owned());
    }
    fn remove_empty(&mut self, folder: &str) {
        if !self.folders.tree.entries(folder).is_empty()
            || !self.prefs.folders.created.remove(folder)
        {
            return;
        }
        self.prefs.folders.moves.retain(|_, v| v != folder);
        if let Some(n) = self.folder_position(folder) {
            self.place(n, None)
        }
        self.index_folders();
        self.changed();
        self.browse(parent(folder).to_owned());
    }
    pub(super) fn show_receipt_folder(&mut self, id: usize, added: bool) {
        let Some(entry) = self.folders.tree.labels.get(id) else {
            return;
        };
        let path = entry.folder.clone();
        // A server name with its own path wins for new uploads.
        if added && path.is_empty() && !self.folders.path.is_empty() {
            self.move_clips(
                &BTreeSet::from([self.list[id].path.clone()]),
                &self.folders.path.clone(),
            );
        } else {
            self.browse(path);
        }
    }
}

#[cfg(feature = "preview-examples")]
impl Board {
    pub(crate) fn example_folder(&mut self, folder: &str, wheel: bool) {
        *self = Self::default();
        self.list = [
            "Games - Ready",
            "Games - Victory",
            "Jingles - Drum roll",
            "Reactions - Crowd - Applause",
            "Reactions - Crowd - Cheers",
            "Reactions - Laugh",
            "Reactions - Gasps",
            "Reactions - Aww",
            "Reactions - Whistle",
            "Reactions - Wow",
            "Reactions - Encore",
            "Air-horn",
            "Doorbell",
            "Crickets",
            "Fanfare",
            "Count me in",
            "Mission complete",
            "Time out",
        ]
        .into_iter()
        .enumerate()
        .map(|(n, name)| Clip {
            name: name.into(),
            path: format!("/sounds/example-{n}.wav"),
            level: 1.,
        })
        .collect();
        for (n, c) in self.list.iter().enumerate() {
            let length = 19_200 + 7_200 * n;
            let samples = (0..length)
                .map(|j| {
                    let part = j as f32 / length as f32;
                    (part * std::f32::consts::PI).sin() * (part * (n + 2) as f32).cos()
                })
                .collect();
            self.cache
                .insert(c.path.clone(), Sample::Ready(Audio::decode(samples)));
        }
        self.open_list();
        self.first_eight();
        self.browse(folder.to_owned());
        if wheel {
            self.tab = Tab::Wheel;
            if !folder.is_empty() {
                self.wheel_navigate(&Item::Folder(folder.to_owned()))
            }
        }
    }

    pub(crate) fn example_panel(&mut self, panel: &str) {
        self.editor.limit = Some(upload::DEFAULT_KIB);
        self.triggers = triggers::Triggers::load("example");
        self.tab = match panel {
            "wheel" => Tab::Wheel,
            "game" => Tab::Game,
            "triggers" => Tab::Triggers,
            "trigger-list" | "trigger-setup" => {
                self.triggers.example(&self.list, panel == "trigger-setup");
                Tab::Triggers
            }
            "add" => Tab::Add,
            "edit" | "trim" => {
                self.example_cut(panel == "edit");
                Tab::Add
            }
            "selected" => {
                self.select(
                    self.list
                        .iter()
                        .position(|clip| clip.name == "Doorbell")
                        .unwrap(),
                );
                Tab::Library
            }
            _ => Tab::Library,
        };
    }
}

#[cfg(test)]
mod tests;
