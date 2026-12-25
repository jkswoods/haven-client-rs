//! Opt-in Haven call relay. The server chooses the call transport. People
//! who didn't advertise support still use the existing one-to-one path.
//! Neither signalling acknowledgements nor SDP work block the audio loop.
mod download;
mod sdp;
#[cfg(test)]
mod tests;
mod upload;
use super::{connection, feedback, video, Controls, Peer, Room, Samples, Status, Wire};
use crate::voice::screen;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{atomic::Ordering::Relaxed, Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
};
use webrtc::peer_connection::{
    PeerConnectionEventHandler, RTCConfiguration, RTCPeerConnectionState,
};

const LOST: &str = "The Haven relay stopped responding. Rejoin or use normal Join voice.";
const LIMIT: usize = crate::voice::MAX_REMOTE_CALLERS;
const FULL: &str = "This call exceeds the native relay limit.";
const MAX_TRACKS: usize = 400;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
enum Kind {
    Mic,
    Screen,
    Game,
    Camera,
}
impl Kind {
    const ALL: [Self; 4] = [Self::Mic, Self::Screen, Self::Game, Self::Camera];
    fn source(self) -> &'static str {
        match self {
            Self::Mic => "mic",
            Self::Screen => "screen",
            Self::Game => "screen-audio",
            Self::Camera => "webcam",
        }
    }
    fn parse(value: &Value) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|k| value["source"] == k.source() && value["kind"] == k.media())
    }
    fn video(self) -> bool {
        matches!(self, Self::Screen | Self::Camera)
    }
    fn media(self) -> &'static str {
        if self.video() {
            "video"
        } else {
            "audio"
        }
    }
}

#[derive(Default, Clone)]
pub(in crate::voice) struct Replies(Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>);
impl Replies {
    pub(in crate::voice) fn receive(&self, id: u64, value: &Value) -> bool {
        let Some(tx) = self.0.lock().unwrap().remove(&id) else {
            return false;
        };
        let _ = tx.send(value.clone());
        true
    }
}
#[derive(Clone)]
struct Rpc {
    replies: Replies,
    wire: Wire,
    audio: Arc<Controls>,
}
impl Rpc {
    async fn ask(&self, name: &'static str, mut data: Value) -> Result<Value, String> {
        if self.audio.stop.load(Relaxed) {
            return Err(LOST.into());
        }
        data["code"] = json!(self.wire.code);
        let (id, command) = crate::protocol::request(name, data);
        let (tx, rx) = oneshot::channel();
        {
            let mut guard = self.replies.0.lock().unwrap();
            if guard.len() >= 24 {
                return Err(LOST.into());
            }
            guard.insert(id, tx);
        }
        if self.wire.tx.send(command).is_err() {
            self.replies.0.lock().unwrap().remove(&id);
            return Err(LOST.into());
        }
        let result = tokio::time::timeout(Duration::from_secs(8), rx).await;
        self.replies.0.lock().unwrap().remove(&id);
        result.ok().and_then(Result::ok).ok_or_else(|| LOST.into())
    }
    async fn require(&self, name: &'static str, data: Value) -> Result<Value, String> {
        let result = self.ask(name, data).await?;
        if result["ok"] != true {
            return Err(format!(
                "Haven declined the voice relay {}. Try normal Join voice.",
                name.trim_start_matches("relay:")
            ));
        }
        Ok(result)
    }
    async fn connect(&self, id: &str, sdp: &str) -> Result<(), String> {
        self.require(
            "relay:connect",
            json!({"transportId":id,"dtlsParameters":sdp::dtls(sdp)?}),
        )
        .await?;
        Ok(())
    }
}

#[derive(Clone)]
struct Network {
    cfg: RTCConfiguration,
    loopback: bool,
    feedback: feedback::Target,
}
impl Network {
    async fn peer(
        &self,
        handler: impl PeerConnectionEventHandler + 'static,
    ) -> Result<Peer, String> {
        connection(
            self.cfg.clone(),
            self.loopback,
            self.feedback.clone(),
            false,
            handler,
        )
        .await
    }
}
#[derive(Default, Clone)]
struct Health(Arc<Mutex<Option<(RTCPeerConnectionState, Instant)>>>);
impl Health {
    fn starting(&self) {
        self.0
            .lock()
            .unwrap()
            .get_or_insert((RTCPeerConnectionState::New, Instant::now()));
    }
    fn update(&self, state: RTCPeerConnectionState) {
        *self.0.lock().unwrap() = Some((state, Instant::now()))
    }
    fn ready(&self) -> Result<bool, String> {
        match *self.0.lock().unwrap() {
            Some((RTCPeerConnectionState::Connected, _)) => Ok(true),
            Some((RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed, _)) => {
                Err(LOST.into())
            }
            Some((_, since)) if since.elapsed() > Duration::from_secs(20) => Err(LOST.into()),
            _ => Ok(false),
        }
    }
}

#[derive(Clone)]
struct Track {
    source: Arc<screen::Source>,
    samples: Samples,
}
#[derive(Clone, Default)]
struct Sending {
    screen: Option<Track>,
    camera: Option<Track>,
}

