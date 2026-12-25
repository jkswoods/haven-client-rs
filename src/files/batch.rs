//! One composer draft, one acknowledged message. Read and upload one item
//! at a time so a large selection never allocates the whole batch in memory.
use super::*;
use crate::{
    eg, icons as i,
    theme::Palette,
    widgets::{self as w, EditMenu as _},
};
use std::sync::Weak;

#[derive(Clone)]
pub struct Part {
    pub(super) file: Pending,
    spoiler: bool,
    pub(super) tags: String,
}
impl Part {
    fn plain(file: Pending) -> Self {
        Self {
            file,
            spoiler: false,
            tags: String::new(),
        }
    }
    fn marked(&self) -> bool {
        self.spoiler || !self.tags.trim().is_empty()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub count: usize,
    mb: usize,
    pub tags: usize,
    pub len: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            count: 10,
            mb: 25,
            tags: 3,
            len: 20,
        }
    }
}
impl Limits {
    pub(super) fn setting(&mut self, key: &str, value: &Value) {
        let Some(n) = value.as_u64().or_else(|| value.as_str()?.parse().ok()) else {
            return;
        };
        let n = n as usize;
        match key {
            "max_attachments" => self.count = n.clamp(1, 50),
            "max_upload_mb" | "max_upload_mb_effective" => self.mb = n.clamp(1, 32),
            "max_tags_per_attachment" => self.tags = n.clamp(1, 20),
            "max_tag_len" => self.len = n.clamp(1, 50),
            _ => {}
        }
    }
    pub fn tags(self, text: &str) -> Result<Vec<String>, String> {
        let mut result: Vec<String> = vec![];
        for item in text.split(',') {
            let name = item.split_whitespace().collect::<Vec<_>>().join(" ");
            if name.is_empty()
                || result
                    .iter()
                    .any(|n| n.to_lowercase() == name.to_lowercase())
            {
                continue;
            }
            if name.encode_utf16().count() > self.len
                || !name
                    .chars()
                    .all(|c| c.is_alphanumeric() || " _+.&'!?-".contains(c))
            {
                return Err(format!(
                    "Use short names up to {} characters. Separate tags with commas.",
                    self.len
                ));
            }
            result.push(name);
        }
        if result.len() > self.tags {
            return Err(format!("Use up to {} tags on each file.", self.tags));
        }
        Ok(result)
    }
    pub(crate) fn check(self, file: &Pending, direct: bool) -> Result<(), String> {
        if file.count() > self.count {
            return Err(format!(
                "This server allows {} attachments per message. Remove some files first.",
                self.count
            ));
        }
        if let Pending::Batch(items) = file {
            if items.is_empty() {
                return Err("Add a file first.".into());
            }
            for item in items {
                if matches!(item.file, Pending::Batch(_) | Pending::Note(_)) {
                    return Err("Voice notes must be sent separately.".into());
                }
                if item.spoiler && !item.file.can_hide(direct) {
                    return Err("This attachment can’t be sent as a spoiler.".into());
                }
                if direct && !item.tags.trim().is_empty() {
                    return Err("Encrypted messages cannot have searchable tags.".into());
                }
                self.tags(&item.tags)?;
            }
        }
        if file.resident_bytes() > 64 * 1024 * 1024 {
            return Err("Send these images in smaller groups.".into());
        }
        Ok(())
    }
    pub(super) fn bytes(self) -> u64 {
        self.mb as u64 * 1024 * 1024
    }
}

