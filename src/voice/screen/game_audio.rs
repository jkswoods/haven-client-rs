//! Only the application explicitly selected for this share may supply samples.
//! No device loopback fallback. Only a separately requested, time-limited
//! level test can run before the authenticated screen-start acknowledgement.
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
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

#[cfg(all(test, any(windows, target_os = "macos")))]
mod device_test;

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
    // Session activity alone is not evidence of audible samples.
    pub active: bool,
}

#[cfg(any(test, feature = "preview-examples"))]
pub(super) fn example() -> Application {
    Application {
        pid: 0,
        instance: 0,
        stream: 0,
        label: "Skyline Racers".into(),
        active: true,
    }
}
pub(super) fn list() -> Vec<Application> {
    choices(platform::list())
}
fn choices(mut apps: Vec<Application>) -> Vec<Application> {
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
    apps.retain(|app| !app.label.trim().is_empty());
    apps.sort_by_cached_key(|a| (!a.active, a.label.to_lowercase(), a.pid, a.stream));
    let mut seen = std::collections::HashSet::new();
    apps.retain(|a| seen.insert((a.pid, a.stream)));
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

mod capture;
pub(in crate::voice) use capture::Track;
pub(super) use capture::{Check, Signal};

#[derive(Default)]
struct Publisher(Option<opus::Encoder>);
impl Publisher {
    fn send(
        &mut self,
        track: &Samples,
        block: &[f32; FRAME],
        captured: Instant,
    ) -> opus::Result<()> {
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
            ..Sample::new(captured)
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
        enc.send(&tx, &[0.; FRAME], Instant::now()).unwrap();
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
        enc.send(&tx, &[0.; FRAME], Instant::now()).unwrap();
        assert!(enc.0.is_none());
        audio.stop();
        assert!(!audio.start(Application {
            pid: 0,
            instance: 0,
            stream: 0,
            label: "Example".into(),
            active: false,
        }));
    }
}

#[test]
fn playback_processes_take_priority_without_including_the_client_or_system() {
    let row = |pid, label: &str, active| Application {
        pid,
        label: label.into(),
        stream: 0,
        instance: 7,
        active,
    };
    let game = std::process::id() + 1;
    let apps = choices(vec![
        row(0, "System", true),
        row(std::process::id(), "Haven", true),
        row(game, "Window", false),
        row(game, "Racers\n\u{202e}", true),
        row(game + 1, "Audio helper", false),
        row(game + 2, "\u{2066}", true),
        Application {
            instance: 0,
            ..row(game + 3, "Gone", true)
        },
    ]);
    assert_eq!(
        apps,
        vec![
            row(game, "Racers", true),
            row(game + 1, "Audio helper", false)
        ]
    );
}
