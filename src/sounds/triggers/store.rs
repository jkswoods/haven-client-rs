//! Voice patterns stay in their own local account/server file. They never
//! enter a sound upload, extension context, account sync or preferences clone.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Rule {
    pub name: String,
    pub path: String,
    pub enabled: bool,
    #[serde(flatten)]
    pub word: Word,
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub(super) struct Book {
    pub paused: bool,
    pub rules: Vec<Rule>,
}
fn key(name: &str) -> String {
    name.nfkc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
impl Book {
    pub fn validate_name(&self, name: &str, except: Option<usize>) -> Result<(), &'static str> {
        let value = key(name);
        if value.is_empty()
            || name.chars().count() > NAME_LIMIT
            || name.chars().any(char::is_control)
        {
            return Err("Enter a short name for the phrase.");
        }
        if self
            .rules
            .iter()
            .enumerate()
            .any(|(i, r)| Some(i) != except && key(&r.name) == value)
        {
            return Err("You already have a trigger with that name.");
        }
        Ok(())
    }
    pub fn read(path: &Path) -> io::Result<Self> {
        match fs::metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
            Ok(m) if !m.is_file() || m.len() > 512 * 1024 => {
                return Err(io::ErrorKind::InvalidData.into())
            }
            _ => {}
        }
        let saved: Self = serde_json::from_slice(&fs::read(path)?)?;
        if saved.rules.len() > LIMIT
            || saved.rules.iter().enumerate().any(|(i, r)| {
                saved.validate_name(&r.name, Some(i)).is_err()
                    || !valid(&r.path)
                    || !r.word.valid()
                    || r.word
                        .phrase()
                        .is_some_and(|s| normalize(&r.name).as_deref() != Ok(s))
                    || r.word.phrase().is_some()
                        && saved.rules[..i]
                            .iter()
                            .any(|prev| prev.word.overlaps(&r.word))
            })
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(saved)
    }
    pub fn write(&self, path: &Path) -> io::Result<()> {
        if self.rules.is_empty() {
            return match fs::remove_file(path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }
        fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let pending = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let bytes = serde_json::to_vec(self)?;
        let mut file = options.open(&pending)?;
        let write = file.write_all(&bytes).and_then(|()| file.sync_all());
        drop(file);
        let result = write.and_then(|()| fs::rename(&pending, path));
        if result.is_err() {
            let _ = fs::remove_file(&pending);
        }
        result
    }
}
