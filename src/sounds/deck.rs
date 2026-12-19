//! The eight positions are saved by server path, never by the current sort
//! order. A removed clip leaves an empty slot instead of playing a substitute.
use super::*;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

pub(super) const COUNT: usize = 8;
type Slots = [String; COUNT];
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    slots: Option<Slots>,
    pub enabled: bool,
    pub shortcut: platform::Binding,
    pub size: u32,
    pub level: u32,
    pub numbers: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            slots: None,
            enabled: false,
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
        if let Some(slots) = &mut prefs.slots {
            for slot in slots.iter_mut() {
                if !valid(slot) {
                    slot.clear()
                }
            }
        }
        prefs
    }
}
pub(super) struct Audio {
    pub samples: Vec<f32>,
    pub peaks: [f32; 13],
}
impl Audio {
    fn decode(samples: Vec<f32>) -> Self {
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
        Self { samples, peaks }
    }
    pub fn duration(&self) -> f32 {
        self.samples.len() as f32 / RATE as f32
    }
}
pub(super) enum Sample {
    Loading(Receiver<Result<Audio, String>>),
    Ready(Audio),
    Failed(String),
}
#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(super) enum Tab {
    #[default]
    Wheel,
    Library,
    Game,
    Add,
}
#[derive(Default)]
pub struct Board {
    pub open: bool,
    pub(super) tab: Tab,
    pub(super) prefs: Settings,
    pub(super) list: Vec<Clip>,
    pub(super) query: String,
    pub(super) selected: Option<usize>,
    pub(super) tuning: bool,
    pub(super) editor: editor::Editor,
    visible: Vec<usize>,
    pub(super) assigning: bool,
    pub(super) loading: Option<Receiver<Result<Vec<Clip>, String>>>,
    pub(super) hint: String,
    pub(super) shortcut_note: String,
    pub(super) cache: HashMap<String, Sample>,
    prepared: bool,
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
    pub fn playing(&self) -> bool {
        self.playback.is_some()
    }
    pub fn open_list(&mut self) {
        self.open = true;
        self.tab = Tab::Library;
        self.tuning = false;
        self.assigning = false;
    }
    pub fn busy(&self) -> bool {
        self.editor.saving()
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
        self.open && self.tab == Tab::Game && self.prefs.enabled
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
        self.tuning = false;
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
        self.cache.retain(|_, s| matches!(s, Sample::Loading(_)));
        self.list.clear();
        self.visible.clear();
        self.resolved.fill(None);
        self.prepared = false;
        self.load(host, token)
    }
    pub fn invalidate(&mut self) {
        self.fetched = false;
        self.playback = None;
        self.preview = None;
        self.list.clear();
        self.visible.clear();
        self.resolved.fill(None);
        self.prepared = false;
        self.cache.clear();
        self.selected = None;
        self.tuning = false;
        self.loading = None;
        self.assigning = false;
        self.revision = self.revision.wrapping_add(1);
    }
    pub(super) fn first_eight(&mut self) {
        let mut slots: Slots = Default::default();
        for (slot, clip) in slots.iter_mut().zip(&self.list) {
            *slot = clip.path.clone()
        }
        self.prefs.slots = Some(slots);
        self.changed()
    }
    fn resolve_slots(&mut self) {
        self.prepared = false;
        self.resolved = std::array::from_fn(|n| {
            let path = self.prefs.slots.as_ref()?.get(n)?;
            if path.is_empty() {
                return None;
            }
            self.list.iter().position(|c| &c.path == path)
        });
    }
    fn changed(&mut self) {
        self.resolve_slots();
        self.revision = self.revision.wrapping_add(1);
        self.dirty = true;
        self.assigning = false;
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
        if index >= COUNT {
            return;
        }
        let path = id
            .and_then(|id| self.list.get(id))
            .map(|c| c.path.clone())
            .unwrap_or_default();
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
        self.tuning = false;
        self.prepared = false;
        self.hint.clear();
    }
    pub(super) fn select(&mut self, id: usize) {
        let Some(clip) = self.list.get(id) else {
            return;
        };
        if let Some(Sample::Failed(_)) = self.cache.get(&clip.path) {
            self.cache.remove(&clip.path);
        }
        self.prepared = false;
        if self.selected != Some(id) {
            self.tuning = false;
        }
        self.selected = Some(id);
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
    pub(super) fn pcm(&self, id: usize) -> Option<Vec<f32>> {
        let audio = self.audio(id)?;
        let gain = self.prefs.level as f32 * 0.01 * self.list.get(id)?.level;
        Some(audio.samples.iter().map(|x| x * gain).collect())
    }
    fn prepare(&mut self, host: &str, token: &str, ctx: &eg::Context) {
        if self.prepared {
            return;
        }
        let wanted = self
            .selected
            .into_iter()
            .chain((0..COUNT).filter_map(|i| self.slot(i)))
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
                        Sample::Failed("Could not load this sound.".into())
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
                let _ = tx.send(audio_file(&host, &token, &path).map(Audio::decode));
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
        data: Vec<f32>,
    ) -> Result<(), String> {
        self.preview = None;
        self.playback = None;
        self.editor.audition = None;
        if let Some(c) = call.filter(|v| v.joined()) {
            if c.audio.deaf.load(Relaxed) {
                return Err("Undeafen to hear previews.".into());
            }
            c.stop_sound();
            c.audio.mixer.lock().unwrap().preview = data.into();
        } else {
            let controls = Arc::new(Controls::default());
            controls.volume.store(100, Relaxed);
            let end =
                Instant::now() + Duration::from_secs_f32(data.len() as f32 / RATE as f32 + 0.25);
            controls.mixer.lock().unwrap().preview = data.into();
            self.preview = Some((audio::output(controls, output)?, end));
        }
        Ok(())
    }
    pub(super) fn play(
        &mut self,
        id: usize,
        call: Option<&Voice>,
        output: &str,
        private: bool,
    ) -> Result<(), String> {
        let data = self.pcm(id).ok_or("Sound is not ready yet.")?;
        if data.is_empty() || self.prefs.level == 0 || self.list[id].level <= 0. {
            return Err("Sound is silent.".into());
        }
        let duration = data.len() as f32 / RATE as f32;
        self.preview = None;
        if private {
            self.listen(call, output, data)?;
        } else if !call.is_some_and(|c| c.play(data)) {
            return Err("Join voice and unmute to share a sound.".into());
        }
        self.hint.clear();
        self.playback = Some((id, Instant::now(), duration, private));
        Ok(())
    }
}
impl App {
    pub(super) fn board_ready(&self) -> bool {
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
        let sharing = self
            .board
            .playback
            .is_some_and(|(_, _, _, private)| !private);
        let voice = (self.board.prefs.enabled || sharing) && self.board_ready();
        let b = &mut self.board;
        if b.file.is_none() {
            let name =
                crate::dm::digest(format!("{}\0{}", self.host, self.identity["id"]).as_bytes());
            let path = crate::configuration()
                .join("profiles")
                .join(format!("{name}-sounds.json"));
            b.prefs = Settings::load(&path);
            b.file = Some(path);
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
            b.playback = None
        }
        if sharing && (!voice || self.call.as_ref().is_some_and(|v| v.audio.silent())) {
            b.stop(self.call.as_ref());
        }
        if let Some(result) = b.editor.poll(ctx) {
            match result {
                Ok(receipt) => {
                    b.stop(self.call.as_ref());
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
        if !b.open || b.tab != Tab::Library {
            b.visible_sounds(Vec::new());
        }
        if b.editor.audition.is_some() && (!b.open || b.tab != Tab::Add) {
            b.stop(self.call.as_ref());
        }
        if !permitted {
            b.open = false;
            b.preview = None;
        }
        if !b.open && !(voice && b.prefs.enabled) {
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
                            b.select(idx);
                        }
                        b.hint = done.note;
                    }
                }
                Err(e) => b.hint = e,
            }
        }
        b.prepare(&self.host, &self.token, ctx);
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
            b.play(0, Some(call), "", private)
        }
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
    fn server_and_playback_levels_are_independent() {
        let mut b = board();
        b.list[1].level = 0.5;
        b.prefs.level = 40;
        let key = b.list[1].path.clone();
        b.cache
            .insert(key, Sample::Ready(Audio::decode(vec![0.8, -0.8])));
        let pcm = b.pcm(1).unwrap();
        assert!((pcm[0] - 0.16).abs() < 0.00001);
        assert!((pcm[1] + 0.16).abs() < 0.00001);
        assert_eq!(b.audio(1).unwrap().samples, [0.8, -0.8]);
    }
}
