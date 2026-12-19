//! Short feed-forward microphone delays. The last repeat fits inside the
//! default 220 ms gate hold. Closing the mic discards the whole delay.
use super::{wave, Block, RATE};

const MS: f32 = RATE as f32 / 1_000.;
const fn samples(ms: usize) -> usize {
    ms * RATE as usize / 1_000
}

pub(super) struct Delay {
    data: Box<[f32]>,
    head: usize,
    phase: f32,
    secondary: f32,
    low: f32,
    smooth: f32,
}
impl Delay {
    pub fn short() -> Self {
        Self::new(samples(32))
    }
    pub fn long() -> Self {
        Self::new(samples(210))
    }
    fn new(length: usize) -> Self {
        Self {
            data: vec![0.; length.next_power_of_two()].into_boxed_slice(),
            head: 0,
            phase: 0.,
            secondary: 0.,
            low: 0.,
            smooth: 0.,
        }
    }
    #[inline]
    pub fn push(&mut self, value: f32) {
        self.data[self.head] = value;
        self.head = (self.head + 1) & (self.data.len() - 1);
    }
    #[inline]
    fn tap(&self, distance: usize) -> f32 {
        debug_assert!((1..=self.data.len()).contains(&distance));
        self.data[self.head.wrapping_sub(distance) & (self.data.len() - 1)]
    }
    #[inline]
    pub fn read_ms(&self, time: f32) -> f32 {
        let distance = time * MS;
        let whole = distance as usize;
        let fraction = distance - whole as f32;
        let a = self.tap(whole);
        a + (self.tap(whole + 1) - a) * fraction
    }
    pub fn alien(&mut self, block: &mut Block, wet: f32) {
        for x in block {
            let wobble = wave(&mut self.phase, 5.3);
            let pulse = wave(&mut self.secondary, 10.6);
            let shifted = self.read_ms(9. + wet * (6.5 * wobble + 0.85 * pulse));
            self.push(*x);
            *x += wet * (shifted * (1. + 0.17 * pulse) - *x);
        }
    }
    pub fn underwater(&mut self, block: &mut Block, wet: f32) {
        for x in block {
            let drift = wave(&mut self.phase, 1.6);
            let wobble = wave(&mut self.secondary, 3.8);
            let alpha = 0.087 + 0.039 * drift;
            self.low += alpha * (*x - self.low);
            self.smooth += alpha * (self.low - self.smooth);
            let shifted = self.read_ms(7. + 1.5 * wobble);
            self.push(self.smooth);
            *x += wet * (shifted * (1.3 + 0.19 * wobble) - *x);
        }
    }
    pub fn chorus(&mut self, block: &mut Block, wet: f32) {
        for x in block {
            let lead = 13. + 3.8 * wave(&mut self.phase, 0.92);
            let harmony = 24. + 5.6 * wave(&mut self.secondary, 1.31);
            let pair = self.read_ms(lead) + self.read_ms(harmony);
            self.push(*x);
            *x += wet * (0.52 * pair - 0.4 * *x);
        }
    }
    pub fn echo(&mut self, block: &mut Block, wet: f32) {
        for x in block {
            let repeats = 0.58 * self.tap(samples(104)) + 0.28 * self.tap(samples(208));
            self.push(*x);
            *x += wet * (repeats - 0.18 * *x);
        }
    }
    pub fn ghost(&mut self, block: &mut Block, high: &Block, wet: f32) {
        for (x, raised) in block.iter_mut().zip(high) {
            let sway = 1. + 0.28 * wave(&mut self.phase, 2.3);
            let reflections = self.tap(samples(37))
                + 0.73 * self.tap(samples(84))
                + 0.52 * self.tap(samples(171));
            self.low += 0.3 * (raised - self.low);
            self.push(self.low);
            // Keep the shifted voice louder than all three reflections
            // combined, even for sustained notes that put them out of phase.
            *x += wet * ((0.8 * raised + 0.19 * reflections) * sway - 0.5 * *x);
        }
    }
}
