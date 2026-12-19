//! Device-local volume and mute choices for a single server and account.
//! Persist opaque keys and levels only. Nothing here enters signalling.
use crate::{configuration, dm::digest};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::PathBuf};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Level {
    pub volume: u32,
    pub muted: bool,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            volume: 100,
            muted: false,
        }
    }
}
impl Level {
    pub fn silent(self) -> bool {
        self.muted || self.volume == 0
    }
    pub fn toggle(&mut self) {
        if self.volume == 0 {
            self.volume = 100;
            self.muted = false;
        } else {
            self.muted = !self.muted;
        }
    }
    pub(super) fn gain(self) -> f32 {
        if self.muted {
            0.
        } else {
            self.volume.min(200) as f32 * 0.01
        }
    }
}

#[derive(Default, Clone)]
pub(super) struct Levels {
    scope: String,
    file: Option<PathBuf>,
    entries: BTreeMap<String, Level>,
}
impl Levels {
    pub fn load(host: &str, account: i64) -> Self {
        if host.is_empty() || account <= 0 {
            return Self::default();
        }
        let scope = digest(format!("{host}\0{account}").as_bytes());
        let path = configuration()
            .join("profiles")
            .join(format!("{scope}-levels.json"));
        let mut entries: BTreeMap<String, Level> = fs::metadata(&path)
            .ok()
            .filter(|m| m.len() <= 1024 * 1024)
            .and_then(|_| fs::read(&path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        entries.retain(|key, v| {
            key.len() == 64
                && key.bytes().all(|b| b.is_ascii_hexdigit())
                && v.volume <= 200
                && *v != Level::default()
        });
        Self {
            scope,
            file: Some(path),
            entries,
        }
    }

    fn key(&self, id: i64) -> String {
        digest(format!("{}\0{id}", self.scope).as_bytes())
    }
    pub fn get(&self, id: i64) -> Level {
        if self.entries.is_empty() {
            return Level::default();
        }
        self.entries.get(&self.key(id)).copied().unwrap_or_default()
    }
    pub fn set(&mut self, id: i64, settings: Level) {
        let key = self.key(id);
        if settings == Level::default() {
            self.entries.remove(&key);
        } else {
            self.entries.insert(key, settings);
        }
    }
    pub fn save(&self) -> io::Result<()> {
        let Some(path) = &self.file else {
            return Ok(());
        };
        fs::create_dir_all(path.parent().unwrap())?;
        let pending = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&pending, serde_json::to_vec(&self.entries)?)?;
        fs::rename(pending, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumes_and_local_mutes_are_private_to_each_account_and_server() {
        let host = "https://example.invalid";
        let mut prefs = Levels::load(host, 502);
        let mut value = Level {
            volume: 65,
            muted: false,
        };
        value.toggle();
        assert_eq!(value.gain(), 0.);
        prefs.set(917382, value);
        prefs.save().unwrap();
        let json = fs::read_to_string(prefs.file.as_ref().unwrap()).unwrap();
        assert!(!json.contains(host) && !json.contains("\"917382\""));
        let mut back = Levels::load(host, 502);
        assert_eq!(back.get(917382), value);
        assert_eq!(back.get(917383), Level::default());
        assert_eq!(Levels::load(host, 503).get(917382), Level::default());
        assert_eq!(
            Levels::load("https://other.invalid", 502).get(917382),
            Level::default()
        );
        value.toggle();
        assert!(!value.silent() && value.volume == 65);
        value.volume = 0;
        value.toggle();
        assert_eq!(value, Level::default());
        back.set(917382, value);
        back.save().unwrap();
        assert!(Levels::load(host, 502).entries.is_empty());
    }
}
