//! Attachments use explicitly selected local files and same-origin upload URLs.
use crate::{chat::preview, eg, protocol, s, App};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};
const LIMIT: u64 = 32 * 1024 * 1024;

fn valid(path: &str) -> bool {
    path.strip_prefix("/uploads/").is_some_and(|v| {
        !v.is_empty()
            && !v.starts_with('.')
            && !v.contains("..")
            && v.len() <= 300
            && v.bytes()
                .all(|x| x.is_ascii_alphanumeric() || b".-_".contains(&x))
    })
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
}
pub fn parse(line: &str) -> Option<Attachment> {
    let line = line.trim();
    let (name, path) = if line.starts_with("/uploads/") {
        (line.strip_prefix("/uploads/")?, line)
    } else {
        let (name, target) = line
            .strip_prefix("[file:")?
            .strip_suffix(')')?
            .split_once("](")?;
        (name, target.split('|').next()?)
    };
    if !valid(path) {
        return None;
    }
    let image = matches!(
        path.rsplit('.').next()?.to_ascii_lowercase().as_str(),
        "png" | "webp" | "jpg" | "jpeg" | "gif"
    );
    Some(Attachment {
        name: safe_name(name),
        path: path.into(),
        image,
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
        "txt" => "text/plain",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "zip" => "application/zip",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}
pub fn upload(host: &str, token: &str, file: &Path) -> Result<String, String> {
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
    let name = safe_name(&file.file_name().unwrap_or_default().to_string_lossy());
    let hash = Sha256::digest(&bytes)
        .iter()
        .take(16)
        .map(|v| format!("{v:02x}"))
        .collect::<String>();
    let boundary = format!("----Haven{hash}");
    let mut body=format!("--{boundary}\r\nContent-Disposition: form-data; name=\"scope\"\r\n\r\nchannel\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: {}\r\n\r\n",mime(&name)).into_bytes();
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
        .limit(LIMIT)
        .read_to_vec()
        .map_err(|_| "File unavailable or larger than 32 MiB.".into())
}
enum Done {
    Uploaded(Value),
    Saved,
    Picture(eg::ColorImage),
}
#[derive(Default)]
pub struct Files {
    pub pending: Option<PathBuf>,
    active: Option<Receiver<Result<Done, String>>>,
    pub image: Option<eg::TextureHandle>,
    pub note: String,
}
impl Files {
    pub fn busy(&self) -> bool {
        self.active.is_some()
    }
}
impl App {
    pub fn begin_upload(&mut self, path: PathBuf, mut body: Value) {
        let host = self.host.clone();
        let token = self.token.clone();
        let (tx, rx) = mpsc::channel();
        self.files.active = Some(rx);
        self.files.note = "Uploading…".into();

        std::thread::spawn(move || {
            let result = upload(&host, &token, &path).map(|line| {
                let content = s(&body, "content");
                body["content"] = json!(if content.is_empty() {
                    line
                } else {
                    format!("{content}\n{line}")
                });
                let _ = tx.send(Ok(Done::Uploaded(body)));
            });
            if let Err(e) = result {
                let _ = tx.send(Err(e));
            }
        });
    }
    pub fn retrieve(&mut self, file: Attachment, previewing: bool) {
        if self.files.busy() {
            return;
        }
        let destination = if previewing {
            None
        } else {
            let Some(p) = rfd::FileDialog::new().set_file_name(&file.name).save_file() else {
                return;
            };
            Some(p)
        };
        let host = self.host.clone();
        let token = self.token.clone();
        self.files.note = "Downloading…".into();
        let (tx, rx) = mpsc::channel();
        self.files.active = Some(rx);
        std::thread::spawn(move || {
            let fetch = || -> Result<Done, String> {
                let data = download(&host, &token, &file.path)?;
                if let Some(path) = destination {
                    let mut out = fs::File::create_new(path)
                        .map_err(|_| "Choose an unused writable filename.")?;
                    out.write_all(&data)
                        .map_err(|_| "Could not save the complete file.")?;
                    return Ok(Done::Saved);
                }
                let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
                    .with_guessed_format()
                    .map_err(|_| "Not an image.")?;
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(8192);
                limits.max_image_height = Some(8192);
                limits.max_alloc = Some(96 * 1024 * 1024);
                reader.limits(limits);
                let img = reader.decode().map_err(|_| "Cannot preview this image.")?;
                let img = if img.width() > 1560 || img.height() > 1200 {
                    img.thumbnail(1560, 1200)
                } else {
                    img
                }
                .to_rgba8();
                Ok(Done::Picture(eg::ColorImage::from_rgba_unmultiplied(
                    [img.width() as usize, img.height() as usize],
                    img.as_raw(),
                )))
            };
            let _ = tx.send(fetch());
        });
    }
    pub fn poll_files(&mut self, ctx: &eg::Context) {
        if let Some(outcome) = self.files.active.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.files.active = None;
            self.files.note.clear();
            match outcome {
                Ok(Done::Saved) => self.files.note = "File saved.".into(),
                Ok(Done::Uploaded(payload)) => {
                    if payload["code"] == self.active["code"] && self.can_post() {
                        self.emit("send-message", payload);
                    } else if let Some(ch) = payload["code"].as_str() {
                        self.nav
                            .drafts
                            .entry(ch.into())
                            .or_default()
                            .push_str(s(&payload, "content"));
                        self.files.note =
                            "Channel changed. Attachment stored with the original draft.".into();
                    }
                }
                Ok(Done::Picture(img)) => {
                    self.files.image =
                        Some(ctx.load_texture("file-preview", img, Default::default()))
                }
                Err(msg) => self.status = msg,
            }
        }
        if let Some(tex) = &self.files.image {
            let response = eg::Modal::new("file".into()).show(ctx, |ui| {
                let size = tex.size_vec2();
                let max = ctx.screen_rect().size() - eg::vec2(70., 100.);
                let scale = (max.x / size.x).min(max.y / size.y).min(1.);
                ui.image((tex.id(), size * scale));
                ui.button("Close").clicked()
            });
            if response.should_close() || response.inner {
                self.files.image = None;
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
