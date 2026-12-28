mod feedback;
pub(super) mod latency;
mod output;
mod recovery;
pub(super) mod relay;
mod video;
use super::{
    audio::{Controls, RATE},
    screen, Status, Wire,
};
use crate::s;
use output::Transmission;
use recovery::Recovery;
use rtc::{
    interceptor::Slot,
    media::Sample,
    peer_connection::configuration::{
        media_engine::{MIME_TYPE_OPUS, MIME_TYPE_VP8},
        RTCOfferOptions,
    },
    rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodecParameters, RtpCodecKind},
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{atomic::Ordering::Relaxed, Arc, Mutex},
    time::Instant,
};
use tokio::sync::broadcast;
use webrtc::{
    media_stream::track_remote::TrackRemote,
    peer_connection::{
        register_default_interceptors, MediaEngine, PeerConnection, PeerConnectionBuilder,
        PeerConnectionEventHandler, RTCConfiguration, RTCConfigurationBuilder, RTCIceCandidateInit,
        RTCIceServer, RTCIceTransportPolicy, RTCPeerConnectionIceEvent, RTCPeerConnectionState,
        RTCSessionDescription, Registry, SettingEngineBuilder,
    },
};

type Peer = Arc<dyn PeerConnection>;
pub(super) type Samples = broadcast::Sender<Arc<Sample>>;
// Leave space for JSON escaping under Haven's 48 KiB signalling limit.
const MAX_OFFER: usize = 46_000;
const MAX_DIRECT: usize = 48;

// Chrome puts the game's video and sound in one MediaStream alongside
// a separate microphone stream. Only treat that pairing as a hint when
// there really is a separate mic. Never silence a user's only audio track
// just because their camera shares its stream ID.
fn paired_audio(desc: &RTCSessionDescription) -> Vec<String> {
    let Ok(parsed) = desc.unmarshal() else {
        return Vec::new();
    };
    let mut audio = HashSet::new();
    let mut video = HashSet::new();
    for media in parsed.media_descriptions.iter().take(32) {
        if media.media_name.port.value == 0
            || media.attribute("inactive").is_some()
            || media.attribute("recvonly").is_some()
        {
            continue;
        }
        let Some(id) = media
            .attribute("msid")
            .flatten()
            .and_then(|value| value.split_ascii_whitespace().next())
            .filter(|id| *id != "-" && id.len() <= 128)
        else {
            continue;
        };
        match media.media_name.media.as_str() {
            "audio" => audio.insert(id),
            "video" => video.insert(id),
            _ => continue,
        };
    }
    if audio.is_subset(&video) {
        return Vec::new();
    }
    audio
        .intersection(&video)
        .map(|id| (*id).to_owned())
        .collect()
}

pub fn config(data: &Value) -> Result<RTCConfiguration, String> {
    let relay = data["iceTransportPolicy"] == "relay";
    let servers = data["iceServers"]
        .as_array()
        .ok_or("Haven did not return its voice policy.")?;
    let mut ice_servers = vec![];
    for entry in servers.iter().take(24) {
        let urls = match &entry["urls"] {
            Value::String(s) => vec![s.as_str()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).take(12).collect(),
            _ => continue,
        };
        for url in urls {
            let Some((scheme, host)) = url.split_once(':') else {
                continue;
            };
            if host.is_empty()
                || url.len() > 2048
                || !matches!(scheme, "stun" | "turn" | "turns" | "stuns")
            {
                continue;
            }
            let turn = scheme.starts_with("turn");
            if relay && !turn {
                continue;
            }
            if turn && (s(entry, "username").is_empty() || s(entry, "credential").is_empty()) {
                continue;
            }
            let address = if !turn {
                url.split('?').next().unwrap_or(url)
            } else {
                url
            };
            ice_servers.push(RTCIceServer {
                urls: vec![address.into()],
                username: s(entry, "username").into(),
                credential: s(entry, "credential").into(),
            });
        }
    }
    if relay && ice_servers.is_empty() {
        return Err("This channel requires a TURN relay. No usable relay was provided.".into());
    }
    Ok(RTCConfigurationBuilder::new()
        .with_ice_servers(ice_servers)
        .with_ice_transport_policy(if relay {
            RTCIceTransportPolicy::Relay
        } else {
            RTCIceTransportPolicy::All
        })
        .build())
}
fn opus_codec() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: MIME_TYPE_OPUS.into(),
        clock_rate: RATE,
        channels: 2,
        sdp_fmtp_line: "minptime=10;useinbandfec=1".into(),
        ..Default::default()
    }
}
pub fn track() -> Samples {
    broadcast::channel(3).0
}

