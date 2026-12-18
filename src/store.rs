//! Local preferences and origin-only bookmarks. No passwords, invite codes or auth tokens.
use crate::address::{clean, Destination};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Profile {
    pub id: Uuid,
    pub name: String,
    pub origin: String,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub tray: bool,
    pub restore: bool,
    pub notifications: bool,
    pub previews: bool,
    pub badges: bool,
    pub shortcuts: bool,
    pub bindings: crate::shortcuts::Bindings,
    pub auto_update: bool,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    pub servers: Vec<Profile>,
    pub preferences: Preferences,
}

impl Config {
    fn validate(&self) -> Result<(), String> {
        self.preferences.bindings.validate()?;
        let mut seen = std::collections::HashSet::new();
        let mut ids = std::collections::HashSet::new();
        if self.servers.len() > 100 {
            return Err("You can save up to 100 servers.".into());
        }
        for server in &self.servers {
            if server.id.is_nil()
                || !ids.insert(server.id)
                || !seen.insert(&server.origin)
                || server.name.is_empty()
                || clean(&server.name, 60) != server.name
                || Destination::parse(&server.origin)?.origin != server.origin
            {
                return Err("Check the local server list for invalid data.".into());
            }
        }
        Ok(())
    }

    pub fn remember(&mut self, server: Profile) {
        self.servers.retain(|p| p.origin != server.origin);
        self.servers.insert(0, server);
    }
}

pub struct Store {
    pub data: Config,
    file: PathBuf,
}

impl Store {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let file = dir.join("connections.json");
        let data = match fs::metadata(&file) {
            Ok(info) if info.len() <= 512 * 1024 => {
                let bytes = fs::read(&file).map_err(|_| "Couldn’t read local settings.")?;
                serde_json::from_slice::<Config>(&bytes).map_err(|_| {
                    "Local settings are damaged. Your existing file was left untouched."
                })?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            _ => return Err("Can’t open the local settings file.".into()),
        };
        data.validate()?;
        Ok(Self { file, data })
    }

    pub fn edit(&mut self, update: impl FnOnce(&mut Config)) -> Result<(), String> {
        let mut next = self.data.clone();
        update(&mut next);
        next.validate()?;
        if next == self.data {
            return Ok(());
        }
        self.write(&next).map_err(|_| {
            "Couldn’t save changes. Check available disk space and folder permissions."
        })?;
        self.data = next;
        Ok(())
    }

    fn write(&self, next: &Config) -> std::io::Result<()> {
        fs::create_dir_all(self.file.parent().unwrap())?;
        let stage = self.file.with_extension(format!("{}.tmp", Uuid::new_v4()));
        let mut options = File::options();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&stage)?;
        let result = (|| {
            file.write_all(&serde_json::to_vec_pretty(next)?)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&stage, &self.file)
        })();
        if result.is_err() {
            let _ = fs::remove_file(stage);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_and_rollback() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let mut store = Store::load(&dir).unwrap();
        let p = Profile {
            id: Uuid::new_v4(),
            name: "Test".into(),
            origin: "https://chat.example".into(),
        };
        store.edit(|c| c.remember(p.clone())).unwrap();
        store.edit(|c| c.remember(p.clone())).unwrap();
        assert_eq!(store.data.servers.len(), 1);
        assert!(store
            .edit(|c| c.servers[0].origin.push_str("/?invite=hidden"))
            .is_err());
        assert_eq!(store.data.servers[0], p);
        assert_eq!(Store::load(&dir).unwrap().data, store.data);
        fs::write(dir.join("connections.json"), b"broken").unwrap();
        assert!(Store::load(&dir).is_err());
        assert_eq!(fs::read(dir.join("connections.json")).unwrap(), b"broken");
        fs::remove_dir_all(dir).unwrap();
    }
}
