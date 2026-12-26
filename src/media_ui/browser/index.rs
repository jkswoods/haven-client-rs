//! The borrow of the active conversation ends before any image is fetched.
//! Neither the index nor the tab selection survives a change of room.
use super::*;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Section {
    #[default]
    Photos,
    Videos,
    Audio,
    Files,
}

impl Section {
    pub(super) const ALL: [Self; 4] = [Self::Photos, Self::Videos, Self::Audio, Self::Files];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Photos => "Photos",
            Self::Videos => "Videos",
            Self::Audio => "Audio",
            Self::Files => "Files",
        }
    }

    pub(super) fn count(self, n: usize) -> String {
        let label = match (self, n) {
            (Self::Videos, 1) => "video",
            (Self::Videos, _) => "videos",
            (Self::Photos, 1) => "photo",
            (Self::Photos, _) => "photos",
            (Self::Audio, 1) => "recording",
            (Self::Audio, _) => "recordings",
            (Self::Files, 1) => "file",
            (Self::Files, _) => "files",
        };
        format!("{n} {label}")
    }
}

#[derive(Default)]
pub(super) struct Index {
    pub(super) photos: Vec<Item>,
    audio: Vec<Item>,
    videos: Vec<Item>,
    files: Vec<Item>,
}

enum Source {
    DirectImage(String),
    Upload(Attachment),
}

pub(super) struct Item {
    pub(super) message: i64,
    pub(super) who: String,
    pub(super) when: String,
    source: Source,
}

impl Item {
    pub(super) fn file(&self) -> Option<&Attachment> {
        match &self.source {
            Source::Upload(file) => Some(file),
            Source::DirectImage(_) => None,
        }
    }
    pub(super) fn name(&self) -> &str {
        self.file().map_or_else(
            || {
                self.url()
                    .split(['?', '#'])
                    .next()
                    .and_then(|path| path.rsplit('/').next())
                    .filter(|name| !name.is_empty())
                    .unwrap_or("Linked image")
            },
            |f| f.name.as_str(),
        )
    }
    pub(super) fn url(&self) -> &str {
        match &self.source {
            Source::DirectImage(url) => url,
            Source::Upload(file) => &file.path,
        }
    }
    pub(super) fn load(
        &self,
        app: &App,
        ctx: &eg::Context,
        small: bool,
    ) -> Load<eg::TextureHandle> {
        let key = match self.file() {
            Some(file) if file.encrypted => {
                let Some(key) = app.dm.file_key(&app.active, file.epoch) else {
                    return Load::Failed("Unlock this attachment first.".into());
                };
                Some(key)
            }
            _ => None,
        };
        if small {
            app.media.thumbnail(self.url(), key)
        } else {
            app.media.image(ctx, self.url(), key, 1536, true)
        }
    }
}

impl Index {
    pub(super) fn items(&self, section: Section) -> &[Item] {
        match section {
            Section::Photos => &self.photos,
            Section::Videos => &self.videos,
            Section::Audio => &self.audio,
            Section::Files => &self.files,
        }
    }

    pub(super) fn available(&self) -> impl Iterator<Item = Section> + '_ {
        Section::ALL
            .into_iter()
            .filter(|&kind| !self.items(kind).is_empty())
    }

    pub(super) fn collect(&mut self, app: &App, m: &Value) {
        let Some(id) = m["id"].as_i64().filter(|&n| n > 0) else {
            return;
        };
        if messages::temporary(m)
            || crate::messages::sensitive(m)
            || dm::protected(m)
            || flag(m, "_unverified")
            || flag(m, "deleted")
            || flag(m, "is_deleted")
            || m["channelCode"].is_string() && m["channelCode"] != app.active["code"]
        {
            return;
        }
        let text = dm::readable(m);
        if !text.contains("/uploads/") && !text.contains("://") {
            return;
        }
        let item = |source| Item {
            message: id,
            who: preview(s(m, "username"), 64),
            when: time_ui::local(s(m, "created_at")),
            source,
        };
        let body = split_body(m, &app.host);
        for (_, spoiler, file) in body.files {
            if spoiler
                || files::sticker(&file.path)
                || file.encrypted && app.dm.file_key(&app.active, file.epoch).is_none()
            {
                continue;
            }
            let group = if file.image {
                &mut self.photos
            } else if file.video() {
                &mut self.videos
            } else if file.audio() {
                &mut self.audio
            } else {
                &mut self.files
            };
            group.push(item(Source::Upload(file)));
        }
        if body.text.contains("://") && public_links(&app.active, m, &app.channels) {
            for url in rich::preview_links(body.text.trim()) {
                if media::external(url).is_some_and(|u| files::image_path(u.path())) {
                    self.photos.push(item(Source::DirectImage(url.to_owned())));
                }
            }
        }
    }
}
