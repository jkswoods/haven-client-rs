mod video;
use super::{
    audio::{Controls, FRAME, RATE},
    screen, Status, Wire,
};
use crate::s;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{atomic::Ordering::Relaxed, Arc},
};
use webrtc::{
    api::{
        interceptor_registry::register_default_interceptors,
        media_engine::{MediaEngine, MIME_TYPE_OPUS},
        setting_engine::SettingEngine,
        APIBuilder, API,
    },
    ice_transport::{ice_candidate::RTCIceCandidateInit, ice_server::RTCIceServer},
    interceptor::registry::Registry,
    peer_connection::{
        configuration::RTCConfiguration, policy::ice_transport_policy::RTCIceTransportPolicy,
        sdp::session_description::RTCSessionDescription, RTCPeerConnection,
    },
    rtp_transceiver::rtp_codec::{RTCRtpCodecCapability, RTCRtpCodecParameters, RTPCodecType},
    track::track_local::track_local_static_sample::TrackLocalStaticSample,
};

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
    Ok(RTCConfiguration {
        ice_servers,
        ice_transport_policy: if relay {
            RTCIceTransportPolicy::Relay
        } else {
            RTCIceTransportPolicy::All
        },
        ..Default::default()
    })
}
fn opus_codec() -> RTCRtpCodecCapability {
    RTCRtpCodecCapability {
        mime_type: MIME_TYPE_OPUS.into(),
        clock_rate: RATE,
        channels: 2,
        sdp_fmtp_line: "minptime=10;useinbandfec=1".into(),
        ..Default::default()
    }
}
pub fn track() -> Arc<TrackLocalStaticSample> {
    Arc::new(TrackLocalStaticSample::new(
        opus_codec(),
        "microphone".into(),
        "haven".into(),
    ))
}
// Only commit a new media layout once the far side accepts it. An established
// peer stays stable during crossed screen-share offers, without SDP rollback.
struct Proposal {
    id: String,
    pending: Option<RTCSessionDescription>,
}

