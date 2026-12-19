use super::*;
use crate::widgets::EditMenu as _;
use crate::{files, protocol};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};
use unicode_normalization::UnicodeNormalization;

pub(super) fn pick_image() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
        .pick_file()
}
fn reply(r: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, String> {
    let mut r = r.map_err(|_| "Connection lost. Refresh the library before trying again.")?;
    let code = r.status().as_u16();
    let data = r
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_json::<Value>()
        .unwrap_or_default();
    match code {
        200..=299 => Ok(data),
        401 | 403 => Err("You no longer have permission to make this change.".into()),
        413 => Err("That file is larger than the server allows.".into()),
        507 => {
            Err("The server is low on disk space. Free some space before uploading again.".into())
        }
        _ => Err(format!(
            "Haven declined this image change (HTTP {code}). {}",
            preview(s(&data, "error"), 120)
        )),
    }
}
fn upload(
    host: &str,
    token: &str,
    kind: &str,
    file: &Path,
    meta: Option<(&str, &str)>,
) -> Result<String, String> {
    let bytes = files::read(file)?;
    let mb = match kind {
        "server-icon" => 2,
        "server-banner" => 4,
        "sticker" | "emoji" => 32,
        _ => return Err("Unsupported upload.".into()),
    };
    if bytes.len() > mb * 1024 * 1024 {
        return Err(format!("Choose an image up to {mb} MB."));
    }
    let ext = match image::guess_format(&bytes) {
        Ok(image::ImageFormat::Png) => "png",
        Ok(image::ImageFormat::Jpeg) => "jpeg",
        Ok(image::ImageFormat::WebP) => "webp",
        Ok(image::ImageFormat::Gif) => "gif",
        _ => return Err("Choose a PNG, JPEG, WebP or GIF.".into()),
    };
    let field = if meta.is_some() { kind } else { "image" };
    let boundary = format!("----Haven{}", &crate::dm::digest(&bytes)[..32]);
    let mut body = Vec::new();
    if let Some((name, pack)) = meta {
        for (k, v) in [("name", name), ("pack_name", pack)] {
            if !v.is_empty() {
                if v.chars().any(char::is_control) || v.contains(&boundary) {
                    return Err("Choose a different name.".into());
                }
                body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
            }
        }
    }
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"image.{ext}\"\r\nContent-Type: image/{ext}\r\n\r\n").as_bytes());
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let v = reply(
        protocol::http()
            .post(format!("{host}/api/upload-{kind}"))
            .header("Authorization", format!("Bearer {token}"))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .send(&body),
    )?;
    let url = s(&v, "url");
    if !files::valid(url) {
        return Err("Haven did not return an image path.".into());
    }
    Ok(url.into())
}

