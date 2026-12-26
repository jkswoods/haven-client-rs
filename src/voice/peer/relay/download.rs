use super::{
    screen,
    sdp::{self, Line, Transport},
    video, Controls, Event, Health, Kind, Network, Rpc, Status, Value, MAX_TRACKS,
};
use crate::voice::{peer::fail, reception};
use futures_util::stream::{self, StreamExt};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::mpsc, task::JoinHandle};
use webrtc::{
    media_stream::track_remote::TrackRemote,
    peer_connection::{PeerConnectionEventHandler, RTCPeerConnectionState, RTCSessionDescription},
};

// The server limits an individual's subscriptions separately from
// announcements. Unwatched feeds must not crowd out a late speaker.
const MAX_ANNOUNCED: usize = super::LIMIT * Kind::ALL.len();

pub(super) struct Input {
    pub state: Status,
    pub sink: screen::Sink,
    pub members: HashSet<i64>,
    pub events: mpsc::Receiver<Event>,
}
#[derive(Clone, Eq, PartialEq, Debug)]
pub(super) struct Producer {
    pub user: i64,
    id: String,
    kind: Kind,
}
impl Producer {
    pub fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            user: value["userId"].as_i64().filter(|id| *id > 0)?,
            id: sdp::id(value, "producerId").ok()?,
            kind: Kind::parse(value)?,
        })
    }
    fn selection(&self, sink: &screen::Sink) -> Option<String> {
        match self.kind {
            Kind::Mic => Some(String::new()),
            Kind::Game => sink
                .selection(self.user, false)
                .filter(|name| !name.is_empty()),
            other => sink.selection(self.user, other == Kind::Camera),
        }
    }
}

struct Route {
    producer: Producer,
    stream: String,
    reader: Option<JoinHandle<()>>,
}
impl Drop for Route {
    fn drop(&mut self) {
        if let Some(reader) = self.reader.take() {
            reader.abort();
        }
    }
}
type Routes = Arc<Mutex<HashMap<u32, Route>>>;
struct Events {
    routes: Routes,
    health: Health,
    sink: screen::Sink,
    state: Status,
    audio: Arc<Controls>,
}
#[async_trait::async_trait]
impl PeerConnectionEventHandler for Events {
    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        self.health.update(state)
    }
    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        let Some(&ssrc) = track.ssrcs().await.first() else {
            return;
        };
        let Some(codec) = track.codec(ssrc).await else {
            return;
        };
        let mut routes = self.routes.lock().unwrap();
        let Some(route) = routes.get_mut(&ssrc) else {
            return;
        };
        let kind = route.producer.kind;
        if !codec.mime_type.eq_ignore_ascii_case(kind.mime())
            || route.reader.as_ref().is_some_and(|t| !t.is_finished())
        {
            return;
        }
        let user = route.producer.user;
        route.reader = Some(if kind.video() {
            tokio::spawn(video::read_track(
                track,
                user,
                self.sink.clone(),
                self.audio.clone(),
                Some(route.stream.clone()),
            ))
        } else {
            tokio::spawn(reception::read_track(
                track,
                user,
                self.audio.clone(),
                self.state.clone(),
                (kind == Kind::Game).then(|| route.stream.clone()),
            ))
        });
    }
}

