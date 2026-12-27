//! A small, per-session second chance for public artwork. The GPU cache is
//! keyed by decoded size and releases older textures. Hold a bounded set
//! of original encoded bytes so those evictions and changes of resolution
//! need only a worker decode, not another trip through the proxy.
pub(super) mod disk;
use super::{decode, Frames, Result, MIB};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::Instant,
};

const ACTIVE: usize = 8 * MIB;
const PARKED: usize = MIB;
const MAX_IMAGES: usize = 128;

#[derive(Default)]
pub(crate) struct CacheControls {
    task: Option<std::sync::mpsc::Receiver<std::io::Result<u64>>>,
    clearing: bool,
    usage: Option<u64>,
    revision: Option<u64>,
    notice: Option<String>,
}

fn space(bytes: u64) -> String {
    match bytes {
        0 => "0 MiB".into(),
        n if n < MIB as u64 => format!("{} KiB", n.div_ceil(1024)),
        n => format!("{:.1} MiB", n as f64 / MIB as f64),
    }
}

impl CacheControls {
    fn start(&mut self, ctx: &crate::eg::Context, clear: bool) {
        if self.task.is_some() || (clear && !disk::DISK.begin_clear()) {
            return;
        }
        let (send, recv) = std::sync::mpsc::channel();
        self.task = Some(recv);
        self.clearing = clear;
        self.revision = Some(disk::DISK.revision());
        self.notice = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = if clear {
                disk::DISK.clear()
            } else {
                disk::DISK.usage()
            };
            let _ = send.send(result);
            ctx.request_repaint();
        });
    }

    pub(crate) fn show(&mut self, ui: &mut crate::eg::Ui, p: crate::theme::Palette) {
        use crate::{eg, widgets as w};
        use std::sync::mpsc;
        if let Some(task) = &self.task {
            match task.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                result => {
                    self.task = None;
                    if self.clearing {
                        self.usage = None;
                        self.notice = Some(match result {
                            Ok(Ok(0)) => "No saved images to clear.".into(),
                            Ok(Ok(n)) => format!("Cleared {}.", space(n)),
                            _ => "Couldn’t clear every image. Try again.".into(),
                        });
                        // A new card may have loaded since the clear finished.
                        let notice = self.notice.take();
                        self.start(ui.ctx(), false);
                        self.notice = notice;
                    } else {
                        self.usage = result.ok().and_then(|v| v.ok());
                    }
                }
            }
        }
        if self.revision != Some(disk::DISK.revision()) {
            self.start(ui.ctx(), false);
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::theme::bold("Public preview images", 15.).color(p.text));
            let used = match self.usage {
                Some(n) => format!("{} of {} MiB", space(n), disk::LIMIT_MB),
                None if self.task.is_some() => "Checking size…".to_owned(),
                None => format!("Up to {} MiB", disk::LIMIT_MB),
            };
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                ui.label(eg::RichText::new(used).size(13.).color(p.secondary));
            });
        });
        w::dialog::hint(ui,p,"Reuse public images across restarts for up to seven days. Clearing removes saved images for all servers on this device. Open cards stay visible.");
        ui.horizontal_wrapped(|ui| {
            let busy = self.task.is_some();
            let button = eg::Button::new(if busy && self.clearing {
                "Clearing…"
            } else {
                "Clear cache"
            });
            if w::hand(ui.add_enabled(!busy, button)).clicked() {
                self.start(ui.ctx(), true);
            }
            if let Some(message) = &self.notice {
                ui.label(eg::RichText::new(message).size(13.).color(p.secondary));
            }
        });
    }
}

#[derive(Default)]
pub(super) struct Cache(Mutex<Pool>);

#[derive(Default)]
struct Pool {
    parked: bool,
    items: HashMap<String, Item>,
}
struct Item {
    used: Instant,
    // Workers rendering different sizes share one in-flight download.
    source: Arc<OnceLock<Result<Vec<u8>>>>,
}

impl Pool {
    fn trim(&mut self) {
        let budget = if self.parked { PARKED } else { ACTIVE };
        let mut bytes = 0;
        let mut ready = Vec::new();
        for (url, item) in &self.items {
            if let Some(Ok(data)) = item.source.get() {
                bytes += data.len();
                ready.push((item.used, url, data.len()));
            }
        }
        if bytes <= budget && ready.len() <= MAX_IMAGES {
            return;
        }
        ready.sort_unstable_by_key(|(used, ..)| *used);
        let mut count = ready.len();
        let mut remove = Vec::new();
        for (_, url, size) in ready {
            if bytes <= budget && count <= MAX_IMAGES {
                break;
            }
            bytes -= size;
            count -= 1;
            remove.push(url.clone());
        }
        for url in remove {
            self.items.remove(&url);
        }
    }
}

