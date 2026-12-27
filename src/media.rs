//! Bounded, per-session media. Preview permission and remote artwork go
//! through Haven. Opt-in public lookups have a separate, credential-free
//! request path and accept only validated provider identifiers.
mod artwork;
use artwork::disk;
pub(crate) use artwork::CacheControls;
#[cfg(feature = "preview-examples")]
pub(crate) mod examples;
pub(crate) mod links;
use crate::{dm::Cipher, eg, files, protocol, s};
use image::{AnimationDecoder, DynamicImage, ImageFormat, ImageReader};
use links::{maps::Tile, Data, Query, Target};
use serde_json::Value;
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    io::Cursor,
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use url::Url;

const MIB: usize = 1024 * 1024;
pub(crate) const GALLERY_PREVIEW: u32 = 768;
pub(crate) const GALLERY_THUMB: u32 = 192;
// egui uploads RGBA textures. Keep the full budget for quick switches,
// then release older photos and animation frames on inactive servers.
const ACTIVE_PIXELS: usize = 20 * MIB;
const PARKED_PIXELS: usize = 3 * MIB;
const PARK_AFTER: Duration = Duration::from_secs(60);
type Error = String;
type Result<T> = std::result::Result<T, Error>;
type Frames = Vec<(eg::ColorImage, u32)>;

pub fn external(text: &str) -> Option<Url> {
    if text.len() > 2048
        || text.contains(['\\', '\r', '\n', '\t'])
        || text
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        return None;
    }
    let url = Url::parse(text).ok()?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || !url.has_host()
    {
        return None;
    }
    Some(url)
}
fn param(url: &str) -> String {
    url::form_urlencoded::byte_serialize(url.as_bytes()).collect()
}
fn bridge(path: &str) -> bool {
    path.strip_prefix("/api/ferry/emote/")
        .and_then(|v| v.rsplit_once('.'))
        .is_some_and(|(id, ext)| {
            matches!(ext, "gif" | "png")
                && (15..=25).contains(&id.len())
                && id.bytes().all(|b| b.is_ascii_digit())
        })
}
#[derive(Clone)]
pub struct Card {
    pub host: String,
    pub site: String,
    pub title: String,
    pub detail: String,
    pub images: Vec<String>,
    pub video: bool,
    pub(crate) resolved: Option<Target>,
    pub(crate) social: Option<Box<links::Social>>,
}
fn clean(s: &str, n: usize) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(n)
        .collect()
}
impl Card {
    fn parse(url: &str, v: &Value) -> Option<Self> {
        let site = clean(s(v, "siteName"), 60);
        let host = external(url)?
            .host_str()?
            .trim_start_matches("www.")
            .to_owned();
        let title = clean(s(v, "title"), 156);
        let detail = clean(
            if s(v, "text").is_empty() {
                s(v, "description")
            } else {
                s(v, "text")
            },
            330,
        );
        let mut images = vec![];
        for image in std::iter::once(&v["image"])
            .chain(v["images"].as_array().into_iter().flatten())
            .take(6)
        {
            if let Some(src) = image
                .as_str()
                .filter(|src| external(src).is_some() || files::valid(src))
            {
                if images.len() < 4 && !images.iter().any(|x| x == src) {
                    images.push(src.to_owned())
                }
            }
        }
        let target = Target::detect(url);
        if !v.is_object()
            || v.get("error").is_some_and(|e| !e.is_null())
            || v["blocked"] == true
            || v["enabled"] == false
        {
            return None;
        }
        if title.is_empty()
            && detail.is_empty()
            && images.is_empty()
            && (target.is_none() || v.get("title").is_none())
        {
            return None;
        }
        // An allowlisted page can have empty Open Graph fields. Keep the
        // permission result, and only trust matching types for short links.
        let social = match target.as_ref() {
            Some(Target::X(_)) => Some(Box::new(links::Social::parse(v))),
            _ => None,
        };
        let resolved = target.and_then(|item| item.resolved(s(v, "url")));
        Some(Self {
            site,
            host,
            title,
            detail,
            images,
            video: v["video"].is_string() || v["kind"] == "youtube",
            resolved,
            social,
        })
    }
}

fn fit(img: DynamicImage, size: u32) -> eg::ColorImage {
    let rgba = if img.width() > size || img.height() > size {
        img.thumbnail(size, size)
    } else {
        img
    }
    .into_rgba8();
    eg::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], &rgba)
}
fn svg(bytes: &[u8], size: u32) -> Result<Frames> {
    // Allow only static self-contained vector artwork. The SVG backend is
    // compiled without text or raster image loaders. No scripts or file I/O.
    if bytes.len() > 384 * 1024 {
        return Err("SVG too large.".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "Invalid SVG.")?;
    let lower = text.to_ascii_lowercase();
    if !lower.contains("<svg")
        || lower.matches('<').count() > 4000
        || [
            "<!entity",
            "<!doctype",
            "<script",
            "<image",
            "<filter",
            "<foreignobject",
            "<use",
            "<pattern",
            "href=",
            "@import",
            "<animate",
        ]
        .iter()
        .any(|tag| lower.contains(tag))
    {
        return Err("This SVG needs unsupported features.".into());
    }
    let tree = resvg::usvg::Tree::from_str(text, &resvg::usvg::Options::default())
        .map_err(|_| "Invalid SVG.")?;
    let dims = tree.size();
    let scale = size.min(1280) as f32 / dims.width().max(dims.height());
    if !scale.is_finite() {
        return Err("Invalid SVG size.".into());
    }
    let w = (dims.width() * scale).round().clamp(1., 1280.) as u32;
    let h = (dims.height() * scale).round().clamp(1., 1280.) as u32;
    let mut pix = resvg::tiny_skia::Pixmap::new(w, h).ok_or("Invalid SVG size.")?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pix.as_mut(),
    );
    Ok(vec![(
        eg::ColorImage::from_rgba_premultiplied([w as usize, h as usize], pix.data()),
        0,
    )])
}
pub fn decode(data: &[u8], size: u32) -> Result<Frames> {
    decode_image(data, size, true)
}

fn decode_image(data: &[u8], size: u32, animate: bool) -> Result<Frames> {
    let format = match image::guess_format(data) {
        Ok(f) => f,
        Err(_) => return svg(data, size),
    };
    let make = || ImageReader::with_format(Cursor::new(data), format);
    let (w, h) = make().into_dimensions().map_err(|_| "Unreadable image.")?;
    if w == 0 || h == 0 || w > 12288 || h > 12288 || u64::from(w) * u64::from(h) > 23_000_000 {
        return Err("Image resolution is too high.".into());
    }
    if animate
        && (w as u64) * (h as u64) <= 1_100_000
        && matches!(format, ImageFormat::Gif | ImageFormat::WebP)
    {
        let frames = if format == ImageFormat::Gif {
            image::codecs::gif::GifDecoder::new(Cursor::new(data))
                .ok()
                .map(|x| x.into_frames())
        } else {
            image::codecs::webp::WebPDecoder::new(Cursor::new(data))
                .ok()
                .filter(|d| d.has_animation())
                .map(|x| x.into_frames())
        };
        if let Some(frames) = frames {
            let mut out = Vec::new();
            let mut pixels = 0;
            for item in frames.take(100) {
                let Ok(frame) = item else { break };
                let (num, den) = frame.delay().numer_denom_ms();
                let img = fit(DynamicImage::ImageRgba8(frame.into_buffer()), size.min(640));
                pixels += img.pixels.len();
                if pixels > 3_000_000 {
                    break;
                }
                out.push((img, (num / den.max(1)).clamp(35, 5000)));
            }
            if !out.is_empty() {
                return Ok(out);
            }
        }
    }
    let mut r = make();
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(100 * MIB as u64);
    limits.max_image_width = Some(12288);
    limits.max_image_height = Some(12288);
    r.limits(limits);
    Ok(vec![(
        fit(r.decode().map_err(|_| "Couldn’t decode image.")?, size),
        0,
    )])
}

