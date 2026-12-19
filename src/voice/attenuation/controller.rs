#[cfg(target_os = "linux")]
use super::linux::Platform;
use super::sessions::Guard;
#[cfg(target_os = "windows")]
use super::windows::Platform;
use crate::voice::{audio::Controls, Devices};
use std::{
    sync::{
        atomic::Ordering::Relaxed,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

type Worker = (SyncSender<()>, JoinHandle<()>);

#[derive(Default)]
pub(in crate::voice) struct Controller {
    worker: Mutex<Option<Worker>>,
}
impl Controller {
    pub(in crate::voice) fn update(&self, ctrl: &Arc<Controls>, devices: &Devices) {
        if devices.simulated() {
            return;
        }
        let mut worker = self.worker.lock().unwrap();
        if let Some((wake, _)) = &*worker {
            let _ = wake.try_send(());
        } else if ctrl.attenuation.amount.load(Relaxed) != 0 {
            let (tx, rx) = mpsc::sync_channel(1);
            let controls = ctrl.clone();
            match thread::Builder::new()
                .name("Haven app audio".into())
                .spawn(move || run(&controls, rx))
            {
                Ok(join) => *worker = Some((tx, join)),
                Err(_) => ctrl.attenuation_unavailable.store(true, Relaxed),
            }
        }
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        if let Some((wake, join)) = self.worker.get_mut().unwrap().take() {
            drop(wake);
            // Finish restoring before a quick rejoin or process exit.
            let _ = join.join();
        }
    }
}

const HOLD: Duration = Duration::from_millis(550);
const TICK: Duration = Duration::from_millis(40);
#[derive(Default)]
struct Envelope {
    last: Option<Instant>,
    percent: u8,
}
impl Envelope {
    fn tick(&mut self, now: Instant, amount: u8, heard: bool, smooth: bool) -> u8 {
        if amount == 0 {
            *self = Self::default();
        } else if heard {
            self.last = Some(now);
        }
        let target = if self
            .last
            .is_some_and(|last| now.duration_since(last) < HOLD)
        {
            amount
        } else {
            0
        };
        self.percent = if !smooth {
            target
        } else if target > self.percent {
            target.min(self.percent + 30)
        } else {
            target.max(self.percent.saturating_sub(8))
        };
        self.percent
    }
}

fn run(ctrl: &Controls, wake: Receiver<()>) {
    let mut mixer = None;
    let mut envelope = Envelope::default();
    let mut refresh = Instant::now();
    let mut applied = 0;
    while !ctrl.stop.load(Relaxed) {
        let amount = ctrl.attenuation.amount.load(Relaxed);
        if amount == 0 {
            mixer = None;
            envelope = Envelope::default();
            applied = 0;
            if wake.recv().is_err() {
                break;
            }
            continue;
        }
        let now = Instant::now();
        let audible = !ctrl.deaf.load(Relaxed)
            && !ctrl.output_fault.load(Relaxed)
            && ctrl.volume.load(Relaxed) != 0;
        let percent = envelope.tick(
            now,
            if audible { amount } else { 0 },
            ctrl.attenuation.take_speech(),
            cfg!(target_os = "windows"),
        );
        let mut delay = TICK;
        if mixer.is_none() {
            mixer = Platform::new().map(Guard::new);
            if mixer
                .as_mut()
                .is_none_or(|backend| !backend.update(0, true))
            {
                ctrl.attenuation_unavailable.store(true, Relaxed);
                mixer = None;
                delay = Duration::from_secs(4);
            } else {
                ctrl.attenuation_unavailable.store(false, Relaxed);
            }
        }
        if let Some(guard) = &mut mixer {
            // Poll for new games only during speech. Windows can use cached
            // session controls to fade between scans. Pulse uses one change.
            let scan = applied == 0 || percent == 0 || now >= refresh;
            if percent != applied || (scan && (percent > 0 || guard.active())) {
                let ok = guard.update(percent, scan);
                ctrl.attenuation_unavailable.store(!ok, Relaxed);
                if !ok {
                    delay = Duration::from_millis(400);
                }
                applied = percent;
                if scan {
                    refresh = now + Duration::from_secs(1);
                }
            }
        }
        if let Err(RecvTimeoutError::Disconnected) = wake.recv_timeout(delay) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pauses_between_words_do_not_pump_and_deafen_is_immediate() {
        let now = Instant::now();
        for smooth in [true, false] {
            let mut envelope = Envelope::default();
            assert_eq!(envelope.tick(now, 50, false, smooth), 0);
            assert!(envelope.tick(now, 50, true, smooth) > 0);
            assert_eq!(envelope.tick(now + HOLD - TICK, 50, false, smooth), 50);
            for i in 0..8 {
                envelope.tick(now + HOLD + TICK * i, 50, false, smooth);
            }
            assert_eq!(envelope.percent, 0);
            envelope.tick(now + HOLD * 2, 90, true, smooth);
            assert_eq!(envelope.tick(now + HOLD * 2, 0, true, smooth), 0);
            assert_eq!(envelope.tick(now + HOLD * 2, 50, false, smooth), 0);
        }
    }
}
