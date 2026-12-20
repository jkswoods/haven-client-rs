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
        mut samples: Receiver<Arc<Sample>>,
        video: Option<Arc<Source>>,
    ) -> Result<Self, String> {
        let (stream, name, kind, codec) = if let Some(source) = &video {
            (
                source.id.clone(),
                format!("video-{}", source.id),
                RtpCodecKind::Video,
                video::codec(),
            )
        } else {
            (
                "haven".into(),
                "microphone".into(),
                RtpCodecKind::Audio,
                opus_codec(),
            )
        };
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
        // No packet can use this value. RTP payload types are seven bits.
        let payload = Arc::new(AtomicU8::new(u8::MAX));
        let negotiated = payload.clone();
        let task = tokio::spawn(async move {
            loop {
                let sample = match samples.recv().await {
                    Ok(sample) => sample,
                    Err(RecvError::Closed) => break,
                    Err(RecvError::Lagged(_)) => {
                        if let Some(source) = &video {
                            source.keyframe();
                        }
                        continue;
                    }
                };
                if video.as_ref().is_some_and(|source| !source.live()) {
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
                    if let Some(source) = &video {
                        source.keyframe();
                    }
                }
            }
        });
        Ok(Self {
            sender,
            payload,
            task,
        })
    }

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
