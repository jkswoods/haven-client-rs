mod feedback;
pub(super) mod latency;
mod output;
mod video;
use super::{
    audio::{Controls, RATE},
    screen, Status, Wire,
};
use crate::s;
use output::Transmission;
use rtc::{
    interceptor::Slot,
    media::Sample,
    peer_connection::configuration::media_engine::{MIME_TYPE_OPUS, MIME_TYPE_VP8},
    rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodecParameters, RtpCodecKind},
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{atomic::Ordering::Relaxed, Arc},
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
        if let Ok(mut status) = self.state.lock() {
            if state == RTCPeerConnectionState::Closed {
                status.links.remove(&self.id);
            } else {
                status.links.insert(self.id, state.to_string());
            }
        }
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

// Only commit a new media layout once the far side accepts it. An established
// peer stays stable during crossed screen-share offers, without SDP rollback.
struct Proposal {
    id: String,
    pending: Option<RTCSessionDescription>,
}

pub struct Room {
    loopback: bool,
    microphones: HashMap<i64, Transmission>,
    feedback: feedback::Target,
    cfg: RTCConfiguration,
    peers: HashMap<i64, Peer>,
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
}
fn fail(_: webrtc::error::Error) -> String {
    "Voice negotiation failed. Try reconnecting to the channel.".into()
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
            microphones: HashMap::new(),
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
        }
    }
    async fn connection(&mut self, id: i64, initiating: bool) -> Result<Peer, String> {
        if let Some(pc) = self.peers.get(&id) {
            return Ok(pc.clone());
        }
        if self.peers.len() >= 48 {
            return Err("The direct voice room is full.".into());
        }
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
            .with(
                Slot::from(14_000),
                feedback::Refresh::new(self.feedback.clone()),
            );
        // Haven's joiner offers first. Chrome and Native answer that initial
        // actpass offer as the DTLS client. If the other person then shares,
        // the offer direction reverses, but the existing transport must not.
        // The default answer would claim the client role a second time.
        let mut settings =
            SettingEngineBuilder::new().with_include_loopback_candidate(self.loopback);
        if initiating {
            settings = settings
                .with_answering_dtls_role(rtc::peer_connection::transport::RTCDtlsRole::Server);
        }
        let settings = settings.build();
        let handler = Events {
            id,
            wire: self.wire.clone(),
            audio: self.audio.clone(),
            state: self.state.clone(),
            sink: self.sink.clone(),
        };
        // Simulated calls must stay on loopback, even on a multi-homed machine.
        let addrs = if self.loopback {
            vec!["127.0.0.1:0"]
        } else {
            vec!["0.0.0.0:0", "[::]:0"]
        };
        let pc: Peer = Arc::new(
            PeerConnectionBuilder::new()
                .with_configuration(self.cfg.clone())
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
        match Transmission::attach(&pc, self.local.subscribe(), None).await {
            Ok(mic) => {
                self.microphones.insert(id, mic);
            }
            Err(e) => {
                let _ = pc.close().await;
                return Err(e);
            }
        }
        self.peers.insert(id, pc.clone());
        Ok(pc)
    }
    pub async fn offer(&mut self, id: i64) -> Result<(), String> {
        if self.peers.contains_key(&id) {
            return Ok(());
        }
        self.connection(id, true).await?;
        self.renegotiate(id).await
    }
    async fn send_offer(&mut self, id: i64, pc: Peer) -> Result<(), String> {
        let offer = pc.create_offer(None).await.map_err(fail)?;
        if offer.sdp.len() > 46_000 {
            return Err("Please rejoin voice to refresh the screen-sharing connection.".into());
        }
        let initial = pc.current_local_description().await.is_none();
        if initial {
            // Initial negotiation starts trickling ICE candidates immediately.
            pc.set_local_description(offer.clone())
                .await
                .map_err(fail)?;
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
                pending: (!initial).then_some(offer),
            },
        );
        Ok(())
    }
    pub async fn signal(&mut self, event: &str, data: &Value) -> Result<(), String> {
        let Some(id) = data["from"]["id"].as_i64() else {
            return Ok(());
        };
        if event == "voice-ice-candidate" {
            let Ok(ice) = serde_json::from_value::<RTCIceCandidateInit>(data["candidate"].clone())
            else {
                return Ok(());
            };
            if let Some(pc) = self.peers.get(&id) {
                if pc.remote_description().await.is_some() {
                    let _ = pc.add_ice_candidate(ice).await;
                    return Ok(());
                }
            }
            if self.queued.len() < 64 {
                let pending = self.queued.entry(id).or_default();
                if pending.len() < 80 {
                    pending.push(ice)
                }
            }
            return Ok(());
        }
        let inbound = event == "voice-offer";
        if inbound {
            if let Some(ours) = self.offers.get(&id) {
                // Haven's web client gives priority to the larger user ID.
                // The other side answers first and retries its own changes.
                if self.wire.local_id >= id || ours.pending.is_none() {
                    return Ok(());
                }
                self.retry.insert(id);
            }
        }
        if !inbound
            && (!self.offers.contains_key(&id)
                || data["offerId"]
                    .as_str()
                    .is_some_and(|v| v != self.offers[&id].id))
        {
            return Ok(());
        }
        let pc = self.connection(id, false).await?;
        let desc = if inbound {
            RTCSessionDescription::offer(s(&data["offer"], "sdp").into())
        } else {
            RTCSessionDescription::answer(s(&data["answer"], "sdp").into())
        }
        .map_err(fail)?;
        if !inbound {
            if let Some(offer) = self.offers.get_mut(&id).and_then(|p| p.pending.take()) {
                pc.set_local_description(offer).await.map_err(fail)?;
            }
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
        if let Some(mic) = self.microphones.get(&id) {
            mic.negotiated().await?;
        }
        if let Some(out) = &self.sharing {
            out.negotiated(id).await?;
        }
        // A new participant may have offered audio only. Answer their offer
        // first, then add the current share without replacing the audio peer.
        if self.retry.remove(&id) || self.sharing.as_ref().is_some_and(|o| !o.joined(id)) {
            self.renegotiate(id).await?;
        }
        if let Some(out) = &self.sharing {
            out.keyframe();
        }
        Ok(())
    }
    pub async fn remove(&mut self, id: i64) {
        if let Some(out) = &mut self.sharing {
            out.remove(id);
        }
        self.microphones.remove(&id);
        self.retry.remove(&id);
        self.queued.remove(&id);
        self.offers.remove(&id);
        if let Some(p) = self.peers.remove(&id) {
            let _ = p.close().await;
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
        self.microphones.clear();
        self.sharing = None;
        for (_, p) in self.peers.drain() {
            let _ = p.close().await;
        }
    }
}
#[cfg(test)]
mod tests;