struct Events {
    id: i64,
    recovery: Arc<Mutex<Recovery>>,
    wire: Wire,
    state: Status,
    audio: Arc<Controls>,
    sink: screen::Sink,
}
#[async_trait::async_trait]
impl PeerConnectionEventHandler for Events {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        if !self.audio.stop.load(Relaxed) {
            if let Ok(candidate) = event.candidate.to_json() {
                self.wire.send(
                    "voice-ice-candidate",
                    json!({"targetUserId":self.id,"candidate":candidate}),
                );
            }
        }
    }
    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        let mut recovery = self.recovery.lock().unwrap();
        recovery.changed(state, Instant::now());
        recovery.report(self.id, &self.state);
    }
    async fn on_track(&self, remote: Arc<dyn TrackRemote>) {
        let Some(&ssrc) = remote.ssrcs().await.first() else {
            return;
        };
        let Some(codec) = remote.codec(ssrc).await else {
            return;
        };
        if codec.mime_type.eq_ignore_ascii_case(MIME_TYPE_VP8) {
            video::read(remote, self.id, self.sink.clone(), self.audio.clone());
        } else if codec.mime_type.eq_ignore_ascii_case(MIME_TYPE_OPUS) {
            tokio::spawn(super::reception::read(
                remote,
                self.id,
                self.audio.clone(),
                self.state.clone(),
            ));
        }
    }
}

// Initial offers and ICE restarts start gathering immediately. Only a
// change to an established media layout waits for the answer before commit.
struct Proposal {
    id: String,
    pending: Option<RTCSessionDescription>,
    sent: Instant,
    media_retries: u8,
}

struct Link {
    pc: Peer,
    mic: Transmission,
    recovery: Arc<Mutex<Recovery>>,
}

