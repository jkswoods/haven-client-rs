//! Encode each source once. Each peer negotiates its own payload type and
//! gets its own packetizer, sequence space and bounded queue.
use super::{fail, opus_codec, video, Peer};
use crate::voice::screen::Source;
use ring::rand::{SecureRandom, SystemRandom};
use rtc::{
    media::Sample,
    rtp_transceiver::rtp_sender::{RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind},
};
use std::{
    sync::{
        atomic::{AtomicU8, Ordering::Relaxed},
        Arc,
    },
    time::Instant,
};
use tokio::sync::broadcast::{error::RecvError, Receiver};
use webrtc::{
    media_stream::{track_local::static_sample::TrackLocalStaticSample, MediaStreamTrack},
    rtp_transceiver::RtpSender,
};

// A relayed call negotiates its four possible senders once, then starts
// forwarding only the sources Haven acknowledged. A direct link prepares
// and connects a sender together when the source actually exists.
pub(super) struct Prepared {
    pub sender: Arc<dyn RtpSender>,
    pub ssrc: u32,
    track: Arc<TrackLocalStaticSample>,
}

pub(super) struct Transmission {
    pub sender: Arc<dyn RtpSender>,
    payload: Arc<AtomicU8>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Transmission {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Transmission {
    pub async fn attach(
        pc: &Peer,
        samples: Receiver<Arc<Sample>>,
        media: Option<(Arc<Source>, bool)>,
    ) -> Result<Self, String> {
        let (stream, name, kind, codec) = if let Some((source, game)) = &media {
            if *game {
                (
                    source.id.clone(),
                    format!("audio-{}", source.id),
                    RtpCodecKind::Audio,
                    opus_codec(),
                )
            } else {
                (
                    source.id.clone(),
                    format!("video-{}", source.id),
                    RtpCodecKind::Video,
                    video::codec(),
                )
            }
        } else {
            (
                "haven".into(),
                "microphone".into(),
                RtpCodecKind::Audio,
                opus_codec(),
            )
        };
        Ok(Prepared::new(pc, stream, name, kind, codec)
            .await?
            .forward(samples, media))
    }
}

impl Prepared {
    pub async fn new(
        pc: &Peer,
        stream: String,
        name: String,
        kind: RtpCodecKind,
        codec: rtc::rtp_transceiver::rtp_sender::RTCRtpCodec,
    ) -> Result<Self, String> {
        let mut bytes = [0; 4];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| "Couldn’t start a media stream.")?;
        let ssrc = u32::from_ne_bytes(bytes).max(1);
        let track = Arc::new(
            TrackLocalStaticSample::new(
                Instant::now(),
                MediaStreamTrack::new(
                    stream,
                    name.clone(),
                    name,
                    kind,
                    vec![RTCRtpEncodingParameters {
                        rtp_coding_parameters: RTCRtpCodingParameters {
                            ssrc: Some(ssrc),
                            ..Default::default()
                        },
                        codec,
                        ..Default::default()
                    }],
                ),
            )
            .map_err(fail)?,
        );
        let sender = pc.add_track(track.clone()).await.map_err(fail)?;
        Ok(Self {
            sender,
            ssrc,
            track,
        })
    }

    pub fn forward(
        &self,
        mut samples: Receiver<Arc<Sample>>,
        media: Option<(Arc<Source>, bool)>,
    ) -> Transmission {
        let track = self.track.clone();
        let ssrc = self.ssrc;
        // No packet can use this value. RTP payload types are seven bits.
        let payload = Arc::new(AtomicU8::new(u8::MAX));
        let negotiated = payload.clone();
        let task = tokio::spawn(async move {
            loop {
                let sample = match samples.recv().await {
                    Ok(sample) => sample,
                    Err(RecvError::Closed) => break,
                    Err(RecvError::Lagged(_)) => {
                        if let Some((source, false)) = &media {
                            source.keyframe();
                        }
                        continue;
                    }
                };
                if media.as_ref().is_some_and(|(source, _)| !source.live()) {
                    break;
                }
                let pt = negotiated.load(Relaxed);
                if pt == u8::MAX {
                    continue;
                }
                if track
                    .sample_writer(ssrc, pt)
                    .write_sample(&sample)
                    .await
                    .is_err()
                {
                    if let Some((source, false)) = &media {
                        source.keyframe();
                    }
                }
            }
        });
        Transmission {
            sender: self.sender.clone(),
            payload,
            task,
        }
    }
}

impl Transmission {
    pub async fn negotiated(&self) -> Result<(), String> {
        // Each sender has exactly one codec. A browser may pick a different
        // dynamic number from the one in our initial offer.
        let params = self.sender.get_parameters().await.map_err(fail)?;
        let codec = params
            .rtp_parameters
            .codecs
            .first()
            .ok_or("No shared media codec was negotiated.")?;
        self.payload.store(codec.payload_type, Relaxed);
        Ok(())
    }
}
