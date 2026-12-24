//! On-demand reads of the transport already in use. Do not ping the server,
//! persist RTC reports, or expose candidate addresses in the UI.
use super::Room;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use webrtc::peer_connection::{RTCStatsReport, RTCStatsReportEntry as Entry, StatsSelector};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Measurement {
    pub ms: f32,
    pub replies: u64,
    pub route: u32,
}
pub(crate) type Reading = oneshot::Receiver<Option<Measurement>>;
pub(in crate::voice) type Request = (i64, oneshot::Sender<Option<Measurement>>);

fn round_trip(report: &RTCStatsReport) -> Option<Measurement> {
    report.iter().find_map(|entry| {
        let Entry::Transport(transport) = entry else {
            return None;
        };
        let Entry::IceCandidatePair(pair) = report.get(&transport.selected_candidate_pair_id)?
        else {
            return None;
        };
        // The ICE stack reports seconds. A zero value before its first reply
        // must not be shown as perfect latency.
        let ms = (pair.current_round_trip_time * 1000.) as f32;
        (pair.nominated && pair.responses_received > 0 && ms.is_finite() && ms > 0.).then_some(
            Measurement {
                ms,
                replies: pair.responses_received,
                route: transport.selected_candidate_pair_changes,
            },
        )
    })
}

impl Room {
    pub(in crate::voice) fn measure(&self, (id, reply): Request) {
        let Some(peer) = self.peers.get(&id).map(|link| link.pc.clone()) else {
            let _ = reply.send(None);
            return;
        };
        tokio::spawn(async move {
            if reply.is_closed() {
                return;
            }
            let stats = peer.get_stats(Instant::now(), StatsSelector::None);
            let value = tokio::time::timeout(Duration::from_millis(750), stats)
                .await
                .ok()
                .as_ref()
                .and_then(round_trip);
            let _ = reply.send(value);
        });
    }
}