#[derive(Default)]
struct Receiving {
    routes: Routes,
    pending: Vec<Producer>,
    lines: Vec<Line>,
    occupied: HashMap<String, usize>,
}
impl Receiving {
    fn remove(&mut self, id: &str) {
        self.pending.retain(|p| p.id != id);
        if let Some(i) = self.occupied.remove(id) {
            if let Some(ssrc) = self.lines[i].ssrc.take() {
                self.routes.lock().unwrap().remove(&ssrc);
            }
        }
    }
    fn drop_source(&mut self, user: i64, kind: Option<Kind>) {
        let keep = |p: &Producer| p.user != user || kind.is_some_and(|k| p.kind != k);
        self.pending.retain(keep);
        let old: Vec<_> = self
            .routes
            .lock()
            .unwrap()
            .values()
            .filter(|r| !keep(&r.producer))
            .map(|r| r.producer.id.clone())
            .collect();
        for id in old {
            self.remove(&id);
        }
    }
    fn publish(&mut self, p: Producer, members: &HashSet<i64>) {
        if !members.contains(&p.user)
            || self.occupied.contains_key(&p.id)
            || self.pending.iter().any(|old| old.id == p.id)
        {
            return;
        }
        self.drop_source(p.user, Some(p.kind));
        if self.occupied.len() + self.pending.len() < MAX_ANNOUNCED {
            self.pending.push(p)
        }
    }
    fn attach(&mut self, consumer: &Value, p: Producer, stream: String) -> Result<String, String> {
        if Producer::parse(consumer).as_ref() != Some(&p) {
            return Err("Haven sent the wrong relay track.".into());
        }
        let id = sdp::id(consumer, "id")?;
        let mid = self
            .lines
            .iter()
            .position(|l| l.ssrc.is_none() && l.kind.video() == p.kind.video())
            .unwrap_or(self.lines.len());
        if mid >= MAX_TRACKS {
            return Err("This call has too many relay tracks. Please rejoin.".into());
        }
        let line = Line::download(&consumer["rtpParameters"], p.kind, mid as u16)?;
        let ssrc = line.ssrc.unwrap();
        let mut routes = self.routes.lock().unwrap();
        if routes.contains_key(&ssrc) {
            return Err("Haven sent conflicting relay tracks.".into());
        }
        if mid == self.lines.len() {
            self.lines.push(line)
        } else {
            self.lines[mid] = line
        }
        self.occupied.insert(p.id.clone(), mid);
        routes.insert(
            ssrc,
            Route {
                producer: p,
                stream,
                reader: None,
            },
        );
        Ok(id)
    }

    // stream-unwatch pauses screen video on Haven. The separate soundtrack and
    // camera would otherwise keep flowing after their tiles close. Haven's
    // fresh subscription replaces the consumer with a paused one. Get that
    // same consumer on the next Watch, then attach and resume it as usual.
    async fn pause_hidden(&mut self, rpc: &Rpc, sink: &screen::Sink, caps: &Value) {
        let hidden: Vec<_> = self
            .routes
            .lock()
            .unwrap()
            .values()
            .filter(|route| matches!(route.producer.kind, Kind::Camera | Kind::Game))
            .filter(|route| route.producer.selection(sink).is_none())
            .map(|route| route.producer.clone())
            .collect();
        if hidden.is_empty() {
            return;
        }
        for producer in &hidden {
            self.remove(&producer.id);
        }
        let mut jobs = stream::iter(hidden)
            .map(|producer| async move {
                // A close from the sharer can cross the request. A failed or
                // late reply for a hidden tile must never disconnect the call.
                let _ = rpc
                    .ask(
                        "relay:consume",
                        json!({
                            "producerId":producer.id, "rtpCapabilities":caps, "fresh":true
                        }),
                    )
                    .await;
                producer
            })
            .buffer_unordered(4);
        while let Some(producer) = jobs.next().await {
            self.pending.push(producer);
        }
    }
    // Bounded bursts matter on a large call. Batch new tracks into one
    // receive offer, then resume them only after the routes are installed.
    async fn subscribe(
        &mut self,
        rpc: &Rpc,
        sink: &screen::Sink,
        capabilities: &Value,
        state: &Status,
    ) -> Result<Vec<(String, bool)>, String> {
        let mut wanted = Vec::new();
        self.pending.retain(|producer| {
            if let Some(stream) = producer.selection(sink) {
                wanted.push((producer.clone(), stream));
                false
            } else {
                true
            }
        });
        let mut requests = stream::iter(wanted)
            .map(|(producer, stream)| async move {
                let reply = rpc
                    .ask(
                        "relay:consume",
                        json!({"producerId":producer.id,"rtpCapabilities":capabilities}),
                    )
                    .await;
                (producer, stream, reply)
            })
            .buffer_unordered(8);
        let mut ids = Vec::new();
        while let Some((producer, stream, result)) = requests.next().await {
            let reply = result?;
            if reply["ok"] != true {
                // It may already have closed. Other tracks in the same
                // burst must still start, especially the microphones.
                let mut status = state.lock().unwrap();
                if producer.kind == Kind::Mic {
                    status.links.insert(producer.user, "unavailable".into());
                } else {
                    status.warning =
                        "A shared video or game track is unavailable on this relay.".into();
                }
                continue;
            }
            let video = producer.kind.video();
            let id = self.attach(&reply["consumer"], producer, stream)?;
            ids.push((id, video));
        }
        Ok(ids)
    }
    fn event(&mut self, event: Event, input: &mut Input) {
        match event {
            Event::Published(p) => self.publish(p, &input.members),
            Event::Closed(id) => self.remove(&id),
            Event::Join(id) => {
                input.members.insert(id);
            }
            Event::Leave(id) => {
                self.drop_source(id, None);
                input.members.remove(&id);
                let mut status = input.state.lock().unwrap();
                status.links.remove(&id);
                status.forwarded.remove(&id);
            }
        }
    }
    fn report(&self, input: &Input, ready: bool) {
        let routes = self.routes.lock().unwrap();
        let mut status = input.state.lock().unwrap();
        let microphones: HashSet<_> = routes
            .values()
            .filter(|r| r.producer.kind == Kind::Mic)
            .map(|r| r.producer.user)
            .collect();
        for &id in &input.members {
            status.forwarded.insert(id);
            if ready && microphones.contains(&id) {
                if !status.links.get(&id).is_some_and(|s| s == "connected") {
                    status.links.insert(id, "connected".into());
                }
            } else if !status
                .links
                .get(&id)
                .is_some_and(|s| matches!(s.as_str(), "connecting" | "unavailable"))
            {
                status.links.insert(id, "connecting".into());
            }
        }
    }
}

