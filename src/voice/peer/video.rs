//! The same encoded video is packetised once for all current participants.
//! RTP transmission and incoming video decode never block the Opus mixer.
use super::{fail, Room};
use crate::voice::{
    audio::Controls,
    screen::{Sink, Source},
};
use std::{
    collections::HashMap,
    sync::{atomic::Ordering::Relaxed, Arc, Weak},
};
use webrtc::{
    api::media_engine::MIME_TYPE_VP8,
    peer_connection::RTCPeerConnection,
    rtcp::payload_feedbacks::{
        full_intra_request::FullIntraRequest, picture_loss_indication::PictureLossIndication,
    },
    rtp_transceiver::{rtp_codec::RTCRtpCodecCapability, rtp_sender::RTCRtpSender, RTCPFeedback},
    track::{
        track_local::track_local_static_sample::TrackLocalStaticSample, track_remote::TrackRemote,
    },
};

pub(super) fn codec() -> RTCRtpCodecCapability {
    RTCRtpCodecCapability {
        mime_type: MIME_TYPE_VP8.into(),
        clock_rate: 90_000,
        // register_default_interceptors adds NACK and PLI.
        rtcp_feedback: vec![RTCPFeedback {
            typ: "ccm".into(),
            parameter: "fir".into(),
        }],
        ..Default::default()
    }
}

pub(super) fn read(
    pc: Weak<RTCPeerConnection>,
    remote: Arc<TrackRemote>,
    author: i64,
    sink: Sink,
    controls: Arc<Controls>,
) {
    tokio::spawn(async move {
        let stream = remote.stream_id();
        while let Ok((packet, _)) = remote.read_rtp().await {
            if controls.stop.load(Relaxed) {
                break;
            }
            if sink.receive(author, &stream, packet) {
                let Some(peer) = pc.upgrade() else { break };
                let pli = PictureLossIndication {
                    sender_ssrc: 0,
                    media_ssrc: remote.ssrc(),
                };
                let _ = peer.write_rtcp(&[Box::new(pli)]).await;
            }
        }
    });
}
pub(super) struct Outgoing {
    source: Arc<Source>,
    track: Arc<TrackLocalStaticSample>,
    senders: HashMap<i64, Arc<RTCRtpSender>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Outgoing {
    fn drop(&mut self) {
        self.task.abort();
        self.source.close();
    }
}
impl Outgoing {
    fn new(source: Arc<Source>, audio: Arc<Controls>) -> Option<Self> {
        let mut rx = source.subscribe()?;
        let track = Arc::new(TrackLocalStaticSample::new(
            codec(),
            format!("video-{}", source.id),
            source.id.clone(),
        ));
        let owner = source.clone();
        let output = track.clone();
        let task = tokio::spawn(async move {
            while let Some(sample) = rx.recv().await {
                if !owner.live() || audio.stop.load(Relaxed) {
                    break;
                }
                if output.write_sample(&sample).await.is_err() {
                    owner.keyframe();
                }
            }
        });
        Some(Self {
            source,
            track,
            senders: HashMap::new(),
            task,
        })
    }

    async fn attach(&mut self, id: i64, pc: &Arc<RTCPeerConnection>) -> Result<(), String> {
        if self.senders.contains_key(&id) || !self.source.live() {
            return Ok(());
        }
        let sender = pc.add_track(self.track.clone()).await.map_err(fail)?;
        self.senders.insert(id, sender.clone());
        self.source.peers(self.senders.len());
        let source = Arc::downgrade(&self.source);
        tokio::spawn(async move {
            while let Ok((feedback, _)) = sender.read_rtcp().await {
                let Some(source) = source.upgrade() else {
                    break;
                };
                if !source.live() {
                    break;
                }
                if feedback.iter().any(|item| {
                    item.as_any().is::<PictureLossIndication>()
                        || item.as_any().is::<FullIntraRequest>()
                }) {
                    source.keyframe();
                }
            }
        });
        Ok(())
    }
    pub(super) fn remove(&mut self, id: i64) {
        self.senders.remove(&id);
        self.source.peers(self.senders.len());
    }
    pub(super) fn joined(&self, id: i64) -> bool {
        self.senders.contains_key(&id)
    }
    pub(super) fn keyframe(&self) {
        self.source.keyframe()
    }
}

impl Room {
    pub async fn set_share(&mut self, source: Option<Arc<Source>>) -> Result<(), String> {
        // Coalesce a stop followed immediately by a new selection.
        if let Some(mut prior) = self.sharing.take() {
            prior.source.close();
            for (id, old) in prior.senders.drain() {
                if let Some(pc) = self.peers.get(&id) {
                    let _ = pc.remove_track(&old).await;
                }
            }
        }
        self.sharing = source
            .filter(|s| s.live())
            .and_then(|s| Outgoing::new(s, self.audio.clone()));
        let mut result = Ok(());
        for id in self.peers.keys().copied().collect::<Vec<_>>() {
            if let Err(e) = self.renegotiate(id).await {
                result = Err(e)
            }
        }
        result
    }

    pub async fn reoffer_share(&mut self, id: i64) -> Result<(), String> {
        if let Some(out) = &self.sharing {
            out.keyframe();
            self.renegotiate(id).await?;
        }
        Ok(())
    }
    pub(super) async fn renegotiate(&mut self, id: i64) -> Result<(), String> {
        let Some(pc) = self.peers.get(&id).cloned() else {
            return Ok(());
        };
        if self.offers.contains_key(&id) {
            self.retry.insert(id);
            return Ok(());
        }
        if let Some(out) = &mut self.sharing {
            out.attach(id, &pc).await?;
        }
        self.send_offer(id, pc).await
    }
}
