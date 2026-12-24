//! Disposable, device-wide space for already validated public artwork. Files
//! are keyed per server and account. No URL, credentials, chat text, provider
//! JSON or Haven permission result is written to the cache.
use super::MIB;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        LazyLock, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(crate) const LIMIT_MB: u64 = 64;
const MAX_FILES: usize = 512;
const MAX_FILE: u64 = 4 * MIB as u64;
const WEEK: u64 = 7 * 24 * 60 * 60;
const HEADER: u64 = 8;

pub(in crate::media) static DISK: LazyLock<Disk> = LazyLock::new(|| {
    #[cfg(test)]
    let root = crate::configuration();
    #[cfg(not(test))]
    let root = {
        #[cfg(feature = "preview-examples")]
        if let Some(storage) = crate::media::examples::STORAGE.get() {
            return Disk::new(storage.join("preview-images-v1"), LIMIT_MB * MIB as u64);
        }
        directories::ProjectDirs::from("org", "HavenClient", "Haven Native")
            .map(|dir| dir.cache_dir().to_owned())
            .unwrap_or_else(crate::configuration)
    };
    Disk::new(root.join("preview-images-v1"), LIMIT_MB * MIB as u64)
});

pub(in crate::media) struct Scope([u8; 32]);
impl Scope {
    pub(in crate::media) fn new(host: &str, account: &str) -> Option<Self> {
        if host.is_empty() || account.is_empty() {
            return None;
        }
        Some(Self(Sha256::digest(format!("{host}\0{account}")).into()))
    }

    pub(in crate::media) fn slot<'a>(
        &self,
        disk: &'a Disk,
        url: &str,
        generation: u64,
    ) -> Slot<'a> {
        let digest = Sha256::new()
            .chain_update(self.0)
            .chain_update(url.as_bytes())
            .finalize();
        let name: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        Slot {
            disk,
            name: format!("{name}.art"),
            generation,
        }
    }
}

// Respect the proxy's storage directives. A seven-day ceiling limits
// how long mutable covers may be reused after relaunch. No expiry timer
// or directory walk ever runs in a frame.
pub(in crate::media) fn lifetime(headers: &ureq::http::HeaderMap) -> Duration {
    let mut seconds = WEEK;
    for value in headers.get_all("cache-control") {
        let Ok(value) = value.to_str() else {
            return Duration::ZERO;
        };
        for rule in value.split(',') {
            let (key, value) = rule.trim().split_once('=').unwrap_or((rule.trim(), ""));
            match key.trim().to_ascii_lowercase().as_str() {
                "private" | "no-store" | "no-cache" => return Duration::ZERO,
                "max-age" => {
                    seconds = seconds.min(value.trim().trim_matches('"').parse().unwrap_or(0))
                }
                _ => {}
            }
        }
    }
    let age = headers
        .get("age")
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .unwrap_or(0);
    Duration::from_secs(seconds.saturating_sub(age))
}

type Files = HashMap<String, (u64, SystemTime)>;
pub(in crate::media) struct Disk {
    root: PathBuf,
    limit: u64,
    // Even generations accept work. Odd generations are being cleared.
    generation: AtomicU64,
    revision: AtomicU64,
    files: Mutex<Option<Files>>,
}

