//! Follow the voice room's authoritative queue. Queue URLs are never followed.
//! A listener explicitly chooses a local file or a matching public chat upload.
//! Leaving, streamer mode or losing the audio output clears all choices.
use super::*;
use crate::chat::preview;
use audio::{Controls, LocalFile, RATE};
use serde_json::{json, Value};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Instant,
};
mod advance;
mod copies;
#[cfg(test)]
mod tests;
mod ui;
mod uploads;

#[derive(Clone, Eq, PartialEq)]
struct Entry {
    id: String,
    title: String,
    who: String,
    owner: i64,
    upload: Option<String>,
}
impl Entry {
    fn parse(v: &Value, key: &str) -> Option<Self> {
        let id = s(v, key);
        if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_graphic()) {
            return None;
        }
        let label = |key, default, len| {
            let raw = s(v, key).trim();
            let text = if raw.is_empty() { default } else { raw };
            preview(text, len).replace(['\n', '\r', '\t'], " ")
        };
        Some(Self {
            id: id.into(),
            title: label("title", "Untitled track", 200),
            who: label("username", "Unknown", 80),
            owner: v["userId"].as_i64().unwrap_or_default(),
            upload: uploads::path(s(v, "url")).map(str::to_owned),
        })
    }
}
struct Clock {
    arrived: Instant,
    seconds: f64,
    duration: Option<f64>,
    playing: bool,
}
impl Clock {
    fn read(v: &Value) -> Option<Self> {
        let seconds = v["positionSeconds"]
            .as_f64()
            .filter(|n| (0.0..=86400.).contains(n))?;
        let duration = v["durationSeconds"]
            .as_f64()
            .filter(|n| *n > 0. && *n <= 86400.);
        Some(Self {
            arrived: Instant::now(),
            seconds,
            duration,
            playing: v["isPlaying"].as_bool()?,
        })
    }
    fn time(&self) -> f64 {
        let elapsed = if self.playing {
            self.arrived.elapsed().as_secs_f64()
        } else {
            0.
        };
        (self.seconds + elapsed).min(self.duration.unwrap_or(86400.))
    }
    fn align(&self, file: &mut LocalFile, force: bool) {
        let target = ((self.time() * RATE as f64) as usize).min(file.samples.len());
        if force || file.position.abs_diff(target) > RATE as usize / 5 {
            file.position = target;
        }
        file.playing = self.playing
            && target < file.samples.len()
            && self.duration.is_none_or(|d| self.time() < d);
    }
}

