use super::{
    sdp::{self, Line, Transport},
    video, Health, Kind, Network, Rpc, Samples, Sending, Track,
};
use crate::voice::peer::{
    fail, opus_codec,
    output::{Prepared, Transmission},
};
use rtc::rtp_transceiver::rtp_sender::RtpCodecKind;
use serde_json::json;
use std::time::Duration;
use tokio::sync::watch;
use webrtc::peer_connection::{
    PeerConnectionEventHandler, RTCPeerConnectionState, RTCSessionDescription,
};

struct Events(Health);
#[async_trait::async_trait]
impl PeerConnectionEventHandler for Events {
    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        self.0.update(state)
    }
}
struct Slot {
    line: Line,
    prepared: Prepared,
    publishing: Option<Live>,
}
struct Live {
    id: String,
    stream: String,
    _transmission: Transmission,
}
impl Slot {
    async fn sync(
        &mut self,
        rpc: &Rpc,
        transport: &str,
        local: &Samples,
        sources: &Sending,
    ) -> Result<(), String> {
        let kind = self.line.kind;
        let track = match kind {
            Kind::Camera => sources.camera.as_ref(),
            Kind::Screen | Kind::Game => sources.screen.as_ref(),
            Kind::Mic => None,
        }
        .filter(|t| t.source.live());
        let next = match (kind, track) {
            (Kind::Mic, _) => Some(("", local)),
            (Kind::Game, Some(Track { source, .. })) => {
                source.sound.samples().map(|a| (source.id.as_str(), a))
            }
            (_, Some(t)) => Some((t.source.id.as_str(), &t.samples)),
            _ => None,
        };
        if self.publishing.as_ref().map(|p| p.stream.as_str()) == next.map(|v| v.0) {
            return Ok(());
        }
        if let Some(old) = self.publishing.take() {
            drop(old._transmission);
            // Haven may already have stopped the producer when it handled
            // screen-share-stopped or webcam-stopped. Closing again is safe.
            rpc.require(
                "relay:close-producer",
                json!({"producerId":old.id,"source":kind.source()}),
            )
            .await?;
        }
        let Some((stream, samples)) = next else {
            return Ok(());
        };
        let response = rpc
            .ask(
                "relay:produce",
                json!({
                    "transportId":transport,"kind":kind.media(),"source":kind.source(),
                    "rtpParameters":self.line.parameters()
                }),
            )
            .await?;
        if response["ok"] != true {
            if track.is_some_and(|t| !t.source.live()) {
                return Ok(());
            }
            return Err("Haven declined to forward a media track. Rejoin the call.".into());
        }
        let id = sdp::id(&response, "producerId")?;
        if track.is_some_and(|t| !t.source.live()) {
            rpc.require(
                "relay:close-producer",
                json!({"producerId":id,"source":kind.source()}),
            )
            .await?;
            return Ok(());
        }
        let send = self.prepared.forward(
            samples.subscribe(),
            track.map(|t| (t.source.clone(), kind == Kind::Game)),
        );
        send.negotiated().await?;
        if let Some(t) = track {
            t.source.keyframe();
        }
        self.publishing = Some(Live {
            id,
            stream: stream.into(),
            _transmission: send,
        });
        Ok(())
    }
}

pub(super) async fn run(
    net: &Network,
    rpc: &Rpc,
    local: Samples,
    mut transport: Transport,
    mut outgoing: watch::Receiver<Sending>,
) -> Result<(), String> {
    let health = Health::default();
    let pc = net.peer(Events(health.clone())).await?;
    let mut planned = Vec::new();
    for kind in Kind::ALL {
        let (media, codec) = if kind.video() {
            (RtpCodecKind::Video, video::codec())
        } else {
            (RtpCodecKind::Audio, opus_codec())
        };
        let prepared = Prepared::new(
            &pc,
            kind.source().into(),
            format!("send-{}", kind.source()),
            media,
            codec,
        )
        .await?;
        planned.push((kind, prepared));
    }
    let offer = pc.create_offer(None).await.map_err(fail)?;
    let senders = planned
        .iter()
        .map(|(k, p)| (*k, p.ssrc))
        .collect::<Vec<_>>();
    let lines = Line::offer(&offer.sdp, &senders)?;
    rpc.connect(&transport.id, &offer.sdp).await?;
    pc.set_local_description(offer).await.map_err(fail)?;
    let answer =
        RTCSessionDescription::answer(transport.description(&lines, true)).map_err(fail)?;
    health.starting();
    pc.set_remote_description(answer).await.map_err(fail)?;
    let mut slots = planned
        .into_iter()
        .map(|(kind, prepared)| Slot {
            line: *lines
                .iter()
                .find(|line| line.kind == kind)
                .expect("matched senders"),
            prepared,
            publishing: None,
        })
        .collect::<Vec<_>>();
    let mut changed = true;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        if changed {
            let next = outgoing.borrow_and_update().clone();
            for slot in &mut slots {
                slot.sync(rpc, &transport.id, &local, &next).await?;
            }
        }
        changed = tokio::select! {
            update=outgoing.changed()=>{ if update.is_err(){break} true },
            _=tick.tick()=>{health.ready()?;false}
        };
    }
    let _ = pc.close().await;
    Ok(())
}
