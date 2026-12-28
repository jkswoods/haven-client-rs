//! One bounded decoder per selected tile. The RTP read task drains unselected tracks
//! without decoding them. Screen selection and media never reach plugins.
use super::{frame, Feed};
use crate::eg;
use bytes::Bytes;
use rtc::rtp::Packet;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        atomic::{
            AtomicBool, AtomicUsize,
            Ordering::{AcqRel, Acquire, Release},
        },
        mpsc::{sync_channel, SyncSender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub(in crate::voice) struct Sink(Arc<Mutex<BTreeMap<Feed, Watch>>>, Arc<tokio::sync::Notify>);
struct Watch {
    stream: String,
    tx: SyncSender<Option<(usize, Packet)>>,
    hidden: bool,
    surface: Arc<Surface>,
    last_pli: Option<Instant>,
    last_packet: Option<Instant>,
}
#[derive(Default)]
struct Surface {
    stopped: AtomicBool,
    // Tag packets across collapse, restore and overflow boundaries so an
    // old decode can never overwrite the new surface after a fast toggle.
    generation: AtomicUsize,
    needs_keyframe: AtomicBool,
    image: Mutex<Rendered>,
}
#[derive(Default, Clone)]
pub(super) struct Rendered {
    pub frame: Option<Arc<eg::ColorImage>>,
    pub error: Option<&'static str>,
    pub count: u64,
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.surface.stopped.store(true, Release);
    }
}
impl Sink {
    pub(in crate::voice) async fn selected(&self) {
        self.1.notified().await;
    }
    pub(in crate::voice) fn selection(&self, author: i64, camera: bool) -> Option<String> {
        let feed = if camera {
            Feed::Camera(author)
        } else {
            Feed::Screen(author)
        };
        self.0.lock().unwrap().get(&feed).map(|w| w.stream.clone())
    }
    #[cfg(test)]
    pub fn watch(&self, author: i64, stream: String, ctx: eg::Context) -> Result<(), &'static str> {
        self.stop();
        self.add(Feed::Screen(author), stream, ctx)
    }
    #[cfg(test)]
    pub(in crate::voice) fn add_screen(&self, author: i64, stream: String) {
        self.add(Feed::Screen(author), stream, eg::Context::default())
            .unwrap();
    }
    #[cfg(test)]
    pub(in crate::voice) fn add_camera(&self, author: i64, stream: String) {
        self.add(Feed::Camera(author), stream, eg::Context::default())
            .unwrap();
    }
    #[cfg(test)]
    pub(in crate::voice) fn track_frames(&self, id: i64) -> (u64, u64) {
        let count = |feed| self.rendered(feed).map_or(0, |frame| frame.count);
        (count(Feed::Screen(id)), count(Feed::Camera(id)))
    }
    pub(super) fn add(
        &self,
        feed: Feed,
        stream: String,
        ctx: eg::Context,
    ) -> Result<(), &'static str> {
        self.remove(feed);
        if self.0.lock().unwrap().len() >= super::MAX_TILES {
            return Err("Close a video to watch another.");
        }
        let surface = Arc::new(Surface::default());
        let viewer = surface.clone();
        let (tx, rx) = sync_channel::<Option<(usize, Packet)>>(512);
        std::thread::Builder::new()
            .name("share-viewer".into())
            .stack_size(6 * 1024 * 1024)
            .spawn(move || {
                let mut decoder = Player::default();
                let mut generation = 0;
                while let Ok(next) = rx.recv() {
                    if viewer.stopped.load(Acquire) {
                        break;
                    }
                    let current = viewer.generation.load(Acquire);
                    if generation != current {
                        decoder = Player::default();
                        generation = current;
                    }
                    let Some((queued, packet)) = next else {
                        continue;
                    };
                    if queued != current {
                        continue;
                    }
                    match decoder.push(packet) {
                        Ok(Some(image)) => {
                            let mut state = viewer.image.lock().unwrap();
                            if queued != viewer.generation.load(Acquire) {
                                continue;
                            }
                            state.frame = Some(Arc::new(image));
                            state.error = None;
                            state.count += 1;
                            drop(state);
                            ctx.request_repaint();
                        }
                        Ok(None) => {}
                        Err(reason) => {
                            let mut state = viewer.image.lock().unwrap();
                            if queued != viewer.generation.load(Acquire) {
                                continue;
                            }
                            viewer.needs_keyframe.store(true, Release);
                            if state.error != Some(reason) {
                                state.error = Some(reason);
                                drop(state);
                                ctx.request_repaint();
                            }
                        }
                    }
                }
            })
            .map_err(|_| "Couldn’t start the viewer.")?;
        self.0.lock().unwrap().insert(
            feed,
            Watch {
                stream,
                tx,
                hidden: false,
                surface,
                last_pli: None,
                last_packet: None,
            },
        );
        self.1.notify_one();
        Ok(())
    }
    /// Keep the negotiated track and audio selection. While folded the RTP
    /// reader drains packets without waking the VP8 decoder or asking for PLIs.
    pub(super) fn hide(&self, feed: Feed, hidden: bool) {
        let mut watches = self.0.lock().unwrap();
        let Some(w) = watches.get_mut(&feed) else {
            return;
        };
        if w.hidden == hidden {
            return;
        }
        w.hidden = hidden;
        w.last_packet = None;
        w.last_pli = None;
        let mut view = w.surface.image.lock().unwrap();
        w.surface.generation.fetch_add(1, AcqRel);
        w.surface.needs_keyframe.store(false, Release);
        *view = Rendered::default();
        if hidden {
            // Wake a sleeping decoder once to drop its prediction buffers.
            // A full queue already wakes it, even if every packet is stale.
            let _ = w.tx.try_send(None);
        }
    }

    pub(super) fn remove(&self, feed: Feed) {
        self.0.lock().unwrap().remove(&feed);
    }
    #[cfg(test)]
    pub fn stop(&self) {
        self.0.lock().unwrap().clear();
    }
    pub(super) fn receiving_since(&self, feed: Feed, since: Instant) -> bool {
        self.0
            .lock()
            .unwrap()
            .get(&feed)
            .and_then(|w| w.last_packet)
            .is_some_and(|t| t.saturating_duration_since(since) > Duration::from_secs(2))
    }
    #[cfg(test)]
    pub(in crate::voice) fn decoded_frames(&self) -> u64 {
        self.0
            .lock()
            .unwrap()
            .values()
            .map(|w| w.surface.image.lock().unwrap().count)
            .sum()
    }
    #[cfg(test)]
    pub(super) fn simulate_frame(&self, last_packet: Option<Instant>) {
        let mut guard = self.0.lock().unwrap();
        let watch = guard.values_mut().next().unwrap();
        watch.surface.image.lock().unwrap().count += 1;
        watch.last_packet = last_packet;
    }
    #[cfg(any(test, feature = "preview-examples"))]
    pub(super) fn set_sample(&self, feed: Feed, frame: Rendered) {
        let watches = self.0.lock().unwrap();
        *watches[&feed].surface.image.lock().unwrap() = frame;
    }
    pub(super) fn rendered(&self, feed: Feed) -> Option<Rendered> {
        self.0
            .lock()
            .unwrap()
            .get(&feed)
            .map(|w| w.surface.image.lock().unwrap().clone())
    }
    /// True means send one RTCP PLI. Rate limit recovery even if every
    /// packet is unusable or the channel is temporarily overloaded.
    pub fn receive(&self, author: i64, stream: &str, packet: Packet) -> bool {
        let mut guard = self.0.lock().unwrap();
        if packet.payload.is_empty() {
            return false;
        }
        let Some((_, w)) = guard.iter_mut().find(|(feed, w)| {
            feed.author() == author && (w.stream.is_empty() || w.stream == stream)
        }) else {
            return false;
        };
        if w.hidden {
            return false;
        }
        w.last_packet = Some(Instant::now());
        let generation = w.surface.generation.load(Acquire);
        if w.tx.try_send(Some((generation, packet))).is_err() {
            // A dropped fragment breaks VP8 prediction. Discard the backlog
            // instead of showing old frames while waiting for a keyframe.
            w.surface.generation.fetch_add(1, AcqRel);
            w.surface.needs_keyframe.store(true, Release);
        }
        if w.last_pli
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
            && (w.last_pli.is_none() || w.surface.needs_keyframe.swap(false, AcqRel))
        {
            w.last_pli = Some(Instant::now());
            return true;
        }
        false
    }
}