#[derive(Clone, Hash, Eq, PartialEq)]
enum Key {
    Image(String, Option<[u8; 32]>, u32),
    // Only artwork from a public, Haven-approved link card. Never promote
    // uploads, DMs, search results, avatars or files into this cache.
    Artwork(String, u32),
    Thumbnail(String, Option<[u8; 32]>),
    Preview(String),
    Lookup(Query),
    Tile(Tile),
    Custom,
}
impl Key {
    fn metadata(&self) -> bool {
        matches!(self, Self::Preview(_) | Self::Lookup(_))
    }
    fn reviews(&self) -> bool {
        matches!(self, Self::Lookup(Query::GameReviews(_)))
    }
}
struct Job {
    key: Key,
    cipher: Option<Cipher>,
    cache_generation: u64,
}
enum Outcome {
    Image(Frames),
    Preview(Card),
    PreviewLimited(Duration),
    Lookup(Arc<Data>),
    Custom(Vec<(String, String)>),
}
type Completion = (Key, Result<Outcome>);
type RunJob = dyn Fn(&Job) -> Result<Outcome> + Send + Sync;

// Don't put a link behind a gallery of slow downloads, or an already
// approved listing behind other links' Haven checks. Each metadata queue
// starts on first use and has the same two slots as its in-flight limit.
struct Workers {
    lifetime: Arc<()>,
    run: Arc<RunJob>,
    wake: crate::connection::Wake,
    result: SyncSender<Completion>,
    previews: OnceCell<SyncSender<Job>>,
    lookups: OnceCell<SyncSender<Job>>,
}

impl Workers {
    fn start(&self, threads: usize, capacity: usize) -> SyncSender<Job> {
        let (tx, rx) = mpsc::sync_channel::<Job>(capacity);
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..threads {
            let rx = rx.clone();
            let result = self.result.clone();
            let run = self.run.clone();
            let wake = self.wake.clone();
            let lifetime = Arc::downgrade(&self.lifetime);
            std::thread::spawn(move || loop {
                let Ok(job) = ({
                    let Ok(lock) = rx.lock() else { break };
                    lock.recv()
                }) else {
                    break;
                };
                // Dropping the queue alone would still drain buffered jobs.
                if lifetime.strong_count() == 0 {
                    break;
                }
                let data = run(&job);
                if result.send((job.key, data)).is_err() {
                    break;
                }
                wake.request();
            });
        }
        tx
    }
}
struct Provider {
    scope: Option<disk::Scope>,
    artwork: Arc<artwork::Cache>,
    host: String,
    token: String,
    media: Mutex<Option<(Instant, String)>>,
}
impl Provider {
    fn proxy(&self, url: &str, renew: bool) -> Result<String> {
        let mut cache = self.media.lock().map_err(|_| "Media unavailable.")?;
        if renew
            || cache
                .as_ref()
                .is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(240))
        {
            let v = protocol::get_json(&self.host, "/api/media-token", Some(&self.token))?;
            if v["enabled"] == false || s(&v, "token").is_empty() {
                return Err("This server has disabled image proxying.".into());
            }
            *cache = Some((Instant::now(), s(&v, "token").into()));
        }
        Ok(format!(
            "/api/media-proxy?url={}&mt={}",
            param(url),
            param(&cache.as_ref().unwrap().1)
        ))
    }
    fn fetch(&self, src: &str) -> Result<Vec<u8>> {
        if files::valid(src) {
            return files::download(&self.host, &self.token, src);
        }
        self.remote(src).map(|(bytes, _)| bytes)
    }
    fn remote(&self, src: &str) -> Result<(Vec<u8>, Duration)> {
        let is_bridge = bridge(src);
        if !is_bridge && external(src).is_none() {
            return Err("Unsupported image address.".into());
        }
        for renew in [false, true] {
            let path = if is_bridge {
                src.to_string()
            } else {
                self.proxy(src, renew)?
            };
            let mut request = protocol::http().get(format!("{}{path}", self.host));
            if is_bridge {
                request = request.header("Authorization", format!("Bearer {}", self.token))
            }
            let mut res = request.call().map_err(|_| "Image unavailable.")?;
            if res.status().as_u16() == 401 && !is_bridge && !renew {
                continue;
            }
            if !res.status().is_success() {
                return Err("This image is unavailable.".into());
            }
            let ttl = disk::lifetime(res.headers());
            return res
                .body_mut()
                .with_config()
                .limit(16 * MIB as u64)
                .read_to_vec()
                .map(|bytes| (bytes, ttl))
                .map_err(|_| "Remote image exceeds 16 MiB.".into());
        }
        Err("Remote image unavailable.".into())
    }
    fn run(&self, job: &Job) -> Result<Outcome> {
        match &job.key {
            Key::Artwork(src, size) => {
                if job.cipher.is_some() || external(src).is_none() {
                    return Err("Unsupported preview image.".into());
                }
                // A fresh session still needs Haven's media-proxy permission,
                // even on a disk hit. Only a download needs an unexpired token.
                let unchecked = self
                    .media
                    .lock()
                    .map_err(|_| "Media unavailable.")?
                    .is_none();
                if unchecked {
                    self.proxy(src, false)?;
                }
                let slot = self
                    .scope
                    .as_ref()
                    .map(|s| s.slot(&disk::DISK, src, job.cache_generation));
                self.artwork
                    .load(src, *size, slot, || self.remote(src))
                    .map(Outcome::Image)
            }
            Key::Image(src, ..) | Key::Thumbnail(src, _) => {
                let mut data = self.fetch(src)?;
                if let Some(key) = &job.cipher {
                    data = key.open(&data)?
                }
                let frames = match &job.key {
                    Key::Image(_, _, size) => decode(&data, *size)?,
                    _ => decode_image(&data, 256, false)?,
                };
                Ok(Outcome::Image(frames))
            }
            Key::Lookup(query) => query.fetch().map(|v| Outcome::Lookup(Arc::new(v))),
            Key::Tile(tile) => Ok(Outcome::Image(decode(&tile.fetch()?, 256)?)),
            Key::Preview(url) => {
                if external(url).is_none() {
                    return Err("Invalid URL.".into());
                }
                let path = format!("{}/api/link-preview?url={}", self.host, param(url));
                let mut response = protocol::http()
                    .get(path)
                    .header("Authorization", format!("Bearer {}", self.token))
                    .call()
                    .map_err(|_| "Haven did not respond.")?;
                match response.status().as_u16() {
                    200 => {}
                    429 => {
                        // Haven specifies Retry-After in seconds. Do not hold a worker
                        // or attempt to contact a provider without Haven's permission.
                        let delay = match response.headers().get("Retry-After") {
                            None => 1,
                            Some(h) => h
                                .to_str()
                                .ok()
                                .and_then(|s| s.trim().parse::<u64>().ok())
                                .filter(|n| *n <= 120)
                                .ok_or("Too many link previews. Try again later.")?,
                        };
                        return Ok(Outcome::PreviewLimited(Duration::from_secs(delay.max(1))));
                    }
                    403 => return Err("This preview isn’t allowed by the server.".into()),
                    _ => return Err("Haven couldn’t load this preview.".into()),
                }
                let v: Value = response
                    .body_mut()
                    .with_config()
                    .limit(2 * MIB as u64)
                    .read_json()
                    .map_err(|_| "Invalid link preview.")?;
                Card::parse(url, &v)
                    .map(Outcome::Preview)
                    .ok_or_else(|| "No preview available.".to_string())
            }
            Key::Custom => {
                let v = protocol::get_json(&self.host, "/api/emojis", Some(&self.token))?;
                Ok(Outcome::Custom(
                    v["emojis"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(3000)
                        .filter_map(|item| {
                            let (name, url) = (s(item, "name"), s(item, "url"));
                            (!name.is_empty()
                                && name.len() <= 100
                                && !name.contains([':', ' ', '/'])
                                && files::valid(url))
                            .then(|| (name.to_owned(), url.into()))
                        })
                        .collect(),
                ))
            }
        }
    }
}

