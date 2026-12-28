//! Play clean Opus packets immediately. On a one-packet gap, spend at most
//! 12 ms of existing playout headroom waiting for reordering. Use Opus's
//! in-band repair and concealment only when the missing audio was short.
use super::{
    audio::{Controls, FRAME, RATE},
    Status,
};
use bytes::Bytes;
use std::{
    collections::VecDeque,
    sync::{atomic::Ordering::Relaxed, Arc},
    time::{Duration, Instant},
};
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};

const WAIT: Duration = Duration::from_millis(12);
const WINDOW: usize = 250;
const PAUSE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
pub struct Quality {
    pub at: Instant,
    pub packets: u32,
    pub missing: u32,
    pub reordered: u32,
    pub jitter_ms: u32,
}
impl Quality {
    pub fn recent(&self) -> bool {
        self.at.elapsed() < PAUSE && self.packets >= 12
    }

    pub fn loss(&self) -> f32 {
        100. * self.missing as f32 / (self.packets + self.missing).max(1) as f32
    }
}

#[derive(Default)]
struct Stats {
    history: VecDeque<(u16, bool)>,
    missing: u32,
    reordered: u32,
    jitter: f32,
}

#[derive(Clone, Copy)]
struct Header {
    seq: u16,
    stamp: u32,
    at: Instant,
}
impl Stats {
    fn record(&mut self, h: Header, prior: Option<Header>, missing: u16, early: bool) -> Quality {
        if self.history.len() == WINDOW {
            let (count, reordered) = self.history.pop_front().unwrap();
            self.missing -= u32::from(count);
            self.reordered -= u32::from(reordered);
        }
        self.history.push_back((missing, early));
        self.missing += u32::from(missing);
        self.reordered += u32::from(early);
        if let Some(prev) = prior {
            // Variation in interarrival time against the sender's RTP clock.
            // Ignore reordered timestamps, long silence and clock resets.
            let elapsed = h.at.saturating_duration_since(prev.at).as_secs_f32();
            let expected = h.stamp.wrapping_sub(prev.stamp) as f32 / RATE as f32;
            if !early && elapsed > 0. && expected > 0. && expected <= 0.2 {
                self.jitter += ((elapsed - expected).abs() * 1000. - self.jitter) / 16.;
            }
        }
        Quality {
            at: h.at,
            packets: self.history.len() as u32,
            missing: self.missing,
            reordered: self.reordered,
            jitter_ms: self.jitter.round() as u32,
        }
    }
}

struct Packet {
    header: Header,
    body: Bytes,
}

struct Listener<'a> {
    id: i64,
    screen: Option<String>,
    audio: &'a Controls,
    state: &'a Status,
    decoder: opus::Decoder,
    pcm: Vec<f32>,
    last: Option<Header>,
    length: usize,
    pending: Option<Packet>,
    stats: Stats,
}
impl<'a> Listener<'a> {
    fn new(id: i64, audio: &'a Controls, state: &'a Status) -> opus::Result<Self> {
        Ok(Self {
            id,
            screen: None,
            audio,
            state,
            decoder: opus::Decoder::new(RATE, opus::Channels::Mono)?,
            pcm: vec![0.; 5760], // Opus supports up to 120 ms at 48 kHz
            last: None,
            length: FRAME,
            pending: None,
            stats: Stats::default(),
        })
    }

    fn accept(&mut self, packet: Packet) {
        if let Some(stream) = &self.screen {
            if !self.audio.screen_audio(self.id, stream, &[]) {
                self.pending = None;
                if self.last.take().is_some() {
                    let _ = self.decoder.reset_state();
                }
                return;
            }
        }
        if self.audio.stop.load(Relaxed)
            || packet.body.is_empty()
            || self.decoder.get_nb_samples(&packet.body).is_err()
        {
            return;
        }
        let h = packet.header;
        if self
            .last
            .is_some_and(|prev| h.at.saturating_duration_since(prev.at) >= PAUSE)
        {
            self.pending = None;
            self.last = None;
            self.stats = Stats::default();
            let _ = self.decoder.reset_state();
        }
        if let Some(pending) = &self.pending {
            if h.at.saturating_duration_since(pending.header.at) < WAIT {
                match h.seq.wrapping_sub(pending.header.seq) {
                    u16::MAX => {
                        // The earlier packet arrived in time. Decode in media order.
                        let next = self.pending.take().unwrap();
                        self.decode(packet, false);
                        self.decode(next, true);
                        return;
                    }
                    0 | 32768.. => return,
                    _ => {}
                }
            }
            self.flush();
        }
        if let Some(prev) = self.last {
            let gap = packet.header.seq.wrapping_sub(prev.seq);
            if gap == 0 || gap >= 32768 {
                return;
            }
            if gap == 2
                && self.screen.is_none()
                && self
                    .audio
                    .mixer
                    .lock()
                    .is_ok_and(|mix| mix.can_wait(self.id))
            {
                self.pending = Some(packet);
                return;
            }
        }
        self.decode(packet, false);
    }

