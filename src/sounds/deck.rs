//! Slots identify clips by server path and folders by their local path.
//! A removed item leaves an empty slot instead of playing a substitute.
use super::*;
#[cfg(test)]
mod bench;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

pub(super) const COUNT: usize = 8;
type Slots = [String; COUNT];

/// Local edits are selection boundaries and gain, never the sound bytes.
/// The server level is always applied as well, including when it is zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Adjustment {
    pub start_ms: u32,
    pub end_ms: u32,
    pub level: u32,
}
impl Adjustment {
    fn apply(self, input: &Arc<Vec<f32>>, gain: f32) -> Option<ClipAudio> {
        let start = (self.start_ms as usize).checked_mul(48)?;
        let end = (self.end_ms as usize).checked_mul(48)?;
        let gain = gain * self.level.min(100) as f32 * 0.01;
        ClipAudio::new(input.clone(), gain).select(start..end, true)
    }
}

#[derive(Clone, Copy)]
struct PlayRequest {
    id: usize,
    revision: u64,
    /// A private listen can never be promoted to a broadcast.
    to_call: Option<Instant>,
    at: Instant,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    slots: Option<Slots>,
    pub edits: HashMap<String, Adjustment>,
    pub folders: folders::Locations,
    pub enabled: bool,
    pub game_focus: bool,
    pub shortcut: platform::Binding,
    pub size: u32,
    pub level: u32,
    pub numbers: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            slots: None,
            edits: HashMap::new(),
            folders: Default::default(),
            enabled: false,
            game_focus: true,
            shortcut: Default::default(),
            size: 100,
            level: 70,
            numbers: true,
        }
    }
}
impl Settings {
    fn load(path: &PathBuf) -> Self {
        let mut prefs: Self = fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        prefs.size = prefs.size.clamp(65, 130);
        prefs.level = prefs.level.min(100);
        prefs.shortcut.validate();
        prefs.folders.validate();
        prefs.edits.retain(|path, e| {
            valid(path) && e.end_ms > e.start_ms && e.end_ms <= 30_000 && e.level <= 100
        });
        if let Some(slots) = &mut prefs.slots {
            for slot in slots.iter_mut() {
                if !valid(slot) && folders::pinned(slot).is_none() {
                    slot.clear()
                }
            }
        }
        prefs
    }
}
pub(super) struct Audio {
    pub samples: Arc<Vec<f32>>,
    pub clipped: bool,
    pub peaks: [f32; 13],
}
impl Audio {
    pub(super) fn decode(mut samples: Vec<f32>) -> Self {
        let clipped = samples.len() > decoder::PLAY_LIMIT;
        samples.truncate(decoder::PLAY_LIMIT);
        samples.shrink_to_fit();
        let mut peaks = [0f32; 13];
        let chunk = samples.len().div_ceil(peaks.len()).max(1);
        let mut top = 0.0001f32;
        for (v, group) in peaks.iter_mut().zip(samples.chunks(chunk)) {
            *v = group.iter().fold(0f32, |m, v| m.max(v.abs()));
            top = top.max(*v);
        }
        for v in &mut peaks {
            *v = (*v / top).sqrt().max(0.07)
        }
        Self {
            samples: Arc::new(samples),
            peaks,
            clipped,
        }
    }
    pub fn duration(&self) -> f32 {
        self.samples.len() as f32 / RATE as f32
    }
}
pub(super) enum Sample {
    Loading(Receiver<Result<Audio, Problem>>),
    Ready(Audio),
    Failed(Problem),
}
#[derive(Default, PartialEq, Eq, Clone, Copy, Hash, Debug)]
pub(super) enum Tab {
    Wheel,
    #[default]
    Library,
    Game,
    Triggers,
    Add,
}
#[derive(Default)]
pub struct Board {
    pub open: bool,
    pub(super) wheel_bounds: Option<(eg::Pos2, f32)>,
    pub(super) folding: Option<control::Fold>,
    pub(super) tab: Tab,
    pub(super) prefs: Settings,
    pub(super) folders: folders::Browser,
    pub(super) list: Vec<Clip>,
    pub(super) query: String,
    pub(super) selected: Option<usize>,
    pending_play: Option<PlayRequest>,
    pub(super) editor: editor::Editor,
    pub(super) triggers: triggers::Triggers,
    profile: Option<(String, i64)>,
    pub(super) clipping: editor::call::Clipping,
    visible: Vec<usize>,
    pub(super) assigning: bool,
    pub(super) loading: Option<Receiver<Result<Vec<Clip>, String>>>,
    pub(super) hint: String,
    pub(super) shortcut_note: String,
    pub(super) recorder: platform::Recorder,
    pub(super) cache: HashMap<String, Sample>,
    pub(super) prepared: bool,
    resolved: [Option<usize>; COUNT],
    pub(super) revision: u64,
    pub(super) dirty: bool,
    pub(super) playback: Option<(usize, Instant, f32, bool)>,
    preview: Option<(cpal::Stream, Instant)>,
    file: Option<PathBuf>,
    fetched: bool,
    idle: Option<Instant>,
}
impl Board {
    pub fn shortcut_label(&self) -> String {
        self.prefs.shortcut.label()
    }
    pub fn enabled(&self) -> bool {
        self.prefs.enabled
    }
    pub fn open_wheel_settings(&mut self) {
        if !self.busy() {
            self.open_list();
            self.tab = Tab::Game;
        }
    }
    pub fn capture_binding(&mut self, input: &mut eg::RawInput) {
        if self.open && self.tab == Tab::Game {
            self.recorder.input(input);
        } else {
            self.recorder = Default::default();
        }
    }
    pub(super) fn manual_pending(&self) -> bool {
        self.pending_play.is_some()
    }
    pub fn playing(&self) -> bool {
        self.playback.is_some()
    }
    pub fn open_list(&mut self) {
        self.folding = None;
        if !self.busy() {
            self.editor.close_edit();
        }
        self.folders.reset();
        self.open = true;
        self.tab = Tab::Library;
        self.pending_play = None;
        self.assigning = false;
    }
    pub fn busy(&self) -> bool {
        self.editor.saving()
    }
    pub fn working(&self) -> bool {
        self.busy()
            || (self.open
                && (self.loading.is_some() || self.pending_play.is_some() || self.recording()))
    }
    pub fn configure(&mut self, settings: &serde_json::Value) {
        if let Some(kb) = settings["max_sound_kb"]
            .as_u64()
            .or_else(|| s(settings, "max_sound_kb").parse().ok())
            .filter(|kb| (256..=10240).contains(kb))
        {
            self.editor.limit = Some(kb as u32);
        }
    }
    pub(super) fn visible_sounds(&mut self, ids: Vec<usize>) {
        if self.visible != ids {
            self.prepared = false;
            self.visible = ids;
        }
    }
    pub fn practice(&self) -> bool {
        self.open && self.tab == Tab::Game && (self.prefs.enabled || self.recorder.active())
    }
    fn load(&mut self, host: &str, token: &str) {
        if self.loading.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.loading = Some(rx);
        self.hint = "Loading sounds…".into();
        self.fetched = true;
        self.prepared = false;
        self.selected = None;
        self.pending_play = None;
        self.assigning = false;
        self.revision = self.revision.wrapping_add(1);
        self.playback = None;
        let host = host.to_owned();
        let token = token.to_owned();
        std::thread::spawn(move || {
            let _ = tx.send(library(&host, &token));
        });
    }
    pub(super) fn refresh(&mut self, host: &str, token: &str) {
        if self.loading.is_some() {
            return;
        }
        self.triggers.detach();
        self.cache.retain(|_, s| matches!(s, Sample::Loading(_)));
        self.list.clear();
        self.folders.clear();
        self.visible.clear();
        self.resolved.fill(None);
        self.prepared = false;
        self.load(host, token)
    }
    pub fn invalidate(&mut self) {
        self.folding = None;
        self.triggers.detach();
        self.fetched = false;
        self.playback = None;
        self.preview = None;
        self.list.clear();
        self.folders.clear();
        self.visible.clear();
        self.resolved.fill(None);
        self.prepared = false;
        self.cache.clear();
        self.selected = None;
        self.pending_play = None;
        self.loading = None;
        self.assigning = false;
        self.revision = self.revision.wrapping_add(1);
    }
    pub(super) fn first_eight(&mut self) {
        let mut slots: Slots = Default::default();
        self.ensure_folders();
        for (slot, key) in slots.iter_mut().zip(self.default_wheel()) {
            *slot = key;
        }
        self.prefs.slots = Some(slots);
        self.changed()
    }
    fn resolve_slots(&mut self) {
        self.prepared = false;
        self.resolved = std::array::from_fn(|n| {
            let path = self.prefs.slots.as_ref()?.get(n)?;
            if !path.starts_with('/') {
                return None;
            }
            self.list.iter().position(|c| &c.path == path)
        });
    }
    pub(super) fn changed(&mut self) {
        self.folders.reset();
        self.resolve_slots();
        self.revision = self.revision.wrapping_add(1);
        self.dirty = true;
        self.assigning = false;
    }
    pub(super) fn slot_key(&self, n: usize) -> Option<&str> {
        self.prefs.slots.as_ref()?.get(n).map(String::as_str)
    }
    pub(super) fn slot(&self, n: usize) -> Option<usize> {
        self.resolved.get(n).copied().flatten()
    }
    pub(super) fn position(&self, id: usize) -> Option<usize> {
        self.prefs
            .slots
            .as_ref()?
            .iter()
            .position(|s| *s == self.list[id].path)
    }
    pub(super) fn place(&mut self, index: usize, id: Option<usize>) {
        let path = id
            .and_then(|id| self.list.get(id))
            .map(|c| c.path.clone())
            .unwrap_or_default();
        self.place_key(index, path)
    }
    pub(super) fn place_key(&mut self, index: usize, path: String) {
        if index >= COUNT {
            return;
        }
        let slots = self.prefs.slots.get_or_insert_with(Default::default);
        if let Some(old) = slots.iter().position(|s| *s == path && !path.is_empty()) {
            slots.swap(old, index);
        } else {
            slots[index] = path
        }
        self.changed();
    }
    pub(super) fn deselect(&mut self) {
        self.selected = None;
        self.pending_play = None;
        self.prepared = false;
        self.hint.clear();
    }
    pub(super) fn select(&mut self, id: usize) {
        let Some(clip) = self.list.get(id) else {
            return;
        };
        if matches!(self.cache.get(&clip.path),Some(Sample::Failed(e)) if e.retryable()) {
            self.cache.remove(&clip.path);
        }
        self.prepared = false;
        self.pending_play = None;
        self.selected = Some(id);
        self.folders.pin = None;
        self.assigning = false;
        self.hint.clear();
    }
    pub(super) fn sample(&self, id: usize) -> Option<&Sample> {
        self.cache.get(&self.list.get(id)?.path)
    }
    pub(super) fn audio(&self, id: usize) -> Option<&Audio> {
        match self.sample(id)? {
            Sample::Ready(a) => Some(a),
            _ => None,
        }
    }
    pub(super) fn pcm(&self, id: usize) -> Option<ClipAudio> {
        let audio = self.audio(id)?;
        let gain = self.prefs.level as f32 * 0.01 * self.list.get(id)?.level;
        if let Some(edit) = self.prefs.edits.get(&self.list[id].path) {
            return edit.apply(&audio.samples, gain);
        }
        Some(ClipAudio::new(audio.samples.clone(), gain))
    }
    fn prepare(&mut self, host: &str, token: &str, ctx: &eg::Context) {
        if self.prepared {
            return;
        }
        let wanted = self
            .selected
            .into_iter()
            .filter(|_| self.open)
            .chain(self.folders.game.into_iter().flatten())
            .chain(self.trigger_sounds())
            .chain(self.wheel_sounds())
            .chain(
                (0..COUNT)
                    .filter(|_| self.open && self.tab != Tab::Triggers || self.prefs.enabled)
                    .filter_map(|i| self.slot(i)),
            )
            .chain(self.visible.iter().copied().take(10))
            .filter_map(|id| self.list.get(id).map(|c| c.path.clone()))
            .collect::<Vec<_>>();
        let mut active = 0;
        self.cache.retain(|path, state| {
            if let Sample::Loading(rx) = state {
                *state = match rx.try_recv() {
                    Ok(Ok(audio)) => Sample::Ready(audio),
                    Ok(Err(e)) => Sample::Failed(e),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Sample::Failed(Problem::Transient("Could not load this sound."))
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        active += 1;
                        return true;
                    }
                }
            }
            wanted.contains(path)
        });
        for path in wanted {
            if active >= 2 {
                break;
            }
            if self.cache.contains_key(&path) {
                continue;
            }
            let (tx, rx) = mpsc::sync_channel(1);
            self.cache.insert(path.clone(), Sample::Loading(rx));
            active += 1;
            let (host, token, ctx) = (host.to_owned(), token.to_owned(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(decoder::download(&host, &token, &path, false).map(Audio::decode));
                ctx.request_repaint();
            });
        }
        self.prepared = active == 0;
        if active > 0 {
            ctx.request_repaint_after(Duration::from_millis(60))
        }
    }
    fn save(&mut self) {
        let Some(path) = &self.file else { return };
        self.dirty = false;
        if fs::create_dir_all(path.parent().unwrap())
            .and_then(|_| fs::write(path, serde_json::to_vec_pretty(&self.prefs)?))
            .is_err()
        {
            self.hint = "Couldn’t save your soundboard preferences.".into()
        }
    }
    pub(crate) fn stop(&mut self, call: Option<&Voice>) {
        self.folding = None;
        self.triggers.interrupt();
        self.pending_play = None;
        self.preview = None;
        self.editor.audition = None;
        self.playback = None;
        if let Some(c) = call {
            c.stop_sound()
        }
        self.hint = "Playback stopped.".into()
    }
    pub(super) fn listen(
        &mut self,
        call: Option<&Voice>,
        output: &str,
        data: ClipAudio,
    ) -> Result<(), String> {
        self.triggers.interrupt();
        self.preview = None;
        self.playback = None;
        self.editor.audition = None;
        if let Some(c) = call.filter(|v| v.joined()) {
            if c.audio.output_fault.load(Relaxed) {
                return Err("Reconnect your audio output to hear previews.".into());
            }
            if c.audio.deaf.load(Relaxed) {
                return Err("Undeafen to hear previews.".into());
            }
            c.stop_sound();
            c.audio.monitor_sound(data);
        } else {
            let controls = Arc::new(Controls::default());
            controls.volume.store(100, Relaxed);
            let end =
                Instant::now() + Duration::from_secs_f32(data.len() as f32 / RATE as f32 + 0.25);
            controls.monitor_sound(data);
            self.preview = Some((audio::output(controls, output)?, end));
        }
        Ok(())
    }
    pub(super) fn queued(&self, id: usize) -> bool {
        self.pending_play.is_some_and(|q| q.id == id)
    }

    pub(super) fn request(&mut self, id: usize, scope: &editor::Scope<'_>, private: bool) {
        if self.queued(id)
            || self
                .playback
                .is_some_and(|(current, _, _, mode)| current == id && mode == private)
        {
            self.stop(scope.call);
            return;
        }
        self.select(id);
        if let Some(Sample::Failed(e)) = self.sample(id) {
            self.hint = e.message().into();
            return;
        }
        if self.audio(id).is_some() {
            if let Err(e) = self.play(id, scope.call, scope.output, private) {
                self.hint = e
            }
            return;
        }
        // Waiting for a download must not silently play much later in a
        // different channel, on a new connection or after closing the panel.
        self.stop(scope.call);
        let to_call = if private {
            None
        } else {
            let Some(call) = scope
                .call
                .filter(|c| scope.allowed && c.joined() && !c.audio.silent())
            else {
                return;
            };
            Some(call.start)
        };
        self.pending_play = Some(PlayRequest {
            id,
            to_call,
            revision: self.revision,
            at: Instant::now(),
        });
        self.hint = "Loading sound…".into();
        self.prepared = false;
    }

    fn play_ready(&mut self, call: Option<&Voice>, output: &str, allowed: bool) {
        let Some(q) = self.pending_play.take() else {
            return;
        };
        if !self.open
            || self.tab != Tab::Library
            || q.revision != self.revision
            || self.selected != Some(q.id)
            || q.at.elapsed() >= Duration::from_secs(4)
            || q.to_call.is_some_and(|at| {
                !allowed || !call.is_some_and(|c| c.start == at && c.joined() && !c.audio.silent())
            })
        {
            self.hint = "Playback cancelled.".into();
            return;
        }
        match self.sample(q.id) {
            Some(Sample::Failed(e)) => self.hint = e.message().into(),
            Some(Sample::Ready(_)) => {
                if let Err(e) = self.play(q.id, call, output, q.to_call.is_none()) {
                    self.hint = e
                }
            }
            _ => self.pending_play = Some(q),
        }
    }
    pub(super) fn play(
        &mut self,
        id: usize,
        call: Option<&Voice>,
        output: &str,
        private: bool,
    ) -> Result<(), String> {
        self.pending_play = None;
        let data = self.pcm(id).ok_or("Sound is not ready yet.")?;
        if data.is_empty() || self.prefs.level == 0 || self.list[id].level <= 0. {
            return Err("Sound is silent.".into());
        }
        let duration = data.len() as f32 / RATE as f32;
        self.triggers.interrupt();
        self.preview = None;
        if private {
            self.listen(call, output, data)?;
        } else if !call.is_some_and(|c| c.play(data)) {
            return Err("Join voice and unmute to share a sound.".into());
        }
        self.hint.clear();
        self.folding = None;
        self.playback = Some((id, Instant::now(), duration, private));
        Ok(())
    }
}
impl App {
    pub(crate) fn owns_trigger_input(&self) -> bool {
        !self.prefs.streamer
            && !self.nav.other_voice
            && self.retry.is_none()
            && self.call.as_ref().is_some_and(|c| {
                c.owned_by(&self.host, self.identity["id"].as_i64().unwrap_or_default())
            })
    }
    pub(crate) fn board_ready(&self) -> bool {
        self.connected
            && self.addons.wheel()
            && self.call.as_ref().is_some_and(|call| {
                call.joined()
                    && self.channels.iter().any(|ch| {
                        s(ch, "code") == call.code
                            && ch["soundboard_enabled"] != 0
                            && ch["soundboard_enabled"] != false
                    })
            })
    }
    pub fn pump_board(&mut self, ctx: &eg::Context) {
        let permitted = self.addons.wheel();
        self.check_clips();
        let sharing = self
            .board
            .playback
            .is_some_and(|(_, _, _, private)| !private);
        let allowed = self.board_ready();
        let voice = (self.board.prefs.enabled || sharing) && allowed;
        let account = self.identity["id"].as_i64().unwrap_or_default();
        let trigger_call = self
            .call
            .as_ref()
            .filter(|_| allowed && self.owns_trigger_input());
        let b = &mut self.board;
        if b.profile
            .as_ref()
            .is_some_and(|(host, id)| host != &self.host || *id != account)
        {
            b.stop(self.call.as_ref());
            *b = Board::default();
        }
        if (b.pending_play.is_some() || b.playback.is_some() || b.editor.audition.is_some())
            && self
                .call
                .as_ref()
                .is_some_and(|v| v.audio.output_fault.load(Relaxed))
        {
            b.stop(self.call.as_ref());
        }
        if b.file.is_none() {
            let name =
                crate::dm::digest(format!("{}\0{}", self.host, self.identity["id"]).as_bytes());
            let path = crate::configuration()
                .join("profiles")
                .join(format!("{name}-sounds.json"));
            b.prefs = Settings::load(&path);
            b.file = Some(path);
            b.profile = Some((self.host.clone(), account));
            if account > 0 && !self.host.is_empty() {
                b.triggers = triggers::Triggers::load(&name);
            }
        }
        if b.dirty && !ctx.input(|i| i.pointer.primary_down()) {
            b.save()
        }
        if b.preview
            .as_ref()
            .is_some_and(|(_, at)| Instant::now() > *at)
        {
            b.preview = None
        }
        if b.playback
            .is_some_and(|(_, t, len, _)| t.elapsed().as_secs_f32() >= len)
        {
            b.playback = None;
            b.triggers.interrupt();
        }
        if b.folding.is_some()
            && (b.playback.is_none()
                || b.open
                || b.folding.as_ref().is_some_and(|f| f.finished(ctx)))
        {
            b.folding = None;
        }
        if sharing
            && (!voice
                || self.call.as_ref().is_some_and(|v| v.audio.silent())
                || b.triggers.automatic.is_some() && trigger_call.is_none())
        {
            b.stop(self.call.as_ref());
        }
        if !b.open
            || b.tab != Tab::Add
            || !permitted
            || self.nav.other_voice
            || !upload::allowed(&self.identity)
        {
            b.cancel_editor_recording();
        }
        if !b.open || b.tab != Tab::Triggers || !permitted || self.prefs.streamer {
            b.triggers.close();
        } else if self.nav.other_voice
            || self.devices.open
            || self
                .call
                .as_ref()
                .is_some_and(|c| c.audio.deaf.load(Relaxed) || c.audio.unavailable())
        {
            b.triggers.cancel();
        }
        if let Some(result) = b.editor.poll(ctx) {
            match result {
                Ok(receipt) => {
                    b.stop(self.call.as_ref());
                    if let Some(old) = &receipt.replaces {
                        if let Some(slots) = &mut b.prefs.slots {
                            for path in slots.iter_mut().filter(|p| *p == old) {
                                path.clone_from(&receipt.path);
                            }
                        }
                        b.prefs.edits.remove(old);
                        b.prefs.folders.replace(old, &receipt.path);
                        b.triggers.replace(old, &receipt.path);
                        b.dirty = true;
                    }
                    b.invalidate();
                    b.query.clear();
                    b.tab = Tab::Library;
                    b.editor.show_after_refresh = Some(receipt);
                }
                Err(e) => {
                    b.editor.note = e.clone();
                    b.hint = e;
                }
            }
        }
        if !b.open || b.tab != Tab::Library || !permitted {
            if b.pending_play.take().is_some() {
                b.hint.clear();
            }
            b.visible_sounds(Vec::new());
        }
        if b.editor.audition.is_some() && (!b.open || b.tab != Tab::Add) {
            b.stop(self.call.as_ref());
        }
        if !permitted {
            b.open = false;
            b.preview = None;
        }
        if !b.open {
            b.folders.reset();
            b.assigning = false;
        }
        let triggers_on = b.trigger_cache(trigger_call.is_some());
        if !b.open && !(voice && b.prefs.enabled) && !triggers_on {
            if b.idle.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(90) {
                b.prepared = false;
                b.cache.clear()
            }
            return;
        }
        b.idle = None;
        if !b.fetched {
            b.load(&self.host, &self.token)
        }
        if let Some(rx) = b.loading.as_ref() {
            let r = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err("Could not load sounds.".into()),
            };
            b.loading = None;
            match r {
                Ok(list) => {
                    b.list = list;
                    b.index_folders();
                    b.hint = if b.list.is_empty() {
                        "No sounds on this server.".into()
                    } else {
                        String::new()
                    };
                    if b.prefs.slots.is_none() && !b.list.is_empty() {
                        b.first_eight()
                    } else {
                        b.resolve_slots()
                    }
                    if let Some(done) = b.editor.show_after_refresh.take() {
                        if let Some(idx) = b.list.iter().position(|s| s.path == done.path) {
                            b.show_receipt_folder(idx, done.added);
                            b.select(idx);
                        }
                        b.hint = done.note;
                    }
                }
                Err(e) => b.hint = e,
            }
        }
        b.prepare(&self.host, &self.token, ctx);
        b.play_ready(self.call.as_ref(), &self.devices.devices.output, allowed);
        if let Some(call) = trigger_call.filter(|_| triggers_on) {
            b.pump_triggers(ctx, call);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn board() -> Board {
        let list = (1..=10)
            .map(|n| Clip {
                name: format!("Clip {n}"),
                path: format!("/uploads/clip-{n}.wav"),
                level: 1.,
            })
            .collect();
        let mut b = Board {
            list,
            ..Default::default()
        };
        b.first_eight();
        b
    }
    impl Board {
        pub(crate) fn fixture_playback(call: &Voice, private: bool) -> Result<(), String> {
            let mut b = board();
            let clip = b.list[0].path.clone();
            b.cache.insert(
                clip,
                Sample::Ready(Audio::decode(crate::voice::test_audio::chime())),
            );
            let scope = editor::Scope {
                host: "",
                token: "",
                allowed: true,
                manage: false,
                call: Some(call),
                output: "",
                mic: None,
            };
            b.request(0, &scope, private);
            if b.playback
                .is_some_and(|(id, _, _, p)| id == 0 && p == private)
            {
                Ok(())
            } else {
                Err(b.hint)
            }
        }
    }
    #[test]
    fn a_single_click_in_the_smallest_window_starts_or_cancels_loading() {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let p = Palette::default();
        p.apply(&ctx);
        let mut app = App {
            board: board(),
            ..Default::default()
        };
        app.board.open_list();
        let key = app.board.list[0].path.clone();
        let (_tx, rx) = mpsc::channel();
        app.board.cache.insert(key, Sample::Loading(rx));
        let mut frame = |events| {
            let input = eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(520., 480.),
                )),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |root| app.show_board(root.ctx(), p))
        };
        for _ in 0..7 {
            frame(vec![]);
        }
        let buttons = frame(vec![])
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                eg::Shape::Text(t) if t.galley.text() == "Play" => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(buttons.len() >= 3, "Play has to be visible on the list");
        let pos = buttons[0];
        assert!(pos.x < 510. && pos.y < 460.);
        for pressed in [true, false] {
            frame(vec![
                eg::Event::PointerMoved(pos),
                eg::Event::PointerButton {
                    pos,
                    button: eg::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]);
        }
        assert!(app.board.queued(0));
        assert!(app.board.pending_play.unwrap().to_call.is_none());
        app.board.open = false;
        app.board.play_ready(None, "", true);
        assert!(!app.board.queued(0));
    }
    #[test]
    fn delayed_playback_cannot_cross_calls_or_run_after_timeout() {
        let mut b = board();
        b.open_list();
        let scope = editor::Scope {
            host: "",
            token: "",
            allowed: false,
            manage: false,
            call: None,
            output: "",
            mic: None,
        };
        b.request(1, &scope, true);
        b.pending_play.as_mut().unwrap().at -= Duration::from_secs(5);
        b.play_ready(None, "", true);
        assert!(!b.queued(1));
        b.request(1, &scope, true);
        b.pending_play.as_mut().unwrap().to_call = Some(Instant::now());
        b.play_ready(None, "", true);
        assert!(!b.queued(1));
        assert!(!b.playing());
    }

    #[test]
    fn personal_edits_preserve_the_shared_recording_and_limit_its_level() {
        let mut b = board();
        let path = b.list[0].path.clone();
        b.prefs.level = 50;
        b.list[0].level = 0.8;
        b.cache.insert(
            path.clone(),
            Sample::Ready(Audio::decode(vec![0.5; 48_000])),
        );
        b.prefs.edits.insert(
            path.clone(),
            Adjustment {
                start_ms: 200,
                end_ms: 600,
                level: 50,
            },
        );
        let saved: Settings =
            serde_json::from_str(&serde_json::to_string(&b.prefs).unwrap()).unwrap();
        assert_eq!(saved.edits, b.prefs.edits);
        let pcm = b.pcm(0).unwrap();
        assert_eq!(pcm.len(), 19200);
        let ctrl = Controls::default();
        ctrl.monitor_sound(pcm);
        let block = ctrl.output_block();
        assert_eq!(block[1], 0.);
        assert!((block[481] - 0.1).abs() < 0.0001);
        assert_eq!(b.audio(0).unwrap().samples.len(), 48_000);
        b.list[0].level = 0.;
        ctrl.monitor_sound(b.pcm(0).unwrap());
        // Playout has a one-sample delay from the previous block.
        assert!(ctrl.output_block()[1..].iter().all(|&x| x == 0.));
        b.prefs.edits.remove(&path);
        assert_eq!(b.pcm(0).unwrap().len(), 48_000);
    }

    #[test]
    fn saved_slots_survive_reordering_and_leave_missing_sounds_empty() {
        let mut first = board();
        assert!(!first.prefs.enabled);
        let rev = first.revision;
        first.place(0, Some(4));
        assert_eq!(first.slot(4), Some(0));
        assert_eq!(first.slot(0), Some(4));
        first.place(1, Some(9));
        first.place(3, None);
        first.prefs.enabled = true;
        assert_ne!(first.revision, rev);
        let path = crate::configuration().join("test-board.json");
        first.file = Some(path.clone());
        first.save();
        let mut next = board();
        next.prefs = Settings::load(&path);
        next.list.reverse();
        next.list.retain(|c| c.path != "/uploads/clip-5.wav");
        next.resolve_slots();
        assert_eq!(next.slot(0), None);
        assert_eq!(next.list[next.slot(1).unwrap()].name, "Clip 10");
        assert!(next.slot(3).is_none());
        assert!(next.prefs.enabled);
        next.invalidate();
        assert!(next.slot(1).is_none());
    }
    #[test]
    fn playback_survives_cache_eviction_and_keeps_its_original_gain() {
        let mut b = board();
        let key = b.list[0].path.clone();
        b.prefs.level = 50;
        b.cache
            .insert(key, Sample::Ready(Audio::decode(vec![0.5; 48_000])));
        let source = Arc::downgrade(&b.audio(0).unwrap().samples);
        let controls = Controls::default();
        controls.monitor_sound(b.pcm(0).unwrap());
        assert_eq!(source.strong_count(), 2);
        b.prefs.level = 10;
        b.cache.clear();
        assert_eq!(source.strong_count(), 1);
        for _ in 0..50 {
            assert_eq!(controls.output_block()[100], 0.25);
        }
        assert_eq!(source.strong_count(), 0);
    }
    #[test]
    fn server_and_playback_levels_are_independent() {
        let mut b = board();
        b.list[1].level = 0.5;
        b.prefs.level = 40;
        let key = b.list[1].path.clone();
        b.cache
            .insert(key, Sample::Ready(Audio::decode(vec![0.8, -0.8])));
        let controls = Controls::default();
        controls.monitor_sound(b.pcm(1).unwrap());
        let pcm = controls.output_block();
        assert!((pcm[1] - 0.16).abs() < 0.00001);
        assert!((pcm[2] + 0.16).abs() < 0.00001);
        assert_eq!(*b.audio(1).unwrap().samples, [0.8, -0.8]);
    }
}
