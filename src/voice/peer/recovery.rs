//! Only repair transports for people already in this call. Silence, mute,
//! deafen and an idle screen share are not signs of a broken connection.
use super::{RTCPeerConnectionState as State, Room, Status};
use serde_json::json;
use std::{
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};

const MAX_RETRIES: u8 = 3;

pub(super) struct Recovery {
    state: State,
    since: Instant,
    retries: u8,
    next: Option<Instant>,
}

impl Recovery {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            state: State::New,
            since: now,
            retries: 0,
            next: Some(now),
        }
    }

    pub(super) fn changed(&mut self, state: State, now: Instant) {
        if self.state != state {
            self.state = state;
            self.since = now;
        }
        if state == State::Connected {
            self.retries = 0;
            self.next = Some(now);
        }
    }

    pub(super) fn exhausted(&self) -> bool {
        self.next.is_none()
    }

    pub(super) fn report(&self, id: i64, status: &Status) {
        let mut status = status.lock().unwrap();
        if self.state == State::Closed {
            status.links.remove(&id);
            return;
        }
        let label = if self.exhausted() {
            "unavailable".into()
        } else if self.retries > 0 {
            "retrying".into()
        } else {
            self.state.to_string()
        };
        status.links.insert(id, label);
    }

    fn due(&mut self, now: Instant, offer: Option<Instant>, polite: bool) -> bool {
        if matches!(self.state, State::Connected | State::Closed)
            || self.next.is_none_or(|next| now < next)
        {
            return false;
        }
        if self.retries == MAX_RETRIES {
            // Still accept a late answer or an offer from either end.
            self.next = None;
            return false;
        }
        // Only the offerer can repeat a missing request. Once both sides
        // have descriptions, let the higher ID try a restart first. Allow
        // transient disconnects to clear without interrupting the call.
        let deadline = if let Some(sent) = offer {
            sent + Duration::from_secs(5)
        } else {
            let grace = match self.state {
                State::Failed => 1,
                State::Disconnected => 8,
                _ => 10,
            };
            self.since + Duration::from_secs(grace + if polite { 3 } else { 0 })
        };
        if now < deadline {
            return false;
        }
        self.retries += 1;
        self.next = Some(now + Duration::from_secs(5 * u64::from(self.retries + 1)));
        true
    }
}

impl Room {
    // A browser can still be applying the initial mic answer when our
    // follow-up offer for a running share arrives. It can ignore that offer
    // as glare even though the original voice connection is healthy. Only
    // retry unacknowledged layout changes. Never restart ICE on this path.
    async fn recover_media(&mut self, now: Instant) -> Result<(), String> {
        let Some((&id, proposal)) = self.offers.iter_mut().find(|(id, offer)| {
            offer.pending.is_some()
                && now >= offer.sent + Duration::from_secs(1 << offer.media_retries)
                && self
                    .peers
                    .get(id)
                    .is_some_and(|link| link.recovery.lock().unwrap().state == State::Connected)
        }) else {
            return Ok(());
        };
        if proposal.media_retries == MAX_RETRIES {
            // The pending description was never committed. Release its slot
            // so a later Retry or a queued source change can negotiate again.
            self.offers.remove(&id);
            if self.retry.remove(&id) {
                self.renegotiate(id).await?;
            }
            return Ok(());
        }
        proposal.sent = now;
        proposal.media_retries += 1;
        self.wire.send(
            "voice-offer",
            json!({"targetUserId":id, "offer":proposal.pending, "offerId":proposal.id}),
        );
        Ok(())
    }

    pub(in crate::voice) async fn recover(&mut self, now: Instant) -> Result<(), String> {
        // Take at most one action each tick. Never hold a lock during SDP
        // generation, or leave a delayed task that can outlive a departure.
        if self.audio.stop.load(Relaxed) {
            return Ok(());
        }
        let Some((id, pc)) = self.peers.iter().find_map(|(&id, link)| {
            let sent = self.offers.get(&id).map(|offer| offer.sent);
            let mut recovery = link.recovery.lock().unwrap();
            if recovery.exhausted() {
                return None;
            }
            let due = recovery.due(now, sent, self.wire.local_id < id);
            if due || recovery.exhausted() {
                recovery.report(id, &self.state);
            }
            due.then(|| (id, link.pc.clone()))
        }) else {
            return self.recover_media(now).await;
        };
        if let Some(proposal) = self.offers.get(&id) {
            // The answer may be late or lost. Reuse its offer ID and the
            // same ICE credentials. Include candidates gathered since the
            // first send, in case the initial signalling never arrived.
            let offer = match &proposal.pending {
                Some(offer) => offer.clone(),
                None => pc
                    .pending_local_description()
                    .await
                    .ok_or("Voice offer expired.")?,
            };
            if offer.sdp.len() > super::MAX_OFFER {
                return Err("Voice offer too large. Try rejoining the call.".into());
            }
            if !self.audio.stop.load(Relaxed) {
                self.wire.send(
                    "voice-offer",
                    json!({"targetUserId":id, "offer":offer, "offerId":proposal.id}),
                );
            }
            return Ok(());
        }
        // A completed exchange without a usable route needs new ICE
        // credentials. Keep the existing peer, tracks and server policy.
        self.send_offer(id, pc, true).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_are_bounded_even_if_ice_keeps_changing_state() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut link = Recovery::new(start);
        assert!(!link.due(at(4), Some(start), false));
        assert!(link.due(at(5), Some(start), false));
        link.changed(State::Connecting, at(6));
        link.changed(State::Failed, at(7));
        assert!(!link.due(at(14), None, false));
        assert!(link.due(at(15), None, false));
        assert!(!link.due(at(29), Some(at(16)), false));
        assert!(link.due(at(30), Some(at(16)), false));
        assert!(!link.due(at(600), None, false));
        link.changed(State::Connected, at(601));
        link.changed(State::Failed, at(602));
        assert!(link.due(at(603), None, false));
        link.changed(State::Closed, at(604));
        assert!(!link.due(at(900), Some(at(603)), false));
    }

    #[test]
    fn healthy_and_transiently_disconnected_calls_are_left_alone() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut link = Recovery::new(start);
        link.changed(State::Connected, start);
        assert!(!link.due(at(300), None, false));
        link.changed(State::Disconnected, at(301));
        assert!(!link.due(at(308), None, false));
        link.changed(State::Connected, at(308));
        assert!(!link.due(at(600), None, false));
        link.changed(State::Disconnected, at(601));
        assert!(!link.due(at(609), None, true));
        assert!(link.due(at(609), None, false));
    }
}