pub(super) async fn run(
    net: &Network,
    rpc: &Rpc,
    mut transport: Transport,
    caps: Value,
    mut input: Input,
) -> Result<(), String> {
    let health = Health::default();
    let mut tracks = Receiving::default();
    let pc = net
        .peer(Events {
            health: health.clone(),
            routes: tracks.routes.clone(),
            sink: input.sink.clone(),
            state: input.state.clone(),
            audio: rpc.audio.clone(),
        })
        .await?;
    let reply = rpc.require("relay:producers", json!({})).await?;
    for producer in reply["producers"]
        .as_array()
        .ok_or(super::LOST)?
        .iter()
        .take(MAX_ANNOUNCED)
        .filter_map(Producer::parse)
    {
        tracks.publish(producer, &input.members);
    }
    let mut connected = false;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        while let Ok(evt) = input.events.try_recv() {
            tracks.event(evt, &mut input)
        }
        if !tracks.pending.is_empty() {
            let ids = tracks
                .subscribe(rpc, &input.sink, &caps, &input.state)
                .await?;
            if !ids.is_empty() {
                let sdp = transport.description(&tracks.lines, false);
                let desc = RTCSessionDescription::offer(sdp).map_err(fail)?;
                pc.set_remote_description(desc).await.map_err(fail)?;
                let answer = pc.create_answer(None).await.map_err(fail)?;
                if !connected {
                    rpc.connect(&transport.id, &answer.sdp).await?;
                    connected = true;
                    health.starting();
                }
                pc.set_local_description(answer).await.map_err(fail)?;
                let mut requests = stream::iter(ids)
                    .map(|(id, video)| async move {
                        rpc.ask("relay:resume", json!({"consumerId":id})).await?;
                        if video {
                            rpc.ask("relay:keyframe", json!({"consumerId":id})).await?;
                        }
                        Ok::<_, String>(())
                    })
                    .buffer_unordered(8);
                while let Some(result) = requests.next().await {
                    result?;
                }
            }
        }
        tracks.report(&input, health.ready()?);
        tokio::select! {
            evt=input.events.recv()=>if let Some(evt)=evt{tracks.event(evt,&mut input)}else{break},
            _=input.sink.selected(),if !tracks.pending.is_empty()=>{},
            _=tick.tick()=>tracks.pause_hidden(rpc, &input.sink, &caps).await
        }
    }
    let _ = pc.close().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unselected_announcements_leave_capacity_for_every_microphone() {
        let members: HashSet<i64> = (1..=super::super::LIMIT as i64).collect();
        let mut receiver = Receiving::default();
        let sink = screen::Sink::default();
        for kind in [Kind::Screen, Kind::Camera, Kind::Game, Kind::Mic] {
            for &user in &members {
                let p = Producer {
                    user,
                    id: format!("{}-{user}", kind.source()),
                    kind,
                };
                receiver.publish(p.clone(), &members);
                receiver.publish(p, &members);
            }
        }
        assert_eq!(receiver.pending.len(), MAX_ANNOUNCED);
        let wanted: Vec<_> = receiver
            .pending
            .iter()
            .filter(|p| p.selection(&sink).is_some())
            .collect();
        assert_eq!(wanted.len(), members.len());
        assert!(wanted.iter().all(|p| p.kind == Kind::Mic));
        receiver.drop_source(1, None);
        assert_eq!(receiver.pending.len(), MAX_ANNOUNCED - Kind::ALL.len());
    }
}