// RFC 7741 section 4.2. Accept the short tail (one or two payload bytes)
// that the generic wrapper in older versions of webrtc-rs rejects.
fn split(payload: Bytes) -> Option<(bool, Bytes)> {
    let first = *payload.first()?;
    let mut offset = 1;
    if first & 0x80 != 0 {
        let flags = *payload.get(offset)?;
        offset += 1;
        if flags & 0x80 != 0 {
            offset += if *payload.get(offset)? & 0x80 != 0 {
                2
            } else {
                1
            };
        }
        offset += usize::from(flags & 0x40 != 0) + usize::from(flags & 0x30 != 0);
    }
    if offset >= payload.len() {
        return None;
    }
    Some((first & 0x17 == 0x10, payload.slice(offset..)))
}

#[derive(Default)]
struct Parts {
    timestamp: Option<u32>,
    first: Option<u16>,
    last: Option<u16>,
    packets: HashMap<u16, Bytes>,
    bytes: usize,
}
type EncodedFrame = (u16, u16, Vec<u8>);
const WAIT: &str = "Waiting for a fresh video frame…";
impl Parts {
    fn clear(&mut self) {
        self.packets.clear();
        self.first = None;
        self.last = None;
        self.bytes = 0;
    }
    fn push(&mut self, packet: Packet) -> Result<Option<EncodedFrame>, &'static str> {
        let number = packet.header.sequence_number;
        let stamp = packet.header.timestamp;
        if let Some(old) = self.timestamp {
            if old != stamp {
                if stamp.wrapping_sub(old) >= (1u32 << 31) {
                    return Ok(None);
                }
                self.clear()
            }
        }
        self.timestamp = Some(stamp);
        if self.packets.contains_key(&number) {
            return Ok(None);
        }
        let (head, part) = split(packet.payload).ok_or(WAIT)?;
        self.bytes += part.len();
        if self.bytes > frame::MAX_BYTES || self.packets.len() >= 4096 {
            self.clear();
            return Err(WAIT);
        }
        self.packets.insert(number, part);
        if head {
            self.first = Some(number);
        }
        if packet.header.marker {
            self.last = Some(number);
        }
        let (Some(first), Some(last)) = (self.first, self.last) else {
            return Ok(None);
        };
        let count = last.wrapping_sub(first) as usize + 1;
        if count != self.packets.len() {
            return Ok(None);
        }
        let mut complete = Vec::with_capacity(self.bytes);
        for pos in 0..count {
            complete.extend_from_slice(
                self.packets
                    .get(&first.wrapping_add(pos as u16))
                    .ok_or(WAIT)?,
            );
        }
        self.clear();
        Ok(Some((first, last, complete)))
    }
}

