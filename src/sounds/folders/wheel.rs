//! Only the eight root slots are persisted. A folder presents its current
//! children live. Back always returns to the exact page we came from.
use super::*;

const PAGE_SIZE: usize = COUNT - 2;
#[derive(Default)]
pub(in crate::sounds) struct Page {
    stack: Vec<(String, usize)>,
}

fn page_count(len: usize) -> usize {
    if len < COUNT {
        1
    } else {
        len.div_ceil(PAGE_SIZE)
    }
}

impl Page {
    pub fn nested(&self) -> bool {
        !self.stack.is_empty()
    }

    pub fn items(&self, board: &Board) -> [Option<Item>; COUNT] {
        let Some((folder, page)) = self.stack.last() else {
            return std::array::from_fn(|n| {
                if let Some(id) = board.slot(n) {
                    return Some(Item::Sound(id));
                }
                let path = pinned(board.slot_key(n)?)?;
                board
                    .folders
                    .tree
                    .dirs
                    .contains_key(path)
                    .then(|| Item::Folder(path.into()))
            });
        };
        let entries = board.folders.tree.entries(folder);
        let pages = page_count(entries.len());
        let start = (page % pages) * PAGE_SIZE;
        std::array::from_fn(|n| {
            if n == COUNT - 1 {
                Some(Item::Back)
            } else if pages > 1 && n == PAGE_SIZE {
                Some(Item::More)
            } else {
                entries.get(start + n).cloned()
            }
        })
    }

    pub fn caption(&self, board: &Board) -> Option<String> {
        let (folder, page) = self.stack.last()?;
        let entries = board.folders.tree.entries(folder);
        let pages = page_count(entries.len());
        let name = leaf(folder);
        Some(if pages > 1 {
            format!("{name} · {}/{}", page + 1, pages)
        } else if entries.is_empty() {
            format!("{name} · Empty")
        } else {
            name.to_owned()
        })
    }

    pub fn advance(&mut self, item: &Item, board: &Board) {
        match item {
            Item::Folder(path) => self.stack.push((path.clone(), 0)),
            Item::Back => {
                self.stack.pop();
            }
            Item::More => {
                if let Some((path, page)) = self.stack.last_mut() {
                    *page = (*page + 1) % page_count(board.folders.tree.entries(path).len())
                }
            }
            Item::Sound(_) => {}
        }
    }

    pub fn sounds(&self, board: &Board) -> [Option<usize>; COUNT] {
        if self.nested() {
            self.items(board)
                .map(|item| item.and_then(|item| item.sound()))
        } else {
            [None; COUNT]
        }
    }
}

impl Board {
    pub(in crate::sounds) fn default_wheel(&self) -> impl Iterator<Item = String> + '_ {
        self.folders
            .tree
            .entries("")
            .iter()
            .filter_map(|entry| match entry {
                Item::Folder(folder) if self.folders.tree.dirs[folder].count > 0 => {
                    Some(format!("{PIN}{folder}"))
                }
                Item::Sound(id) => Some(self.list[*id].path.clone()),
                _ => None,
            })
    }

    pub(in crate::sounds) fn wheel_sounds(&self) -> impl Iterator<Item = usize> {
        let sounds = if self.open && self.tab == Tab::Wheel {
            self.folders.page.sounds(self)
        } else {
            [None; COUNT]
        };
        sounds.into_iter().flatten()
    }

    pub(in crate::sounds) fn set_game_sounds(&mut self, ids: [Option<usize>; COUNT]) {
        if self.folders.game != ids {
            self.folders.game = ids;
            self.prepared = false;
        }
    }

    pub(in crate::sounds) fn ready_slots(&self) -> usize {
        Page::default()
            .items(self)
            .into_iter()
            .flatten()
            .filter(|entry| match entry {
                Item::Folder(_) => true,
                Item::Sound(id) => self.audio(*id).is_some(),
                _ => false,
            })
            .count()
    }

    pub(super) fn folder_position(&self, folder: &str) -> Option<usize> {
        (0..COUNT).find(|&n| self.slot_key(n).and_then(|key| key.strip_prefix(PIN)) == Some(folder))
    }

    pub(super) fn pin_folder(&mut self, folder: String) {
        self.deselect();
        self.folders.reset();
        self.folders.pin = Some(folder);
        self.tab = Tab::Wheel;
        self.assigning = true;
    }

    pub(in crate::sounds) fn wheel_navigate(&mut self, item: &Item) {
        let mut page = std::mem::take(&mut self.folders.page);
        page.advance(item, self);
        self.folders.page = page;
        self.deselect();
    }

    pub(in crate::sounds) fn choose_slot(&mut self, n: usize, entry: Option<&Item>) {
        if self.assigning {
            if let Some(path) = self.folders.pin.take() {
                self.place_key(n, format!("{PIN}{path}"));
            } else if let Some(id) = self.selected {
                self.place(n, Some(id));
            } else {
                self.assigning = false;
                return;
            }
            self.hint = format!("Saved in slot {}.", n + 1);
        } else if let Some(item) = entry {
            match item {
                Item::Sound(id) => self.select(*id),
                _ => self.wheel_navigate(item),
            }
        } else if !self.folders.page.nested() {
            self.tab = Tab::Library;
            self.hint = "Choose a sound or pin a folder to fill this slot.".into();
        }
    }
}