enum Event {
    Join(i64),
    Leave(i64),
    Published(download::Producer),
    Closed(String),
}
struct Worker {
    net: Network,
    rpc: Rpc,
    outgoing: watch::Receiver<Sending>,
    incoming: mpsc::Receiver<Event>,
    members: HashSet<i64>,
    local: Samples,
    state: Status,
    sink: screen::Sink,
}
impl Worker {
    async fn run(self) -> Result<(), String> {
        let reply = self.rpc.require("relay:join", json!({})).await?;
        let send = sdp::Transport::parse(&reply["send"], self.net.loopback)?;
        let recv = sdp::Transport::parse(&reply["recv"], self.net.loopback)?;
        let capabilities = sdp::capabilities(&reply["rtpCapabilities"])?;
        self.state.lock().unwrap().server_relay = true;
        let upload = upload::run(&self.net, &self.rpc, self.local, send, self.outgoing);
        let download = download::run(
            &self.net,
            &self.rpc,
            recv,
            capabilities,
            download::Input {
                state: self.state,
                sink: self.sink,
                members: self.members,
                events: self.incoming,
            },
        );
        tokio::pin!(upload, download);
        tokio::select! {result=&mut upload=>result,result=&mut download=>result}
    }
}

pub(super) struct Handle {
    sending: watch::Sender<Sending>,
    events: mpsc::Sender<Event>,
    members: HashMap<i64, bool>,
    task: JoinHandle<Result<(), String>>,
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.task.abort()
    }
}
fn member(user: &Value, me: i64) -> Option<(i64, bool)> {
    let id = user["id"]
        .as_i64()
        .filter(|id| *id > 0 && *id != me && user["isBot"] != true)?;
    Some((id, user["relayCapable"] == true))
}
// The same capacity check applies to the initial list and every later join.
// Duplicate notifications need no slot, including in a room already at capacity.
fn has_room(members: &HashMap<i64, bool>, id: i64, capable: bool) -> bool {
    members.contains_key(&id)
        || (members.len() < LIMIT
            && (capable || members.values().filter(|v| !**v).count() < super::MAX_DIRECT))
}

impl Handle {
    pub(super) fn direct(&self, id: i64) -> bool {
        self.members.get(&id) == Some(&false)
    }
    pub(super) fn video(&self, out: Option<&video::Outgoing>, camera: bool) -> Result<(), String> {
        if self.sending.is_closed() {
            return Err(LOST.into());
        }
        self.sending.send_modify(|value| {
            let slot = if camera {
                &mut value.camera
            } else {
                &mut value.screen
            };
            *slot = out.map(|v| Track {
                source: v.source.clone(),
                samples: v.track.clone(),
            });
        });
        Ok(())
    }
    fn send(&self, event: Event) -> Result<(), String> {
        self.events.try_send(event).map_err(|_| LOST.into())
    }
    fn event(&mut self, me: i64, event: &str, data: &Value, state: &Status) -> Result<(), String> {
        match event {
            "relay:lost" => return Err(LOST.into()),
            "voice-user-joined" => {
                if let Some((id, capable)) = member(&data["user"], me) {
                    if !has_room(&self.members, id, capable) {
                        // Keep existing callers connected. Signals from an unadmitted
                        // participant cannot create a direct link or relay subscription.
                        state.lock().unwrap().warning = FULL.into();
                        return Ok(());
                    }
                    if let Some(last) = self.members.get(&id) {
                        if *last != capable {
                            return Err("A caller changed connection type. Please rejoin.".into());
                        }
                        return Ok(());
                    }
                    self.members.insert(id, capable);
                    if capable {
                        self.send(Event::Join(id))?;
                    }
                }
            }
            "voice-user-left" => {
                if let Some(id) = data["user"]["id"].as_i64() {
                    if self.members.remove(&id) == Some(true) {
                        self.send(Event::Leave(id))?;
                    }
                }
            }
            "relay:new-producer" => {
                if let Some(producer) = download::Producer::parse(data) {
                    if self.members.get(&producer.user) == Some(&true) {
                        self.send(Event::Published(producer))?
                    }
                }
            }
            "relay:producer-closed" => {
                if let Ok(id) = sdp::id(data, "producerId") {
                    self.send(Event::Closed(id))?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
impl Room {
    pub(in crate::voice) fn begin_relay(
        &mut self,
        replies: Replies,
        users: &Value,
    ) -> Result<(), String> {
        let this = self.wire.local_id;
        let mut members = HashMap::new();
        for (id, capable) in users
            .as_array()
            .ok_or(LOST)?
            .iter()
            .filter_map(|user| member(user, this))
        {
            if !has_room(&members, id, capable) {
                return Err(FULL.into());
            }
            if members
                .insert(id, capable)
                .is_some_and(|last| last != capable)
            {
                return Err(LOST.into());
            }
        }
        let (sending, outgoing) = watch::channel(Sending::default());
        let (events, incoming) = mpsc::channel(512);
        let worker = Worker {
            net: Network {
                cfg: self.cfg.clone(),
                loopback: self.loopback,
                feedback: self.feedback.clone(),
            },
            rpc: Rpc {
                replies,
                wire: self.wire.clone(),
                audio: self.audio.clone(),
            },
            outgoing,
            incoming,
            members: members
                .iter()
                .filter_map(|(&id, &on)| on.then_some(id))
                .collect(),
            state: self.state.clone(),
            sink: self.sink.clone(),
            local: self.local.clone(),
        };
        self.relay = Some(Handle {
            sending,
            events,
            members,
            task: tokio::spawn(worker.run()),
        });
        Ok(())
    }
    pub(in crate::voice) fn use_mesh(&self, id: i64) -> bool {
        self.relay.as_ref().is_none_or(|r| r.direct(id))
    }
    pub(in crate::voice) fn relay_event(&mut self, name: &str, data: &Value) -> Result<(), String> {
        if let Some(handle) = self.relay.as_mut() {
            handle.event(self.wire.local_id, name, data, &self.state)?
        }
        Ok(())
    }
    pub(in crate::voice) async fn check_relay(&mut self) -> Result<(), String> {
        if let Some(handle) = self.relay.as_mut().filter(|h| h.task.is_finished()) {
            (&mut handle.task).await.map_err(|_| LOST)??;
            return Err(LOST.into());
        }
        Ok(())
    }
}
