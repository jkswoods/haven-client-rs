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
    tokio::spawn(read_track(remote, author, sink, controls, None));
}

pub(super) async fn read_track(
    remote: Arc<dyn TrackRemote>,
    author: i64,
    sink: Sink,
    controls: Arc<Controls>,
    relay_stream: Option<String>,
) {
    let stream = match relay_stream {
        Some(id) => id,
        None => remote.stream_id().await,
    };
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
}
pub(super) struct Outgoing {
    pub(super) source: Arc<Source>,
    pub(super) track: Samples,
    relayed: bool,
    senders: HashMap<i64, Vec<Transmission>>,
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
            relayed: false,
            task,
        })
    }

    async fn attach(&mut self, id: i64, pc: &Peer) -> Result<(), String> {
        if self.senders.contains_key(&id) || !self.source.live() {
            return Ok(());
        }
        let video = Transmission::attach(
            pc,
            self.track.subscribe(),
            Some((self.source.clone(), false)),
        )
        .await?;
        let mut streams = vec![video];
        if let Some(audio) = self.source.sound.samples() {
            match Transmission::attach(pc, audio.subscribe(), Some((self.source.clone(), true)))
                .await
            {
                Ok(track) => streams.push(track),
                Err(e) => {
                    let _ = pc.remove_track(&streams[0].sender).await;
                    self.source.close();
                    return Err(e);
                }
            }
        }
        self.senders.insert(id, streams);
        self.source
            .peers(self.senders.len() + usize::from(self.relayed));
        Ok(())
    }
    pub(super) async fn negotiated(&self, id: i64) -> Result<(), String> {
        if let Some(streams) = self.senders.get(&id) {
            for stream in streams {
                stream.negotiated().await?;
            }
        }
        Ok(())
    }
    pub(super) fn remove(&mut self, id: i64) {
        self.senders.remove(&id);
        self.source
            .peers(self.senders.len() + usize::from(self.relayed));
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
        self.set_video(source, false).await
    }
    pub async fn set_camera(&mut self, source: Option<Arc<Source>>) -> Result<(), String> {
        self.set_video(source, true).await
    }
    async fn set_video(&mut self, source: Option<Arc<Source>>, camera: bool) -> Result<(), String> {
        let slot = if camera {
            &mut self.camera
        } else {
            &mut self.sharing
        };
        // Coalesce a stop followed immediately by a new selection.
        if let Some(mut prior) = slot.take() {
            prior.source.close();
            for (id, old) in prior.senders.drain() {
                if let Some(link) = self.peers.get(&id) {
                    for stream in old {
                        let _ = link.pc.remove_track(&stream.sender).await;
                    }
                }
            }
        }
        *slot = source
            .filter(|s| s.live())
            .and_then(|s| Outgoing::new(s, self.audio.clone()));
        if let Ok(mut target) = self.feedback.lock() {
            target[usize::from(camera)] = slot
                .as_ref()
                .map(|out| Arc::downgrade(&out.source))
                .unwrap_or_default();
        }
        if let Some(relay) = &self.relay {
            if let Some(out) = slot.as_mut() {
                out.relayed = true;
                out.source.peers(1);
            }
            relay.video(slot.as_ref(), camera)?;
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
        if self.sharing.is_some() || self.camera.is_some() {
            for out in [&self.sharing, &self.camera].into_iter().flatten() {
                out.keyframe();
            }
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
        for out in [&mut self.sharing, &mut self.camera].into_iter().flatten() {
            out.attach(id, &pc).await?;
        }
        self.send_offer(id, pc, false).await
    }
}
