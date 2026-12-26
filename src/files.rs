//! Attachments use explicitly selected local files and same-origin upload URLs.
mod batch;
use crate::{chat::preview, dm::Cipher, flag, protocol, s, App};
pub(crate) use batch::{transfer, video_path};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};
const LIMIT: u64 = 32 * 1024 * 1024;

pub fn valid(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/uploads/") else {
        return false;
    };
    rest.len() <= 420
        && rest.matches('/').count() <= 1
        && rest.split('/').all(|segment| {
            !segment.is_empty()
                && segment.len() <= 250
                && !segment.starts_with('.')
                && !segment.contains("..")
                && segment
                    .bytes()
                    .all(|x| x.is_ascii_alphanumeric() || b".-_".contains(&x))
        })
}

pub(crate) const STICKER_SIZE: u32 = 350;
pub(crate) fn sticker(path: &str) -> bool {
    path.starts_with("/uploads/stickers/") && valid(path) && image_path(path)
}

pub fn image_path(path: &str) -> bool {
    matches!(
        path.rsplit('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "png" | "webp" | "jpg" | "jpeg" | "gif" | "bmp" | "svg"
    )
}
fn safe_name(value: &str) -> String {
    let name = value
        .chars()
        .filter(|c| {
            !c.is_control()
                && !"/\\[]()<>:;?*\"|".contains(*c)
                && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .take(170)
        .collect::<String>();
    let clean = name.trim().trim_start_matches('.');
    if clean.is_empty() {
        "attachment".into()
    } else {
        clean.into()
    }
}
#[derive(Clone, Debug)]
pub struct Attachment {
    pub name: String,
    pub path: String,
    pub image: bool,
    pub encrypted: bool,
    pub epoch: Option<u32>,
}
impl Attachment {
    pub(crate) fn video(&self) -> bool {
        // Haven's browser recorder and ordinary movies can both use
        // WebM. Keep a labelled voice note on the one-click audio path.
        let voice = self
            .name
            .get(..14)
            .is_some_and(|p| p.eq_ignore_ascii_case("voice-message-"))
            && self
                .name
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("webm"));
        !self.image && !voice && (video_path(&self.name) || video_path(&self.path))
    }
    pub(crate) fn audio(&self) -> bool {
        !self.image && (crate::notes::audio(&self.name) || crate::notes::audio(&self.path))
    }
}
#[cfg(test)]
pub fn parse(line: &str) -> Option<Attachment> {
    parse_at(line, "")
}
pub fn parse_at(line: &str, host: &str) -> Option<Attachment> {
    let line = line.trim();
    if let Some(payload) = line.strip_prefix("e2e-img:") {
        let (mime, path) = payload.split_once(':')?;
        let ext = match mime {
            "image/jpeg" => "jpg",
            "image/png" => "png",
            "image/webp" => "webp",
            "image/gif" => "gif",
            "image/svg+xml" => "svg",
            _ => return None,
        };
        return valid(path).then(|| Attachment {
            name: format!("image.{ext}"),
            path: path.into(),
            image: true,
            encrypted: true,
            epoch: None,
        });
    }
    if let Some(payload) = line.strip_prefix("e2e-file:") {
        let v: Value = serde_json::from_str(payload).ok()?;
        let path = s(&v, "url");
        return valid(path).then(|| Attachment {
            name: safe_name(s(&v, "name")),
            path: path.into(),
            image: false,
            encrypted: true,
            epoch: None,
        });
    }
    let (label, target) = if let Some(body) = line
        .strip_prefix("[file:")
        .or_else(|| line.strip_prefix("!["))
    {
        let (name, rest) = body.strip_suffix(')')?.split_once("](")?;
        (Some(name), rest.split('|').next()?)
    } else {
        (None, line)
    };
    let target = target.strip_prefix(host).unwrap_or(target);
    // Some avatars and old uploads include a cache version. Never accept
    // arbitrary query strings, fragments or redirects as authenticated paths.
    let path = target
        .split_once("?v=")
        .filter(|(_, v)| {
            !v.is_empty()
                && v.len() < 40
                && v.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
        .map_or(target, |(p, _)| p);
    if !valid(path) {
        return None;
    }
    let name = label
        .filter(|s| !s.is_empty())
        .unwrap_or(path.rsplit('/').next()?);
    Some(Attachment {
        name: safe_name(name),
        path: path.into(),
        image: image_path(path) || image_path(name),
        encrypted: false,
        epoch: None,
    })
}
fn mime(name: &str) -> &'static str {
    match name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "txt" => "text/plain",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "ogv" => "video/ogg",
        "mkv" => "video/x-matroska",
        "zip" => "application/zip",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}
#[cfg(test)]
pub fn upload(host: &str, token: &str, file: &Path) -> Result<String, String> {
    send_one(host, token, &Pending::Disk(file.into()), None, LIMIT)
}
#[derive(Clone)]
pub enum Pending {
    Batch(Vec<batch::Part>),
    Disk(PathBuf),
    Pasted(std::sync::Arc<[u8]>),
    Note(std::sync::Arc<[u8]>),
    Edited {
        bytes: std::sync::Arc<[u8]>,
        jpeg: bool,
    },
}
impl Pending {
    pub(crate) fn resident_bytes(&self) -> usize {
        match self {
            Self::Batch(items) => items
                .iter()
                .map(|i| i.file.resident_bytes() + i.tags.len())
                .sum(),
            Self::Disk(_) => 0,
            Self::Pasted(v) | Self::Note(v) | Self::Edited { bytes: v, .. } => v.len(),
        }
    }
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        match self {
            Self::Batch(_) => Err("Choose one attachment first.".into()),
            Self::Disk(path) => read(path),
            Self::Pasted(v) | Self::Note(v) | Self::Edited { bytes: v, .. } => Ok(v.to_vec()),
        }
    }
    pub fn same_source(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Batch(a), Self::Batch(b)) => Self::same_batch(a, b),
            (Self::Disk(a), Self::Disk(b)) => a == b,
            (Self::Pasted(a), Self::Pasted(b))
            | (Self::Note(a), Self::Note(b))
            | (Self::Edited { bytes: a, .. }, Self::Edited { bytes: b, .. }) => {
                std::sync::Arc::ptr_eq(a, b)
            }
            _ => false,
        }
    }
    pub fn editable(&self) -> bool {
        let name = self.name();
        matches!(mime(&name), "image/png" | "image/webp" | "image/jpeg")
            || name.to_lowercase().ends_with(".bmp")
    }
    pub fn name(&self) -> String {
        match self {
            Self::Batch(items) if items.len() == 1 => items[0].file.name(),
            Self::Batch(items) => format!("{} attachments", items.len()),
            Self::Disk(file) => safe_name(&file.file_name().unwrap_or_default().to_string_lossy()),
            Self::Note(_) => "Voice note.wav".into(),
            Self::Pasted(_) => "pasted-image.png".into(),
            Self::Edited { jpeg: true, .. } => "edited-image.jpg".into(),
            Self::Edited { jpeg: false, .. } => "edited-image.png".into(),
        }
    }
}
pub(crate) fn read(file: &Path) -> Result<Vec<u8>, String> {
    let input = fs::File::open(file).map_err(|_| "Couldn’t open the file.")?;
    if !input
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= LIMIT)
    {
        return Err("Select a regular file up to 32 MiB.".into());
    }
    let mut bytes = Vec::new();
    input
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Couldn’t read the attachment.")?;
    if bytes.len() as u64 > LIMIT || bytes.is_empty() {
        return Err("The attachment is empty or too large.".into());
    }
    Ok(bytes)
}
fn send_one(
    host: &str,
    token: &str,
    file: &Pending,
    key: Option<&Cipher>,
    limit: u64,
) -> Result<String, String> {
    let mut bytes = file.bytes()?;
    if bytes.is_empty() || bytes.len() as u64 > limit {
        return Err(format!("Select a file up to {} MiB.", limit / 1024 / 1024));
    }
    let name = file.name();
    let size = bytes.len();
    let content_type = mime(&name);
    let picture = content_type.starts_with("image/");
    let (wire_name, media_type, scope) = if let Some(key) = key {
        bytes = key.seal(&bytes)?;
        (
            if picture {
                "e2e-image.enc"
            } else {
                "e2e-file.enc"
            },
            "application/octet-stream",
            "dm",
        )
    } else {
        (name.as_str(), content_type, "channel")
    };
    let hash = Sha256::digest(&bytes)
        .iter()
        .take(16)
        .map(|v| format!("{v:02x}"))
        .collect::<String>();
    let boundary = format!("----Haven{hash}");
    let mut body=format!("--{boundary}\r\nContent-Disposition: form-data; name=\"scope\"\r\n\r\n{scope}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{wire_name}\"\r\nContent-Type: {media_type}\r\n\r\n").into_bytes();
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let mut res = protocol::http()
        .post(format!("{host}/api/upload-file"))
        .header("Authorization", format!("Bearer {token}"))
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .send(&body)
        .map_err(|_| "Upload failed. Check your connection.")?;
    let ok = res.status().is_success();
    let reply: Value = res
        .body_mut()
        .with_config()
        .limit(262144)
        .read_json()
        .map_err(|_| "Unexpected upload response.")?;
    let url = s(&reply, "url");
    if !ok || !valid(url) {
        return Err(preview(
            reply["error"].as_str().unwrap_or("Server refused upload."),
            200,
        ));
    }
    if key.is_some() {
        return Ok(if picture {
            format!("e2e-img:{content_type}:{url}")
        } else {
            format!(
                "e2e-file:{}",
                json!({"mime":content_type,"size":size,"url":url,"name":name})
            )
        });
    }
    if reply["isImage"] == true {
        Ok(url.into())
    } else {
        Ok(format!(
            "[file:{name}]({url}|{:.1} KB)",
            bytes.len() as f32 / 1024.
        ))
    }
}
pub fn download(host: &str, token: &str, path: &str) -> Result<Vec<u8>, String> {
    download_limited(host, token, path, LIMIT)
}
pub(crate) fn download_limited(
    host: &str,
    token: &str,
    path: &str,
    limit: u64,
) -> Result<Vec<u8>, String> {
    let limit = limit.min(LIMIT);
    if !valid(path) {
        return Err("Bad upload path.".into());
    }
    let mut res = protocol::http()
        .get(format!("{host}{path}"))
        .header("Authorization", format!("Bearer {token}"))
        .call()
        .map_err(|_| "Download failed.")?;
    if !res.status().is_success() {
        return Err("This file is unavailable or still processing.".into());
    }
    res.body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|_| {
            format!(
                "File unavailable or larger than {} MiB.",
                limit / 1024 / 1024
            )
        })
}
enum Done {
    Uploaded(Value, Option<[u8; 32]>),
    Saved,
}
#[derive(Default)]
pub struct Files {
    pub(crate) limits: batch::Limits,
    pub(crate) selected: usize,
    upload_owner: Option<std::sync::Arc<()>>,
    delivery: crate::composer::Delivery,
    pub pending: Option<Pending>,
    pub picture: crate::picture::Workspace,
    pasting: Option<Receiver<Result<Pending, String>>>,
    pub backup: Option<(String, String)>,
    active: Option<Receiver<Result<Done, String>>>,
    uploading: Option<std::sync::Arc<Pending>>,
    pub attachments: std::collections::HashMap<String, Pending>,
    pub note: String,
}
impl Files {
    pub fn busy(&self) -> bool {
        self.active.is_some() || self.pasting.is_some()
    }
    pub fn paste(&mut self, ctx: crate::eg::Context) {
        if !self.accepts_more() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pasting = Some(rx);
        self.note = "Preparing clipboard image…".into();
        std::thread::spawn(move || {
            let _ = tx.send(crate::composer::clipboard());
            ctx.request_repaint();
        });
    }
    pub fn leave_draft(&mut self) {
        self.selected = 0;
        self.upload_owner = None;
        if self.pasting.take().is_some() {
            self.note.clear();
        }
        self.picture = Default::default();
    }
}
impl App {
    pub fn begin_upload(&mut self, path: Pending, mut body: Value) {
        let cipher = self.dm.cipher(&self.active).cloned();
        if flag(&self.active, "is_dm") && cipher.is_none() {
            self.files.pending = Some(path);
            self.status = "Unlock this conversation first.".into();
            return;
        }
        self.files.backup = Some((s(&body, "code").into(), s(&body, "content").into()));
        self.files.delivery = crate::composer::Delivery::from_payload(&body);
        let host = self.host.clone();
        let token = self.token.clone();
        let (tx, rx) = mpsc::channel();
        self.files.active = Some(rx);
        self.files.note = "Uploading…".into();
        let path = std::sync::Arc::new(path);
        self.files.uploading = Some(path.clone());
        let limits = self.files.limits;
        let owner =
            std::sync::Arc::downgrade(self.files.upload_owner.insert(std::sync::Arc::new(())));
        let wake = self.wake.clone();

        std::thread::spawn(move || {
            let result =
                transfer(&host, &token, &path, cipher.as_ref(), limits, owner).map(|result| {
                    let line = result.lines;
                    if !result.tags.is_empty() {
                        body["mediaTags"] = json!(result.tags);
                    }
                    let content = s(&body, "content");
                    body["content"] = json!(if content.is_empty() {
                        line
                    } else {
                        format!("{content}\n{line}")
                    });
                    let _ = tx.send(Ok(Done::Uploaded(body, cipher.as_ref().map(Cipher::id))));
                });
            if let Err(e) = result {
                let _ = tx.send(Err(e));
            }
            wake.request();
        });
    }
    pub fn retrieve(&mut self, file: Attachment) {
        if self.files.busy() {
            return;
        }
        let Some(path) = rfd::FileDialog::new().set_file_name(&file.name).save_file() else {
            return;
        };
        let host = self.host.clone();
        let token = self.token.clone();
        let key = if file.encrypted {
            self.dm.file_key(&self.active, file.epoch).cloned()
        } else {
            None
        };
        if file.encrypted && key.is_none() {
            self.status = "Unlock this attachment first.".into();
            return;
        }
        self.files.note = "Downloading…".into();
        let (tx, rx) = mpsc::channel();
        self.files.active = Some(rx);
        std::thread::spawn(move || {
            let fetch = || -> Result<Done, String> {
                let data = download(&host, &token, &file.path)?;
                let data = if let Some(key) = key {
                    key.open(&data)?
                } else {
                    data
                };
                let mut out = fs::File::create_new(path)
                    .map_err(|_| "Choose an unused writable filename.")?;
                out.write_all(&data)
                    .map_err(|_| "Could not save the complete file.")?;
                Ok(Done::Saved)
            };
            let _ = tx.send(fetch());
        });
    }
    pub fn poll_files(&mut self) {
        use std::sync::mpsc::TryRecvError;
        if let Some(rx) = &self.files.pasting {
            let result = match rx.try_recv() {
                Ok(value) => value,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("Couldn’t read this image.".into()),
            };
            self.files.pasting = None;
            self.files.note.clear();
            match result {
                Ok(file) => match self.files.append(vec![file]) {
                    Ok(()) => self.nav.composer_focus = true,
                    Err(e) => self.files.note = e,
                },
                Err(e) => self.files.note = e,
            }
        }
        let Some(rx) = &self.files.active else { return };
        let outcome = match rx.try_recv() {
            Ok(v) => v,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("File transfer was interrupted.".into()),
        };
        self.files.active = None;
        self.files.note.clear();
        self.files.note = match outcome {
            Ok(Done::Saved) => "File saved.".into(),
            Ok(Done::Uploaded(mut payload, expected)) => {
                if payload["code"] == self.active["code"]
                    && self.files.upload_owner.take().is_some()
                    && self.files.uploading.as_ref().is_some_and(|file| {
                        self.files
                            .limits
                            .check(file, flag(&self.active, "is_dm"))
                            .is_ok()
                    })
                    && self.can_post()
                    && self.dm.cipher(&self.active).map(Cipher::id) == expected
                {
                    match self
                        .files
                        .delivery
                        .check(self, true)
                        .and_then(|_| self.protect(&mut payload).map_err(Into::into))
                    {
                        Ok(()) => {
                            self.outbox.finish_upload(true);
                            let file = self.files.uploading.take();
                            let content = self
                                .files
                                .backup
                                .take()
                                .map(|(_, text)| text)
                                .unwrap_or_default();
                            self.dispatch_post(payload, content, file);
                            return;
                        }
                        Err(e) => e,
                    }
                } else {
                    "Conversation changed. Attachment returned to its draft.".into()
                }
            }
            Err(msg) => msg,
        };
        self.return_upload();
    }
    pub fn return_upload(&mut self) {
        self.files.upload_owner = None;
        if let Some((code, content)) = self.files.backup.take() {
            // Dropping the receiver prevents a late HTTP result from posting
            // the file after the socket has gone away.
            if self.files.active.take().is_some() {
                self.files.note = "Upload interrupted. Review the draft before sending.".into();
            }
            let file = self.files.uploading.take();
            if self.outbox.finish_upload(false) {
                // An undoable upload keeps its own original draft. Never merge
                // its text, delivery options or file into a newer composition.
                return;
            }
            self.restore_delivery(&code, self.files.delivery);
            let here = self.active["code"] == code;
            let draft = if here {
                &mut self.draft
            } else {
                self.nav.drafts.entry(code.clone()).or_default()
            };
            if !draft.is_empty() && !content.is_empty() {
                draft.insert(0, '\n')
            }
            draft.insert_str(0, &content);
            if let Some(file) = file {
                let value = std::sync::Arc::unwrap_or_clone(file);
                if here {
                    self.files.pending = Some(value)
                } else {
                    self.files.attachments.insert(code, value);
                }
            }
        }
    }
}
#[test]
fn attachment_paths() {
    assert!(parse("[file:sample.txt](/uploads/stored.txt|10 KB)").is_some());
    assert!(parse("/uploads/photo.jpg").unwrap().image);
    for path in [
        "/uploads/../profile",
        "/uploads/%2f",
        "//external/file.exe",
        "/uploads/f?q",
    ] {
        assert!(parse(path).is_none())
    }
    assert_eq!(safe_name("../../a\\b.txt"), "ab.txt")
}