    fn flush(&mut self) {
        if let Some(packet) = self.pending.take() {
            self.decode(packet, false);
        }
    }

    fn repair(&mut self, prev: Header, packet: &Packet, count: usize) {
        let delta = packet.header.stamp.wrapping_sub(prev.stamp) as usize;
        let samples = delta.saturating_sub(self.length);
        // No synthetic backlog after a long gap, timestamp discontinuity
        // or invalid Opus duration. Only the last gap can have in-band FEC.
        if count > 4 || samples > 4 * FRAME || samples == 0 || !samples.is_multiple_of(count * 120)
        {
            let _ = self.decoder.reset_state();
            return;
        }
        let buf = &mut self.pcm[..samples / count];
        for index in 0..count {
            let result = if index + 1 == count {
                self.decoder
                    .decode_float(&packet.body, buf, true)
                    .or_else(|_| self.decoder.decode_float(&[], buf, false))
            } else {
                self.decoder.decode_float(&[], buf, false)
            };
            if let Ok(n) = result {
                if let Some(stream) = &self.screen {
                    self.audio.screen_audio(self.id, stream, &buf[..n]);
                } else {
                    self.audio.enqueue(self.id, &buf[..n]);
                }
            }
        }
    }

    fn decode(&mut self, packet: Packet, early: bool) {
        let h = packet.header;
        let mut missing = 0;
        if let Some(prev) = self.last {
            missing = h.seq.wrapping_sub(prev.seq).saturating_sub(1);
            if missing > 0 {
                self.repair(prev, &packet, usize::from(missing));
            }
        }
        let Ok(n) = self
            .decoder
            .decode_float(&packet.body, &mut self.pcm, false)
        else {
            return;
        };
        if n == 0 {
            return;
        }
        let previous = self.last;
        self.last = Some(h);
        self.length = n;
        if let Some(stream) = &self.screen {
            self.audio.screen_audio(self.id, stream, &self.pcm[..n]);
            return;
        }
        let quality = self.stats.record(h, previous, missing, early);
        let level = super::mix::rms(&self.pcm[..n]);
        self.audio.receive(self.id, &self.pcm[..n], level);
        let audible = level >= 0.01;
        if let Ok(mut st) = self.state.lock() {
            st.received += n as u64;
            st.quality.insert(self.id, quality);
            if audible {
                st.audible += 1;
                st.last_sound.insert(
                    self.id,
                    super::VoiceLevel {
                        at: h.at,
                        level: super::meter(level),
                    },
                );
            }
        }
    }
}

pub(super) async fn read(
    remote: Arc<dyn TrackRemote>,
    id: i64,
    audio: Arc<Controls>,
    state: Status,
) {
    let stream = remote.stream_id().await;
    let screen = audio
        .mixer
        .lock()
        .unwrap()
        .shared
        .separate(id, &stream)
        .then_some(stream);
    read_track(remote, id, audio, state, screen).await;
}

