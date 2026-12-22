//! Screens are scoped to one Voice instance. A capture needs two grants:
//! local confirmation after the OS chooser, then acknowledgement from Haven.
mod capture;
mod frame;
mod roster;
pub(crate) use roster::list as stream_list;
pub(crate) mod ui;
mod viewer;
pub(crate) use capture::screenshot;
pub(super) use capture::Source;
pub(super) use viewer::Sink;

use super::{audio::Controls, Wire};
use crate::{eg, protocol::ScreenAck};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::watch;

pub(super) struct Media {
    pub source: watch::Receiver<Option<Arc<Source>>>,
    pub sink: Sink,
}

#[derive(PartialEq, Eq, Clone, Debug)]
pub struct Remote {
    pub name: String,
    stream: String,
}

#[derive(Default)]
pub struct View {
    pub texture: Option<eg::TextureHandle>,
    pub(crate) frame: u64,
    pub fullscreen: bool,
}

struct Recovery {
    author: i64,
    stream: String,
    waiting_for_id: bool,
    ctx: eg::Context,
    frame: u64,
    since: Instant,
    step: u8,
}

pub struct Screens {
    wire: Wire,
    audio: Arc<Controls>,
    local: Option<Arc<Source>>,
    active: watch::Sender<Option<Arc<Source>>>,
    requested: Option<Instant>,
    pub detail: bool,
    pub message: Option<&'static str>,
    pub preview_texture: Option<eg::TextureHandle>,
    pub remote: BTreeMap<i64, Remote>,
    pub view: View,
    sink: Sink,
    recovery: Option<Recovery>,
    cameras: BTreeSet<i64>,
    pub has_streams: bool,
}
impl Screens {
    pub(super) fn new(wire: Wire, has_streams: bool, audio: Arc<Controls>) -> (Self, Media) {
        let (active, source) = watch::channel(None);
        let sink = Sink::default();
        let media = Media {
            source,
            sink: sink.clone(),
        };
        (
            Self {
                wire,
                audio,
                local: None,
                active,
                requested: None,
                detail: false,
                message: None,
                preview_texture: None,
                remote: BTreeMap::new(),
                view: View::default(),
                sink,
                recovery: None,
                cameras: BTreeSet::new(),
                has_streams,
            },
            media,
        )
    }
    pub fn choosing(&self) -> bool {
        self.local.is_some() && !self.live()
    }
    pub fn live(&self) -> bool {
        self.local.as_ref().is_some_and(|s| s.live())
    }
    pub fn requesting(&self) -> bool {
        self.requested.is_some()
    }
    pub fn preview(&self) -> Option<Arc<eg::ColorImage>> {
        self.local.as_ref()?.preview()
    }
    pub fn choose(&mut self, ctx: &eg::Context, parent: isize) {
        if self.local.is_some() || !self.has_streams {
            return;
        }
        self.message = None;
        match Source::pick(parent, ctx.clone()) {
            Ok(source) => self.local = Some(source),
            Err(e) => self.message = Some(e),
        }
    }
    pub fn confirm(&mut self) {
        if self.requesting() || self.live() || !self.has_streams {
            return;
        }
        if let Some(source) = self
            .local
            .as_ref()
            .filter(|v| !v.closed() && v.preview().is_some())
        {
            self.requested = Some(Instant::now());
            self.wire.send(
                "screen-share-started",
                json!({"streamId":source.id,"hasAudio":false}),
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
        if source.closed() || !self.has_streams {
            self.stop();
            return;
        }
        self.requested = None;
        if let Err(e) = ack.decision {
            self.stop();
            self.message = Some(e);
            return;
        }
        source.start(self.detail);
        self.preview_texture = None;
        self.active.send_replace(Some(source.clone()));
    }
    /// Revoke capture before signalling: the network need not be reachable
    /// for Stop sharing, switching servers or dropping a call to work.
    pub fn stop(&mut self) {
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
        self.recovery.as_ref().map(|r| r.author)
    }
    pub fn unwatch(&mut self) {
        if let Some(author) = self.watching() {
            self.wire.send("stream-unwatch", json!({"sharerId":author}));
        }
        self.reset_view();
    }
    fn reset_view(&mut self) {
        self.audio.mixer.lock().unwrap().shared.stop();
        self.sink.stop();
        self.recovery = None;
        self.view = View::default();
    }
    pub fn watch(&mut self, author: i64, ctx: &eg::Context) {
        if !self.remote.contains_key(&author) {
            return;
        }
        // The server tracks viewers separately from peer negotiation. A
        // decoder retry or a late stream ID must not make us leave/rejoin.
        if self.watching() == Some(author) {
            self.reset_view();
        } else {
            self.unwatch();
            self.wire.send("stream-watch", json!({"sharerId":author}));
        }
        let remote = &self.remote[&author];
        let waiting_for_id = remote.stream.is_empty() && self.cameras.contains(&author);
        self.recovery = Some(Recovery {
            author,
            stream: remote.stream.clone(),
            waiting_for_id,
            ctx: ctx.clone(),
            frame: 0,
            since: Instant::now(),
            step: 0,
        });
        if waiting_for_id {
            self.wire
                .send("request-screen-renegotiate", json!({"sharerId":author}));
        } else {
            if let Err(e) = self.sink.watch(author, remote.stream.clone(), ctx.clone()) {
                self.unwatch();
                self.message = Some(e);
                return;
            }
            self.audio
                .mixer
                .lock()
                .unwrap()
                .watch_audio(author, &remote.stream);
            self.wire.send(
                "request-video-keyframe",
                json!({"sharerId":author,"source":"screen"}),
            );
        }
    }
    fn reconnect(&mut self, manual: bool) {
        if let Some(r) = &self.recovery {
            if manual && !r.waiting_for_id {
                self.wire
                    .send("request-screen-renegotiate", json!({"sharerId":r.author}));
            }
            let full = self.view.fullscreen;
            self.watch(r.author, &r.ctx.clone());
            self.view.fullscreen = full && self.watching().is_some();
        }
    }
    pub fn latest(&self) -> Option<(u64, Arc<eg::ColorImage>)> {
        let view = self.sink.rendered()?;
        Some((view.count, view.frame?))
    }
    pub fn video_error(&self) -> Option<&'static str> {
        let r = self.recovery.as_ref()?;
        if r.waiting_for_id {
            return Some("Waiting for a separate screen track…");
        }
        if r.frame == 0 && r.step >= 3 {
            return Some("No video received. Try reconnecting.");
        }
        self.sink.rendered()?.error
    }
    pub(super) fn receive(&mut self, event: &str, data: &Value) {
        if event == "video-keyframe-request" && data["source"] != "webcam" {
            if let Some(source) = &self.local {
                source.keyframe();
            }
        } else {
            self.announcement(event, data);
        }
    }
    fn check_video(&mut self, ctx: &eg::Context, now: Instant) {
        let Some(recovery) = &mut self.recovery else {
            return;
        };
        let id = recovery.author;
        let rendered = self.sink.rendered().unwrap_or_default();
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
        if recovery.step == 0 && recovery.frame != 0 {
            self.wire.send(
                "request-video-keyframe",
                json!({"sharerId":id, "source":"screen"}),
            );
        } else if recovery.frame == 0
            || rendered.error.is_some()
            || self.sink.receiving_since(recovery.since)
        {
            self.wire
                .send("request-screen-renegotiate", json!({"sharerId":id}));
        } else {
            return;
        }
        recovery.step += 1;
        ctx.request_repaint_after(Duration::from_secs(1));
    }
    pub fn poll(&mut self, ctx: &eg::Context, foreground: bool) {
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
            if source.closed() {
                self.message = source.error();
                self.stop();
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
        self.check_video(ctx, Instant::now());
    }
    #[cfg(test)]
    pub(crate) fn synthetic(&mut self) {
        assert!(self.local.is_none());
        self.local = Some(Source::synthetic());
    }
}
impl Drop for Screens {
    fn drop(&mut self) {
        self.stop();
        self.unwatch();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::s;

    fn viewer() -> (Screens, crate::protocol::CommandReceiver) {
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
        s.view.fullscreen = true;
        assert_eq!(rx.try_recv().unwrap().0, "stream-watch");
        assert_eq!(rx.try_recv().unwrap().0, "request-screen-renegotiate");
        assert!(
            s.sink.rendered().is_none(),
            "ambiguous camera must not be decoded"
        );
        s.receive(
            "active-screen-sharers",
            &json!({"sharers":[{"id":2,"streamId":"display","username":"Alex"}]}),
        );
        assert_eq!(s.watching(), Some(2));
        assert!(s.sink.rendered().is_some() && s.view.fullscreen);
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
        assert!(s.watching().is_none() && !s.view.fullscreen && s.sink.rendered().is_none());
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
        s.reconnect(true);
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
        let initial = s.recovery.as_ref().unwrap().since;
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
        s.view.fullscreen = true;
        s.reconnect(true);
        assert_eq!(rx.try_recv().unwrap().0, "request-screen-renegotiate");
        assert_eq!(rx.try_recv().unwrap().0, "request-video-keyframe");
        assert!(s.view.fullscreen && s.video_error().is_none());
        assert_eq!(s.watching(), Some(2));
        s.poll(&ctx, false);
        assert_eq!(rx.try_recv().unwrap().0, "stream-unwatch");
        s.check_video(&ctx, initial + Duration::from_secs(120));
        assert!(s.watching().is_none() && !s.view.fullscreen && rx.try_recv().is_err());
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
        let start = s.recovery.as_ref().unwrap().since;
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
        assert_eq!(s.recovery.as_ref().unwrap().step, 0);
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