pub enum Load<T> {
    Waiting,
    Failed(String),
    Ready(T),
}
struct Movie {
    frames: Vec<(eg::TextureHandle, u32)>,
    duration: u32,
    pixels: usize,
}
impl Movie {
    fn frame(&self, ctx: &eg::Context) -> eg::TextureHandle {
        if self.frames.len() > 1 && self.duration > 0 {
            let Some(time) =
                ctx.input(|i| (i.viewport().minimized != Some(true)).then_some(i.time))
            else {
                return self.frames[0].0.clone();
            };
            let mut at = (time * 1000.) as u64 % self.duration as u64;
            for (tex, delay) in &self.frames {
                if at < *delay as u64 {
                    ctx.request_repaint_after(Duration::from_millis((*delay as u64 - at).max(16)));
                    return tex.clone();
                }
                at -= *delay as u64;
            }
        }
        self.frames[0].0.clone()
    }
}
enum Cached {
    Pending(u8),
    RetryPreview(u8),
    Error(String),
    Movie(Movie),
    Info(Arc<Card>),
    Lookup(Arc<Data>),
}
struct Entry {
    value: Cached,
    used: Instant,
    created: Instant,
}
impl Entry {
    fn pixels(&self) -> usize {
        match &self.value {
            Cached::Movie(m) => m.pixels,
            _ => 0,
        }
    }
}
// A busy photo gallery or map must not evict hundreds of small permission
// decisions, titles and provider summaries as it cycles through textures.
const MAX_DETAILS: usize = 512;
const MAX_MEDIA: usize = 320;
fn trim(store: &mut HashMap<Key, Entry>, budget: usize, keep: Option<&Key>) {
    let mut pixels = store.values().map(Entry::pixels).sum::<usize>();
    let mut details = store.keys().filter(|k| k.metadata()).count();
    let mut media = store.len() - details;
    if pixels <= budget && media <= MAX_MEDIA && details <= MAX_DETAILS {
        return;
    }
    let mut candidates = store
        .iter()
        .filter(|(k, v)| Some(*k) != keep && !matches!(v.value, Cached::Pending(_)))
        .map(|(k, v)| (v.used, k, v.pixels()))
        .collect::<Vec<_>>();
    candidates.sort_unstable_by_key(|(used, ..)| *used);
    let mut evict = Vec::new();
    for (_, key, weight) in candidates {
        if pixels <= budget && media <= MAX_MEDIA && details <= MAX_DETAILS {
            break;
        }
        if key.metadata() {
            if details <= MAX_DETAILS {
                continue;
            }
            details -= 1;
        } else {
            if media <= MAX_MEDIA && (pixels <= budget || weight == 0) {
                continue;
            }
            media -= 1;
        }
        pixels = pixels.saturating_sub(weight);
        evict.push(key.clone());
    }
    for key in evict {
        store.remove(&key);
    }
}
#[derive(Default)]
enum Residency {
    #[default]
    Active,
    Leaving(Instant),
    Parked,
}
#[derive(Default)]
pub struct Media {
    pub(crate) reading: crate::preferences::Reading,
    artwork: Arc<artwork::Cache>,
    residency: Residency,
    wake: crate::connection::Wake,
    store: RefCell<HashMap<Key, Entry>>,
    preview_after: Option<Instant>,
    workers: Option<Workers>,
    paused: bool,
    deferred_emoji: Cell<bool>,
    queued: Option<SyncSender<Job>>,
    rx: Option<Receiver<Completion>>,
    pub emojis: Vec<(String, String)>,
    pub emoji_version: u64,
    pub(crate) attachment_epoch: u64,
    pub(crate) markup: crate::rich::Markup,
    pub(crate) channel_tags: HashMap<String, String>,
    pub viewer: Option<Viewer>,
    pub(crate) video: Option<crate::media_ui::video::Video>,
    pub(crate) browser: Option<Box<crate::media_ui::Browser>>,
    pub folded: RefCell<std::collections::HashSet<eg::Id>>,
}
impl Media {
    pub(crate) fn close_viewers(&mut self) {
        self.attachment_epoch = self.attachment_epoch.wrapping_add(1);
        self.video = None;
        self.viewer = None;
        self.browser = None;
        self.markup = Default::default();
    }
    pub(crate) fn shared_media_changed(&mut self) {
        self.attachment_epoch = self.attachment_epoch.wrapping_add(1);
        if let Some(b) = &mut self.browser {
            b.dirty = true;
        }
    }
    pub fn background(&mut self, yes: bool) {
        self.residency = if yes {
            self.close_viewers();
            Residency::Leaving(Instant::now() + PARK_AFTER)
        } else {
            self.artwork.park(false);
            Residency::Active
        };
    }
    fn budget(&mut self, now: Instant) -> usize {
        if matches!(self.residency,Residency::Leaving(at) if at<=now) {
            self.residency = Residency::Parked;
            self.artwork.park(true);
            if let Some(workers) = &mut self.workers {
                workers.previews.take();
                workers.lookups.take();
            }
            trim(self.store.get_mut(), PARKED_PIXELS, None);
        }
        if matches!(self.residency, Residency::Parked) {
            PARKED_PIXELS
        } else {
            ACTIVE_PIXELS
        }
    }
    pub fn suspend(&mut self) {
        self.video = None;
        self.markup = Default::default();
        self.queued = None;
        self.workers = None;
        self.rx = None;
        self.preview_after = None;
        self.store.get_mut().retain(|_, entry| {
            matches!(
                entry.value,
                Cached::Movie(_) | Cached::Info(_) | Cached::Lookup(_)
            )
        });
    }
    /// Stop background work without losing this sign-in's preview decisions,
    /// rate limits or provider. No disk entries are removed.
    pub(crate) fn pause_for_game(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        if paused {
            self.video = None;
            self.markup = Default::default();
            if let Some(workers) = &mut self.workers {
                workers.lifetime = Arc::new(());
                workers.previews.take();
                workers.lookups.take();
            }
            self.rx = None;
            self.queued = None;
            let store = self.store.get_mut();
            if store
                .get(&Key::Custom)
                .is_some_and(|e| matches!(e.value, Cached::Pending(_)))
            {
                self.deferred_emoji.set(true);
            }
            store.retain(|_, entry| !matches!(entry.value, Cached::Movie(_) | Cached::Pending(_)));
            self.artwork.release();
        } else if let Some(workers) = &mut self.workers {
            // Give the resumed view its own result channel. In-flight work
            // from before the switch cannot replace a newer preview.
            let (send, done) = mpsc::sync_channel(5);
            workers.result = send;
            self.queued = Some(workers.start(3, 32));
            self.rx = Some(done);
            if self.deferred_emoji.replace(false) {
                self.reload_emoji();
            }
        }
    }
    pub fn start(&mut self, host: String, token: String, identity: &Value) {
        if self.workers.is_some() {
            return;
        }
        let provider = Provider {
            scope: identity["id"]
                .as_i64()
                .filter(|&id| id > 0)
                .and_then(|id| disk::Scope::new(&host, &id.to_string())),
            artwork: self.artwork.clone(),
            host,
            token,
            media: Mutex::new(None),
        };
        self.start_workers(move |job| provider.run(job));
        self.reload_emoji();
    }
    fn start_workers(&mut self, run: impl Fn(&Job) -> Result<Outcome> + Send + Sync + 'static) {
        let (result, done) = mpsc::sync_channel(5);
        let workers = Workers {
            lifetime: Arc::new(()),
            run: Arc::new(run),
            wake: self.wake.clone(),
            result,
            previews: OnceCell::new(),
            lookups: OnceCell::new(),
        };
        if !self.paused {
            self.queued = Some(workers.start(3, 32));
            self.rx = Some(done);
        }
        self.workers = Some(workers);
    }
    pub fn reload_emoji(&self) {
        self.deferred_emoji.set(self.paused);
        self.store.borrow_mut().remove(&Key::Custom);
        self.queue(&Key::Custom, None);
    }
    fn queue(&self, key: &Key, cipher: Option<&Cipher>) {
        if self.paused {
            return;
        }
        let mut store = self.store.borrow_mut();
        let now = Instant::now();
        let mut attempts = 0;
        if let Some(item) = store.get_mut(key) {
            item.used = now;
            let expired = match &item.value {
                // A redraw isn't a freshness signal. Keep successful previews
                // and negative results until refresh, retry or LRU eviction.
                Cached::Error(_) if key.metadata() || matches!(key, Key::Artwork(..)) => false,
                Cached::Error(_) => item.created.elapsed() > Duration::from_secs(120),
                Cached::Pending(_) => item.created.elapsed() > Duration::from_secs(90),
                Cached::RetryPreview(n) => {
                    attempts = *n;
                    true
                }
                _ => false,
            };
            if !expired {
                return;
            }
        }
        // Only the current viewport can resubmit a deferred preview. A server
        // cooldown never holds up ordinary images, uploaded files or emoji.
        let preview = matches!(key, Key::Preview(_));
        if preview && self.preview_after.is_some_and(|at| now < at) {
            return;
        }
        // Bound Haven and direct provider work separately to avoid queueing a
        // whole conversation of previews when scrolling or panning a map.
        let thumb = matches!(key, Key::Thumbnail(..));
        if preview || thumb || matches!(key, Key::Lookup(_) | Key::Tile(_)) {
            let mut active = store
                .iter()
                .filter(|(k, v)| {
                    let same_kind = if thumb {
                        matches!(k, Key::Thumbnail(..))
                    } else if preview {
                        matches!(k, Key::Preview(_))
                    } else {
                        matches!(k, Key::Lookup(_) | Key::Tile(_))
                    };
                    same_kind
                        && matches!(v.value, Cached::Pending(_))
                        && v.created.elapsed() <= Duration::from_secs(90)
                })
                .take(2);
            // Keep at least one provider slot available for a listing when
            // multiple Steam cards are waiting on the same slow review API.
            if let Some((first, _)) = active.next() {
                if active.next().is_some() || key.reviews() && first.reviews() {
                    return;
                }
            }
        }
        let queue = match (&self.workers, key) {
            (Some(w), Key::Preview(_)) => Some(w.previews.get_or_init(|| w.start(2, 2))),
            (Some(w), Key::Lookup(_)) => Some(w.lookups.get_or_init(|| w.start(2, 2))),
            _ => self.queued.as_ref(),
        };
        if queue.is_some_and(|tx| {
            tx.try_send(Job {
                key: key.clone(),
                cipher: cipher.cloned(),
                cache_generation: if matches!(key, Key::Artwork(..)) {
                    disk::DISK.generation()
                } else {
                    0
                },
            })
            .is_ok()
        }) {
            store.insert(
                key.clone(),
                Entry {
                    value: Cached::Pending(attempts),
                    used: now,
                    created: now,
                },
            );
        }
    }
    pub fn poll(&mut self, ctx: &eg::Context) {
        self.markup.next_frame();
        self.wake.bind(ctx);
        let budget = self.budget(Instant::now());
        for count in 1..=4 {
            let Some((key, res)) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) else {
                break;
            };
            if count == 4 {
                ctx.request_repaint();
            }
            let store = self.store.get_mut();
            let Some(entry) = store.get_mut(&key) else {
                continue;
            };
            entry.created = Instant::now();
            entry.value = match res {
                Ok(Outcome::Image(frames)) => {
                    let pixels = frames.iter().map(|(v, _)| v.pixels.len()).sum();
                    let duration = frames.iter().map(|(_, d)| *d).sum();
                    let frames = frames
                        .into_iter()
                        .map(|(img, delay)| {
                            (
                                ctx.load_texture("Haven media", img, eg::TextureOptions::LINEAR),
                                delay,
                            )
                        })
                        .collect();
                    Cached::Movie(Movie {
                        frames,
                        duration,
                        pixels,
                    })
                }
                Ok(Outcome::Preview(v)) => Cached::Info(Arc::new(v)),
                Ok(Outcome::PreviewLimited(delay)) => {
                    let attempts = match entry.value {
                        Cached::Pending(n) => n,
                        _ => continue,
                    };
                    let backoff = Duration::from_secs(1 << attempts.min(4));
                    let until = entry.created + delay.max(backoff);
                    self.preview_after = Some(self.preview_after.map_or(until, |at| at.max(until)));
                    if attempts < 4 {
                        Cached::RetryPreview(attempts + 1)
                    } else {
                        Cached::Error("Too many link previews. Try again later.".into())
                    }
                }
                Ok(Outcome::Lookup(v)) => Cached::Lookup(v),
                Ok(Outcome::Custom(list)) => {
                    self.emojis = list;
                    self.emoji_version += 1;
                    store.remove(&key);
                    continue;
                }
                Err(e) => Cached::Error(e),
            };
            trim(store, budget, (budget == ACTIVE_PIXELS).then_some(&key));
            ctx.request_repaint();
        }
        if let Some(at) = self.preview_after {
            if let Some(wait) = at.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(wait);
            } else {
                self.preview_after = None;
            }
        }
    }
    pub fn image(
        &self,
        ctx: &eg::Context,
        url: &str,
        cipher: Option<&Cipher>,
        size: u32,
        request: bool,
    ) -> Load<eg::TextureHandle> {
        self.load_image(url, cipher, size, request, request.then_some(ctx))
    }
    /// Prefetch nearby media, but only run the animation clock for visible
    /// artwork. The first frame still participates in layout and galleries.
    pub(crate) fn image_in(
        &self,
        ui: &eg::Ui,
        bounds: eg::Rect,
        url: &str,
        cipher: Option<&Cipher>,
        size: u32,
        request: bool,
    ) -> Load<eg::TextureHandle> {
        let animate = (request && ui.is_rect_visible(bounds)).then_some(ui.ctx());
        self.load_image(url, cipher, size, request, animate)
    }
    pub(crate) fn artwork(
        &self,
        ui: &eg::Ui,
        bounds: eg::Rect,
        url: &str,
        size: u32,
        request: bool,
    ) -> Load<eg::TextureHandle> {
        let visible = request && ui.is_rect_visible(bounds);
        self.preview_image(url, size, visible, visible.then_some(ui.ctx()))
    }
    fn preview_image(
        &self,
        url: &str,
        size: u32,
        request: bool,
        animate: Option<&eg::Context>,
    ) -> Load<eg::TextureHandle> {
        // A gallery's thumbnail strip needs only stills. Reuse a previously
        // opened image, or its pending request, before decoding a second copy.
        if size == GALLERY_THUMB {
            let large = if files::valid(url) {
                Key::Image(url.to_owned(), None, GALLERY_PREVIEW)
            } else {
                Key::Artwork(url.to_owned(), GALLERY_PREVIEW)
            };
            if let Some(item) = self.store.borrow_mut().get_mut(&large) {
                match &item.value {
                    Cached::Movie(m) => {
                        item.used = Instant::now();
                        return Load::Ready(m.frames[0].0.clone());
                    }
                    Cached::Pending(_) if item.created.elapsed() <= Duration::from_secs(90) => {
                        return Load::Waiting
                    }
                    _ => {}
                }
            }
        }
        let animate = animate.filter(|_| size != GALLERY_THUMB);
        if files::valid(url) {
            return self.load_image(url, None, size, request, animate);
        }
        self.texture(Key::Artwork(url.to_owned(), size), None, request, animate)
    }
    fn load_image(
        &self,
        url: &str,
        cipher: Option<&Cipher>,
        size: u32,
        request: bool,
        animate: Option<&eg::Context>,
    ) -> Load<eg::TextureHandle> {
        let key = Key::Image(url.to_owned(), cipher.map(Cipher::id), size);
        self.texture(key, cipher, request, animate)
    }
    fn texture(
        &self,
        key: Key,
        cipher: Option<&Cipher>,
        request: bool,
        animate: Option<&eg::Context>,
    ) -> Load<eg::TextureHandle> {
        if request {
            self.queue(&key, cipher);
        }
        match self.store.borrow().get(&key).map(|i| &i.value) {
            Some(Cached::Movie(m)) => {
                Load::Ready(animate.map_or_else(|| m.frames[0].0.clone(), |ctx| m.frame(ctx)))
            }
            Some(Cached::Error(e)) => Load::Failed(e.clone()),
            _ => Load::Waiting,
        }
    }
    /// Prefer the first frame already loaded for chat. Fetch a small, still
    /// preview only when necessary. Grid cells never retain texture handles.
    pub(crate) fn thumbnail(&self, url: &str, cipher: Option<&Cipher>) -> Load<eg::TextureHandle> {
        let identity = cipher.map(Cipher::id);
        let photo = Key::Image(url.to_owned(), identity, 1536);
        let thumb = Key::Thumbnail(url.to_owned(), identity);
        {
            let mut store = self.store.borrow_mut();
            let cached = store.contains_key(&thumb);
            if let Some(entry) = store.get_mut(&photo) {
                match &entry.value {
                    Cached::Movie(movie) => {
                        entry.used = Instant::now();
                        return Load::Ready(movie.frames[0].0.clone());
                    }
                    Cached::Error(error) => return Load::Failed(error.clone()),
                    Cached::Pending(_)
                        if !cached && entry.created.elapsed() <= Duration::from_secs(90) =>
                    {
                        return Load::Waiting
                    }
                    _ => {}
                }
            }
        }
        self.queue(&thumb, cipher);
        match self.store.borrow().get(&thumb).map(|v| &v.value) {
            Some(Cached::Movie(movie)) => Load::Ready(movie.frames[0].0.clone()),
            Some(Cached::Error(e)) => Load::Failed(e.clone()),
            _ => Load::Waiting,
        }
    }
    pub fn preview(&self, url: &str, request: bool) -> Load<Arc<Card>> {
        let key = Key::Preview(url.to_string());
        if request {
            self.queue(&key, None);
        }
        match self.store.borrow().get(&key).map(|i| &i.value) {
            Some(Cached::Info(card)) => Load::Ready(card.clone()),
            Some(Cached::Error(e)) => Load::Failed(e.clone()),
            _ => Load::Waiting,
        }
    }
    pub(crate) fn preview_age(&self, url: &str) -> Option<Duration> {
        let store = self.store.borrow();
        let entry = store.get(&Key::Preview(url.to_owned()))?;
        matches!(entry.value, Cached::Info(_)).then(|| entry.created.elapsed())
    }
    /// Only invalidate this card. The next visible frame repeats the Haven
    /// permission check before considering any optional lookups. Never queue
    /// work from this action or cancel a matching request already in flight.
    pub(crate) fn refresh_preview(&self, url: &str) {
        let mut store = self.store.borrow_mut();
        let key = Key::Preview(url.to_owned());
        if !matches!(
            store.get(&key).map(|v| &v.value),
            Some(Cached::Info(_) | Cached::Error(_))
        ) {
            return;
        }
        let Some(entry) = store.remove(&key) else {
            return;
        };
        let Some(mut target) = Target::detect(url) else {
            return;
        };
        if let Cached::Info(info) = entry.value {
            if let Some(actual) = &info.resolved {
                target = actual.clone();
            }
        }
        let mut invalidate = |q: Query| {
            let key = Key::Lookup(q);
            if matches!(store.get(&key).map(|v| &v.value), Some(Cached::Pending(_))) {
                return None;
            }
            match store.remove(&key)?.value {
                Cached::Lookup(data) => Some(data),
                _ => None,
            }
        };
        if let Some(Data::Resolved(item)) = target.lookup().and_then(&mut invalidate).as_deref() {
            target = item.clone();
            if let Some(q) = target.lookup() {
                invalidate(q);
            }
        }
        match target {
            Target::Steam(id) => {
                invalidate(Query::GameReviews(id));
            }
            Target::Github(repo) if repo.thread.is_none() => {
                invalidate(Query::Readme(repo.slug));
            }
            Target::Spotify(music) if music.kind == "album" => {
                invalidate(Query::Tracks(music.id));
            }
            _ => {}
        }
    }
    pub(crate) fn lookup(&self, query: &Query, request: bool) -> Load<Arc<Data>> {
        let key = Key::Lookup(query.clone());
        if request {
            self.queue(&key, None)
        }
        match self.store.borrow().get(&key).map(|i| &i.value) {
            Some(Cached::Lookup(value)) => Load::Ready(value.clone()),
            Some(Cached::Error(err)) => Load::Failed(err.clone()),
            _ => Load::Waiting,
        }
    }
    pub(crate) fn retry_lookup(&self, query: &Query) {
        self.store.borrow_mut().remove(&Key::Lookup(query.clone()));
    }
    pub(crate) fn tile(
        &self,
        ctx: &eg::Context,
        tile: Tile,
        request: bool,
    ) -> Load<eg::TextureHandle> {
        let key = Key::Tile(tile);
        if request {
            self.queue(&key, None)
        }
        match self.store.borrow().get(&key).map(|i| &i.value) {
            Some(Cached::Movie(m)) => Load::Ready(m.frame(ctx)),
            Some(Cached::Error(err)) => Load::Failed(err.clone()),
            _ => Load::Waiting,
        }
    }
    pub(crate) fn retry_tiles(&self) {
        self.store
            .borrow_mut()
            .retain(|k, v| !(matches!(k, Key::Tile(_)) && matches!(v.value, Cached::Error(_))));
    }
    pub fn retry(&self, url: &str) {
        self.store.borrow_mut().retain(|k, v| {
            !(matches!(k,Key::Image(path,..)|Key::Artwork(path,_)|Key::Thumbnail(path,_)|Key::Preview(path) if path==url)
                && matches!(v.value, Cached::Error(_)))
        })
    }
}

