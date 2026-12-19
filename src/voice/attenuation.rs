//! Speech-triggered attenuation is local to this listener. No system mixer work
//! runs on the network, device callback or encoder threads.
use super::Playback;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

#[cfg(any(target_os = "windows", target_os = "linux"))]
mod controller;
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) use controller::Controller;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
pub(super) mod macos;
#[cfg(any(target_os = "windows", target_os = "linux", test))]
mod sessions;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Default)]
pub(super) struct Signal {
    pub amount: AtomicU8,
    #[cfg(any(target_os = "windows", target_os = "linux", test))]
    incoming: std::sync::atomic::AtomicBool,
}
impl Signal {
    pub(super) fn configure(&self, prefs: Playback) -> bool {
        let amount = if prefs.lower_apps {
            prefs.reduction_percent.clamp(10, 90)
        } else {
            0
        };
        let changed = self.amount.swap(amount, Relaxed) != amount;
        #[cfg(any(target_os = "windows", target_os = "linux", test))]
        if amount == 0 {
            self.incoming.store(false, Relaxed);
        }
        changed
    }
    #[cfg(any(target_os = "windows", target_os = "linux", test))]
    pub(super) fn heard(&self, level: f32) {
        if level >= 0.01 && level.is_finite() && self.amount.load(Relaxed) > 0 {
            self.incoming.store(true, Relaxed);
        }
    }
    #[cfg(any(target_os = "windows", target_os = "linux", test))]
    fn take_speech(&self) -> bool {
        self.incoming.swap(false, Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::{
        audio::{Controls, FRAME},
        Level,
    };
    #[test]
    fn incoming_only_and_independent_of_board_mic_and_private_preview() {
        let c = Controls::default();
        let prefs: Playback = serde_json::from_str(r#"{"duck_soundboard":false}"#).unwrap();
        assert!(!prefs.lower_apps);
        assert_eq!(prefs.reduction_percent, 50);
        let signal = &c.attenuation;
        c.volume.store(100, Relaxed);
        c.configure(prefs);
        c.enqueue(1, &[0.5; FRAME]);
        assert!(!signal.take_speech());
        c.configure(Playback {
            lower_apps: true,
            reduction_percent: 150,
            ..prefs
        });
        assert_eq!(signal.amount.load(Relaxed), 90);
        c.speech.tick(0.5, &mut 0);
        c.monitor_sound(vec![0.5; FRAME]);
        c.enqueue(1, &[0.003; FRAME]);
        c.mixer.lock().unwrap().set_level(
            2,
            Level {
                volume: 0,
                muted: false,
            },
        );
        c.enqueue(2, &[0.5; FRAME]);
        c.mixer.lock().unwrap().set_level(
            2,
            Level {
                volume: 100,
                muted: true,
            },
        );
        c.enqueue(2, &[0.5; FRAME]);
        assert!(!signal.take_speech());
        c.mute.store(true, Relaxed);
        c.enqueue(1, &[0.1; FRAME]);
        assert!(signal.take_speech());
        assert!(!signal.take_speech());
        c.volume.store(0, Relaxed);
        c.enqueue(1, &[0.2; FRAME]);
        c.deaf.store(true, Relaxed);
        c.volume.store(100, Relaxed);
        c.enqueue(1, &[0.2; FRAME]);
        assert!(!signal.take_speech());
        c.configure(prefs);
        assert_eq!(signal.amount.load(Relaxed), 0);
    }
}