#[derive(Default)]
struct Player {
    parts: Parts,
    last: Option<u16>,
    decoder: Option<vp8_decoder::Decoder>,
    ssrc: Option<u32>,
}
impl Player {
    fn push(&mut self, packet: Packet) -> Result<Option<eg::ColorImage>, &'static str> {
        if self.ssrc != Some(packet.header.ssrc) {
            *self = Self {
                ssrc: Some(packet.header.ssrc),
                ..Self::default()
            };
        }
        let Some((first, last, frame)) = self.parts.push(packet)? else {
            return Ok(None);
        };
        if self
            .last
            .is_some_and(|seq| last.wrapping_sub(seq) >= 32768 || last == seq)
        {
            return Ok(None);
        }
        let next = self.last.map(|seq| seq.wrapping_add(1));
        self.last = Some(last);
        let key = frame::keyframe(&frame).inspect_err(|_| {
            self.decoder = None;
        })?;
        if key {
            self.decoder.get_or_insert_with(vp8_decoder::Decoder::new);
        } else if next != Some(first) {
            self.decoder = None;
        }
        match self.decoder.as_mut().ok_or(WAIT)?.decode(&frame) {
            Ok(Some(picture)) => frame::display(picture).map(Some),
            Ok(None) => Ok(None),
            Err(_) => {
                self.decoder = None;
                Err(WAIT)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn packet(seq: u16, timestamp: u32, b: &[u8], marker: bool) -> Packet {
        let mut p = Packet::default();
        p.header.sequence_number = seq;
        p.header.timestamp = timestamp;
        p.header.marker = marker;
        p.payload = Bytes::copy_from_slice(b);
        p
    }
    #[test]
    fn short_fragment_extension_handling_and_reordering_across_wrap() {
        let mut parts = Parts::default();
        assert!(parts
            .push(packet(0, 787, &[0, 30], true))
            .unwrap()
            .is_none());
        assert!(parts
            .push(packet(65535, 787, &[0, 20], false))
            .unwrap()
            .is_none());
        assert!(parts
            .push(packet(65535, 787, &[0, 20], false))
            .unwrap()
            .is_none());
        let frame = parts
            .push(packet(65534, 787, &[0x90, 0xf0, 0x80, 0, 1, 22, 10], false))
            .unwrap()
            .unwrap();
        assert_eq!(frame, (65534, 0, vec![10, 20, 30]));
        assert!(split(Bytes::from_static(&[0x90, 0x80, 0xff])).is_none());
        assert!(parts
            .push(packet(2, 795, &[0x10, 2], false))
            .unwrap()
            .is_none());
        assert!(parts.push(packet(4, 795, &[0, 4], true)).unwrap().is_none());
        assert_eq!(
            parts
                .push(packet(5, 800, &[0x10, 5], true))
                .unwrap()
                .unwrap()
                .2,
            [5]
        );
    }
    #[test]
    fn folding_discards_the_picture_and_resets_the_worker_without_more_traffic() {
        let sink = Sink::default();
        let feed = Feed::Screen(2);
        let (tx, rx) = sync_channel(2);
        sink.0.lock().unwrap().insert(
            feed,
            Watch {
                stream: "game".into(),
                tx,
                hidden: false,
                surface: Arc::default(),
                last_pli: None,
                last_packet: None,
            },
        );
        sink.simulate_frame(Some(Instant::now()));
        let data = packet(7, 43, &[0x10, 1, 1, 1], true);
        assert!(sink.receive(2, "game", data.clone()));
        sink.hide(feed, true);
        sink.hide(feed, true);
        assert_eq!(sink.rendered(feed).unwrap().count, 0);
        assert!(!sink.receive(2, "game", data.clone()));
        let before = rx.try_recv().unwrap().unwrap().0;
        assert!(rx.try_recv().unwrap().is_none());
        assert!(rx.try_recv().is_err());
        sink.hide(feed, false);
        assert!(sink.receive(2, "game", data));
        assert_ne!(before, rx.try_recv().unwrap().unwrap().0);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn only_the_selected_screen_is_consumed() {
        let viewer = Sink::default();
        let p = packet(7, 43, &[0x10, 1, 1, 1], true);
        assert!(!viewer.receive(2, "screen", p.clone()));
        viewer
            .watch(2, "screen".into(), eg::Context::default())
            .unwrap();
        assert!(!viewer.receive(1, "screen", p.clone()));
        assert!(!viewer.receive(2, "camera", p.clone()));
        assert!(viewer.receive(2, "screen", p.clone()));
        assert!(!viewer.receive(2, "screen", p.clone()));
        viewer.stop();
        assert!(!viewer.receive(2, "screen", p));
        assert!(viewer.rendered(Feed::Screen(2)).is_none());
    }
}
