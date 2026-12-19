//! Optional rolling buffer for the call's remote playout. Single writer on
//! the mixer thread. Never touches the microphone, a file or the network.
use super::audio::{Controls, RATE};
use std::time::{Duration, Instant};

const CAPACITY: usize = RATE as usize * 30;

pub(super) struct History {
    pcm: Box<[i16]>,
    head: usize,
    count: usize,
    last: Instant,
}
impl History {
    fn new() -> Self {
        Self {
            pcm: vec![0; CAPACITY].into_boxed_slice(),
            head: 0,
            count: 0,
            last: Instant::now(),
        }
    }
    fn stale(&self) -> bool {
        self.last.elapsed() > Duration::from_secs(1)
    }
    pub(super) fn push(&mut self, input: &[f32], audible: bool) {
        // Never splice the old conversation into a resumed device's audio.
        if self.stale() {
            self.head = 0;
            self.count = 0;
        }
        self.last = Instant::now();
        let mut left = input;
        while !left.is_empty() {
            let n = left.len().min(CAPACITY - self.head);
            let out = &mut self.pcm[self.head..self.head + n];
            if audible {
                for (dst, &x) in out.iter_mut().zip(left) {
                    *dst = (x.clamp(-1., 1.) * 32767.) as i16;
                }
            } else {
                out.fill(0);
            }
            self.head = (self.head + n) % CAPACITY;
            self.count = (self.count + n).min(CAPACITY);
            left = &left[n..];
        }
    }
    fn extract(&self, out: &mut Vec<i16>) {
        if self.stale() {
            return;
        }
        if self.count == CAPACITY {
            out.extend_from_slice(&self.pcm[self.head..]);
        }
        out.extend_from_slice(&self.pcm[..self.head]);
    }
}
impl Controls {
    pub fn enable_clips(&self, yes: bool) {
        let buffer = yes.then(History::new);
        let old = std::mem::replace(&mut self.mixer.lock().unwrap().history, buffer);
        drop(old);
    }
    pub fn clipping(&self) -> bool {
        self.mixer.lock().unwrap().history.is_some()
    }
    pub fn recent_audio(&self) -> Result<Vec<f32>, String> {
        // Reserve off the audio thread and only hold the lock for two contiguous copies.
        let mut out = Vec::with_capacity(CAPACITY);
        self.mixer
            .lock()
            .unwrap()
            .history
            .as_ref()
            .ok_or("Turn on call clips first.")?
            .extract(&mut out);
        if out.len() < RATE as usize / 20 {
            return Err("Waiting for call audio. Try again in a moment.".into());
        }
        if !out.iter().any(|x| x.unsigned_abs() > 3) {
            return Err("No audible voices in the last 30 seconds.".into());
        }
        Ok(out.into_iter().map(|x| f32::from(x) / 32767.).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rolling_window_orders_partial_wrapped_and_repeated_cuts() {
        let ctrl = Controls::default();
        assert!(!ctrl.clipping());
        ctrl.enable_clips(true);
        let push = |samples: &[f32], audible| {
            ctrl.mixer
                .lock()
                .unwrap()
                .history
                .as_mut()
                .unwrap()
                .push(samples, audible)
        };
        push(&[0.25; 2400], true);
        assert_eq!(ctrl.recent_audio().unwrap().len(), 2400);
        push(&vec![0.5; CAPACITY - 1800], true);
        push(&[3.0; 960], true);
        push(&[0.8; 101], false);
        for _ in 0..2 {
            let v = ctrl.recent_audio().unwrap();
            assert_eq!(v.len(), CAPACITY);
            assert!((v[0] - 0.25).abs() < 0.001 && (v[739] - 0.5).abs() < 0.001);
            assert_eq!(v[CAPACITY - 102], 1.);
            assert_eq!(&v[CAPACITY - 101..], &[0.; 101]);
        }
        ctrl.mixer.lock().unwrap().clear();
        assert!(!ctrl.clipping());
        assert!(ctrl.recent_audio().is_err());
    }
    #[test]
    fn silence_and_device_interruptions_cannot_resurface_an_old_conversation() {
        let mut buffer = History::new();
        buffer.push(&[1.; 4800], true);
        buffer.last -= Duration::from_secs(2);
        let mut out = Vec::new();
        buffer.extract(&mut out);
        assert!(out.is_empty());
        buffer.push(&[0.25; 300], true);
        buffer.extract(&mut out);
        assert_eq!(out.len(), 300);
        assert!(out.iter().all(|&x| x < 8300));
    }
}