impl Cache {
    pub(super) fn release(&self) {
        if let Ok(mut pool) = self.0.lock() {
            pool.items.clear();
        }
    }

    pub(super) fn park(&self, parked: bool) {
        if let Ok(mut pool) = self.0.lock() {
            pool.parked = parked;
            if parked {
                pool.trim()
            }
        }
    }

    pub(super) fn load(
        &self,
        url: &str,
        size: u32,
        slot: Option<disk::Slot<'_>>,
        fetch: impl FnOnce() -> Result<(Vec<u8>, std::time::Duration)>,
    ) -> Result<Frames> {
        let source = {
            let mut pool = self.0.lock().map_err(|_| "Image unavailable.")?;
            let now = Instant::now();
            let item = pool.items.entry(url.to_owned()).or_insert_with(|| Item {
                used: now,
                source: Default::default(),
            });
            item.used = now;
            item.source.clone()
        };
        // No other download, decode or GUI action waits for this mutex.
        let mut decoded = None;
        let mut reusable = true;
        let bytes = source
            .get_or_init(|| {
                if let Some(bytes) = slot.as_ref().and_then(disk::Slot::read) {
                    if let Ok(frames) = decode(&bytes, size) {
                        decoded = Some(frames);
                        return Ok(bytes);
                    }
                }
                let (bytes, ttl) = fetch()?;
                decoded = Some(decode(&bytes, size)?);
                reusable = !ttl.is_zero();
                if let Some(slot) = slot {
                    // Full or read-only storage cannot prevent a live preview.
                    let _ = slot.store(&bytes, ttl);
                }
                Ok(bytes)
            })
            .as_ref()
            .map_err(Clone::clone);
        let result = bytes.and_then(|data| decoded.map_or_else(|| decode(data, size), Ok));
        if let Ok(mut pool) = self.0.lock() {
            if !reusable
                || result.is_err()
                || source
                    .get()
                    .is_some_and(|r| r.as_ref().is_ok_and(|v| v.len() > ACTIVE / 2))
            {
                if pool
                    .items
                    .get(url)
                    .is_some_and(|item| Arc::ptr_eq(&item.source, &source))
                {
                    pool.items.remove(url);
                }
            } else {
                pool.trim();
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    const PNG: &[u8] = include_bytes!("../../assets/icon.png");

    #[test]
    fn simultaneous_sizes_share_one_download_and_failures_can_be_retried() {
        let cache = Cache::default();
        let calls = AtomicUsize::new(0);
        std::thread::scope(|threads| {
            for size in [32, 96, 160] {
                let (cache, calls) = (&cache, &calls);
                threads.spawn(move || {
                    let frames = cache
                        .load("cover", size, None, || {
                            calls.fetch_add(1, Ordering::Relaxed);
                            Ok((PNG.to_vec(), std::time::Duration::from_secs(600)))
                        })
                        .unwrap();
                    assert!(frames[0].0.size[0] <= size as usize);
                });
            }
        });
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(cache
            .load("another", 32, None, || Ok((
                vec![0; 15],
                std::time::Duration::ZERO
            )))
            .is_err());
        assert!(cache
            .load("another", 32, None, || Ok((
                PNG.to_vec(),
                std::time::Duration::ZERO
            )))
            .is_ok());
        assert!(Cache::default()
            .load("cover", 32, None, || Err("different session".into()))
            .is_err());
    }

    #[test]
    fn parking_preserves_the_latest_small_images_within_a_lower_limit() {
        let cache = Cache::default();
        let now = Instant::now();
        for n in 0..6 {
            cache.0.lock().unwrap().items.insert(
                n.to_string(),
                Item {
                    used: now + std::time::Duration::from_secs(n),
                    source: Arc::new(OnceLock::from(Ok(vec![0; PARKED / 2]))),
                },
            );
        }
        cache.park(true);
        let pool = cache.0.lock().unwrap();
        assert_eq!(pool.items.len(), 2);
        assert!(pool.items.contains_key("5") && pool.items.contains_key("4"));
    }
}
