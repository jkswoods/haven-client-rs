//! File choices belong to an exact entry in this call. Keep the opened
//! handle, never a pathname to reopen at the direction of a server event.
mod batch;
use super::*;
use std::{fs::File, io::Read, path::PathBuf, time::SystemTime};

pub(super) const LIMIT: u64 = 20 * 1024 * 1024;
const SLOTS: usize = 12;
pub(super) const FORMATS: &[&str] = &["mp3", "wav", "flac", "m4a", "ogg", "opus", "aac"];

struct CopyFile {
    file: File,
    extension: String,
    length: u64,
    changed: Option<SystemTime>,
}
impl CopyFile {
    fn open(path: PathBuf) -> Result<Self, &'static str> {
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !FORMATS.contains(&extension.as_str()) {
            return Err("Choose a supported audio file.");
        }
        let valid = |m: &std::fs::Metadata| m.is_file() && m.len() > 0 && m.len() <= LIMIT;
        const SIZE_ERROR: &str = "Choose a regular audio file up to 20 MiB.";
        if !path.metadata().as_ref().is_ok_and(valid) {
            return Err(SIZE_ERROR);
        }
        let file = File::open(path).map_err(|_| "Couldn’t read this file.")?;
        let info = file.metadata().map_err(|_| SIZE_ERROR)?;
        if !valid(&info) {
            return Err(SIZE_ERROR);
        }
        Ok(Self {
            file,
            extension,
            length: info.len(),
            changed: info.modified().ok(),
        })
    }
    fn decode(self) -> Decoded {
        if !self.file.metadata().is_ok_and(|m| {
            m.is_file() && m.len() == self.length && self.changed == m.modified().ok()
        }) {
            return Err("This file changed. Choose your copy again.");
        }
        let mut buf = Vec::new();
        self.file
            .take(LIMIT + 1)
            .read_to_end(&mut buf)
            .map_err(|_| "Couldn’t read this file.")?;
        if buf.len() as u64 != self.length {
            return Err("This file changed. Choose your copy again.");
        }
        crate::sounds::listen_file(buf, &self.extension)
    }
}

type Opening = Receiver<Result<CopyFile, &'static str>>;
#[derive(Default)]
pub(super) struct Copies {
    choices: Vec<(Entry, CopyFile)>,
    opening: Option<(Entry, Opening)>,
    review: Option<batch::Review>,
}
impl Copies {
    pub(super) fn retain(&mut self, keep: impl Fn(&Entry) -> bool) {
        self.choices.retain(|(e, _)| keep(e));
        if self.opening.as_ref().is_some_and(|(e, _)| !keep(e)) {
            self.opening = None;
        }
    }
    fn take(&mut self, entry: &Entry) -> Option<CopyFile> {
        let n = self.choices.iter().position(|(e, _)| e == entry)?;
        Some(self.choices.swap_remove(n).1)
    }
    pub(super) fn has(&self, entry: &Entry) -> bool {
        self.choices.iter().any(|(e, _)| e == entry)
            || self.opening.as_ref().is_some_and(|(e, _)| e == entry)
    }
    pub(super) fn can_add(&self) -> bool {
        !self.reviewing() && self.opening.is_none() && self.choices.len() < SLOTS
    }
    pub(super) fn choose(&mut self, ctx: &eg::Context, entry: &Entry) -> &'static str {
        if !self.can_add() || self.has(entry) {
            return "Wait for the current choice or forget a file first.";
        }
        let Some(path) = rfd::FileDialog::new()
            .set_title("Choose your copy for this track")
            .add_filter("My audio", FORMATS)
            .pick_file()
        else {
            return "";
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let wake = ctx.clone();
        self.opening = Some((entry.clone(), rx));
        let _ = std::thread::Builder::new()
            .name("listen-open".into())
            .spawn(move || {
                let _ = tx.send(CopyFile::open(path));
                wake.request_repaint();
            });
        ""
    }
    fn poll(&mut self) -> Result<(), &'static str> {
        let Some((_, job)) = &self.opening else {
            return Ok(());
        };
        let file = match job.try_recv() {
            Ok(file) => file,
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) => Err("File reader stopped."),
        };
        let (entry, _) = self.opening.take().unwrap();
        self.choices.push((entry, file?));
        Ok(())
    }
}
impl Queue {
    pub(super) fn advance_files(&mut self, ctx: &eg::Context) {
        if let Err(msg) = self.copies.poll() {
            self.note = msg;
        }
        // A rapid sequence of skips cannot start overlapping decoders.
        if self.pending.is_some()
            || self.following
            || self.clock.is_none()
            || std::sync::Arc::strong_count(&self.decoder) > 1
        {
            return;
        }
        let Some(source) = self.current.as_ref().and_then(|e| self.copies.take(e)) else {
            return;
        };
        self.start_decode(ctx, move || source.decode());
    }
    pub(super) fn start_decode(
        &mut self,
        ctx: &eg::Context,
        load: impl FnOnce() -> Decoded + Send + 'static,
    ) {
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending = Some(rx);
        let slot = self.decoder.clone();
        self.note = "";
        let wake = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("listen-decode".into())
            .spawn(move || {
                let _ = tx.send(load());
                drop(slot);
                wake.request_repaint();
            });
    }
}

#[cfg(test)]
impl Copies {
    pub(super) fn example(&mut self, entry: &Entry) {
        let copy = CopyFile::open("assets/sounds/arrive.wav".into()).unwrap();
        self.choices.push((entry.clone(), copy));
    }
}
