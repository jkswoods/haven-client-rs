//! Only the application explicitly selected for this share may supply samples.
//! No device loopback fallback. The worker never opens an input before the
//! authenticated screen-start acknowledgement, or restarts a stopped source.
use crate::{
    eg,
    voice::{
        audio::{FRAME, RATE},
        peer::{self, Samples},
    },
};
use rtc::media::Sample;
use std::{
    sync::{
        atomic::{
            AtomicBool,
            Ordering::{Acquire, Release},
        },
        Arc, OnceLock,
    },
    time::{Duration, Instant},
};

#[cfg(any(target_os = "windows", target_os = "macos"))]
#[path = "game_audio/native.rs"]
mod platform;
#[cfg(target_os = "linux")]
#[path = "game_audio/linux.rs"]
mod platform;

// Compile the selection and isolation tests on Unix even when PulseAudio
// is not installed. Opening a stream requires the opt-in Linux fixture.
#[cfg(all(test, target_os = "macos"))]
#[allow(dead_code)]
#[path = "game_audio/linux.rs"]
mod pulse_tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Application {
    pub pid: u32,
    instance: u64,
    pub stream: u32,
    pub label: String,
}

#[cfg(any(test, feature = "preview-examples"))]
pub(super) fn example() -> Application {
    Application {
        pid: 0,
        instance: 0,
        stream: 0,
        label: "Skyline Racers".into(),
    }
}
pub(super) fn list() -> Vec<Application> {
    let mut apps = platform::list();
    apps.retain(|a| {
        a.pid != 0 && a.pid != std::process::id() && a.instance != 0 && !a.label.trim().is_empty()
    });
    for app in &mut apps {
        app.label = app
            .label
            .chars()
            .filter(|c| {
                !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
            .take(64)
            .collect();
    }
    apps.sort_by_cached_key(|a| (a.label.to_lowercase(), a.pid, a.stream));
    apps.dedup_by_key(|a| (a.pid, a.stream));
    apps.truncate(128);
    apps
}
pub(super) type Choices = std::sync::mpsc::Receiver<Vec<Application>>;
pub(super) fn scan(ctx: eg::Context) -> Choices {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("share-apps".into())
        .spawn(move || {
            let _ = tx.send(list());
            ctx.request_repaint();
        });
    rx
}

#[derive(Default)]
pub(in crate::voice) struct Track {
    tx: OnceLock<Samples>,
    stopped: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
}
impl Track {
    pub(in crate::voice) fn samples(&self) -> Option<&Samples> {
        self.tx.get()
    }
    pub(super) fn stop(&self) {
        self.stopped.store(true, Release);
    }
    pub(super) fn failed(&self) -> bool {
        self.failed.load(Acquire)
    }
    pub(super) fn start(&self, app: Application) -> bool {
        let samples = peer::track();
        if self.stopped.load(Acquire) || self.tx.set(samples.clone()).is_err() {
            return false;
        }
        let stop = self.stopped.clone();
        let failed = self.failed.clone();
        std::thread::Builder::new()
            .name("share-app-audio".into())
            .spawn(move || {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if !stop.load(Acquire) {
                        #[cfg(test)]
                        if app == example() {
                            // Exercise the negotiated game audio track in browser tests
                            // without opening an application or a physical device.
                            let mut encoder = Publisher::default();
                            while !stop.load(Acquire) {
                                if encoder.send(&samples, &[0.; FRAME]).is_err() {
                                    break;
                                }
                                std::thread::sleep(Duration::from_millis(20));
                            }
                            return;
                        }
                        if let Some(mut src) = platform::Input::open(&app) {
                            let mut block = [0.; FRAME];
                            let mut used = 0;
                            let mut encoder = Publisher::default();
                            while !stop.load(Acquire) {
                                let Some(n) = src.read(&mut block[used..]) else {
                                    break;
                                };
                                if n == 0 {
                                    std::thread::sleep(Duration::from_millis(4));
                                    continue;
                                }
                                used += n;
                                if used == FRAME {
                                    if stop.load(Acquire) || encoder.send(&samples, &block).is_err()
                                    {
                                        break;
                                    }
                                    used = 0;
                                }
                            }
                        }
                    }
                }));
                if !stop.load(Acquire) {
                    failed.store(true, Release);
                }
            })
            .is_ok()
    }
    #[cfg(test)]
    pub(in crate::voice) fn fixture(&self) -> Samples {
        self.tx.get_or_init(peer::track).clone()
    }
}

impl Drop for Track {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Default)]
struct Publisher(Option<opus::Encoder>);
impl Publisher {
    fn send(&mut self, track: &Samples, block: &[f32; FRAME]) -> opus::Result<()> {
        if track.receiver_count() == 0 {
            self.0 = None;
            return Ok(());
        }
        if self.0.is_none() {
            let mut enc = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Audio)?;
            enc.set_bitrate(opus::Bitrate::Bits(80_000))?;
            self.0 = Some(enc)
        }
        let mut packet = [0; 1275];
        let n = self.0.as_mut().unwrap().encode_float(block, &mut packet)?;
        let _ = track.send(Arc::new(Sample {
            data: bytes::Bytes::copy_from_slice(&packet[..n]),
            duration: Duration::from_millis(20),
            ..Sample::new(Instant::now())
        }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_track_starts_empty_and_discards_codec_state_without_listeners() {
        let audio = Track::default();
        assert!(audio.samples().is_none());
        let tx = audio.fixture();
        let mut enc = Publisher::default();
        let mut rx = tx.subscribe();
        enc.send(&tx, &[0.; FRAME]).unwrap();
        let packet = rx.try_recv().unwrap();
        assert_eq!(packet.duration, Duration::from_millis(20));
        assert_eq!(
            opus::Decoder::new(RATE, opus::Channels::Mono)
                .unwrap()
                .decode_float(&packet.data, &mut [0.; FRAME], false)
                .unwrap(),
            FRAME
        );
        drop(rx);
        enc.send(&tx, &[0.; FRAME]).unwrap();
        assert!(enc.0.is_none());
        audio.stop();
        assert!(!audio.start(Application {
            pid: 0,
            instance: 0,
            stream: 0,
            label: "Example".into()
        }));
    }
}
