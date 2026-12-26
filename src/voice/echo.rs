//! Opt-in acoustic echo cancellation for loudspeaker calls. A delayed copy
//! of the actual playout is projected out of the microphone block. No system
//! loopback, extra input device or look-ahead. The output callback only writes
//! the preallocated ring. Delay search runs on the 20 ms voice worker.
use super::audio::{Block, Controls, FRAME};

const SPAN: usize = 16 * FRAME; // 300 ms of possible delay plus the current block
const STEP: usize = 16;
const SMALL: usize = FRAME / STEP;
const MIN_ENERGY: f32 = 1e-6;

pub(super) struct History {
    pcm: Box<[f32]>,
    pos: usize,
    written: u64,
}
impl History {
    pub fn new() -> Self {
        Self {
            pcm: vec![0.; SPAN].into_boxed_slice(),
            pos: 0,
            written: 0,
        }
    }
    pub fn clear(&mut self) {
        self.pos = 0;
        self.written = 0;
        self.pcm.fill(0.);
    }
    pub fn push(&mut self, samples: &[f32], gain: f32) {
        let count = samples.len().min(SPAN);
        let first = count.min(SPAN - self.pos);
        let (a, b) = self.pcm.split_at_mut(self.pos);
        for (out, &v) in b[..first]
            .iter_mut()
            .chain(&mut a[..count - first])
            .zip(&samples[samples.len() - count..])
        {
            *out = if v.is_finite() {
                (v * gain).clamp(-1., 1.)
            } else {
                0.
            };
        }
        self.pos = (self.pos + count) % SPAN;
        self.written = self.written.wrapping_add(count as u64);
    }
}
pub(super) struct Filter {
    window: Box<[f32]>,
    coarse: Box<[f32]>,
    visited: u64,
}
impl Filter {
    pub fn new() -> Self {
        Self {
            window: vec![0.; SPAN].into_boxed_slice(),
            coarse: vec![0.; SPAN / STEP].into_boxed_slice(),
            visited: 0,
        }
    }
    fn snapshot(&mut self, r: &History) -> bool {
        if r.written < FRAME as u64 || r.written == self.visited {
            return false;
        }
        self.visited = r.written;
        let (a, b) = r.pcm.split_at(r.pos);
        self.window[..b.len()].copy_from_slice(b);
        self.window[b.len()..].copy_from_slice(a);
        true
    }
    pub fn apply(&mut self, block: &mut Block, controls: &Controls) {
        // Never hold the playout lock across signal processing.
        let fresh = controls
            .mixer
            .try_lock()
            .ok()
            .is_some_and(|m| m.echo.as_ref().is_some_and(|r| self.snapshot(r)));
        if fresh {
            self.cancel(block);
        }
    }
    fn cancel(&mut self, block: &mut Block) {
        let initial = dot(block, block);
        if !initial.is_finite() || initial < MIN_ENERGY || block.iter().any(|v| v.abs() > 1.) {
            return;
        }
        reduce(&self.window, &mut self.coarse);
        // Fit a direct path, then at most one strong reflection. Refuse a
        // weak match so simultaneous unrelated speech keeps its level.
        for _ in 0..2 {
            let energy = dot(block, block);
            if energy < MIN_ENERGY || energy < initial * 0.0001 {
                return;
            }
            let Some(offset) = self.delay(block) else {
                return;
            };
            let speaker = &self.window[offset..offset + FRAME];
            let reference = dot(speaker, speaker);
            if reference < MIN_ENERGY {
                return;
            }
            let cross = dot(speaker, block);
            let similarity = cross * cross / (energy * reference);
            if !similarity.is_finite() || similarity < 0.31 {
                return;
            }
            let gain = (cross / reference).clamp(-2., 2.);
            let weight = ((similarity - 0.31) / 0.15).clamp(0., 1.) * gain;
            for (x, y) in block.iter_mut().zip(speaker) {
                *x = (*x - *y * weight).clamp(-1., 1.);
            }
        }
    }
    fn delay(&self, mic: &Block) -> Option<usize> {
        let mut model = [0.; SMALL];
        reduce(mic, &mut model);
        let energy = dot(&model, &model);
        if energy < MIN_ENERGY / (STEP * STEP) as f32 {
            return None;
        }
        let mut best = 0.12;
        let mut peak = None;
        // Only a normalized, energy-bearing match can advance to a full-rate
        // check. Newer playout wins ties on periodic signals.
        let mut power = dot(&self.coarse[..SMALL], &self.coarse[..SMALL]);
        for (i, part) in self.coarse.windows(SMALL).enumerate() {
            if i > 0 {
                let tail = part[SMALL - 1];
                let head = self.coarse[i - 1];
                power += tail * tail - head * head;
            }
            if power < MIN_ENERGY / (STEP * STEP) as f32 {
                continue;
            }
            let cross = dot(part, &model);
            let score = cross * cross / (power * energy);
            if score >= best {
                best = score;
                peak = Some(i * STEP);
            }
        }
        let center = peak?;
        let mut high = 0.;
        let mut index = center;
        for offset in center.saturating_sub(STEP)..=(center + STEP).min(SPAN - FRAME) {
            let src = &self.window[offset..offset + FRAME];
            let cross = dot(src, mic);
            let score = cross * cross / dot(src, src).max(MIN_ENERGY);
            if score > high {
                index = offset;
                high = score;
            }
        }
        Some(index)
    }
}
fn reduce(input: &[f32], output: &mut [f32]) {
    for (out, samples) in output.iter_mut().zip(input.as_chunks::<STEP>().0) {
        *out = samples.iter().sum::<f32>() / STEP as f32;
    }
}
fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests;