pub(super) async fn read_track(
    remote: Arc<dyn TrackRemote>,
    id: i64,
    audio: Arc<Controls>,
    state: Status,
    screen: Option<String>,
) {
    let Ok(mut listener) = Listener::new(id, &audio, &state) else {
        return;
    };
    // Latch the track type even if the roster arrives late, or some
    // remaining packets arrive after Stop.
    listener.screen = screen;
    while !audio.stop.load(Relaxed) {
        let next = remote.poll();
        tokio::pin!(next);
        // Keep polling the same event after a reorder deadline expires.
        let result = if let Some(pending) = &listener.pending {
            let deadline = (pending.header.at + WAIT).into();
            match tokio::time::timeout_at(deadline, &mut next).await {
                Ok(result) => result,
                Err(_) => {
                    listener.flush();
                    next.await
                }
            }
        } else {
            next.await
        };
        let packet = match result {
            Some(TrackRemoteEvent::OnRtpPacket(packet)) => packet,
            None | Some(TrackRemoteEvent::OnEnded) => break,
            _ => continue,
        };
        listener.accept(Packet {
            header: Header {
                seq: packet.header.sequence_number,
                stamp: packet.header.timestamp,
                at: Instant::now(),
            },
            body: packet.payload,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tones(samples: usize, count: usize) -> Vec<Bytes> {
        let mut enc =
            opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip).unwrap();
        enc.set_inband_fec(true).unwrap();
        enc.set_packet_loss_perc(20).unwrap();
        enc.set_bitrate(opus::Bitrate::Bits(20000)).unwrap();
        (0..count)
            .map(|k| {
                let input = (k * samples..(k + 1) * samples)
                    .map(|i| {
                        let time = i as f32 / RATE as f32;
                        0.4 * (std::f32::consts::TAU * time * (170. + time * 80.)).sin()
                    })
                    .collect::<Vec<_>>();
                Bytes::from(enc.encode_vec_float(&input, 1500).unwrap())
            })
            .collect()
    }
    fn packet(tones: &[Bytes], start: Instant, index: usize, ms: u64) -> Packet {
        Packet {
            body: tones[index].clone(),
            header: Header {
                seq: (u16::MAX - 1).wrapping_add(index as u16),
                stamp: (u32::MAX - 1270).wrapping_add((index * FRAME) as u32),
                at: start + Duration::from_millis(ms),
            },
        }
    }
    fn samples(controls: &Controls) -> Vec<f32> {
        controls.mixer.lock().unwrap().loopback_samples()
    }

    #[test]
    fn real_voice_replaces_the_start_hint_and_expires_even_if_the_end_hint_is_lost() {
        let audio = Controls::default();
        let state = Status::default();
        let mut rx = Listener::new(7, &audio, &state).unwrap();
        let at = Instant::now();
        let hint = Some(at);
        let later = |ms| at + Duration::from_millis(ms);
        assert!(state.lock().unwrap().remote_level(7, hint, at).is_some());
        rx.accept(packet(&tones(FRAME, 1), at, 0, 20));
        let snap = state.lock().unwrap();
        let level = snap.remote_level(7, hint, later(20)).unwrap();
        assert!(level > 0 && level <= 100);
        assert!(snap.remote_level(7, hint, later(300)).unwrap() < level);
        assert_eq!(snap.remote_level(7, hint, later(410)), None);
        assert!(snap.remote_level(7, Some(later(450)), later(470)).is_some());
        assert_eq!(snap.remote_level(8, hint, later(900)), None);
        assert_eq!(snap.remote_level(8, None, later(30)), None);
    }

    #[test]
    fn ordered_is_immediate_and_out_of_order_sounds_identical_across_wrap() {
        let tones = tones(FRAME, 4);
        let start = Instant::now();
        let mut baseline = vec![];
        for arrival in [
            [(0, 0), (1, 20), (2, 40), (3, 60)],
            [(0, 0), (2, 40), (1, 46), (3, 60)],
        ] {
            let audio = Controls::default();
            let state = Status::default();
            let mut rx = Listener::new(1, &audio, &state).unwrap();
            for (i, ms) in arrival {
                rx.accept(packet(&tones, start, i, ms));
                if i == 0 || (i == 2 && !baseline.is_empty()) {
                    assert_eq!(samples(&audio).len(), FRAME);
                }
                rx.accept(packet(&tones, start, i, ms + 1));
            }
            rx.accept(packet(&tones, start, 0, 65));
            let quality = state.lock().unwrap().quality[&1];
            assert_eq!((quality.packets, quality.missing), (4, 0));
            let out = samples(&audio);
            assert_eq!(out.len(), 4 * FRAME);
            if baseline.is_empty() {
                assert_eq!(quality.reordered, 0);
                baseline = out;
            } else {
                assert_eq!(quality.reordered, 1);
                assert_eq!(out, baseline);
            }
        }
    }

    #[test]
    fn missing_packet_uses_the_following_opus_repair_then_plays_it_once() {
        let tones = tones(FRAME, 6);
        let start = Instant::now();
        let audio = Controls::default();
        let state = Status::default();
        let mut rx = Listener::new(1, &audio, &state).unwrap();
        let mut reference = opus::Decoder::new(RATE, opus::Channels::Mono).unwrap();
        let mut expected = vec![];
        let mut pcm = [0.; FRAME];
        for i in [0, 1, 2, 3, 5] {
            rx.accept(packet(&tones, start, i, i as u64 * 20));
            if i == 5 {
                assert!(rx.pending.is_some());
                assert_eq!(samples(&audio).len(), FRAME * 4);
                reference.decode_float(&tones[i], &mut pcm, true).unwrap();
                expected.extend_from_slice(&pcm);
                // The missing packet arrives after the deadline.
                rx.accept(packet(&tones, start, 4, 114));
            }
            reference.decode_float(&tones[i], &mut pcm, false).unwrap();
            expected.extend_from_slice(&pcm);
        }
        rx.flush();
        assert_eq!(samples(&audio), expected);
        let q = state.lock().unwrap().quality[&1];
        assert_eq!((q.packets, q.missing, q.reordered), (5, 1, 0));
        assert!((q.loss() - 100. / 6.).abs() < 0.01);
    }

    #[test]
    fn a_burst_is_bounded_and_a_long_pause_resets_the_decoder() {
        let tones = tones(FRAME, 12);
        let start = Instant::now();
        for (skip, frames) in [(2, 4), (4, 6), (5, 2), (10, 2)] {
            let audio = Controls::default();
            let state = Status::default();
            let mut rx = Listener::new(1, &audio, &state).unwrap();
            rx.accept(packet(&tones, start, 0, 0));
            rx.accept(packet(&tones, start, skip + 1, 20 * (skip + 1) as u64));
            assert_eq!(samples(&audio).len(), frames * FRAME);
            assert_eq!(state.lock().unwrap().quality[&1].missing, skip as u32);
            rx.accept(packet(&tones, start, 0, 3100));
            let q = state.lock().unwrap().quality[&1];
            assert_eq!((q.packets, q.missing, q.jitter_ms), (1, 0, 0));
        }
    }

    #[test]
    fn short_packets_keep_their_duration_and_bad_payloads_never_expand_into_audio() {
        let tones = tones(FRAME / 2, 5);
        let start = Instant::now();
        let audio = Controls::default();
        let state = Status::default();
        let mut rx = Listener::new(1, &audio, &state).unwrap();
        for index in [0, 1, 2, 3, 4] {
            let mut p = packet(&tones, start, index, index as u64 * 10);
            p.header.stamp = (index * FRAME / 2) as u32;
            if index == 1 {
                p.body = Bytes::new()
            }
            if index == 3 {
                p.body = Bytes::from_static(&[3])
            }
            rx.accept(p);
            rx.flush();
        }
        assert_eq!(samples(&audio).len(), 5 * FRAME / 2);
        assert_eq!(state.lock().unwrap().quality[&1].missing, 2);
    }

    #[test]
    fn shared_game_and_repaired_game_packets_are_never_reported_as_speech() {
        let tones = tones(FRAME, 8);
        let audio = Controls::default();
        let state = Status::default();
        let mut rx = Listener::new(1, &audio, &state).unwrap();
        rx.screen = Some("display".into());
        let now = Instant::now();
        {
            let mut mixer = audio.mixer.lock().unwrap();
            mixer.shared.roster([(1, "display".into())].into());
            mixer.watch_audio(1, "display");
        }
        for i in [0, 1, 3, 4] {
            rx.accept(packet(&tones, now, i, i as u64 * 20));
        }
        assert_eq!(
            audio.mixer.lock().unwrap().shared.buffered().len(),
            FRAME * 5
        );
        assert!(samples(&audio).is_empty());
        audio.mixer.lock().unwrap().shared.stop();
        rx.accept(packet(&tones, now, 5, 100));
        assert!(
            samples(&audio).is_empty() && audio.mixer.lock().unwrap().shared.buffered().is_empty()
        );
        let state = state.lock().unwrap();
        assert!(state.last_sound.is_empty() && state.quality.is_empty() && state.audible == 0);
    }

    #[test]
    fn old_loss_expires_and_silence_is_not_jitter() {
        let start = Instant::now();
        let mut stats = Stats::default();
        let mut prev = Header {
            seq: 1,
            stamp: 0,
            at: start,
        };
        let mut quality = stats.record(prev, None, 2, true);
        for _ in 0..WINDOW {
            let curr = Header {
                seq: prev.seq + 1,
                stamp: prev.stamp + FRAME as u32,
                at: prev.at + Duration::from_millis(20),
            };
            quality = stats.record(curr, Some(prev), 0, false);
            prev = curr;
        }
        assert_eq!(
            (
                quality.packets,
                quality.missing,
                quality.reordered,
                quality.jitter_ms
            ),
            (WINDOW as u32, 0, 0, 0)
        );
        let paused = Header {
            seq: prev.seq + 1,
            stamp: prev.stamp + RATE,
            at: prev.at + Duration::from_millis(890),
        };
        assert_eq!(stats.record(paused, Some(prev), 0, false).jitter_ms, 0);
        let delayed = Header {
            seq: paused.seq + 1,
            stamp: paused.stamp + FRAME as u32,
            at: paused.at + Duration::from_millis(100),
        };
        assert_eq!(stats.record(delayed, Some(paused), 0, false).jitter_ms, 5);
    }
}