pub(super) fn branding(host: &str, token: &str, key: &str, file: &Path) -> Result<String, String> {
    let kind = match key {
        "server_icon" => "server-icon",
        "server_banner" => "server-banner",
        _ => return Err("Invalid branding setting.".into()),
    };
    upload(host, token, kind, file, None)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asset {
    pub name: String,
    pub pack: String,
    pub url: String,
}
fn valid_name(name: &str, sticker: bool) -> bool {
    if sticker {
        return (1..=40).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    }
    static EMOJI: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^[\p{L}\p{Nd}_-][\p{L}\p{Nd}\p{Mn}\p{Mc}_-]+$").unwrap()
    });
    name.chars().count() <= 32
        && !name.chars().any(|c| ('\u{fe00}'..='\u{fe0f}').contains(&c))
        && EMOJI.is_match(name)
}
fn list_endpoint(sticker: bool) -> &'static str {
    if sticker {
        "/api/stickers"
    } else {
        "/api/emojis"
    }
}
pub(crate) fn list(host: &str, token: &str, sticker: bool) -> Result<Vec<Asset>, String> {
    let data = protocol::get_json(host, list_endpoint(sticker), Some(token))?;
    let rows = data[if sticker { "stickers" } else { "emojis" }]
        .as_array()
        .ok_or("Haven did not return a library.")?;
    let mut assets = Vec::new();
    for row in rows.iter().take(5000) {
        let (name, url) = (s(row, "name"), s(row, "url"));
        if !valid_name(name, sticker)
            || !files::valid(url)
            || !files::image_path(url)
            || sticker != url.starts_with("/uploads/stickers/")
        {
            continue;
        }
        assets.push(Asset {
            name: name.into(),
            pack: preview(s(row, "pack_name"), 40),
            url: url.into(),
        });
    }
    Ok(assets)
}
enum Job {
    List,
    Add(PathBuf, String, String),
    Remove(Asset),
}
impl Job {
    fn run(self, host: &str, token: &str, sticker: bool) -> Result<Vec<Asset>, String> {
        let all = list(host, token, sticker)?;
        match self {
            Self::List => return Ok(all),
            Self::Add(file, name, pack) => {
                let name = name.nfc().collect::<String>();
                if !valid_name(&name, sticker) {
                    return Err("Use letters, numbers, underscores and dashes.".into());
                }
                if all.iter().any(|a| a.name.eq_ignore_ascii_case(&name)) {
                    return Err("That name is already in use.".into());
                }
                upload(
                    host,
                    token,
                    if sticker { "sticker" } else { "emoji" },
                    &file,
                    Some((&name, &pack)),
                )?;
            }
            Self::Remove(item) => {
                if !valid_name(&item.name, sticker) || !all.contains(&item) {
                    return Err("The library changed. Refresh it first.".into());
                }
                let mut url = url::Url::parse(&format!("{host}{}", list_endpoint(sticker)))
                    .map_err(|_| "Invalid server address.")?;
                url.path_segments_mut()
                    .map_err(|_| "Invalid server address.")?
                    .push(&item.name);
                let result = reply(
                    protocol::http()
                        .delete(url.as_str())
                        .header("Authorization", format!("Bearer {token}"))
                        .call(),
                )?;
                if result["ok"] != true {
                    return Err("Haven did not confirm removal.".into());
                }
            }
        }
        list(host, token, sticker)
    }
}
#[derive(Default)]
pub(super) struct Library {
    data: Option<Vec<Asset>>,
    job: Option<Receiver<Result<Vec<Asset>, String>>>,
    writing: bool,
    error: String,
    select: Option<PathBuf>,
    name: String,
    pack: String,
    confirm: Option<Asset>,
    query: String,
    limit: usize,
}
impl Library {
    pub fn saving(&self) -> bool {
        self.job.is_some() && self.writing
    }
    pub fn dirty(&self) -> bool {
        self.select.is_some()
    }
    fn start(&mut self, app: &App, sticker: bool, job: Job, ctx: &eg::Context) {
        if !app.can_admin()
            || !app.access_rights.permits(if sticker {
                Section::Stickers
            } else {
                Section::Emoji
            })
            || self.job.is_some()
        {
            return;
        }
        self.error.clear();
        self.writing = !matches!(job, Job::List);
        self.confirm = None;
        let (tx, rx) = mpsc::channel();
        let (host, token, ctx) = (app.host.clone(), app.token.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(job.run(&host, &token, sticker));
            ctx.request_repaint();
        });
        self.job = Some(rx);
    }
    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &App, sticker: bool) {
        if self.data.is_none() && self.job.is_none() && self.error.is_empty() {
            self.start(app, sticker, Job::List, ui.ctx());
        }
        if let Some(job) = &self.job {
            match job.try_recv() {
                Ok(Ok(v)) => {
                    self.data = Some(v);
                    self.limit = 50;
                    self.select = None;
                    self.name.clear();
                }
                Ok(Err(e)) => self.error = e,
                Err(mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                Err(_) => self.error = "Couldn’t contact the library.".into(),
            }
            self.job = None;
        }
        if !self.error.is_empty() {
            ui.colored_label(p.danger, &self.error);
        }
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if w::labeled(
                ui,
                p,
                i::PLUS,
                if sticker { "Add sticker" } else { "Add emoji" },
                true,
                145.,
                34.,
            )
            .clicked()
            {
                if let Some(path) = pick_image() {
                    self.name = path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .nfc()
                        .filter(|c| {
                            (if sticker {
                                c.is_ascii_alphanumeric()
                            } else {
                                c.is_alphanumeric()
                            }) || matches!(c, '-' | '_')
                        })
                        .take(if sticker { 40 } else { 32 })
                        .collect::<String>()
                        .to_lowercase();
                    self.select = Some(path);
                    self.confirm = None;
                }
            }
            if w::tool(ui, p, i::REFRESH_CW, "Refresh library", false).clicked()
                && self.select.is_none()
            {
                action = Some(Job::List);
            }
        });
        if let Some(path) = self.select.clone() {
            w::dim(p).show(ui, |ui| {
                ui.label(preview(
                    &path.file_name().unwrap_or_default().to_string_lossy(),
                    48,
                ));
                ui.horizontal_wrapped(|ui| {
                    ui.edit(
                        eg::TextEdit::singleline(&mut self.name)
                            .desired_width(158.)
                            .hint_text("Name")
                            .char_limit(if sticker { 40 } else { 32 }),
                    );
                    if sticker {
                        ui.edit(
                            eg::TextEdit::singleline(&mut self.pack)
                                .desired_width(140.)
                                .hint_text("Pack · General")
                                .char_limit(40),
                        );
                    }
                    if w::hand(
                        ui.add_enabled(valid_name(&self.name, sticker), eg::Button::new("Upload")),
                    )
                    .clicked()
                    {
                        action = Some(Job::Add(
                            path,
                            if sticker {
                                self.name.to_ascii_lowercase()
                            } else {
                                self.name.clone()
                            },
                            self.pack.trim().to_string(),
                        ));
                    }
                    if w::hand(ui.button("Cancel")).clicked() {
                        self.select = None;
                    }
                });
                ui.label(
                    R::new(if sticker {
                        "Use 1–40 Latin letters, numbers, dashes or underscores."
                    } else {
                        "Use 2–32 letters, numbers, dashes or underscores."
                    })
                    .size(12.)
                    .color(p.muted),
                );
            });
        }
        if let Some(data) = &self.data {
            ui.add_space(8.);
            if ui
                .edit(
                    eg::TextEdit::singleline(&mut self.query)
                        .hint_text("Find by name or pack")
                        .margin(8)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                self.limit = 50;
            }
            let q = self.query.to_lowercase();
            let mut count = 0;
            for item in data.iter().filter(|v| {
                v.name.to_lowercase().contains(&q) || v.pack.to_lowercase().contains(&q)
            }) {
                count += 1;
                if count > self.limit {
                    break;
                }
                ui.push_id(&item.url, |ui| {
                    ui.horizontal(|ui| {
                        let (area, _) =
                            ui.allocate_exact_size(eg::vec2(42., 42.), eg::Sense::hover());
                        if ui.is_rect_visible(area) {
                            if let Some(tex) = app.profile_picture(ui.ctx(), &item.url, 96) {
                                w::picture(ui.painter(), area, &tex, 6);
                            }
                        }
                        let text = if sticker {
                            format!("{}   ·   {}", item.name, item.pack)
                        } else {
                            format!(":{}:", item.name)
                        };
                        ui.add_sized(
                            [ui.available_width() - 56., 42.],
                            eg::Label::new(text).truncate(),
                        );
                        if w::hand(
                            ui.add_enabled_ui(self.select.is_none(), |ui| {
                                w::tool_at(ui, p, i::TRASH_2, "Remove", false, 32., 16., p.danger)
                            })
                            .inner,
                        )
                        .clicked()
                        {
                            self.confirm = Some(item.clone());
                        }
                    });
                    if self.confirm.as_ref() == Some(item) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Remove for everyone?");
                            if w::hand(ui.button("Cancel")).clicked() {
                                self.confirm = None;
                            }
                            if w::hand(ui.button(R::new("Remove").color(p.danger))).clicked() {
                                action = Some(Job::Remove(item.clone()));
                            }
                        });
                    }
                });
            }
            if count == 0 {
                ui.colored_label(p.muted, "No matching images.");
            }
            if count > self.limit && w::hand(ui.button("Show more")).clicked() {
                self.limit += 50;
            }
        }
        if let Some(job) = action {
            self.start(app, sticker, job, ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_emoji_and_sticker_pack_names_have_separate_rules() {
        assert!(valid_name("海風", false) && valid_name("こんにちは", false));
        assert!(!valid_name("海風", true) && valid_name("x", true));
        for invalid in ["x", "a:", "a\u{fe0f}", "../a", "\u{301}a", "/uploads/name"] {
            assert!(!valid_name(invalid, false));
        }
    }
    #[test]
    #[ignore = "uploads and removes temporary images on an admin-enabled loopback server"]
    fn alpha5_server_media() {
        use crate::loopback::{desktop_fixture, reserve_sockets, until};
        assert_eq!(std::env::var("HAVEN_TEST_ADMIN").as_deref(), Ok("1"));
        reserve_sockets(1);
        let mut app = desktop_fixture("HAVEN_TEST_LOGIN");
        until(&mut app, "admin", |a| {
            a.can_admin() && a.access_rights.owner
        });
        for sticker in [true, false] {
            let prefix = if sticker { "test" } else { "海風" };
            let name = format!("{prefix}_{}", std::process::id());
            let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon.png");
            let all = Job::Add(file, name.clone(), "Example".into())
                .run(&app.host, &app.token, sticker)
                .unwrap();
            let item = all.into_iter().find(|v| v.name == name).unwrap();
            if sticker {
                assert_eq!(item.pack, "Example");
            }
            let remaining = Job::Remove(item)
                .run(&app.host, &app.token, sticker)
                .unwrap();
            assert!(remaining.iter().all(|v| v.name != name));
        }
    }
}
