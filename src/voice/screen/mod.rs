//! Screens are scoped to one Voice instance. A capture needs two grants:
//! local confirmation after the OS chooser, then acknowledgement from Haven.
mod camera;
mod capture;
#[cfg(any(test, feature = "preview-examples"))]
mod example;
mod frame;
mod game_audio;
mod roster;
mod setup;
pub(crate) use roster::list as stream_list;
#[cfg(feature = "preview-examples")]
pub(crate) use setup::example_share;
pub(crate) mod ui;
mod viewer;
pub(crate) use capture::screenshot;
pub(super) use capture::Source;
pub(super) use viewer::Sink;

use super::{audio::Controls, Wire};
use crate::{eg, protocol::ScreenAck};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::watch;

pub(super) struct Media {
    pub source: watch::Receiver<Option<Arc<Source>>>,
    pub camera: watch::Receiver<Option<Arc<Source>>>,
    pub sink: Sink,
}

#[derive(PartialEq, Eq, Clone, Debug)]
pub struct Remote {
    pub name: String,
    stream: String,
    has_audio: Option<bool>,
}

const MAX_TILES: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
enum Feed {
    Screen(i64),
    Camera(i64),
}
impl Feed {
    fn author(self) -> i64 {
        match self {
            Self::Screen(id) | Self::Camera(id) => id,
        }
    }
    fn source(self) -> &'static str {
        match self {
            Self::Screen(_) => "screen",
            Self::Camera(_) => "webcam",
        }
    }
}

#[derive(Default)]
struct View {
    pub texture: Option<eg::TextureHandle>,
    surround: ui::Surround,
    travel: ui::Travel,
    pub(crate) frame: u64,
}

struct Recovery {
    // Lives for this Watch selection, including reconnects. Never persist a
    // game level with the caller's microphone preferences.
    sound: super::Level,
    view: View,
    stream: String,
    waiting_for_id: bool,
    hidden: bool,
    ctx: eg::Context,
    frame: u64,
    since: Instant,
    step: u8,
}

#[derive(Copy, Clone, Default, PartialEq, Eq, Debug)]
enum Stage {
    #[default]
    Chat,
    Expanded,
    Picture,
    Window,
}

