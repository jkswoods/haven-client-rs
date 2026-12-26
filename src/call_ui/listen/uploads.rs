//! The shared queue is metadata, never authority to download. Resolve a selection
//! against full posts in the currently open public call channel. Never pass the
//! URL from an event to the network layer, even after a positive match.
use super::*;
use crate::{chat::public_channel, files, media_ui::room_audio};
use std::sync::Arc;
use w::dialog as d;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Upload {
    pub(super) message: i64,
    owner: i64,
    pub(super) path: String,
    pub(super) name: String,
}

pub(super) fn path(raw: &str) -> Option<&str> {
    let basename = raw.strip_prefix("/uploads/")?;
    if basename.contains('/') || !files::valid(raw) {
        return None;
    }
    let ext = basename.rsplit_once('.')?.1.to_ascii_lowercase();
    copies::FORMATS.contains(&ext.as_str()).then_some(raw)
}

#[derive(Default)]
pub(super) struct Offer {
    pub(super) share: bool,
    pub(super) listen: Option<Upload>,
    choices: Vec<Upload>,
}

// Reuse only while browsing the same chat, with the same rights and queue
// selection. Re-read the actual post on each click, even with a cache hit.
#[derive(PartialEq, Eq)]
struct Lookup {
    revision: u64,
    rows: usize,
    author: Option<i64>,
    picking: bool,
    track: Option<(i64, String)>,
}

#[derive(Default)]
pub(super) struct Menu {
    cache: Option<(Lookup, Arc<Offer>)>,
    pub(super) picking: bool,
    pub(super) selected: Option<Upload>,
}

#[cfg(feature = "preview-examples")]
impl Offer {
    pub(super) fn example() -> Self {
        Self {
            share: true,
            ..Default::default()
        }
    }
}

impl App {
    pub(super) fn open_call_chat(&self) -> bool {
        let Some(call) = self.call.as_ref() else {
            return false;
        };
        self.connected
            && !self.prefs.streamer
            && self.retry.is_none()
            && self.music_allowed()
            && self.active["code"] == call.code
            && public_channel(&self.active, &self.channels)
            && self.channels.iter().any(|room| {
                room["code"] == call.code
                    && public_channel(room, &self.channels)
                    && (room["id"].is_null() || room["id"] == self.active["id"])
            })
    }

    fn chat_uploads<'a>(
        &'a self,
        owner: i64,
        exact: Option<&'a str>,
    ) -> impl Iterator<Item = Upload> + 'a {
        self.messages
            .iter()
            .rev()
            .filter(move |m| {
                owner > 0
                    && m["user_id"] == owner
                    && m["id"].as_i64().is_some_and(|id| id > 0)
                    && s(m, "content").contains(exact.unwrap_or("/uploads/"))
            })
            .flat_map(move |msg| self.audio_in_post(msg))
    }

    fn audio_in_post(&self, msg: &Value) -> impl Iterator<Item = Upload> {
        let message = msg["id"].as_i64().unwrap_or_default();
        let owner = msg["user_id"].as_i64().unwrap_or_default();
        room_audio(self, msg).into_iter().filter_map(move |file| {
            path(&file.path)?;
            Some(Upload {
                message,
                owner,
                name: file.name,
                path: file.path,
            })
        })
    }

    pub(super) fn upload_visible(&self, file: &Upload) -> bool {
        self.open_call_chat()
            && self
                .messages
                .iter()
                .rev()
                .find(|m| m["id"] == file.message)
                .is_some_and(|m| self.audio_in_post(m).any(|f| &f == file))
    }

    pub(super) fn chat_file_offer(&mut self) -> Arc<Offer> {
        if !self.open_call_chat() {
            if let Some(call) = &mut self.call {
                call.queue.uploads = Menu::default();
            }
            return Arc::default();
        }
        let queue = &self.call.as_ref().unwrap().queue;
        let author = self.identity["id"]
            .as_i64()
            .filter(|id| *id > 0 && self.can_post());
        let track = queue
            .current
            .as_ref()
            .filter(|e| {
                !queue.following
                    && queue.pending.is_none()
                    && !queue.uploads.picking
                    && !queue.copies.has(e)
                    && !queue.copies.reviewing()
            })
            .and_then(|e| Some((e.owner, e.upload.clone()?)));
        let key = Lookup {
            revision: self.media.attachment_epoch,
            rows: self.messages.len(),
            author,
            picking: queue.uploads.picking,
            track,
        };
        if let Some((old, offer)) = &queue.uploads.cache {
            if old == &key {
                return offer.clone();
            }
        }
        let mut choices = vec![];
        if let Some(id) = author.filter(|_| key.picking) {
            let mut seen = std::collections::HashSet::new();
            choices = self
                .chat_uploads(id, None)
                .filter(|f| seen.insert(f.path.clone()))
                .take(24)
                .collect();
        }
        let listen = key.track.as_ref().and_then(|(owner, path)| {
            self.chat_uploads(*owner, Some(path))
                .find(|f| &f.path == path)
        });
        let offer = Arc::new(Offer {
            share: author.is_some(),
            choices,
            listen,
        });
        self.call.as_mut().unwrap().queue.uploads.cache = Some((key, offer.clone()));
        offer
    }

    pub(super) fn queue_upload(&mut self, file: Upload) {
        if !self.can_post() || self.identity["id"] != file.owner || !self.upload_visible(&file) {
            return;
        }
        let Some(call) = self.call.as_mut() else {
            return;
        };
        let q = &mut call.queue;
        if !q.uploads.picking
            || q.uploads.selected.as_ref() != Some(&file)
            || q.busy.is_some()
            || q.next.len() >= 200
        {
            return;
        }
        q.uploads = Menu::default();
        q.busy = Some(Instant::now());
        q.note = "";
        let data = json!({"code":call.code,"url":file.path,"title":file.name});
        self.emit("music-share", data);
    }

    pub(super) fn listen_upload(&mut self, ctx: &eg::Context, file: Upload) {
        if !self.upload_visible(&file) {
            return;
        }
        let Some(call) = self.call.as_mut() else {
            return;
        };
        let q = &mut call.queue;
        let Some(entry) = q.current.as_ref() else {
            return;
        };
        if q.clock.is_none()
            || entry.owner != file.owner
            || entry.upload.as_ref() != Some(&file.path)
            || q.following
            || q.pending.is_some()
            || q.copies.has(entry)
            || q.copies.reviewing()
            || q.uploads.picking
            || !ui::playback_available(&call.audio)
            || std::sync::Arc::strong_count(&q.decoder) > 1
        {
            return;
        }
        q.output_epoch
            .get_or_insert_with(|| call.audio.mixer.lock().unwrap().output_epoch);
        let (host, token, path) = (self.host.clone(), self.token.clone(), file.path.clone());
        q.source = Some(file);
        q.source_epoch = self.media.attachment_epoch;
        q.start_decode(ctx, move || {
            let data = files::download_limited(&host, &token, &path, copies::LIMIT)
                .map_err(|_| "Couldn’t load this chat file. Check access and the 20 MiB limit.")?;
            let ext = path
                .rsplit_once('.')
                .ok_or("No audio format.")?
                .1
                .to_ascii_lowercase();
            crate::sounds::listen_file(data, &ext)
        });
    }
}

