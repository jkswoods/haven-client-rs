//! Opt-in tap on the local call microphone. The encoder never waits for
//! recognition. Only the soundboard owner can turn a fresh match into a play.
mod english;
mod matcher;
pub use english::{normalize, Model};
#[cfg(test)]
pub(crate) mod tests;
use super::audio::{Block, Controls};
use crate::eg;
use matcher::Detector;
pub(super) use matcher::PAUSE_FRAMES;
pub use matcher::{Sensitivity, Take, Word, MAX_TAKES, TAKES};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::*},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex, Weak,
    },
    time::{Duration, Instant},
};

const FRESH: Duration = Duration::from_millis(350);
struct Frame {
    at: Instant,
    epoch: u64,
    samples: Block,
}
struct Hit {
    at: Instant,
    epoch: u64,
    index: usize,
}
#[derive(Default)]
pub(super) struct Tap {
    armed: AtomicBool,
    epoch: AtomicU64,
    input: Mutex<Option<SyncSender<Frame>>>,
}
impl Tap {
    // A word must never span a privacy boundary (including a PTT release),
    // nor can a match queued just before one be played after it.
    pub(super) fn reset(&self) {
        if self.armed.load(Relaxed) {
            self.epoch.fetch_add(1, Release);
        }
    }
    pub(super) fn push(&self, samples: &Block) {
        if !self.armed.load(Acquire) {
            return;
        }
        let epoch = self.epoch.load(Acquire);
        let Ok(slot) = self.input.try_lock() else {
            self.reset();
            return;
        };
        if let Some(tx) = slot.as_ref() {
            if tx
                .try_send(Frame {
                    at: Instant::now(),
                    epoch,
                    samples: *samples,
                })
                .is_err()
            {
                self.reset();
            }
        }
    }
}

struct Matches {
    english: Option<english::Spotter>,
    trained: Option<Detector>,
    indices: Vec<usize>,
}
impl Matches {
    fn new(words: Vec<Word>, model: &Model) -> Result<Self, &'static str> {
        let phrases = words
            .iter()
            .enumerate()
            .filter_map(|(index, w)| Some((index, w.phrase()?, w.sensitivity)))
            .collect::<Vec<_>>();
        let english = (!phrases.is_empty())
            .then(|| model.open(&phrases))
            .transpose()?;
        let (indices, examples): (Vec<_>, Vec<_>) = words
            .into_iter()
            .enumerate()
            .filter(|(_, w)| w.phrase().is_none())
            .unzip();
        let trained = (!examples.is_empty()).then(|| Detector::new(examples));
        Ok(Self {
            english,
            trained,
            indices,
        })
    }
    fn push(&mut self, block: &Block) -> Option<usize> {
        if let Some(id) = self.english.as_mut().and_then(|s| s.push(block)) {
            return Some(id);
        }
        let index = self.trained.as_mut()?.push(block)?;
        self.indices.get(index).copied()
    }
    fn reset(&mut self) {
        if let Some(s) = &mut self.english {
            s.reset();
        }
        if let Some(s) = &mut self.trained {
            s.reset();
        }
    }
}

pub struct Listener {
    source: Weak<Controls>,
    hits: Receiver<Hit>,
    ready: Arc<AtomicBool>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(audio) = self.source.upgrade() {
            audio.words.reset();
            audio.words.armed.store(false, Release);
            audio.words.input.lock().unwrap().take();
        }
    }
}
impl Listener {
    pub fn start(
        audio: &Arc<Controls>,
        words: Vec<Word>,
        model: Model,
        ctx: &eg::Context,
    ) -> Result<Self, &'static str> {
        let mut slot = audio.words.input.lock().unwrap();
        if slot.is_some() || words.is_empty() {
            return Err("Voice triggers are unavailable.");
        }
        // At most 120 ms of mic audio. A stalled worker drops the partial
        // word instead of processing a backlog or slowing down the call.
        let (input, frames) = mpsc::sync_channel::<Frame>(6);
        let (found, hits) = mpsc::sync_channel(1);
        let source = Arc::downgrade(audio);
        let owner = source.clone();
        let ctx = ctx.clone();
        let ready = Arc::new(AtomicBool::new(false));
        let started = ready.clone();
        std::thread::Builder::new()
            .name("haven-words".into())
            .spawn(move || {
                let Ok(mut detector) = Matches::new(words, &model) else {
                    drop(found);
                    ctx.request_repaint();
                    return;
                };
                started.store(true, Release);
                ctx.request_repaint();
                let mut last: Option<(u64, Instant)> = None;
                while let Ok(frame) = frames.recv() {
                    let Some(audio) = owner.upgrade() else { break };
                    if audio.words.epoch.load(Acquire) != frame.epoch || frame.at.elapsed() > FRESH
                    {
                        continue;
                    }
                    if last.is_some_and(|(e, at)| {
                        e != frame.epoch || frame.at.duration_since(at) > Duration::from_millis(125)
                    }) {
                        detector.reset();
                    }
                    last = Some((frame.epoch, frame.at));
                    if let Some(index) = detector.push(&frame.samples) {
                        let event = Hit {
                            index,
                            epoch: frame.epoch,
                            at: frame.at,
                        };
                        if found.try_send(event).is_ok() {
                            ctx.request_repaint();
                        }
                        detector.reset();
                    }
                }
            })
            .map_err(|_| "Couldn’t start voice triggers. Pause and resume to retry.")?;
        *slot = Some(input);
        audio.words.armed.store(true, Release);
        Ok(Self {
            source,
            hits,
            ready,
        })
    }
    pub fn ready(&self) -> bool {
        self.ready.load(Acquire)
    }
    pub fn belongs_to(&self, audio: &Arc<Controls>) -> bool {
        self.source.as_ptr() == Arc::as_ptr(audio)
    }
    pub fn poll(&self, audio: &Arc<Controls>) -> Result<Option<usize>, &'static str> {
        let hit =
            match self.hits.try_recv() {
                Ok(hit) => hit,
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
                Err(mpsc::TryRecvError::Disconnected) => return Err(
                    "Offline matching stopped. Check disk space, then pause and resume triggers.",
                ),
            };
        Ok((self.belongs_to(audio)
            && hit.epoch == audio.words.epoch.load(Acquire)
            && hit.at.elapsed() <= FRESH
            && !audio.silent()
            && (!audio.push_mode.load(Relaxed) || audio.held()))
        .then_some(hit.index))
    }
}
