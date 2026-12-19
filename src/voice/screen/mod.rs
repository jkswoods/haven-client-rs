//! Screens are scoped to one Voice instance. A capture needs two grants:
//! local confirmation after the OS chooser, then acknowledgement from Haven.
mod capture;
mod frame;
pub(crate) mod ui;
mod viewer;
pub(crate) use capture::screenshot;
pub(super) use capture::Source;
pub(super) use viewer::Sink;

use super::Wire;
use crate::{eg, protocol::ScreenAck, s};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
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

pub struct Screens {
    wire: Wire,
    local: Option<Arc<Source>>,
    active: watch::Sender<Option<Arc<Source>>>,
    requested: Option<Instant>,
    pub detail: bool,
    pub message: Option<&'static str>,
    pub preview_texture: Option<eg::TextureHandle>,
    pub remote: BTreeMap<i64, Remote>,
    pub view: View,
    sink: Sink,
    recovery: Option<(Instant, u8)>,
    pub has_streams: bool,
}
impl Screens {
    pub(super) fn new(wire: Wire, has_streams: bool) -> (Self, Media) {
        let (active, source) = watch::channel(None);
        let sink = Sink::default();
        let media = Media {
            source,
            sink: sink.clone(),
        };
        (
            Self {
                wire,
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
        self.sink.current()
    }
    pub fn unwatch(&mut self) {
        self.sink.stop();
        self.recovery = None;
        self.view = View::default();
    }
    pub fn watch(&mut self, author: i64, ctx: &eg::Context) {
        self.unwatch();
        if let Some(remote) = self.remote.get(&author) {
            if let Err(e) = self.sink.watch(author, remote.stream.clone(), ctx.clone()) {
                self.message = Some(e);
                return;
            }
            self.recovery = Some((Instant::now(), 0));
            self.wire.send(
                "request-video-keyframe",
                json!({"sharerId":author,"source":"screen"}),
            );
        }
    }
    pub fn latest(&self) -> Option<(u64, Arc<eg::ColorImage>)> {
        let view = self.sink.rendered()?;
        Some((view.count, view.frame?))
    }
    pub fn video_error(&self) -> Option<&'static str> {
        self.sink.rendered()?.error
    }
    pub(super) fn receive(&mut self, event: &str, data: &Value) {
        let id = data["userId"]
            .as_i64()
            .or_else(|| data["user"]["id"].as_i64());
        fn remote(v: &Value) -> Remote {
            let name = crate::chat::preview(s(v, "username"), 48);
            Remote {
                name: if name.is_empty() {
                    "Someone".into()
                } else {
                    name
                },
                stream: s(v, "streamId").chars().take(128).collect(),
            }
        }
        match event {
            "active-screen-sharers" => {
                let Some(list) = data["sharers"].as_array() else {
                    return;
                };
                let current = self.watching();
                let next = list
                    .iter()
                    .take(48)
                    .filter_map(|v| Some((v["id"].as_i64()?, remote(v))))
                    .filter(|(id, _)| *id != self.wire.local_id)
                    .collect::<BTreeMap<_, _>>();
                if current.is_some_and(|id| next.get(&id) != self.remote.get(&id)) {
                    self.unwatch()
                }
                self.remote = next;
            }
            "screen-share-started" => {
                if let Some(id) = id.filter(|id| *id != self.wire.local_id) {
                    let next = remote(data);
                    if self.watching() == Some(id) && self.remote.get(&id) != Some(&next) {
                        self.unwatch();
                    }
                    if self.remote.len() < 48 || self.remote.contains_key(&id) {
                        self.remote.insert(id, next);
                    }
                }
            }
            "screen-share-stopped" | "voice-user-left" => {
                if let Some(id) = id {
                    if self.watching() == Some(id) {
                        self.unwatch();
                    }
                    self.remote.remove(&id);
                }
            }
            "video-keyframe-request" if data["source"] != "webcam" => {
                if let Some(source) = &self.local {
                    source.keyframe();
                }
            }
            _ => {}
        }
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
        if let (Some(id), Some((t, step))) = (self.watching(), self.recovery) {
            if self.latest().is_some() {
                self.recovery = None;
            } else if step < 2 && t.elapsed() > Duration::from_secs(if step == 0 { 3 } else { 7 }) {
                self.wire
                    .send("request-screen-renegotiate", json!({"sharerId":id}));
                self.recovery = Some((Instant::now(), step + 1));
            }
        }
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
    use std::sync::mpsc;
    #[test]
    fn stale_ack_denial_timeout_and_switch_never_start_or_resume_capture() {
        let (tx, rx) = mpsc::channel();
        let (mut share, media) = Screens::new(
            Wire {
                local_id: 1,
                code: "EXAMPLE1".into(),
                tx,
            },
            true,
        );
        let ctx = eg::Context::default();
        let ready = |share: &mut Screens| {
            share.synthetic();
            let timeout = Instant::now();
            while share.preview().is_none() {
                assert!(timeout.elapsed() < Duration::from_secs(3));
                std::thread::yield_now();
            }
            share.confirm();
            share.confirm();
            let (event, data) = rx.recv_timeout(Duration::from_secs(1)).unwrap();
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
        let stale = ready(&mut share);
        share.stop();
        assert_eq!(rx.recv().unwrap().0, "screen-share-stopped");
        let mut reject = ready(&mut share);
        share.acknowledge(stale);
        assert!(media.source.borrow().is_none());
        reject.decision = Err("denied");
        share.acknowledge(reject);
        assert!(!share.live() && !share.choosing());
        let ack = ready(&mut share);
        share.requested = Some(Instant::now() - Duration::from_secs(9));
        share.poll(&ctx, true);
        assert_eq!(rx.recv().unwrap().0, "screen-share-stopped");
        share.acknowledge(ack);
        assert!(media.source.borrow().is_none());
        let ack = ready(&mut share);
        share.acknowledge(ack);
        assert!(share.live());
        let previous = media.source.borrow().clone().unwrap();
        share.poll(&ctx, false);
        assert!(previous.closed());
        assert!(media.source.borrow().is_none());
        assert_eq!(rx.recv().unwrap().0, "screen-share-stopped");
    }
    #[test]
    fn snapshots_and_stops_close_only_the_selected_stream() {
        let (tx, _) = mpsc::channel();
        let (mut share, _) = Screens::new(
            Wire {
                local_id: 1,
                code: "EXAMPLE1".into(),
                tx,
            },
            true,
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
