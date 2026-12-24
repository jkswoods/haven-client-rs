//! Share the encoded VP8 frames, independently of the Opus mixer.
use super::{Peer, Room, Samples, Transmission};
use crate::voice::{
    audio::Controls,
    screen::{Sink, Source},
};
use rtc::{
    peer_connection::configuration::media_engine::MIME_TYPE_VP8,
    rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication,
    rtp_transceiver::rtp_sender::{RTCPFeedback, RTCRtpCodec},
};
use std::{
    collections::HashMap,
    sync::{atomic::Ordering::Relaxed, Arc},
};
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};

pub(super) fn codec() -> RTCRtpCodec {
    RTCRtpCodec {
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

pub(super) fn read(remote: Arc<dyn TrackRemote>, author: i64, sink: Sink, controls: Arc<Controls>) {
    tokio::spawn(async move {
        let stream = remote.stream_id().await;
        while !controls.stop.load(Relaxed) {
            let packet = match remote.poll().await {
                Some(TrackRemoteEvent::OnRtpPacket(packet)) => packet,
                None | Some(TrackRemoteEvent::OnEnded) => break,
                _ => continue,
            };
            let media_ssrc = packet.header.ssrc;
            if sink.receive(author, &stream, packet) {
                let pli = PictureLossIndication {
                    sender_ssrc: 0,
                    media_ssrc,
                };
                let _ = remote.write_rtcp(vec![Box::new(pli)]).await;
            }
        }
    });
}
pub(super) struct Outgoing {
    source: Arc<Source>,
    track: Samples,
    senders: HashMap<i64, Transmission>,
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
        let track: Samples = tokio::sync::broadcast::channel(2).0;
        let owner = source.clone();
        let output = track.clone();
        let task = tokio::spawn(async move {
            while let Some(sample) = rx.recv().await {
                if !owner.live() || audio.stop.load(Relaxed) {
                    break;
                }
                let _ = output.send(Arc::new(sample));
            }
        });
        Some(Self {
            source,
            track,
            senders: HashMap::new(),
            task,
        })
    }

    async fn attach(&mut self, id: i64, pc: &Peer) -> Result<(), String> {
        if self.senders.contains_key(&id) || !self.source.live() {
            return Ok(());
        }
        let sender =
            Transmission::attach(pc, self.track.subscribe(), Some(self.source.clone())).await?;
        self.senders.insert(id, sender);
        self.source.peers(self.senders.len());
        Ok(())
    }
    pub(super) async fn negotiated(&self, id: i64) -> Result<(), String> {
        if let Some(stream) = self.senders.get(&id) {
            stream.negotiated().await?;
        }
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
                if let Some(link) = self.peers.get(&id) {
                    let _ = link.pc.remove_track(&old.sender).await;
                }
            }
        }
        self.sharing = source
            .filter(|s| s.live())
            .and_then(|s| Outgoing::new(s, self.audio.clone()));
        if let Ok(mut target) = self.feedback.lock() {
            *target = self
                .sharing
                .as_ref()
                .map(|out| Arc::downgrade(&out.source))
                .unwrap_or_default();
        }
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
        let Some(pc) = self.peers.get(&id).map(|link| link.pc.clone()) else {
            return Ok(());
        };
        if self.offers.contains_key(&id) {
            self.retry.insert(id);
            return Ok(());
        }
        if let Some(out) = &mut self.sharing {
            out.attach(id, &pc).await?;
        }
        self.send_offer(id, pc, false).await
    }
}