type Decoded = Result<Vec<f32>, &'static str>;
#[derive(Default)]
pub(crate) struct Queue {
    pub(crate) open: bool,
    current: Option<Entry>,
    clock: Option<Clock>,
    next: Vec<Entry>,
    busy: Option<Instant>,
    confirm: Option<String>,
    pending: Option<Receiver<Decoded>>,
    following: bool,
    copies: copies::Copies,
    uploads: uploads::Menu,
    source: Option<uploads::Upload>,
    source_epoch: u64,
    decoder: std::sync::Arc<()>,
    output_epoch: Option<u64>,
    local_duration: Option<f64>,
    matching: bool,
    advance: advance::Advance,
    media_keys: Option<Instant>,
    level: Option<u8>,
    note: &'static str,
}
enum Action {
    Move(usize, usize),
    Remove(usize),
    Shuffle,
    Clear,
    Skip,
    Toggle,
    Seek(f64),
    QueueUpload(uploads::Upload),
    ListenUpload(uploads::Upload),
}
#[derive(Clone, Copy, Default)]
struct Rights {
    manage: bool,
    user: i64,
}
impl Rights {
    fn controls(self, track: &Entry) -> bool {
        self.manage || self.user > 0 && self.user == track.owner
    }
}
impl Queue {
    pub(crate) fn now_listening(&self) -> Option<(&str, &str)> {
        let clock = self.clock.as_ref()?;
        let media = self.current.as_ref()?;
        if !self.following
            || !clock.playing
            || clock.time() >= self.local_duration?
            || clock
                .duration
                .is_some_and(|duration| clock.time() >= duration)
        {
            return None;
        }
        Some((&media.id, &media.title))
    }
    fn stop(&mut self, audio: &Controls) {
        self.release_track(audio);
        self.copies = Default::default();
        self.matching = false;
        self.uploads = Default::default();
        self.advance = Default::default();
        self.output_epoch = None;
    }
    fn release_track(&mut self, audio: &Controls) {
        self.pending = None;
        self.source = None;
        self.local_duration = None;
        self.advance.next_track();
        self.media_keys = None;
        if self.following {
            audio.mixer.lock().unwrap().listening = None;
            self.following = false;
        }
    }
    fn align(&mut self, audio: &Controls, force: bool) {
        if !self.following {
            return;
        }
        if let Some((file, level)) = &mut audio.mixer.lock().unwrap().listening {
            *level = f32::from(self.level.unwrap_or(40)) * 0.01;
            if let Some(clock) = &self.clock {
                clock.align(file, force);
            }
        } else {
            self.following = false;
            self.source = None;
            self.copies = Default::default();
            self.advance = Default::default();
            self.media_keys = None;
            self.note = "Output changed. Choose your file again to listen.";
        }
    }
    fn tick(&mut self, audio: &Controls, ctx: &eg::Context) {
        if self.busy.is_some_and(|t| t.elapsed().as_secs() >= 8) {
            self.busy = None;
            self.note = "No queue update arrived. Check the list before trying again.";
        }
        if audio.deaf.load(Relaxed) || audio.output_fault.load(Relaxed) || audio.stop.load(Relaxed)
        {
            self.stop(audio);
            return;
        }
        if self
            .output_epoch
            .is_some_and(|epoch| epoch != audio.mixer.lock().unwrap().output_epoch)
        {
            self.stop(audio);
            self.note = "Output changed. Choose your files again to listen.";
            return;
        }
        self.advance_files(ctx);
        if let Some(job) = &self.pending {
            let result = match job.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("File reader stopped."),
            };
            self.pending = None;
            if !matches!(&result, Ok(samples) if self.clock.is_some() && !samples.is_empty()) {
                self.source = None;
            }
            match result {
                Ok(samples) if self.clock.is_some() && !samples.is_empty() => {
                    self.following = true;
                    self.local_duration = Some(samples.len() as f64 / RATE as f64);
                    let mut file = LocalFile {
                        samples,
                        position: 0,
                        playing: false,
                    };
                    self.clock.as_ref().unwrap().align(&mut file, true);
                    let gain = f32::from(self.level.unwrap_or(40)) * 0.01;
                    audio.mixer.lock().unwrap().listening = Some((file, gain));
                }
                Ok(_) => self.note = "No audio available.",
                Err(e) => self.note = e,
            }
        }
        self.align(audio, false);
    }
    pub(crate) fn receive(&mut self, code: &str, event: &str, v: &Value, audio: &Controls) {
        if code.is_empty() || v["channelCode"] != code {
            return;
        }
        match event {
            "music-shared" | "music-stopped" => {
                self.confirm = None;
                self.busy = None;
                self.note = "";
                let next = (event == "music-shared")
                    .then(|| Entry::parse(v, "trackId"))
                    .flatten();
                let clock = Clock::read(&v["syncState"]);
                if let (Some(entry), Some(clock)) = (next, clock) {
                    if self.current.as_ref() != Some(&entry) {
                        self.copies.cancel_review();
                        self.release_track(audio);
                    }
                    // Haven promotes the head before sending the revised queue.
                    // Retain only this exact match, never a recycled ID.
                    self.copies.retain(|e| e.id != entry.id || e == &entry);
                    self.next.retain(|e| e.id != entry.id);
                    self.current = Some(entry);
                    self.clock = Some(clock);
                    self.align(audio, true);
                } else {
                    self.stop(audio);
                    self.next.clear();
                    self.current = None;
                    self.clock = None;
                }
            }
            "music-control" | "music-seek" if self.current.is_some() => {
                if let Some(clock) = Clock::read(&v["syncState"]) {
                    self.advance.resync();
                    self.clock = Some(clock);
                    self.align(audio, true);
                }
            }
            "music-queue-update" => {
                let Some(rows) = v["queue"].as_array().filter(|r| r.len() <= 200) else {
                    return;
                };
                let mut seen = std::collections::HashSet::new();
                let valid: Option<Vec<_>> = rows
                    .iter()
                    .map(|v| Entry::parse(v, "id").filter(|e| seen.insert(e.id.clone())))
                    .collect();
                if let Some(rows) = valid {
                    if rows
                        .iter()
                        .any(|e| self.current.as_ref().is_some_and(|v| v.id == e.id))
                    {
                        return;
                    }
                    self.copies
                        .retain(|e| Some(e) == self.current.as_ref() || rows.contains(e));
                    self.note = if rows != self.next && self.copies.cancel_review() {
                        "The queue changed. Select your files again to review the new matches."
                    } else {
                        ""
                    };
                    self.next = rows;
                    self.busy = None;
                    self.confirm = None;
                }
            }
            _ => {}
        }
    }
    fn command(
        &mut self,
        code: &str,
        rights: Rights,
        op: Action,
        audio: &Controls,
    ) -> Option<(&'static str, Value)> {
        if self.busy.is_some() || code.len() != 8 || rights.user <= 0 {
            return None;
        }
        let current = self.current.as_ref()?;
        let controls = rights.controls(current);
        let result = match op {
            Action::Remove(pos) if rights.manage => (
                "music-queue-remove",
                json!({"code":code,"entryId":self.next.get(pos)?.id}),
            ),
            Action::Shuffle if rights.manage && self.next.len() > 1 => {
                ("music-queue-shuffle", json!({"code":code}))
            }
            Action::Move(a, b)
                if rights.manage && a.abs_diff(b) == 1 && a.max(b) < self.next.len() =>
            {
                let mut ids = self.next.iter().map(|v| &v.id).collect::<Vec<_>>();
                ids.swap(a, b);
                ("music-queue-reorder", json!({"code":code,"entryIds":ids}))
            }
            Action::Clear if controls && self.confirm.as_ref() == Some(&current.id) => {
                ("music-stop", json!({"code":code}))
            }
            Action::Skip if controls => (
                "music-finished",
                json!({"code":code,"trackId":current.id,"isSkip":true}),
            ),
            // Haven sends pause/seek only to the *other* listeners.
            Action::Toggle | Action::Seek(_) if controls && self.following => {
                let c = self.clock.as_mut()?;
                let seconds = c.time();
                let (event, payload) = match op {
                    Action::Seek(to)
                        if to.is_finite()
                            && to >= 0.
                            && to <= c.duration.or(self.local_duration)? =>
                    {
                        c.seconds = to;
                        ("music-seek", json!({"code":code,"positionSeconds":to}))
                    }
                    Action::Toggle => {
                        c.playing = !c.playing;
                        c.seconds = seconds;
                        (
                            "music-control",
                            json!({"code":code,"action":if c.playing{"play"}else{"pause"},"positionSeconds":seconds}),
                        )
                    }
                    _ => return None,
                };
                c.arrived = Instant::now();
                self.advance.resync();
                self.align(audio, true);
                return Some((event, payload));
            }
            _ => return None,
        };
        if matches!(op, Action::Skip | Action::Clear) {
            self.advance.manual_skip();
        }
        self.busy = Some(Instant::now());
        self.confirm = None;
        Some(result)
    }
}
impl App {
    pub(crate) fn poll_listening(&mut self, ctx: &eg::Context) {
        let Some(call) = &self.call else { return };
        let allowed =
            !self.prefs.streamer && self.connected && self.retry.is_none() && self.music_allowed();
        // Membership, edits, content warnings, channel changes and removals
        // invalidate media. Appending ordinary chat cannot change this post.
        let removed = allowed
            && call.queue.source.as_ref().is_some_and(|file| {
                !self.open_call_chat()
                    || call.queue.source_epoch != self.media.attachment_epoch
                        && !self.upload_visible(file)
            });
        let call = self.call.as_mut().unwrap();
        call.queue.source_epoch = self.media.attachment_epoch;
        if !allowed {
            call.queue.open = false;
            call.queue.stop(&call.audio);
            call.queue.confirm = None;
        } else {
            if removed {
                call.queue.release_track(&call.audio);
                call.queue.note =
                    "Chat playback stopped. Open the original call channel to check the upload.";
            }
            call.queue.tick(&call.audio, ctx);
            if let Some(body) = call.queue.natural_end(
                &call.code,
                self.identity["id"].as_i64().unwrap_or_default(),
                ctx,
            ) {
                self.emit("music-finished", body);
            }
        }
    }
    fn listening_rights(&self) -> Rights {
        let Some(call) = self.call.as_ref().filter(|_| {
            self.connected && !self.prefs.streamer && self.retry.is_none() && self.music_allowed()
        }) else {
            return Rights::default();
        };
        let manage = if self.active["code"] == call.code {
            self.channel_permission("manage_music_queue")
        } else {
            self.access_rights.owner
                || self
                    .channels
                    .iter()
                    .find(|c| c["code"] == call.code)
                    .and_then(|ch| ch["permissions"].as_array())
                    .map_or_else(
                        || self.access_rights.has("manage_music_queue"),
                        |keys| keys.iter().any(|k| k == "manage_music_queue" || k == "*"),
                    )
        };
        Rights {
            manage,
            user: self.identity["id"].as_i64().unwrap_or_default(),
        }
    }
    pub(crate) fn listen_keys(&self) -> Option<(u64, Instant, Instant)> {
        let call = self.call.as_ref()?;
        let requested = call.queue.media_keys?;
        if call.queue.following
            && call.queue.clock.is_some()
            && !call.audio.private()
            && !call.audio.deaf.load(Relaxed)
            && !call.audio.output_fault.load(Relaxed)
            && !call.audio.stop.load(Relaxed)
            && self
                .listening_rights()
                .controls(call.queue.current.as_ref()?)
        {
            Some((self.session_id.0, call.start, requested))
        } else {
            None
        }
    }
    pub(crate) fn listen_keys_failed(&mut self) {
        if let Some(call) = &mut self.call {
            call.queue.media_keys = None;
            call.queue.note =
                "Media keys are unavailable or already in use. Use the controls here.";
        }
    }
    pub(crate) fn listen_key(&mut self, scope: (u64, Instant, Instant), skip: bool) {
        if self.listen_keys() != Some(scope) {
            return;
        }
        let rights = self.listening_rights();
        let Some(call) = &mut self.call else {
            return;
        };
        if call.queue.confirm.is_some()
            || call.queue.copies.reviewing()
            || call.queue.uploads.picking
        {
            return;
        }
        let action = if skip { Action::Skip } else { Action::Toggle };
        if let Some((event, data)) = call.queue.command(&call.code, rights, action, &call.audio) {
            self.emit(event, data);
        }
    }
    pub(crate) fn listening_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        if !self.call.as_ref().is_some_and(|c| c.queue.open) {
            return;
        }
        let rights = self.listening_rights();
        if rights.user <= 0 {
            return;
        }
        let offer = self.chat_file_offer();
        let call = self.call.as_mut().unwrap();
        let op = call
            .queue
            .draw(ctx, p, rights, &call.audio, call.start, &offer);
        let Some(op) = op else { return };
        match op {
            Action::QueueUpload(file) => return self.queue_upload(file),
            Action::ListenUpload(file) => return self.listen_upload(ctx, file),
            _ => (),
        }
        let rights = self.listening_rights();
        let Some(call) = &mut self.call else { return };
        if let Some((event, data)) = call.queue.command(&call.code, rights, op, &call.audio) {
            self.emit(event, data);
        }
    }
}

#[cfg(feature = "preview-examples")]
pub(crate) fn example(ctx: &eg::Context, p: Palette, start: Instant) {
    let audio = Controls::default();
    let mut q = Queue {
        open: true,
        ..Default::default()
    };
    let code = "aa001234";
    q.receive(
        code,
        "music-shared",
        &json!({"channelCode":code,"userId":1,"username":"Sam","title":"Morning in the woods",
        "trackId":"1","syncState":{"positionSeconds":83,"durationSeconds":202,"isPlaying":false}}),
        &audio,
    );
    q.receive(
        code,
        "music-queue-update",
        &json!({"channelCode":code,"queue":[
        {"id":"2","title":"On the coastal path","userId":2,"username":"Kai"},
        {"id":"3","title":"City birds","userId":3,"username":"Alex"},
        {"id":"4","title":"A summer storm","userId":1,"username":"Sam"}]}),
        &audio,
    );
    q.following = true;
    q.draw(
        ctx,
        p,
        Rights {
            manage: true,
            user: 1,
        },
        &audio,
        start,
        &uploads::Offer::example(),
    );
}