impl Pending {
    pub(crate) fn count(&self) -> usize {
        match self {
            Self::Batch(v) => v.len(),
            _ => 1,
        }
    }
    pub(crate) fn at(&self, index: usize) -> &Self {
        match self {
            Self::Batch(v) => &v[index.min(v.len() - 1)].file,
            _ => self,
        }
    }
    pub(crate) fn replace_at(&mut self, index: usize, next: Self) {
        match self {
            Self::Batch(v) => {
                if let Some(item) = v.get_mut(index) {
                    item.file = next;
                }
            }
            _ => *self = next,
        }
    }
    pub(crate) fn has_tags(&self) -> bool {
        matches!(self,Self::Batch(items) if items.iter().any(|i| !i.tags.trim().is_empty()))
    }
    fn can_hide(&self, direct: bool) -> bool {
        let name = self.name();
        image_path(&name) || (!direct && video_path(&name))
    }
    pub(super) fn same_batch(a: &[Part], b: &[Part]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| {
                a.spoiler == b.spoiler && a.tags == b.tags && a.file.same_source(&b.file)
            })
    }
    fn parts(self) -> Vec<Part> {
        match self {
            Self::Batch(v) => v,
            other => vec![Part::plain(other)],
        }
    }
    fn pack(mut v: Vec<Part>) -> Option<Self> {
        if v.is_empty() {
            None
        } else if v.len() == 1 && !v[0].marked() {
            Some(v.remove(0).file)
        } else {
            Some(Self::Batch(v))
        }
    }
    // Do not start a transfer if another selected file is already missing
    // or too large. Recheck the bytes after reading to handle later changes.
    fn preflight(&self, limits: Limits) -> Result<(), String> {
        for n in 0..self.count() {
            let size = match self.at(n) {
                Self::Disk(path) => fs::metadata(path)
                    .ok()
                    .filter(|m| m.is_file())
                    .map(|m| m.len())
                    .ok_or_else(|| {
                        format!("File {} is missing or is not a regular file.", n + 1)
                    })?,
                f => f.resident_bytes() as u64,
            };
            if size == 0 || size > limits.bytes() {
                return Err(format!(
                    "File {} must be non-empty and at most {} MiB.",
                    n + 1,
                    limits.mb
                ));
            }
        }
        Ok(())
    }
}
pub(crate) fn video_path(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "mp4" | "mov" | "m4v" | "webm" | "ogv" | "mkv"
        )
    })
}

impl Files {
    pub fn configure(&mut self, data: &Value) {
        let mut limits = Limits::default();
        for key in [
            "max_attachments",
            "max_upload_mb",
            "max_upload_mb_effective",
            "max_tags_per_attachment",
            "max_tag_len",
        ] {
            limits.setting(key, &data[key]);
        }
        self.limits = limits;
    }
    pub fn setting(&mut self, data: &Value) {
        self.limits.setting(s(data, "key"), &data["value"]);
    }
    pub(crate) fn accepts_more(&self) -> bool {
        !self.busy()
            && !self.picture.open()
            && self
                .pending
                .as_ref()
                .is_none_or(|f| !matches!(f, Pending::Note(_)) && f.count() < self.limits.count)
    }
    pub(crate) fn append(&mut self, files: Vec<Pending>) -> Result<(), String> {
        if files.is_empty() {
            return Ok(());
        }
        if !self.accepts_more()
            || files.len() + self.pending.as_ref().map_or(0, Pending::count) > self.limits.count
        {
            return Err(format!(
                "Keep up to {} attachments in one message. Send voice notes separately.",
                self.limits.count
            ));
        }
        let size = self.pending.as_ref().map_or(0, Pending::resident_bytes)
            + files.iter().map(Pending::resident_bytes).sum::<usize>();
        if size > 64 * 1024 * 1024 {
            return Err("Send these images in smaller groups.".into());
        }
        let mut parts = self.pending.take().map(Pending::parts).unwrap_or_default();
        self.selected = parts.len();
        parts.extend(files.into_iter().map(Part::plain));
        self.pending = Pending::pack(parts);
        self.picture = Default::default();
        Ok(())
    }
    pub(crate) fn remove_selected(&mut self) {
        let mut v = self.pending.take().map(Pending::parts).unwrap_or_default();
        if self.selected < v.len() {
            v.remove(self.selected);
        }
        self.selected = self.selected.min(v.len().saturating_sub(1));
        self.pending = Pending::pack(v);
        self.picture = Default::default();
    }
    pub(crate) fn select_attachment(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        direct: bool,
        can_create: bool,
    ) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        let count = pending.count();
        self.selected = self.selected.min(count.saturating_sub(1));
        let n = self.selected;
        let file = pending.at(n);
        let can_hide = file.can_hide(direct);
        if count == 1 && direct && !can_hide {
            return;
        }
        let info = match pending {
            Pending::Batch(v) => Some(&v[n]),
            _ => None,
        };
        let mut spoiler = info.is_some_and(|i| i.spoiler);
        let mut tags = info.map(|i| i.tags.clone()).unwrap_or_default();
        let mut next = n;
        let mut reordered = None;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            if count > 1 {
                if w::tool_at(
                    ui,
                    p,
                    i::CHEVRON_LEFT,
                    "Previous attachment",
                    false,
                    25.,
                    15.,
                    p.secondary,
                )
                .clicked()
                {
                    next = (n + count - 1) % count;
                }
                ui.label(format!("{} of {}", n + 1, count));
                if w::tool_at(
                    ui,
                    p,
                    i::CHEVRON_RIGHT,
                    "Next attachment",
                    false,
                    25.,
                    15.,
                    p.secondary,
                )
                .clicked()
                {
                    next = (n + 1) % count;
                }
            }
            if can_hide {
                changed |= w::hand(ui.toggle_value(&mut spoiler, "Spoiler"))
                    .on_hover_text("Hide until someone chooses to reveal this attachment")
                    .changed();
            }
            if !direct {
                let label = if tags.trim().is_empty() {
                    "Tags".to_owned()
                } else {
                    format!(
                        "Tags · {}",
                        tags.split(',').filter(|v| !v.trim().is_empty()).count()
                    )
                };
                ui.menu_button(label, |ui| {
                    ui.set_width(226.);
                    ui.strong("Attachment tags");
                    changed |= ui
                        .edit(
                            eg::TextEdit::singleline(&mut tags)
                                .hint_text("Screenshots, maps")
                                .char_limit(1100)
                                .desired_width(220.),
                        )
                        .changed();
                    match self.limits.tags(&tags) {
                        Ok(_) => {
                            ui.weak(format!(
                                "Separate up to {} tags with commas.",
                                self.limits.tags
                            ));
                        }
                        Err(e) => {
                            ui.colored_label(p.danger, e);
                        }
                    }
                    if !can_create {
                        ui.weak("Only existing server tags will be applied.");
                    }
                });
            }
            if count > 1 {
                ui.menu_button(w::glyph(i::ELLIPSIS, 15., p.secondary), |ui| {
                    if w::hand(ui.add_enabled(n > 0, eg::Button::new("Move earlier"))).clicked() {
                        reordered = Some(n - 1);
                        ui.close();
                    }
                    if w::hand(ui.add_enabled(n + 1 < count, eg::Button::new("Move later")))
                        .clicked()
                    {
                        reordered = Some(n + 1);
                        ui.close();
                    }
                });
            }
        });
        if changed || reordered.is_some() {
            let mut v = self.pending.take().map(Pending::parts).unwrap_or_default();
            v[n].spoiler = spoiler;
            v[n].tags = tags;
            if let Some(to) = reordered {
                v.swap(n, to);
                next = to;
            }
            self.pending = Pending::pack(v);
        }
        if n != next {
            self.selected = next;
            self.picture = Default::default();
        }
    }
}