pub enum Slide {
    Ready(eg::TextureHandle, Option<files::Attachment>),
    // Hold URLs, not twenty pinned full-size textures. The viewer only
    // requests the selected photo and reuses a cached preview while waiting.
    Gallery {
        preview: String,
        original: Option<String>,
    },
}
impl Slide {
    pub fn load(&self, media: &Media, ctx: &eg::Context) -> Load<eg::TextureHandle> {
        match self {
            Self::Ready(texture, _) => Load::Ready(texture.clone()),
            Self::Gallery { preview, original } => {
                let Some(url) = original else {
                    return media.preview_image(preview, 768, true, Some(ctx));
                };
                let high = media.preview_image(url, 1920, true, Some(ctx));
                if matches!(high, Load::Ready(_)) {
                    return high;
                }
                let low =
                    media.preview_image(preview, 768, matches!(high, Load::Failed(_)), Some(ctx));
                if matches!(low, Load::Ready(_)) || matches!(high, Load::Failed(_)) {
                    low
                } else {
                    high
                }
            }
        }
    }
}
pub struct Viewer {
    pub motion: crate::motion::Photo,
    pub slides: Vec<Slide>,
    pub current: usize,
    pub zoom: f32,
    pub pan: eg::Vec2,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearby_movies_prefetch_but_only_visible_frames_wake_the_window() {
        let ctx = eg::Context::default();
        let mut media = Media::default();
        let (tx, rx) = std::sync::mpsc::sync_channel(2);
        media.queued = Some(tx);
        let url = "/uploads/animated.gif";
        let offscreen = eg::Rect::from_min_size(eg::pos2(0., -50.), eg::Vec2::splat(32.));
        let visible = offscreen.translate(eg::vec2(0., 80.));
        let _ = ctx.run_ui(Default::default(), |ui| {
            let _ = media.image_in(ui, offscreen, url, None, 1536, true);
        });
        let key = rx.try_recv().unwrap().key;
        let texture = |name| {
            ctx.load_texture(
                name,
                eg::ColorImage::filled([8, 8], crate::C::WHITE),
                Default::default(),
            )
        };
        let (first, next) = (texture("first"), texture("next"));
        media.store.get_mut().get_mut(&key).unwrap().value = Cached::Movie(Movie {
            frames: vec![(first.clone(), 100), (next.clone(), 100)],
            duration: 200,
            pixels: 128,
        });
        let mut tick = 0;
        let mut frame = |rect, minimized, expected: &eg::TextureHandle| {
            tick += 1;
            let mut input = eg::RawInput {
                time: Some(tick as f64 + 0.15),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&eg::ViewportId::ROOT)
                .unwrap()
                .minimized = Some(minimized);
            let out = ctx.run_ui(input, |ui| {
                let Load::Ready(tex) = media.image_in(ui, rect, url, None, 1536, true) else {
                    panic!("already prefetched")
                };
                assert_eq!(tex.id(), expected.id());
            });
            out.viewport_output[&eg::ViewportId::ROOT].repaint_delay
        };
        for _ in 0..4 {
            frame(offscreen, false, &first);
        }
        assert_eq!(frame(offscreen, false, &first), Duration::MAX);
        assert!(frame(visible, false, &next) <= Duration::from_millis(100));
        assert_eq!(frame(visible, true, &first), Duration::MAX);
        assert!(frame(visible, false, &next) <= Duration::from_millis(100));
        assert_eq!(frame(offscreen, false, &first), Duration::MAX);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn browsing_limits_thumbnail_work_and_reuses_cached_chat_images() {
        let mut media = Media::default();
        let (tx, rx) = std::sync::mpsc::sync_channel(20);
        media.queued = Some(tx);
        for n in 0..20 {
            let _ = media.thumbnail(&format!("/uploads/image{n}.png"), None);
        }
        assert_eq!(rx.try_iter().count(), 2);
        let ctx = eg::Context::default();
        let image = ctx.load_texture(
            "first",
            eg::ColorImage::filled([8, 8], crate::C::WHITE),
            Default::default(),
        );
        let id = image.id();
        let key = Key::Image("/uploads/reuse.png".into(), None, 1536);
        let now = Instant::now();
        media.store.get_mut().insert(
            key,
            Entry {
                value: Cached::Movie(Movie {
                    frames: vec![(image, 0)],
                    duration: 0,
                    pixels: 64,
                }),
                used: now,
                created: now,
            },
        );
        assert!(
            matches!(media.thumbnail("/uploads/reuse.png",None), Load::Ready(texture) if texture.id() == id)
        );
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn inactive_servers_shed_old_textures_but_keep_metadata_and_inflight_work() {
        let mut media = Media::default();
        let now = Instant::now();
        for n in 0..8 {
            let used = now - Duration::from_secs(8 - n);
            media.store.get_mut().insert(
                Key::Image(format!("photo-{n}"), None, 800),
                Entry {
                    value: Cached::Movie(Movie {
                        frames: vec![],
                        duration: 0,
                        pixels: 2 * MIB,
                    }),
                    used,
                    created: used,
                },
            );
        }
        media.store.get_mut().insert(
            Key::Custom,
            Entry {
                value: Cached::Pending(0),
                used: now,
                created: now,
            },
        );
        media.store.get_mut().insert(
            Key::Preview("preview".into()),
            Entry {
                value: Cached::Error("unavailable".into()),
                used: now - PARK_AFTER,
                created: now,
            },
        );
        media.background(true);
        assert_eq!(media.budget(now), ACTIVE_PIXELS);
        media.background(false);
        assert_eq!(media.budget(now + PARK_AFTER * 2), ACTIVE_PIXELS);
        assert_eq!(media.store.get_mut().len(), 10);
        media.background(true);
        assert_eq!(media.budget(now + PARK_AFTER * 2), PARKED_PIXELS);
        let store = media.store.get_mut();
        assert_eq!(store.len(), 3);
        assert!(store.contains_key(&Key::Image("photo-7".into(), None, 800)));
        assert!(store.contains_key(&Key::Custom));
        assert!(store.contains_key(&Key::Preview("preview".into())));
        media.background(false);
        assert_eq!(media.budget(now), ACTIVE_PIXELS);
    }
    #[test]
    fn no_foreign_auth_or_non_http_cards() {
        for url in [
            "javascript:alert(1)",
            "file:///tmp/abc",
            "//bad.invalid",
            "https://user@bad.invalid",
            "data:text/html,text",
        ] {
            assert!(external(url).is_none())
        }
        assert!(bridge("/api/ferry/emote/123456789123456789.gif"));
        assert!(!bridge("/api/ferry/emote/../../bad.gif"));
        let c=Card::parse("https://example.org/watch?a=1&b=2",&serde_json::json!({"siteName":"  Example ","text":" See   this! ","image":"file:///tmp/secret","images":["https://example.org/image.jpg","https://example.org/image.jpg","javascript:alert(1)"]})).unwrap();
        assert_eq!(c.site, "Example");
        assert_eq!(c.detail, "See this!");
        assert_eq!(c.images, ["https://example.org/image.jpg"]);
        assert_eq!(param("a?x=2&b=+"), "a%3Fx%3D2%26b%3D%2B");
    }
    #[test]
    fn raster_and_vector_limits() {
        let img = decode(include_bytes!("../assets/icon.png"), 128).unwrap();
        assert_eq!(img[0].0.size, [128, 128]);
        let safe=br#"<svg width="20" height="10" xmlns="http://www.w3.org/2000/svg"><rect width="20" height="10" fill="red"/></svg>"#;
        assert_eq!(decode(safe, 64).unwrap()[0].0.size, [64, 32]);
        assert!(decode(br#"<svg><image href="file:///bad"/></svg>"#, 64).is_err());
        assert!(decode(b"broken image", 512).is_err());
    }
}

#[cfg(test)]
#[test]
#[ignore = "binds a disposable loopback HTTP fixture"]
fn preview_and_authenticated_images() {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        time::Duration,
    };
    const LINK: &str = "https://example.org/news?id=4&x=2";
    const PHOTO: &str = "https://example.org/header.png";
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let provider = Provider {
        scope: disk::Scope::new(&host, "example"),
        artwork: Default::default(),
        host,
        token: "fixture-only".into(),
        media: Mutex::new(None),
    };
    let server = std::thread::spawn(move || {
        let preview=serde_json::json!({"title":"Photo of the day","siteName":"Example","description":"Our favourite view.","image":PHOTO}).to_string();
        let png = include_bytes!("../assets/icon.png").as_slice();
        let token = "/api/media-token".to_string();
        let proxy = format!("/api/media-proxy?url={}&mt=", param(PHOTO));
        for (path, bearer, status, data) in [
            (
                format!("/api/link-preview?url={}", param(LINK)),
                true,
                "429 Too Many Requests\r\nRetry-After: 7",
                br#"{"error":"Please wait"}"# as &[u8],
            ),
            (
                format!("/api/link-preview?url={}", param(LINK)),
                true,
                "403 Forbidden",
                br#"{"title":"Denied"}"#,
            ),
            (
                format!("/api/link-preview?url={}", param(LINK)),
                true,
                "200 OK",
                preview.as_bytes(),
            ),
            (
                token.clone(),
                true,
                "200 OK",
                br#"{"token":"old","enabled":true}"#,
            ),
            (
                format!("{proxy}old"),
                false,
                "401 Unauthorized",
                b"" as &[u8],
            ),
            (
                token.clone(),
                true,
                "200 OK",
                br#"{"token":"new","enabled":true}"#,
            ),
            (
                format!("{proxy}new"),
                false,
                "200 OK\r\nCache-Control: public, max-age=7200",
                png,
            ),
            ("/uploads/header.png".to_string(), true, "200 OK", png),
            (
                "/uploads/denied.png".to_string(),
                true,
                "403 Forbidden",
                b"" as &[u8],
            ),
            (
                "/uploads/moved.png".to_string(),
                true,
                "302 Found",
                b"" as &[u8],
            ),
            (token.clone(), true, "200 OK", br#"{"enabled":false}"#),
            (
                token,
                true,
                "200 OK",
                br#"{"token":"third","enabled":true}"#,
            ),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut reader = BufReader::new(&stream).lines();
            assert_eq!(
                reader.next().unwrap().unwrap(),
                format!("GET {path} HTTP/1.1")
            );
            let headers = reader
                .map(|s| s.unwrap().to_lowercase())
                .take_while(|s| !s.is_empty())
                .collect::<Vec<_>>();
            assert_eq!(
                headers.iter().any(|s| s.starts_with("authorization:")),
                bearer
            );
            if bearer {
                assert!(headers
                    .iter()
                    .any(|s| s == "authorization: bearer fixture-only"))
            }
            let redirect = if status.starts_with("302") {
                "Location: https://invalid.invalid/blocked\r\n"
            } else {
                ""
            };
            write!(
                stream,
                "HTTP/1.1 {status}\r\n{redirect}Content-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            )
            .unwrap();
            stream.write_all(data).unwrap();
        }
    });
    let get = |key| {
        provider.run(&Job {
            key,
            cipher: None,
            cache_generation: disk::DISK.generation(),
        })
    };
    assert!(
        matches!(get(Key::Preview(LINK.into())), Ok(Outcome::PreviewLimited(delay)) if delay == Duration::from_secs(7))
    );
    assert!(get(Key::Preview(LINK.into())).is_err());
    let Outcome::Preview(card) = get(Key::Preview(LINK.into())).unwrap() else {
        panic!()
    };
    assert_eq!(card.title, "Photo of the day");
    assert_eq!(card.detail, "Our favourite view.");
    assert_eq!(card.images, [PHOTO]);
    for key in [
        Key::Artwork(card.images[0].clone(), 96),
        Key::Image("/uploads/header.png".into(), None, 96),
    ] {
        let Outcome::Image(pics) = get(key).unwrap() else {
            panic!()
        };
        assert_eq!(pics[0].0.size, [96, 96]);
    }
    assert!(provider.fetch("/uploads/denied.png").is_err());
    assert!(provider.fetch("/uploads/moved.png").is_err());
    let relaunch = || {
        Provider {
            scope: disk::Scope::new(&provider.host, "example"),
            host: provider.host.clone(),
            token: provider.token.clone(),
            artwork: Default::default(),
            media: Mutex::new(None),
        }
        .run(&Job {
            key: Key::Artwork(PHOTO.into(), 120),
            cipher: None,
            cache_generation: disk::DISK.generation(),
        })
    };
    assert!(
        relaunch().is_err(),
        "disabled proxy must also block cached artwork"
    );
    assert!(
        matches!(relaunch(), Ok(Outcome::Image(_))),
        "reuse approved artwork without a second image request"
    );
    server.join().unwrap();
}

#[cfg(test)]
mod stability {
    use super::*;
    use crate::{theme, App, C};
    use serde_json::json;

    fn image(ctx: &eg::Context, dims: [usize; 2]) -> Cached {
        let tex = ctx.load_texture(
            "preview",
            eg::ColorImage::filled(dims, C::WHITE),
            Default::default(),
        );
        Cached::Movie(Movie {
            frames: vec![(tex, 0)],
            duration: 0,
            pixels: dims[0] * dims[1],
        })
    }

    #[test]
    fn compact_and_full_profile_editors_share_one_photo_with_all_five_masks() {
        let ctx = eg::Context::default();
        theme::fonts(&ctx);
        theme::Palette::default().apply(&ctx);
        let path = "/uploads/avatar.png";
        let mut app = App {
            connected: true,
            identity: json!({"id": 7, "username":"Avery", "avatar":path, "avatarShape":"hex"}),
            ..App::default()
        };
        app.profiles.card = Some(app.identity.clone());
        app.start_profile_edit();
        let value = image(&ctx, [192, 128]);
        let Cached::Movie(ref movie) = value else {
            unreachable!()
        };
        let id = movie.frames[0].0.id();
        let now = Instant::now();
        app.media.store.get_mut().insert(
            Key::Image(path.into(), None, 384),
            Entry {
                value,
                used: now,
                created: now,
            },
        );
        for size in [eg::vec2(520., 480.), eg::vec2(990., 756.)] {
            let mut render = || {
                ctx.run_ui(
                    eg::RawInput {
                        screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |root| app.profile_dialog(root.ctx(), theme::Palette::default()),
                )
            };
            for _ in 0..3 {
                let _ = render();
            }
            let photos = render()
                .shapes
                .iter()
                .filter(|s| s.shape.texture_id() == id)
                .count();
            assert_eq!(photos, 6, "header and five shape previews at {size:?}");
            assert_eq!(app.media.store.borrow().len(), 1);
        }
    }

    #[test]
    fn sticker_renders_as_a_texture_in_the_feed_and_when_restored() {
        let ctx = eg::Context::default();
        theme::fonts(&ctx);
        let path = "/uploads/stickers/wave.webp";
        let mut app = App {
            draft: path.into(),
            ..App::default()
        };
        let value = image(&ctx, [112, 90]);
        let Cached::Movie(ref movie) = value else {
            unreachable!()
        };
        let id = movie.frames[0].0.id();
        let now = Instant::now();
        app.media.store.get_mut().insert(
            Key::Image(path.into(), None, files::STICKER_SIZE),
            Entry {
                value,
                used: now,
                created: now,
            },
        );
        for restored in [false, true] {
            let out = ctx.run_ui(eg::RawInput::default(), |root| {
                eg::CentralPanel::default().show_inside(root, |ui| {
                    let p = theme::Palette::default();
                    if restored {
                        app.input_bar(ui, p);
                    } else {
                        app.message_content(ui, p, &json!({"content":path}), 15.);
                    }
                });
            });
            assert!(!out
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, eg::Shape::Text(t) if t.galley.text().contains(path))));
            assert!(ctx.tessellate(out.shapes, out.pixels_per_point).iter().any(|p| matches!(
                &p.primitive, eg::epaint::Primitive::Mesh(m) if m.texture_id == id && !m.vertices.is_empty()
            )));
        }
    }

    #[test]
    fn previews_never_move_the_next_message() {
        let ctx = eg::Context::default();
        theme::fonts(&ctx);
        let app = App::default();
        let url = "https://example.org/article";
        let upload = "/uploads/photo.png";
        let remote = "https://example.org/image.jpg";
        let messages = [
            json!({"content":upload}),
            json!({"id":8,"content":format!("{upload}\n/uploads/movie.mp4\n{upload}")}),
            json!({"content":url}),
            json!({"content":remote}),
        ];
        let put = |key, value| {
            let now = Instant::now();
            app.media.store.borrow_mut().insert(
                key,
                Entry {
                    value,
                    used: now,
                    created: now,
                },
            );
        };
        let measure = |width: f32| {
            let mut positions = Vec::new();
            let input = eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(width, 1200.),
                )),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |root| {
                eg::CentralPanel::default().show_inside(root, |ui| {
                    positions.clear();
                    for (idx, m) in messages.iter().enumerate() {
                        ui.push_id(idx, |ui| {
                            app.message_content(ui, theme::Palette::default(), m, 15.)
                        });
                        positions.push(ui.next_widget_position().y);
                    }
                });
            });
            positions
        };
        for width in [232., 310., 580.] {
            app.media.store.borrow_mut().clear();
            let reference = measure(width);
            let [single, grid, rich_link, remote_photo] = reference[..] else {
                panic!("expected a position for each row")
            };
            assert!(
                single > 90. && grid - single > 110.,
                "{width}: {reference:?}"
            );
            assert!(
                rich_link - grid > 130. && remote_photo - rich_link > 90.,
                "{width}: {reference:?}"
            );
            let photo = Key::Image(upload.into(), None, 1536);
            let preview = Key::Preview(url.into());
            let thumb = Key::Artwork(remote.into(), 768);
            put(photo.clone(), image(&ctx, [48, 520]));
            put(preview.clone(), Cached::Info(Arc::new(Card::parse(url,&json!({"title":"A long title ".repeat(15),"description":"Details ".repeat(40),"image":remote})).unwrap())));
            assert_eq!(reference, measure(width));
            put(thumb.clone(), image(&ctx, [800, 30]));
            assert_eq!(reference, measure(width));
            for key in [photo, preview, thumb] {
                put(key, Cached::Error("Retry".into()));
            }
            assert_eq!(reference, measure(width));
            for path in [upload, url, remote] {
                app.media.retry(path);
            }
            assert_eq!(reference, measure(width));
            put(
                Key::Preview(url.into()),
                Cached::Info(Arc::new(
                    Card::parse(url, &json!({"title":"Text only"})).unwrap(),
                )),
            );
            assert_eq!(reference, measure(width));
        }
    }
}
#[cfg(test)]
mod preview_tests;