pub struct Room {
    loopback: bool,
    feedback: feedback::Target,
    cfg: RTCConfiguration,
    peers: HashMap<i64, Link>,
    queued: HashMap<i64, Vec<RTCIceCandidateInit>>,
    wire: Wire,
    state: Status,
    audio: Arc<Controls>,
    local: Samples,
    offers: HashMap<i64, Proposal>,
    sequence: u64,
    retry: HashSet<i64>,
    sink: screen::Sink,
    sharing: Option<video::Outgoing>,
    camera: Option<video::Outgoing>,
    relay: Option<relay::Handle>,
}
fn fail(_: webrtc::error::Error) -> String {
    "Voice negotiation failed. Try reconnecting to the channel.".into()
}
// Both direct and relay paths must honour the server’s TURN requirement
// and the same codec, interceptor and loopback rules.
async fn connection(
    cfg: RTCConfiguration,
    loopback: bool,
    feedback: feedback::Target,
    initiating: bool,
    handler: impl PeerConnectionEventHandler + 'static,
) -> Result<Peer, String> {
    let mut engine = MediaEngine::default();
    for (rtp_codec, payload_type, kind) in [
        (opus_codec(), 111, RtpCodecKind::Audio),
        (video::codec(), 96, RtpCodecKind::Video),
    ] {
        engine
            .register_codec(
                RTCRtpCodecParameters {
                    rtp_codec,
                    payload_type,
                },
                kind,
            )
            .map_err(fail)?;
    }
    let registry = register_default_interceptors(Registry::new(), &mut engine)
        .map_err(fail)?
        .with(Slot::from(14_000), feedback::Refresh::new(feedback));
    // Haven's joiner offers first. Chrome and Native answer that initial
    // actpass offer as the DTLS client. If the other person then shares,
    // the offer direction reverses, but the existing transport must not.
    // The default answer would claim the client role a second time.
    let mut settings = SettingEngineBuilder::new().with_include_loopback_candidate(loopback);
    if initiating {
        settings =
            settings.with_answering_dtls_role(rtc::peer_connection::transport::RTCDtlsRole::Server);
    }
    let settings = settings.build();
    // Simulated calls must stay on loopback, even on a multi-homed machine.
    let addrs = if loopback {
        vec!["127.0.0.1:0"]
    } else {
        vec!["0.0.0.0:0", "[::]:0"]
    };
    let pc: Peer = Arc::new(
        PeerConnectionBuilder::new()
            .with_configuration(cfg)
            .with_media_engine(engine)
            .with_interceptor_registry(registry)
            .with_setting_engine(settings)
            .with_handler(Arc::new(handler))
            .with_runtime(Arc::new(webrtc::runtime::TokioRuntime))
            .with_udp_addrs(addrs)
            .build()
            .await
            .map_err(fail)?,
    );
    Ok(pc)
}
impl Room {
    pub fn new(
        cfg: RTCConfiguration,
        wire: Wire,
        state: Status,
        audio: Arc<Controls>,
        local: Samples,
        loopback: bool,
        sink: screen::Sink,
    ) -> Self {
        Self {
            loopback,
            feedback: Default::default(),
            cfg,
            peers: HashMap::new(),
            queued: HashMap::new(),
            wire,
            state,
            audio,
            local,
            offers: HashMap::new(),
            sequence: 0,
            retry: HashSet::new(),
            sink,
            sharing: None,
            camera: None,
            relay: None,
        }
    }
    async fn connection(&mut self, id: i64, initiating: bool) -> Result<Peer, String> {
        if let Some(link) = self.peers.get(&id) {
            return Ok(link.pc.clone());
        }
        if self.peers.len() >= MAX_DIRECT {
            return Err("The direct voice room is full.".into());
        }
        let recovery = Arc::new(Mutex::new(Recovery::new(Instant::now())));
        let handler = Events {
            id,
            recovery: recovery.clone(),
            wire: self.wire.clone(),
            audio: self.audio.clone(),
            state: self.state.clone(),
            sink: self.sink.clone(),
        };
        let pc = connection(
            self.cfg.clone(),
            self.loopback,
            self.feedback.clone(),
            initiating,
            handler,
        )
        .await?;
        let mic = match Transmission::attach(&pc, self.local.subscribe(), None).await {
            Ok(mic) => mic,
            Err(e) => {
                let _ = pc.close().await;
                return Err(e);
            }
        };
        self.peers.insert(
            id,
            Link {
                pc: pc.clone(),
                mic,
                recovery,
            },
        );
        Ok(pc)
    }
    pub async fn offer(&mut self, id: i64) -> Result<(), String> {
        if self.peers.contains_key(&id) {
            return Ok(());
        }
        self.connection(id, true).await?;
        self.renegotiate(id).await
    }
    async fn send_offer(&mut self, id: i64, pc: Peer, restart: bool) -> Result<(), String> {
        let options = restart.then_some(RTCOfferOptions { ice_restart: true });
        let offer = pc.create_offer(options).await.map_err(fail)?;
        if offer.sdp.len() > MAX_OFFER {
            return Err("Please rejoin voice to refresh the screen-sharing connection.".into());
        }
        let apply = restart || pc.current_local_description().await.is_none();
        if apply {
            pc.set_local_description(offer.clone())
                .await
                .map_err(fail)?;
        }
        if self.audio.stop.load(Relaxed) {
            return Ok(());
        }
        self.sequence += 1;
        let oid = format!(
            "native-{id}-{}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            self.sequence
        );
        self.wire.send(
            "voice-offer",
            json!({"targetUserId":id,"offer":offer,"offerId":oid}),
        );
        self.offers.insert(
            id,
            Proposal {
                id: oid,
                pending: (!apply).then_some(offer),
                sent: Instant::now(),
                media_retries: 0,
            },
        );
        Ok(())
    }
    pub async fn signal(&mut self, event: &str, data: &Value) -> Result<(), String> {
        let Some(id) = data["from"]["id"].as_i64() else {
            return Ok(());
        };
        if self.relay.as_ref().is_some_and(|relay| !relay.direct(id)) {
            return Ok(());
        }
        if event == "voice-ice-candidate" {
            let Ok(ice) = serde_json::from_value::<RTCIceCandidateInit>(data["candidate"].clone())
            else {
                return Ok(());
            };
            if let Some(link) = self.peers.get(&id) {
                // A restart has an old remote description. Wait for the
                // new answer before adding early candidates to its route.
                let awaiting_ice = self.offers.get(&id).is_some_and(|p| p.pending.is_none());
                if !awaiting_ice && link.pc.remote_description().await.is_some() {
                    let _ = link.pc.add_ice_candidate(ice).await;
                    return Ok(());
                }
            }
            if self.queued.len() < 64 || self.queued.contains_key(&id) {
                let pending = self.queued.entry(id).or_default();
                if pending.len() < 80 {
                    pending.push(ice)
                }
            }
            return Ok(());
        }
        let inbound = event == "voice-offer";
        // Haven's web client gives priority to the larger user ID. This
        // also applies when a share or a reconnect crosses the first offer.
        if inbound
            && self.offers.contains_key(&id)
            && self.wire.local_id >= id
            && !self.peers[&id].recovery.lock().unwrap().exhausted()
        {
            return Ok(());
        }
        if !inbound
            && (!self.offers.contains_key(&id)
                || data["offerId"]
                    .as_str()
                    .is_some_and(|v| v != self.offers[&id].id))
        {
            return Ok(());
        }
        let desc = if inbound {
            RTCSessionDescription::offer(s(&data["offer"], "sdp").into())
        } else {
            RTCSessionDescription::answer(s(&data["answer"], "sdp").into())
        }
        .map_err(fail)?;
        let pc = self.connection(id, false).await?;
        if inbound {
            if let Some(ours) = self.offers.get(&id) {
                if ours.pending.is_none() {
                    // Our offer has already started gathering ICE.
                    // Yield the offer, keeping the microphone and transport.
                    pc.set_local_description(RTCSessionDescription::rollback(None).map_err(fail)?)
                        .await
                        .map_err(fail)?;
                }
                if ours.pending.is_some() || self.sharing.is_some() || self.camera.is_some() {
                    self.retry.insert(id);
                }
                self.offers.remove(&id);
            }
        } else if let Some(offer) = self.offers.get_mut(&id).and_then(|p| p.pending.take()) {
            pc.set_local_description(offer).await.map_err(fail)?;
        }
        // on_track can fire while applying the remote description.
        let paired = paired_audio(&desc);
        self.audio.mixer.lock().unwrap().shared.pair(id, paired);
        pc.set_remote_description(desc).await.map_err(fail)?;
        self.offers.remove(&id);
        for c in self.queued.remove(&id).unwrap_or_default() {
            let _ = pc.add_ice_candidate(c).await;
        }
        if inbound {
            let answer = pc.create_answer(None).await.map_err(fail)?;
            pc.set_local_description(answer.clone())
                .await
                .map_err(fail)?;
            self.wire.send(
                "voice-answer",
                json!({"targetUserId":id,"answer":answer,"offerId":data["offerId"]}),
            );
        }
        self.peers[&id].mic.negotiated().await?;
        for out in [&self.sharing, &self.camera].into_iter().flatten() {
            out.negotiated(id).await?;
        }
        // A new participant may have offered audio only. Answer their offer
        // first, then add the current share without replacing the audio peer.
        if self.retry.remove(&id)
            || [&self.sharing, &self.camera]
                .into_iter()
                .flatten()
                .any(|o| !o.joined(id))
        {
            self.renegotiate(id).await?;
        }
        for out in [&self.sharing, &self.camera].into_iter().flatten() {
            out.keyframe();
        }
        Ok(())
    }
    pub async fn remove(&mut self, id: i64) {
        for out in [&mut self.sharing, &mut self.camera].into_iter().flatten() {
            out.remove(id);
        }
        self.retry.remove(&id);
        self.queued.remove(&id);
        self.offers.remove(&id);
        if let Some(link) = self.peers.remove(&id) {
            drop(link.mic);
            let _ = link.pc.close().await;
        }
        if let Ok(mut m) = self.audio.mixer.lock() {
            m.remove(id)
        }
        if let Ok(mut st) = self.state.lock() {
            st.links.remove(&id);
            st.last_sound.remove(&id);
            st.quality.remove(&id);
        }
    }
    pub async fn close(&mut self) {
        self.relay.take();
        self.offers.clear();
        self.queued.clear();
        self.retry.clear();
        self.sharing = None;
        self.camera = None;
        for (_, link) in self.peers.drain() {
            drop(link.mic);
            let _ = link.pc.close().await;
        }
    }
}
#[cfg(test)]
mod tests;