impl Menu {
    pub(super) fn add(&mut self, ui: &mut eg::Ui, offer: &Offer, ready: bool) {
        if offer.share
            && w::hand(ui.add_enabled(ready, eg::Button::new("Add from chat…")))
                .on_hover_text("Choose one of your audio uploads in this call channel")
                .clicked()
        {
            self.picking = true;
            self.selected = None;
        }
    }
    pub(super) fn draw(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        offer: &Offer,
        ready: bool,
    ) -> Option<Action> {
        ui.horizontal_wrapped(|ui| {
            if w::hand(ui.button("Back")).clicked() {
                *self = Self::default();
            }
            ui.label(bold("Your audio in this channel", 16.));
        });
        if !self.picking || !offer.share {
            *self = Self::default();
            return None;
        }
        if let Some(file) = &self.selected {
            if !offer.choices.contains(file) {
                self.selected = None;
                d::hint(ui, p, "That post changed. Check the list again.");
                return None;
            }
            ui.add(eg::Label::new(bold(&file.name, 16.)).truncate())
                .on_hover_text(&file.name);
            d::hint(
                ui,
                p,
                "Everyone in the call can see this file. Some clients play it automatically.",
            );
            let mut submit = false;
            let mut change = false;
            ui.horizontal_wrapped(|ui| {
                submit =
                    w::hand(ui.add_enabled(ready, eg::Button::new("Add to room queue"))).clicked();
                change = w::hand(ui.button("Choose another")).clicked();
            });
            if submit {
                return Some(Action::QueueUpload(file.clone()));
            }
            if change {
                self.selected = None;
            }
            return None;
        }
        if offer.choices.is_empty() {
            d::hint(ui,p,"Post an audio file in this public call channel or load older messages. Voice notes and hidden posts stay out of this list.");
        } else {
            d::hint(
                ui,
                p,
                "Choose a recent upload. You can review it before anyone else hears it.",
            );
        }
        for file in &offer.choices {
            ui.push_id((file.message, &file.path), |ui| {
                let row = eg::Button::new(&file.name)
                    .truncate()
                    .min_size(eg::vec2(ui.available_width(), 34.));
                if w::hand(ui.add(row)).on_hover_text(&file.name).clicked() {
                    self.selected = Some(file.clone());
                }
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FILE: &str = "[file:rain.wav](/uploads/room-sound.wav|15 KB)";
    fn with_post() -> App {
        let channel = json!({"id":11,"code":"testroom","name":"Beach"});
        App {
            active: channel.clone(),
            channels: vec![channel],
            messages: vec![
                json!({"id":31,"user_id":7,"content":FILE,"channelCode":"testroom","channel_id":11}),
            ],
            ..Default::default()
        }
    }
    #[test]
    fn adding_an_upload_needs_a_second_deliberate_click() {
        use crate::widgets::dialog::harness::Dialog;
        for size in [eg::vec2(520., 480.), eg::vec2(1280., 800.)] {
            let mut screen = Dialog::new(
                (
                    Queue {
                        open: true,
                        ..Default::default()
                    },
                    Controls::default(),
                    Instant::now(),
                    false,
                ),
                size,
                |(q, a, start, sent), ctx, p| {
                    let offer = Offer {
                        share: true,
                        choices: with_post().chat_uploads(7, None).collect(),
                        listen: None,
                    };
                    *sent |= matches!(
                        q.draw(
                            ctx,
                            p,
                            Rights {
                                user: 7,
                                manage: false
                            },
                            a,
                            *start,
                            &offer
                        ),
                        Some(Action::QueueUpload(_))
                    );
                },
            );
            screen.click("Add from chat…");
            assert!(screen.item.0.uploads.picking);
            screen.click("rain.wav");
            assert!(screen.item.0.uploads.selected.is_some());
            assert!(!screen.item.3);
            screen.click("Choose another");
            screen.click("rain.wav");
            screen.click("Add to room queue");
            assert!(screen.item.3);
        }
    }

    #[test]
    fn only_the_original_public_and_permanent_audio_post_can_match() {
        let app = with_post();
        let find = |app: &App| app.chat_uploads(7, Some("/uploads/room-sound.wav")).next();
        let item = find(&app).unwrap();
        assert_eq!(item.name, "rain.wav");
        assert!(app.chat_uploads(12, None).next().is_none());
        for (key, value) in [
            ("nsfw", json!(true)),
            ("burn_seconds", json!(60)),
            ("destruct_at", json!("tomorrow")),
            ("ephemeral", json!(true)),
            ("deleted", json!(true)),
            ("_unverified", json!(true)),
            ("_unchecked_preview", json!(true)),
            ("encrypted", json!(true)),
            ("is_archived", json!(1)),
            ("thread_id", json!(4)),
            ("channel_code", json!("other")),
            ("channelCode", json!("other")),
            ("channel_id", json!(12)),
            ("user_id", json!(3)),
            ("id", json!(0)),
        ] {
            let mut changed = with_post();
            changed.messages[0][key] = value;
            assert!(find(&changed).is_none(), "{key}");
        }
        for text in [
            format!("||\n{FILE}\n||"),
            format!("\x60\x60\x60\n{FILE}\n\x60\x60\x60"),
            format!("spoiler-img:{FILE}"),
            FILE.replace("rain.wav", "Voice note.wav"),
            FILE.replace("rain.wav", "voice-message-300.wav"),
            FILE.replace("(/uploads", "(https://example.invalid/uploads"),
            FILE.replace("(/uploads", "(/uploads/bot-audio"),
            FILE.replace("(/uploads", "(/uploads/.."),
            FILE.replace("room-sound.wav", "room-sound.wav?send=true"),
            FILE.replace("room-sound.wav", "room-sound.mp4"),
        ] {
            let mut changed = with_post();
            changed.messages[0]["content"] = json!(text);
            assert!(changed.chat_uploads(7, None).next().is_none(), "{text}");
        }
        for key in ["encrypted", "is_nsfw", "is_group", "is_dm", "is_private"] {
            let mut changed = with_post();
            changed.active[key] = json!(1);
            assert!(find(&changed).is_none(), "{key}");
        }
    }

    #[test]
    fn changing_the_file_under_a_queue_id_cannot_reuse_a_choice_or_worker() {
        let mut queue = Queue::default();
        let audio = Controls::default();
        let event = |path: &str| {
            json!({"channelCode":"testroom","trackId":"one","url":path,
            "title":"Room noise","userId":7,"syncState":{"isPlaying":true,"positionSeconds":0}})
        };
        queue.receive(
            "testroom",
            "music-shared",
            &event("/uploads/room-sound.wav"),
            &audio,
        );
        let (tx, rx) = mpsc::sync_channel(1);
        queue.pending = Some(rx);
        queue.source = with_post().chat_uploads(7, None).next();
        queue.receive(
            "testroom",
            "music-shared",
            &event("/uploads/other.wav"),
            &audio,
        );
        assert!(
            queue.pending.is_none() && queue.source.is_none() && tx.send(Ok(vec![0.])).is_err()
        );
        for value in [
            "https://example.org/uploads/track.wav",
            "/uploads/external.wav#id",
            "/uploads/../file.wav",
            "/uploads/deleted-attachments/file.wav",
            "/uploads/key%2Ewav",
            "/uploads/sound.wav?auth=hidden",
            "/uploads/video.mp4",
        ] {
            assert!(path(value).is_none());
        }
    }
}