fn directory(root: &Path) -> io::Result<bool> {
    match root.symlink_metadata() {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(io::Error::other("Not a cache directory")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn scan(root: &Path) -> io::Result<Files> {
    let mut files = Files::new();
    if !directory(root)? {
        return Ok(files);
    }
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(files),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !name
            .strip_suffix(".art")
            .is_some_and(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
            || !entry.file_type()?.is_file()
        {
            continue;
        }
        let meta = entry.metadata()?;
        files.insert(name, (meta.len(), meta.modified().unwrap_or(UNIX_EPOCH)));
    }
    Ok(files)
}

impl Disk {
    fn new(root: PathBuf, limit: u64) -> Self {
        Self {
            root,
            limit,
            generation: AtomicU64::new(0),
            revision: AtomicU64::new(0),
            files: Mutex::new(None),
        }
    }
    pub(in crate::media) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }
    pub(super) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
    pub(super) fn usage(&self) -> io::Result<u64> {
        let mut index = self
            .files
            .lock()
            .map_err(|_| io::Error::other("Cache busy"))?;
        let files = scan(&self.root)?;
        let bytes = files.values().map(|(size, _)| size).sum();
        *index = Some(files);
        Ok(bytes)
    }
    pub(super) fn begin_clear(&self) -> bool {
        let current = self.generation();
        current & 1 == 0
            && self
                .generation
                .compare_exchange(current, current + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
    }
    pub(super) fn clear(&self) -> io::Result<u64> {
        let result = (|| {
            let mut index = self
                .files
                .lock()
                .map_err(|_| io::Error::other("Cache busy"))?;
            *index = None;
            let files = scan(&self.root)?;
            let mut bytes = 0;
            let mut error = None;
            for (name, (len, _)) in files {
                match fs::remove_file(self.root.join(name)) {
                    Ok(()) => bytes += len,
                    Err(e) => error = Some(e),
                }
            }
            if let Some(e) = error {
                return Err(e);
            }
            Ok(bytes)
        })();
        self.generation.fetch_add(1, Ordering::Release);
        self.revision.fetch_add(1, Ordering::Release);
        result
    }
}

pub(in crate::media) struct Slot<'a> {
    disk: &'a Disk,
    name: String,
    generation: u64,
}
impl Slot<'_> {
    fn current(&self) -> bool {
        self.generation & 1 == 0 && self.generation == self.disk.generation()
    }
    pub(super) fn read(&self) -> Option<Vec<u8>> {
        let mut index = self.disk.files.lock().ok()?;
        if !self.current() {
            return None;
        }
        if index.is_none() {
            *index = Some(scan(&self.disk.root).ok()?);
        }
        let files = index.as_mut()?;
        let (size, used) = files.get_mut(&self.name)?;
        if *size <= HEADER || *size > MAX_FILE + HEADER {
            return None;
        }
        let path = self.disk.root.join(&self.name);
        if !directory(&self.disk.root).ok()? || !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let mut file = File::open(path).ok()?;
        let mut expiry = [0; 8];
        file.read_exact(&mut expiry).ok()?;
        let now = SystemTime::now();
        if now.duration_since(UNIX_EPOCH).ok()?.as_secs() >= u64::from_le_bytes(expiry) {
            return None;
        }
        let mut bytes = Vec::with_capacity((*size - HEADER) as usize);
        file.take(MAX_FILE + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 + HEADER != *size {
            return None;
        }
        *used = now;
        Some(bytes)
    }
    pub(super) fn store(&self, bytes: &[u8], ttl: Duration) -> io::Result<()> {
        let size = bytes.len() as u64 + HEADER;
        if ttl.is_zero()
            || size > MAX_FILE + HEADER
            || size > self.disk.limit
            || image::guess_format(bytes).is_err()
        {
            return Ok(());
        }
        let mut index = self
            .disk
            .files
            .lock()
            .map_err(|_| io::Error::other("Cache busy"))?;
        if !self.current() {
            return Ok(());
        }
        let dir = &self.disk.root;
        if !directory(dir)? {
            fs::create_dir_all(dir)?;
        }
        if index.is_none() {
            *index = Some(scan(dir)?);
        }
        let files = index.as_mut().unwrap();
        let path = dir.join(&self.name);
        if files.contains_key(&self.name) {
            remove(&path)?;
            files.remove(&self.name);
        }
        let mut total = files.values().map(|(len, _)| len).sum::<u64>();
        while total + size > self.disk.limit || files.len() >= MAX_FILES {
            let Some((victim, &(len, _))) = files.iter().min_by_key(|(_, (_, used))| *used) else {
                break;
            };
            let victim = victim.clone();
            remove(&dir.join(&victim))?;
            total -= len;
            files.remove(&victim);
        }
        let now = SystemTime::now();
        let expiry =
            now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() + ttl.as_secs().min(WEEK);
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path)?;
        let result = file
            .write_all(&expiry.to_le_bytes())
            .and_then(|_| file.write_all(bytes));
        drop(file);
        if let Err(e) = result {
            let _ = fs::remove_file(path);
            return Err(e);
        }
        files.insert(self.name.clone(), (size, now));
        self.disk.revision.fetch_add(1, Ordering::Release);
        Ok(())
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests;