impl App {
    pub(crate) fn attach_paths(&mut self, paths: Vec<PathBuf>) {
        if !self.can_post() || !self.can_upload() || self.note.is_some() {
            return;
        }
        match self
            .files
            .append(paths.into_iter().map(Pending::Disk).collect())
        {
            Ok(()) => {
                self.nav.composer_focus = true;
                self.files.note.clear();
            }
            Err(e) => self.status = e,
        }
    }
}
pub(crate) struct Upload {
    pub lines: String,
    pub tags: Vec<Value>,
}
pub(crate) fn transfer(
    host: &str,
    token: &str,
    file: &Pending,
    key: Option<&Cipher>,
    limits: Limits,
    owner: Weak<()>,
) -> Result<Upload, String> {
    limits.check(file, key.is_some())?;
    file.preflight(limits)?;
    assemble(file, limits, |item| {
        if owner.upgrade().is_none() {
            return Err("Upload cancelled.".into());
        }
        send_one(host, token, item, key, limits.bytes())
    })
}
fn assemble(
    file: &Pending,
    limits: Limits,
    mut upload: impl FnMut(&Pending) -> Result<String, String>,
) -> Result<Upload, String> {
    let mut lines = Vec::new();
    let mut tags = Vec::new();
    for n in 0..file.count() {
        let mut line = upload(file.at(n)).map_err(|e| {
            if file.count() > 1 {
                format!(
                    "File {} of {} failed. No message sent. {e}",
                    n + 1,
                    file.count()
                )
            } else {
                e
            }
        })?;
        if let Pending::Batch(v) = file {
            let item = &v[n];
            if !item.tags.trim().is_empty() {
                let parsed = parse_at(&line, "")
                    .filter(|f| !f.encrypted)
                    .ok_or("Unable to associate tags with the upload.")?;
                tags.push(json!({"url":parsed.path,"tags":limits.tags(&item.tags)?}));
            }
            if item.spoiler {
                line.insert_str(0, "spoiler-img:");
            }
        }
        lines.push(line);
    }
    Ok(Upload {
        lines: lines.join("\n"),
        tags,
    })
}

#[cfg(test)]
mod tests;