pub struct Room {
    api: API,
    cfg: RTCConfiguration,
    peers: HashMap<i64, Arc<RTCPeerConnection>>,
    queued: HashMap<i64, Vec<RTCIceCandidateInit>>,
    wire: Wire,
    state: Status,
    audio: Arc<Controls>,
    local: Arc<TrackLocalStaticSample>,
    offers: HashMap<i64, Proposal>,
    sequence: u64,
    retry: HashSet<i64>,
    sink: screen::Sink,
    sharing: Option<video::Outgoing>,
}
fn fail(_: webrtc::Error) -> String {
    "Voice negotiation failed. Try reconnecting to the channel.".into()
}
impl Room {
    pub fn new(
        cfg: RTCConfiguration,
        wire: Wire,
        state: Status,
        audio: Arc<Controls>,
        local: Arc<TrackLocalStaticSample>,
        loopback: bool,
        sink: screen::Sink,
    ) -> Result<Self, String> {
        let mut engine = MediaEngine::default();
        engine
            .register_codec(
                RTCRtpCodecParameters {
                    capability: opus_codec(),
                    payload_type: 111,
                    ..Default::default()
                },
                RTPCodecType::Audio,
            )
            .map_err(fail)?;
        engine
            .register_codec(
                RTCRtpCodecParameters {
                    capability: video::codec(),
                    payload_type: 96,
                    ..Default::default()
                },
                RTPCodecType::Video,
            )
            .map_err(fail)?;
        let registry = register_default_interceptors(Registry::new(), &mut engine).map_err(fail)?;
        let mut settings = SettingEngine::default();
        if loopback {
            settings.set_include_loopback_candidate(true);
            settings.set_ip_filter(Box::new(|ip| ip.is_loopback()));
        }
        let api = APIBuilder::new()
            .with_media_engine(engine)
            .with_setting_engine(settings)
            .with_interceptor_registry(registry)
            .build();
        Ok(Self {
            api,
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
        })
    }
    async fn connection(&mut self, id: i64) -> Result<Arc<RTCPeerConnection>, String> {
        if let Some(pc) = self.peers.get(&id) {
            return Ok(pc.clone());
        }
        if self.peers.len() >= 48 {
            return Err("The direct voice room is full.".into());
        }
        let pc = Arc::new(
            self.api
                .new_peer_connection(self.cfg.clone())
                .await
                .map_err(fail)?,
        );
        let wire = self.wire.clone();
        let audio = self.audio.clone();
        pc.on_ice_candidate(Box::new(move |candidate| {
            if !audio.stop.load(Relaxed) {
                if let Some(Ok(c)) = candidate.map(|c| c.to_json()) {
                    wire.send(
                        "voice-ice-candidate",
                        json!({"targetUserId":id,"candidate":c}),
                    );
                }
            }
            Box::pin(async {})
        }));
        let status = self.state.clone();
        pc.on_peer_connection_state_change(Box::new(move |state| {
            if let Ok(mut x) = status.lock() {
                x.links.insert(id, state.to_string());
            }
            Box::pin(async {})
        }));
        let audio = self.audio.clone();
        let status = self.state.clone();
        let screen = self.sink.clone();
        let conn = Arc::downgrade(&pc);
        pc.on_track(Box::new(move |remote, _, _| {
            let audio = audio.clone();
            let screen = screen.clone();
            let conn = conn.clone();
            let state = status.clone();
            Box::pin(async move {
                if remote
                    .codec()
                    .capability
                    .mime_type
                    .eq_ignore_ascii_case(webrtc::api::media_engine::MIME_TYPE_VP8)
                {
                    video::read(conn, remote, id, screen, audio);
                    return;
                }
                if !remote
                    .codec()
                    .capability
                    .mime_type
                    .eq_ignore_ascii_case(MIME_TYPE_OPUS)
                {
                    return;
                }
                tokio::spawn(async move {
                    let Ok(mut decoder) = opus::Decoder::new(RATE, opus::Channels::Mono) else {
                        return;
                    };
                    let mut pcm = vec![0f32; 5760];
                    let mut last: Option<u16> = None;
                    let mut length = FRAME;
                    while let Ok((packet, _)) = remote.read_rtp().await {
                        if audio.stop.load(Relaxed) {
                            break;
                        }
                        let seq = packet.header.sequence_number;
                        if let Some(previous) = last {
                            let gap = seq.wrapping_sub(previous);
                            if gap == 0 || gap > 32768 {
                                continue;
                            }
                            if (2..=5).contains(&gap) {
                                for _ in 1..gap {
                                    if let Ok(n) =
                                        decoder.decode_float(&[], &mut pcm[..length], false)
                                    {
                                        audio.enqueue(id, &pcm[..n]);
                                    }
                                }
                            }
                        }
                        last = Some(seq);
                        if let Ok(n) = decoder.decode_float(&packet.payload, &mut pcm, false) {
                            if n == 0 {
                                continue;
                            }
                            length = n;
                            audio.enqueue(id, &pcm[..n]);
                            if let Ok(mut st) = state.lock() {
                                st.received += n as u64;
                                if pcm[..n].iter().any(|v| v.abs() > 0.025) {
                                    st.audible += 1;
                                    st.last_sound.insert(id, std::time::Instant::now());
                                }
                            }
                        }
                    }
                });
            })
        }));
        let sender = pc.add_track(self.local.clone()).await.map_err(fail)?;
        tokio::spawn(async move { while sender.read_rtcp().await.is_ok() {} });
        self.peers.insert(id, pc.clone());
        Ok(pc)
    }
    pub async fn offer(&mut self, id: i64) -> Result<(), String> {
        if self.peers.contains_key(&id) {
            return Ok(());
        }
        self.connection(id).await?;
        self.renegotiate(id).await
    }
    async fn send_offer(&mut self, id: i64, pc: Arc<RTCPeerConnection>) -> Result<(), String> {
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
        let pc = self.connection(id).await?;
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
        }
    }
    pub async fn close(&mut self) {
        for (_, p) in self.peers.drain() {
            let _ = p.close().await;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn must_respect_relay_policy() {
        assert!(config(&json!({"iceServers":[],"iceTransportPolicy":"relay"})).is_err());
        let cfg=config(&json!({"iceServers":[{"urls":"stun:example.invalid"},{"urls":["turn:example.invalid"],"username":"u","credential":"p"}],"iceTransportPolicy":"relay"})).unwrap();
        assert_eq!(cfg.ice_transport_policy, RTCIceTransportPolicy::Relay);
        assert_eq!(cfg.ice_servers.len(), 1);
    }
}
