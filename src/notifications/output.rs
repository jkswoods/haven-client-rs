//! One local output on demand. There is no microphone, WebRTC sender, call
//! mixer, or soundboard handle here. The device closes after a short idle.
use super::Cue;
use crate::voice::audio;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{self, SyncSender},
        Arc,
    },
    time::Duration,
};

struct Play {
    device: String,
    cue: Cue,
    volume: u8,
}
#[derive(Default)]
pub(super) struct Player {
    queue: Option<SyncSender<Option<Play>>>,
    fault: Arc<AtomicBool>,
}

impl Player {
    pub fn failed(&self) -> bool {
        self.fault.load(Relaxed)
    }
    pub fn stop(&self) {
        if let Some(q) = &self.queue {
            let _ = q.try_send(None);
        }
    }
    pub fn play(&mut self, device: &str, cue: Cue, volume: u8) {
        let queue = self.queue.get_or_insert_with(|| {
            let (tx, rx) = mpsc::sync_channel::<Option<Play>>(4);
            let fault = self.fault.clone();
            std::thread::spawn(move || {
                let speaker = Arc::new(audio::Controls::default());
                let mut stream = None;
                let mut current = String::new();
                loop {
                    let mut next = match rx.recv_timeout(Duration::from_secs(4)) {
                        Ok(value) => value,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            stream = None;
                            match rx.recv() {
                                Ok(value) => value,
                                Err(_) => break,
                            }
                        }
                        Err(_) => break,
                    };
                    // Coalesce activity during an expensive device open.
                    while let Ok(newer) = rx.try_recv() {
                        next = newer;
                    }
                    speaker.mixer.lock().unwrap().clear();
                    let Some(req) = next else {
                        stream = None;
                        continue;
                    };
                    if stream.is_none()
                        || current != req.device
                        || speaker.output_fault.load(Relaxed)
                    {
                        drop(stream.take());
                        current = req.device;
                        speaker.output_fault.store(false, Relaxed);
                        stream = audio::output(speaker.clone(), &current).ok();
                        fault.store(stream.is_none(), Relaxed);
                    }
                    if stream.is_some() {
                        speaker
                            .volume
                            .store(u32::from(req.volume.min(100)), Relaxed);
                        let clip = req.cue.samples().collect();
                        speaker.mixer.lock().unwrap().preview = clip;
                    }
                }
            });
            tx
        });
        let _ = queue.try_send(Some(Play {
            device: device.to_owned(),
            cue,
            volume,
        }));
    }
}