pub struct Screens {
    wire: Wire,
    audio: Arc<Controls>,
    local: Option<Arc<Source>>,
    replacement: Option<Arc<Source>>,
    camera: camera::Camera,
    active: watch::Sender<Option<Arc<Source>>>,
    requested: Option<Instant>,
    options: setup::Options,
    pub message: Option<&'static str>,
    preview_texture: Option<(eg::TextureHandle, Arc<eg::ColorImage>)>,
    viewers: Option<usize>,
    pub remote: BTreeMap<i64, Remote>,
    stage: Stage,
    folded: bool,
    dock_height: Option<f32>,
    picture: ui::Placement,
    zoom: ui::Zoom,
    spotlight: bool,
    pinned: bool,
    selected: Option<Feed>,
    sink: Sink,
    tiles: BTreeMap<Feed, Recovery>,
    cameras: BTreeMap<i64, Remote>,
    pub has_streams: bool,
}
impl Screens {
    pub(super) fn new(wire: Wire, has_streams: bool, audio: Arc<Controls>) -> (Self, Media) {
        let (active, source) = watch::channel(None);
        let (cam_tx, camera) = watch::channel(None);
        let sink = Sink::default();
        let media = Media {
            camera,
            source,
            sink: sink.clone(),
        };
        (
            Self {
                wire,
                audio,
                local: None,
                replacement: None,
                camera: camera::Camera::new(cam_tx),
                active,
                requested: None,
                options: Default::default(),
                message: None,
                preview_texture: None,
                viewers: None,
                remote: BTreeMap::new(),
                stage: Stage::Chat,
                folded: false,
                dock_height: None,
                picture: Default::default(),
                zoom: Default::default(),
                spotlight: false,
                pinned: false,
                selected: None,
                sink,
                tiles: BTreeMap::new(),
                cameras: BTreeMap::new(),
                has_streams,
            },
            media,
        )
    }
    pub fn choosing(&self) -> bool {
        self.choosing_camera() || self.local.is_some() && !self.live()
    }
    pub fn live(&self) -> bool {
        self.local.as_ref().is_some_and(|s| s.live())
    }
    pub(crate) fn shared_application(&self) -> Option<(&str, &str)> {
        let src = self
            .local
            .as_ref()
            .filter(|s| s.live() && !s.sound.failed())?;
        let app = self.options.selected.as_ref()?;
        Some((&src.id, &app.label))
    }
    pub fn requesting(&self) -> bool {
        self.requested.is_some()
    }
    pub fn preview(&self) -> Option<Arc<eg::ColorImage>> {
        self.replacement.as_ref().or(self.local.as_ref())?.preview()
    }
    pub fn choose(&mut self, ctx: &eg::Context, parent: isize) {
        if self.choosing_camera()
            || self.local.is_some()
            || !self.has_streams
            || self.audio.stop.load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        self.message = None;
        self.options.clear_apps();
        self.options.parent = parent;
        self.pick_window(ctx);
    }
    fn pick_window(&mut self, ctx: &eg::Context) {
        if !self.has_streams
            || self.live()
            || self.requesting()
            || self.choosing_camera()
            || self.audio.stop.load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        if let Some(old) = self.local.take() {
            old.close();
        }
        self.preview_texture = None;
        self.options.reset_preview();
        match Source::pick(self.options.parent, ctx.clone(), self.options.cap) {
            Ok(source) => self.local = Some(source),
            Err(e) => {
                self.stop();
                self.message = Some(e)
            }
        }
        ctx.request_repaint();
    }
    pub fn confirm(&mut self) {
        if self.requesting()
            || self.live()
            || !self.has_streams
            || !self.options.ready()
            || self.audio.stop.load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        if let Some(source) = self
            .local
            .as_ref()
            .filter(|v| !v.closed() && v.preview().is_some())
        {
            self.options.close_editor();
            self.requested = Some(Instant::now());
            self.wire.send(
                "screen-share-started",
                json!({"streamId":source.id,"hasAudio":self.options.selected.is_some()}),
            );
        }
    }
    pub(crate) fn acknowledge(&mut self, ack: ScreenAck) {
        if ack.code != self.wire.code || self.requested.is_none() {
            return;
        }
        let Some(source) = self.local.as_ref().filter(|s| s.id == ack.stream) else {
            return;
        };
        if source.closed()
            || !self.has_streams
            || self.audio.stop.load(std::sync::atomic::Ordering::Acquire)
        {
            self.stop();
            return;
        }
        self.requested = None;
        if let Err(e) = ack.decision {
            self.stop();
            self.message = Some(e);
            return;
        }
        if let Some(app) = self.options.selected.clone() {
            if !source.sound.start(app) {
                self.stop();
                self.message = Some(setup::AUDIO_FAILED);
                return;
            }
        }
        source.publish(self.options.quality);
        self.options.started = Some(Instant::now());
        self.preview_texture = None;
        self.options.preview_since = None;
        self.active.send_replace(Some(source.clone()));
    }
    /// Revoke capture before signalling: the network need not be reachable
    /// for Stop sharing, switching servers or dropping a call to work.
    pub fn stop(&mut self) {
        self.viewers = None;
        self.cancel_switch();
        self.options.clear_apps();
        if let Some(source) = self.local.take() {
            source.close();
            let published = self.active.send_replace(None).is_some();
            if self.requested.take().is_some() || published {
                self.wire.send("screen-share-stopped", json!({}));
            }
        }
        self.preview_texture = None;
    }
    pub fn watching(&self) -> Option<i64> {
        self.selected.map(Feed::author)
    }
    pub fn watching_screen(&self, author: i64) -> bool {
        self.tiles.contains_key(&Feed::Screen(author))
    }
    fn present(&mut self, stage: Stage) {
        if !matches!(stage, Stage::Expanded | Stage::Window) {
            self.zoom = ui::Zoom::default();
        }
        self.stage = stage;
        self.folded = false;
        self.pinned = false;
        self.sync_visible_feeds();
    }
    fn fold(&mut self, folded: bool) {
        self.folded = folded;
        self.sync_visible_feeds();
    }
    // One set of decoders per call, regardless of surface. The mini player
    // shows a single selected feed. Leave the other subscriptions intact.
    fn sync_visible_feeds(&mut self) {
        for (&feed, tile) in &mut self.tiles {
            let hidden =
                self.folded || (self.stage == Stage::Picture && self.selected != Some(feed));
            if tile.hidden == hidden {
                continue;
            }
            tile.hidden = hidden;
            self.sink.hide(feed, hidden);
            tile.view = View::default();
            tile.frame = 0;
            tile.since = Instant::now();
            tile.step = 0;
            if !hidden && !tile.waiting_for_id {
                self.wire.send(
                    "request-video-keyframe",
                    json!({"sharerId":feed.author(),"source":feed.source()}),
                );
            }
        }
    }
    pub fn unwatch(&mut self) {
        self.zoom = ui::Zoom::default();
        self.folded = false;
        self.selected = None;
        self.stage = Stage::Chat;
        self.spotlight = false;
        self.pinned = false;
        self.audio.mixer.lock().unwrap().shared.stop();
        for (feed, _) in std::mem::take(&mut self.tiles) {
            self.end(feed);
        }
    }
    fn end(&self, feed: Feed) {
        self.sink.remove(feed);
        if let Feed::Screen(id) = feed {
            self.wire.send("stream-unwatch", json!({"sharerId":id}));
        }
    }
    fn forget(&mut self, feed: Feed) {
        if self.tiles.remove(&feed).is_none() {
            return;
        }
        self.end(feed);
        if self.selected == Some(feed) {
            self.zoom = ui::Zoom::default();
            self.selected = None;
            self.audio.mixer.lock().unwrap().shared.stop();
            if let Some((&next, _)) = self.tiles.first_key_value() {
                self.focus(next)
            } else {
                self.stage = Stage::Chat;
                self.folded = false;
                self.spotlight = false;
                self.pinned = false;
            }
        }
    }
    fn focus(&mut self, feed: Feed) {
        let Some(tile) = self.tiles.get(&feed) else {
            return;
        };
        if self.selected != Some(feed) {
            self.zoom = ui::Zoom::default();
        }
        self.selected = Some(feed);
        let mut mix = self.audio.mixer.lock().unwrap();
        if self.offers_sound(feed) {
            mix.watch_audio(feed.author(), &tile.stream);
            mix.shared.adjust(tile.sound);
        } else {
            mix.shared.stop();
        }
        drop(mix);
        self.sync_visible_feeds();
    }
    fn offers_sound(&self, feed: Feed) -> bool {
        matches!(feed, Feed::Screen(_))
            && self
                .info(feed)
                .is_some_and(|r| !r.stream.is_empty() && r.has_audio != Some(false))
    }
    fn info(&self, feed: Feed) -> Option<&Remote> {
        match feed {
            Feed::Screen(id) => self.remote.get(&id),
            Feed::Camera(id) => self.cameras.get(&id),
        }
    }
    pub fn toggle_screen(&mut self, id: i64, ctx: &eg::Context) {
        self.toggle(Feed::Screen(id), ctx)
    }
    fn toggle(&mut self, feed: Feed, ctx: &eg::Context) {
        if self.tiles.contains_key(&feed) {
            self.forget(feed)
        } else {
            let initial = self.tiles.is_empty();
            if !initial && self.stage == Stage::Picture && self.tiles.len() < MAX_TILES {
                self.present(Stage::Chat);
            }
            self.open_tile(feed, ctx, true);
            if initial && self.selected == Some(feed) && matches!(feed, Feed::Screen(_)) {
                self.present(Stage::Picture);
            }
        }
    }
    #[cfg(test)]
    pub fn watch(&mut self, author: i64, ctx: &eg::Context) {
        if !self.remote.contains_key(&author) {
            return;
        }
        let feed = Feed::Screen(author);
        if !self.tiles.contains_key(&feed) {
            self.unwatch();
        }
        self.open_tile(feed, ctx, true);
    }
    fn open_tile(&mut self, feed: Feed, ctx: &eg::Context, focus: bool) {
        let Some(remote) = self.info(feed).cloned() else {
            return;
        };
        let author = feed.author();
        let waiting_for_id = remote.stream.is_empty()
            && (matches!(feed, Feed::Camera(_)) || self.cameras.contains_key(&author));
        if !self.tiles.contains_key(&feed) {
            if self.tiles.len() >= MAX_TILES {
                self.message = Some("Close a video to watch another.");
                return;
            }
            self.fold(false);
            if matches!(feed, Feed::Screen(_)) {
                self.wire.send("stream-watch", json!({"sharerId":author}));
            }
        }
        self.sink.remove(feed);
        let sound = self.tiles.get(&feed).map(|r| r.sound).unwrap_or_default();
        let hidden =
            self.folded || (self.stage == Stage::Picture && !focus && self.selected != Some(feed));
        self.tiles.insert(
            feed,
            Recovery {
                sound,
                view: View::default(),
                stream: remote.stream.clone(),
                waiting_for_id,
                hidden,
                ctx: ctx.clone(),
                frame: 0,
                since: Instant::now(),
                step: 0,
            },
        );
        if waiting_for_id {
            if matches!(feed, Feed::Screen(_)) {
                self.wire
                    .send("request-screen-renegotiate", json!({"sharerId":author}));
            }
        } else {
            if let Err(e) = self.sink.add(feed, remote.stream, ctx.clone()) {
                self.forget(feed);
                self.message = Some(e);
                return;
            }
            if hidden {
                self.sink.hide(feed, true);
            } else {
                self.keyframe(feed);
            }
        }
        if focus || self.selected == Some(feed) {
            self.focus(feed);
        }
    }
    fn keyframe(&self, feed: Feed) {
        self.wire.send(
            "request-video-keyframe",
            json!({"sharerId":feed.author(),"source":feed.source()}),
        );
    }
    fn reconnect(&mut self, feed: Feed, manual: bool) {
        if let Some(r) = self.tiles.get(&feed) {
            if manual && !r.waiting_for_id && matches!(feed, Feed::Screen(_)) {
                self.wire.send(
                    "request-screen-renegotiate",
                    json!({"sharerId":feed.author()}),
                );
            }
            self.open_tile(feed, &r.ctx.clone(), false);
        }
    }
    #[cfg(test)]
    pub fn latest(&self) -> Option<(u64, Arc<eg::ColorImage>)> {
        let view = self.sink.rendered(self.selected?)?;
        Some((view.count, view.frame?))
    }
    #[cfg(test)]
    pub fn video_error(&self) -> Option<&'static str> {
        self.tile_error(self.selected?)
    }
    fn tile_error(&self, feed: Feed) -> Option<&'static str> {
        let r = self.tiles.get(&feed)?;
        if r.waiting_for_id {
            return Some("Waiting for a separate video track…");
        }
        if r.frame == 0 && r.step >= 3 {
            return Some("No video received. Try reconnecting.");
        }
        self.sink.rendered(feed)?.error
    }
    pub(super) fn receive(&mut self, event: &str, data: &Value) {
        if event == "video-keyframe-request" {
            let request = if data["source"] == "webcam" {
                &self.camera.local
            } else {
                &self.local
            };
            if let Some(source) = request {
                source.keyframe();
            }
        } else {
            self.announcement(event, data);
        }
    }
    fn check_video(&mut self, ctx: &eg::Context, now: Instant) {
        for (&feed, recovery) in &mut self.tiles {
            if recovery.hidden {
                continue;
            }
            Self::check_one(ctx, now, feed, recovery, &self.wire, &self.sink);
        }
    }
    fn check_one(
        ctx: &eg::Context,
        now: Instant,
        feed: Feed,
        recovery: &mut Recovery,
        wire: &Wire,
        sink: &Sink,
    ) {
        let id = feed.author();
        let rendered = sink.rendered(feed).unwrap_or_default();
        if rendered.count != recovery.frame {
            recovery.frame = rendered.count;
            recovery.since = now;
            recovery.step = 0;
        }
        // An idle desktop can intentionally send no frames. Ask for a fresh
        // picture once. Only renegotiate a started stream when the network
        // is still sending packets but the decoder cannot make progress.
        let idle = now.saturating_duration_since(recovery.since);
        let delay = Duration::from_secs(match recovery.step {
            0 if recovery.frame == 0 => 3,
            0 => 6,
            1 => 10,
            2 => 18,
            _ => return,
        });
        if idle < delay {
            ctx.request_repaint_after(delay - idle);
            return;
        }
        if (recovery.step == 0 && recovery.frame != 0) || matches!(feed, Feed::Camera(_)) {
            wire.send(
                "request-video-keyframe",
                json!({"sharerId":id, "source":feed.source()}),
            );
        } else if recovery.frame == 0
            || rendered.error.is_some()
            || sink.receiving_since(feed, recovery.since)
        {
            wire.send("request-screen-renegotiate", json!({"sharerId":id}));
        } else {
            return;
        }
        recovery.step += 1;
        ctx.request_repaint_after(Duration::from_secs(1));
    }
    pub fn poll(&mut self, ctx: &eg::Context, foreground: bool) {
        self.camera_tick(foreground);
        if !foreground {
            if self.local.is_some() {
                self.stop();
                self.message = Some("Screen sharing stopped when you switched servers.");
            }
            if self.watching().is_some() {
                self.unwatch();
            }
            return;
        }
        if let Some(source) = &self.local {
            // Loss of one playback process must not tear down the picture.
            // Its audio channel stays silent until the user selects a source.
            if !self.has_streams {
                self.message = Some("Screen sharing is no longer available.");
                self.stop();
            } else if source.closed() {
                self.message = source.error();
                self.stop();
            } else if !source.live()
                && !self.requesting()
                && source.preview().is_some()
                && self
                    .options
                    .preview_since
                    .get_or_insert_with(Instant::now)
                    .elapsed()
                    >= Duration::from_secs(90)
            {
                self.stop();
                self.message = Some("Private preview closed after 90 seconds. Nothing was shared.");
            } else if self
                .requested
                .is_some_and(|t| t.elapsed() > Duration::from_secs(7))
            {
                self.stop();
                self.message = Some("No response from the server. Screen sharing didn’t start.");
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
        self.poll_switch();
        self.check_video(ctx, Instant::now());
    }
    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    pub(crate) fn synthetic_with_sound(&mut self) {
        self.synthetic();
        self.options.selected = Some(game_audio::example());
    }
    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    pub(crate) fn test_review_window(&mut self) {
        let source = self.local.as_ref().unwrap();
        source.pause(true);
        self.replacement = Some(Source::synthetic_replacement());
    }
    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    pub(crate) fn test_accept_window(&mut self) {
        assert!(self.preview().is_some());
        self.apply_switch();
        assert!(!self.local.as_ref().unwrap().paused());
    }
    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    pub(crate) fn test_mute_game(&self, mute: bool) {
        self.local.as_ref().unwrap().sound.mute(mute);
    }
    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    pub(crate) fn test_switch_game(&self, valid: bool) {
        let mut app = game_audio::example();
        if !valid {
            app.label = "Closed game".into();
        }
        assert!(self.local.as_ref().unwrap().sound.replace(app));
    }
    #[cfg(test)]
    pub(crate) fn synthetic(&mut self) {
        assert!(self.local.is_none());
        self.local = Some(Source::synthetic());
    }
}
impl Drop for Screens {
    fn drop(&mut self) {
        self.stop_camera();
        self.stop();
        self.unwatch();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::s;

    #[test]
    fn preview_stays_private_through_tuning_and_cancel_forgets_the_sound_source() {
        use crate::widgets::dialog::harness::Dialog;
        for size in [eg::vec2(520., 480.), eg::vec2(1280., 840.)] {
            let (mut s, mut rx) = viewer();
            s.synthetic();
            s.options.selected = Some(game_audio::example());
            let start = Instant::now();
            while s.preview().is_none() {
                assert!(start.elapsed() < Duration::from_secs(4));
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut d = Dialog::new(s, size, |s, ctx, p| {
                if s.choosing() {
                    s.confirmation(ctx, p, "Game night")
                }
            });
            assert!(d.visible("Start sharing"));
            d.click("720p  ·  30 fps  ·  Auto");
            d.click("1440p");
            d.click("60 fps");
            assert_eq!(d.item.options.quality.size, frame::Resolution::Quad);
            assert_eq!(d.item.options.quality.fps, 60);
            d.click("Done");
            assert!(d.visible("Choose at 60 fps…"));
            d.item.confirm();
            assert!(!d.item.requesting());
            assert!(!d.item.live());
            d.key(eg::Key::Escape, eg::Modifiers::NONE);
            assert!(d.item.local.is_none());
            assert!(!d.item.choosing());
            assert!(d.item.options.selected.is_none() && rx.try_recv().is_err());
        }
    }
    pub(super) fn viewer() -> (Screens, crate::protocol::CommandReceiver) {
        let (tx, rx) = crate::protocol::commands();
        let (s, _) = Screens::new(
            Wire {
                local_id: 1,
                code: "EXAMPLE1".into(),
                tx,
            },
            true,
            Arc::default(),
        );
        (s, rx)
    }

    #[test]
    fn activity_tracks_only_a_confirmed_share_and_its_selected_app() {
        let (mut s, _) = viewer();
        s.synthetic();
        s.options.selected = Some(game_audio::example());
        assert!(s.shared_application().is_none());
        s.local.as_ref().unwrap().start(false);
        assert_eq!(s.shared_application().unwrap().1, "Skyline Racers");
        s.stop();
        assert!(s.shared_application().is_none());
    }
    #[test]
    fn camera_preview_is_private_until_click_and_stops_on_access_loss_or_switch() {
        use crate::widgets::dialog::harness::Dialog;
        for size in [eg::vec2(520., 480.), eg::vec2(1300., 800.)] {
            let (mut screen, mut rx) = viewer();
            let make = |s: &mut Screens| {
                let cam = Source::fixture("camera");
                let t = Instant::now();
                while cam.preview().is_none() {
                    assert!(t.elapsed() < Duration::from_secs(4));
                    std::thread::yield_now();
                }
                s.camera.local = Some(cam.clone());
                cam
            };
            let cam = make(&mut screen);
            let mut dialog = Dialog::new(screen, size, |s, ctx, p| {
                if s.choosing_camera() {
                    s.camera_dialog(ctx, p, "General");
                }
            });
            assert!(dialog.visible("Private camera preview"));
            assert!(!cam.live() && rx.try_recv().is_err());
            dialog.click("Cancel");
            assert!(cam.closed() && rx.try_recv().is_err());
            let cam = make(&mut dialog.item);
            dialog.click("Start camera");
            assert!(cam.live());
            let (event, data) = rx.try_recv().unwrap();
            assert_eq!(event, "webcam-started");
            assert_eq!(data["streamId"], cam.id);
            assert_eq!(data["code"], "EXAMPLE1");
            assert!(dialog.item.camera.active.borrow().as_ref().unwrap().live());
            dialog.item.has_streams = false;
            dialog.item.poll(&eg::Context::default(), true);
            assert!(cam.closed() && !dialog.item.has_camera());
            assert_eq!(rx.try_recv().unwrap().0, "webcam-stopped");
            dialog.item.has_streams = true;
            let cam = make(&mut dialog.item);
            dialog.item.poll(&eg::Context::default(), false);
            assert!(cam.closed() && rx.try_recv().is_err());
            dialog.item.synthetic();
            assert!(!dialog.item.can_choose_camera());
        }
    }
    #[test]
    fn screen_grid_focus_only_changes_audio_and_replacements_need_consent() {
        let (mut s, mut rx) = viewer();
        let ctx = eg::Context::default();
        for n in 2..=6 {
            s.receive(
                "screen-share-started",
                &json!({"userId":n,"streamId":format!("g{n}")}),
            );
            if n < 5 {
                s.toggle_screen(n, &ctx);
            }
        }
        s.receive("webcam-started", &json!({"userId":2,"streamId":"c2"}));
        s.toggle(Feed::Camera(2), &ctx);
        assert!(s.sink.rendered(Feed::Camera(2)).is_some());
        assert!(s.sink.rendered(Feed::Screen(2)).is_some());
        assert!(!s.audio.screen_audio(2, "g2", &[]));
        s.toggle_screen(6, &ctx);
        assert_eq!(s.tiles.len(), MAX_TILES);
        assert!(!s.watching_screen(6));
        s.focus(Feed::Screen(3));
        assert!(s.audio.screen_audio(3, "g3", &[]));
        assert!(!s.audio.screen_audio(2, "g2", &[]));
        s.receive(
            "screen-share-started",
            &json!({"userId":2,"streamId":"changed"}),
        );
        assert!(!s.watching_screen(2));
        assert!(s.sink.rendered(Feed::Camera(2)).is_some());
        assert!(s.audio.screen_audio(3, "g3", &[]));
        s.receive("webcam-stopped", &json!({"userId":2}));
        assert!(s.sink.rendered(Feed::Camera(2)).is_none());
        s.poll(&ctx, false);
        assert!(s.tiles.is_empty() && s.watching().is_none());
        assert!(!s.audio.screen_audio(3, "g3", &[]));
        let mut watched = Vec::new();
        let mut left = Vec::new();
        for (event, data) in crate::protocol::drain(&mut rx) {
            match event {
                "stream-watch" => watched.push(data["sharerId"].as_i64().unwrap()),
                "stream-unwatch" => left.push(data["sharerId"].as_i64().unwrap()),
                _ => (),
            }
        }
        assert_eq!(watched, [2, 3, 4]);
        assert_eq!(left, [2, 3, 4]);
    }
    #[test]
    fn a_full_relay_roster_keeps_the_last_camera_and_share_without_extra_decoders() {
        use crate::voice::MAX_REMOTE_CALLERS;
        let (mut s, mut rx) = viewer();
        let last = (MAX_REMOTE_CALLERS + 1) as i64;
        let mut streams = Vec::new();
        for id in 1..=last {
            for kind in ["screen", "webcam"] {
                streams.push(json!({"userId":id,"type":kind,"streamId":format!("{kind}-{id}")}));
            }
        }
        s.receive("stream-info", &json!({"streams":streams}));
        assert_eq!(s.remote.len(), MAX_REMOTE_CALLERS);
        assert_eq!(s.cameras.len(), MAX_REMOTE_CALLERS);
        assert!(s.tiles.is_empty() && rx.try_recv().is_err());
        s.receive(
            "webcam-started",
            &json!({"userId":last,"streamId":"fresh-camera"}),
        );
        assert_eq!(s.cameras[&last].stream, "fresh-camera");
        let ctx = eg::Context::default();
        s.toggle_screen(last, &ctx);
        s.toggle(Feed::Camera(last), &ctx);
        assert_eq!(s.tiles.len(), 2);
        assert_eq!(s.tiles[&Feed::Camera(last)].stream, "fresh-camera");
        assert_eq!(
            s.tiles[&Feed::Screen(last)].stream,
            format!("screen-{last}")
        );
        s.receive(
            "screen-share-started",
            &json!({"userId":last+1,"streamId":"excess"}),
        );
        assert!(!s.remote.contains_key(&(last + 1)));
    }
    #[test]
    fn silent_shares_keep_their_identity_but_never_play_through_the_game_mixer() {
        let (mut screen, mut rx) = viewer();
        let ctx = eg::Context::default();
        let feed = Feed::Screen(4);
        screen.receive(
            "screen-share-started",
            &json!({"userId":4,"streamId":"window","hasAudio":false}),
        );
        screen.toggle_screen(4, &ctx);
        screen.receive(
            "stream-viewers-update",
            &json!({"streams":[{"sharerId":4}]}),
        );
        screen.receive(
            "stream-info",
            &json!({"streams":[{"userId":4,"type":"screen"}]}),
        );
        assert!(!screen.offers_sound(feed));
        assert!(screen
            .audio
            .mixer
            .lock()
            .unwrap()
            .shared
            .separate(4, "window"));
        assert!(!screen.audio.screen_audio(4, "window", &[]));
        for available in [true, false] {
            screen.receive(
                "active-screen-sharers",
                &json!({"sharers":[{"id":4,"streamId":"window","hasAudio":available}]}),
            );
            assert_eq!(screen.offers_sound(feed), available);
            assert_eq!(screen.audio.screen_audio(4, "window", &[]), available);
        }
        assert_eq!(
            crate::protocol::drain(&mut rx)
                .filter(|c| c.0 == "stream-watch")
                .count(),
            1
        );
    }
    #[test]
    fn partial_rosters_can_identify_but_never_replace_a_selected_screen() {
        let (mut s, mut rx) = viewer();
        let ctx = eg::Context::default();
        let roster = json!({"streams":[
            {"userId":1,"username":"Self","type":"screen"},
            {"userId":2,"username":"Alex","type":"screen"},
            {"userId":2,"username":"Alex","type":"webcam"},
            {"userId":3,"username":"Sam","type":"webcam"},
            {"userId":-4,"type":"screen"}
        ]});
        s.receive("stream-info", &roster);
        assert_eq!(s.remote.len(), 1);
        assert_eq!(s.remote[&2].name, "Alex");
        s.watch(2, &ctx);
        s.stage = Stage::Expanded;
        assert_eq!(rx.try_recv().unwrap().0, "stream-watch");
        assert_eq!(rx.try_recv().unwrap().0, "request-screen-renegotiate");
        assert!(
            s.sink.rendered(Feed::Screen(2)).is_none(),
            "ambiguous camera must not be decoded"
        );
        s.receive(
            "active-screen-sharers",
            &json!({"sharers":[{"id":2,"streamId":"display","username":"Alex"}]}),
        );
        assert_eq!(s.watching(), Some(2));
        assert!(s.sink.rendered(Feed::Screen(2)).is_some() && s.stage == Stage::Expanded);
        assert_eq!(rx.try_recv().unwrap().0, "request-video-keyframe");
        s.receive(
            "stream-viewers-update",
            &json!({"streams":[{"sharerId":2,"sharerName":"Alex","viewers":[]}]}),
        );
        s.receive("stream-info", &roster);
        assert!(s.video_error().is_none() && rx.try_recv().is_err());
        assert_eq!(s.remote[&2].stream, "display");
        assert_eq!(s.watching(), Some(2));
        s.receive(
            "screen-share-started",
            &json!({"userId":2,"username":"Alex","streamId":"replacement"}),
        );
        assert!(
            s.watching().is_none()
                && s.stage == Stage::Chat
                && s.sink.rendered(Feed::Screen(2)).is_none()
        );
        assert_eq!(rx.try_recv().unwrap().0, "stream-unwatch");
        assert_eq!(s.remote[&2].stream, "replacement");
        s.watch(2, &ctx);
        s.receive("stream-viewers-update", &json!({"streams":[]}));
        assert!(s.watching().is_none() && s.remote.is_empty());
    }

    #[test]
    fn only_the_selected_share_appears_in_the_viewer_list() {
        let (mut s, mut rx) = viewer();
        let ctx = eg::Context::default();
        s.receive(
            "active-screen-sharers",
            &json!({"sharers":[
                {"id":2,"streamId":"one"}, {"id":3,"streamId":"two"}
            ]}),
        );
        s.watch(99, &ctx);
        s.watch(2, &ctx);
        s.reconnect(Feed::Screen(2), true);
        s.watch(3, &ctx);
        s.unwatch();
        s.unwatch();
        let watching: Vec<_> = crate::protocol::drain(&mut rx)
            .filter(|(name, _)| name.starts_with("stream-"))
            .collect();
        assert_eq!(
            watching,
            vec![
                ("stream-watch", json!({"code":"EXAMPLE1","sharerId":2})),
                ("stream-unwatch", json!({"code":"EXAMPLE1","sharerId":2})),
                ("stream-watch", json!({"code":"EXAMPLE1","sharerId":3})),
                ("stream-unwatch", json!({"code":"EXAMPLE1","sharerId":3}))
            ]
        );
    }

    #[test]
    fn recovery_is_bounded_and_user_retry_resets_the_budget_without_leaving_voice() {
        let (mut s, mut rx) = viewer();
        let ctx = eg::Context::default();
        s.receive(
            "screen-share-started",
            &json!({"userId":2,"streamId":"one"}),
        );
        s.watch(2, &ctx);
        let initial = s.tiles.values().next().unwrap().since;
        assert_eq!(rx.try_recv().unwrap().0, "stream-watch");
        assert_eq!(
            rx.try_recv().unwrap(),
            (
                "request-video-keyframe",
                json!({"code":"EXAMPLE1","source":"screen","sharerId":2})
            )
        );
        for secs in 0..=60 {
            s.check_video(&ctx, initial + Duration::from_secs(secs));
            if matches!(secs, 3 | 10 | 18) {
                assert_eq!(
                    rx.try_recv().unwrap(),
                    (
                        "request-screen-renegotiate",
                        json!({"code":"EXAMPLE1","sharerId":2})
                    )
                );
            }
            assert!(rx.try_recv().is_err());
        }
        assert!(s.video_error().is_some());
        s.stage = Stage::Expanded;
        s.reconnect(Feed::Screen(2), true);
        assert_eq!(rx.try_recv().unwrap().0, "request-screen-renegotiate");
        assert_eq!(rx.try_recv().unwrap().0, "request-video-keyframe");
        assert!(s.stage == Stage::Expanded && s.video_error().is_none());
        assert_eq!(s.watching(), Some(2));
        s.poll(&ctx, false);
        assert_eq!(rx.try_recv().unwrap().0, "stream-unwatch");
        s.check_video(&ctx, initial + Duration::from_secs(120));
        assert!(s.watching().is_none() && s.stage == Stage::Chat && rx.try_recv().is_err());
    }

    #[test]
    fn static_desktop_requests_one_keyframe_until_new_packets_arrive() {
        let (mut s, mut rx) = viewer();
        let ctx = eg::Context::default();
        s.receive(
            "screen-share-started",
            &json!({"userId":2,"streamId":"one"}),
        );
        s.watch(2, &ctx);
        let start = s.tiles.values().next().unwrap().since;
        assert_eq!(rx.try_recv().unwrap().0, "stream-watch");
        rx.try_recv().unwrap();
        s.sink.simulate_frame(None);
        for secs in [0, 5, 6, 10, 18, 60] {
            s.check_video(&ctx, start + Duration::from_secs(secs));
        }
        assert_eq!(rx.try_recv().unwrap().0, "request-video-keyframe");
        assert!(rx.try_recv().is_err());
        s.sink.simulate_frame(Some(start + Duration::from_secs(65)));
        for secs in [61, 67, 71, 79, 95] {
            s.check_video(&ctx, start + Duration::from_secs(secs));
        }
        assert_eq!(
            crate::protocol::drain(&mut rx)
                .map(|v| v.0)
                .collect::<Vec<_>>(),
            [
                "request-video-keyframe",
                "request-screen-renegotiate",
                "request-screen-renegotiate"
            ]
        );
        s.sink.simulate_frame(None);
        s.check_video(&ctx, start + Duration::from_secs(96));
        assert_eq!(s.tiles.values().next().unwrap().step, 0);
    }
    #[test]
    fn stale_ack_denial_timeout_and_switch_never_start_or_resume_capture() {
        let (tx, mut rx) = crate::protocol::commands();
        let (mut share, media) = Screens::new(
            Wire {
                local_id: 1,
                code: "EXAMPLE1".into(),
                tx,
            },
            true,
            Arc::default(),
        );
        let ctx = eg::Context::default();
        let ready = |share: &mut Screens, rx: &mut crate::protocol::CommandReceiver| {
            share.synthetic();
            let timeout = Instant::now();
            while share.preview().is_none() {
                assert!(timeout.elapsed() < Duration::from_secs(3));
                std::thread::yield_now();
            }
            share.confirm();
            share.confirm();
            let (event, data) = rx.try_recv().unwrap();
            assert_eq!(event, "screen-share-started");
            assert_eq!(data["hasAudio"], false);
            assert!(rx.try_recv().is_err());
            assert!(media.source.borrow().is_none());
            ScreenAck {
                code: "EXAMPLE1".into(),
                stream: s(&data, "streamId").into(),
                decision: Ok(()),
            }
        };
        let stale = ready(&mut share, &mut rx);
        share.stop();
        assert_eq!(rx.try_recv().unwrap().0, "screen-share-stopped");
        let mut reject = ready(&mut share, &mut rx);
        share.acknowledge(stale);
        assert!(media.source.borrow().is_none());
        reject.decision = Err("denied");
        share.acknowledge(reject);
        assert!(!share.live() && !share.choosing());
        let ack = ready(&mut share, &mut rx);
        share.requested = Some(Instant::now() - Duration::from_secs(9));
        share.poll(&ctx, true);
        assert_eq!(rx.try_recv().unwrap().0, "screen-share-stopped");
        share.acknowledge(ack);
        assert!(media.source.borrow().is_none());
        let ack = ready(&mut share, &mut rx);
        share.acknowledge(ack);
        assert!(share.live());
        let previous = media.source.borrow().clone().unwrap();
        share.poll(&ctx, false);
        assert!(previous.closed());
        assert!(media.source.borrow().is_none());
        assert_eq!(rx.try_recv().unwrap().0, "screen-share-stopped");
    }
    #[test]
    fn snapshots_and_stops_close_only_the_selected_stream() {
        let (tx, _) = crate::protocol::commands();
        let (mut share, _) = Screens::new(
            Wire {
                local_id: 1,
                code: "EXAMPLE1".into(),
                tx,
            },
            true,
            Arc::default(),
        );
        let ctx = eg::Context::default();
        share.receive(
            "active-screen-sharers",
            &json!({"sharers":[{"id":2,"streamId":"s1"},{"id":3,"streamId":"s2"}]}),
        );
        share.watch(2, &ctx);
        share.receive("voice-user-left", &json!({"user":{"id":3}}));
        assert_eq!(share.watching(), Some(2));
        share.receive("screen-share-stopped", &json!({"userId":2}));
        assert!(share.watching().is_none() && share.remote.is_empty());
    }
}