pub(crate) fn profile_upload(
    host: &str,
    token: &str,
    kind: &str,
    bytes: &[u8],
) -> Result<String, String> {
    let field = match kind {
        "avatar" | "banner" | "border" => kind,
        "persona-avatar" => "avatar",
        _ => return Err("Unknown picture type.".into()),
    };
    let ext = match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png) => "png",
        Ok(image::ImageFormat::Jpeg) => "jpg",
        Ok(image::ImageFormat::Gif) => "gif",
        Ok(image::ImageFormat::WebP) => "webp",
        _ => return Err("Choose a PNG, JPEG, GIF or WebP image.".into()),
    };
    let name = format!("{field}.{ext}");
    let boundary = format!("----Haven{}", &crate::dm::digest(bytes)[..32]);
    let mut body=format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: {}\r\n\r\n",mime(&name)).into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let mut res = protocol::http()
        .post(format!("{host}/api/upload-{kind}"))
        .header("Authorization", format!("Bearer {token}"))
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .send(&body)
        .map_err(|_| "Couldn’t update the picture.")?;
    let ok = res.status().is_success();
    let data: Value = res
        .body_mut()
        .with_config()
        .limit(65536)
        .read_json()
        .map_err(|_| "Unexpected upload response.")?;
    if ok && valid(s(&data, "url")) {
        Ok(s(&data, "url").to_string())
    } else {
        Err(preview(
            data["error"].as_str().unwrap_or("Picture rejected."),
            180,
        ))
    }
}

#[test]
fn an_interrupted_upload_cannot_post_after_reconnecting() {
    let mut app = App {
        active: serde_json::json!({"code":"room"}),
        ..Default::default()
    };
    let (send, rx) = mpsc::channel();
    app.files.active = Some(rx);
    app.files.uploading = Some(std::sync::Arc::new(Pending::Pasted(std::sync::Arc::from(
        [42],
    ))));
    app.files.backup = Some(("room".into(), "caption".into()));
    app.draft = "more".into();
    app.return_upload();
    assert_eq!(app.draft, "caption\nmore");
    assert_eq!(app.files.pending.as_ref().unwrap().bytes().unwrap(), [42]);
    assert!(send.send(Ok(Done::Uploaded(Value::Null, None))).is_err());
    assert!(!app.files.busy());
}
