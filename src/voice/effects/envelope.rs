//! Keep consonants and vowel resonances closer to the original speaker in
//! character voices. Only Girl and Shrek need this extra millisecond of delay.
use super::{Block, Pitch, BUFFER, MASK, RATE};
use crate::voice::audio::FRAME;
use std::f32::consts::PI;

const HALF: usize = 48;
const LAGS: usize = 16;
const _: () = assert!(RATE == 48_000 && FRAME == 960 && BUFFER >= FRAME * 2);

pub(super) struct Envelope {
    previous: f32,
    energy: f32,
    brightness: f32,
    unvoiced: f32,
    history: [f32; 2 * HALF],
    coefficients: [f32; HALF + 1],
}

impl Default for Envelope {
    fn default() -> Self {
        Self {
            previous: 0.,
            energy: 0.,
            brightness: 0.,
            unvoiced: 0.,
            history: [0.; 2 * HALF],
            coefficients: [0.; HALF + 1],
        }
    }
}

impl Envelope {
    // S and sh have a lot of high-frequency energy and little fundamental
    // pitch. Blend back the original consonant at the centre of the two
    // moving pitch heads, without starting a second delay line.
    fn consonants(&mut self, block: &mut Block, source: &Pitch) {
        let start = source.index.wrapping_sub(2 * FRAME);
        for (i, x) in block.iter_mut().enumerate() {
            let dry = source.history[start.wrapping_add(i) & MASK];
            let diff = dry - self.previous;
            self.previous = dry;
            self.energy += 0.006 * (dry * dry - self.energy);
            self.brightness += 0.006 * (diff * diff - self.brightness);
            let ratio = self.brightness / (self.energy + 1e-6);
            let weight = ((ratio - 0.16) * 3.).clamp(0., 1.);
            self.unvoiced += 0.012 * (weight - self.unvoiced);
            *x += self.unvoiced * (dry - *x);
        }
    }

    // Estimate the smooth spectral envelope from just the first 16 lags
    // of pre-emphasised speech at 12 kHz. This follows broad vowel peaks,
    // leaving the individual harmonics at the pitch chosen in settings.
    fn correction(block: &Block, semitones: f32) -> [f32; HALF + 1] {
        let mut down = [0.; FRAME / 4];
        let mut previous = 0.;
        for (dst, group) in down.iter_mut().zip(block.as_chunks::<4>().0) {
            let average = group.iter().sum::<f32>() * 0.25;
            *dst = average - previous * 0.92;
            previous = average;
        }
        let mut lags = [0.; LAGS];
        for (k, value) in lags.iter_mut().enumerate() {
            let window = 1. + (PI * k as f32 / LAGS as f32).cos();
            *value = window * down.iter().zip(&down[k..]).map(|(a, b)| a * b).sum::<f32>();
        }
        // The symmetric correlation has only one zero-lag tap. A small
        // floor bounds the gain in spectral valleys and on silent frames.
        let power = |bin: f32| {
            let angle = PI * bin / 24.;
            let mut p = lags[0] * 0.5125 + 5e-6;
            for (k, lag) in lags.iter().enumerate().skip(1) {
                p += lag * (angle * k as f32).cos();
            }
            p.max(1e-7)
        };
        // Move vowel resonances 60% of the way back. Sample the necessary
        // gain every 250 Hz, taper the ends, and build a symmetric FIR.
        let ratio = (semitones * 0.6 / 12.).exp2();
        let mut taps = [0.; HALF + 1];
        for bin in 2..=19 {
            let j = bin as f32;
            let gain = (power((j * ratio).min(21.)) / power(j))
                .sqrt()
                .clamp(0.44, 2.);
            let taper = ((j - 1.) / 3.).min(1.) * ((20. - j) * 0.25).min(1.);
            let change = (gain - 1.) * taper / 96.;
            for (k, tap) in taps.iter_mut().enumerate() {
                *tap += change * (PI * j * k as f32 / 96.).cos();
            }
        }
        for (k, tap) in taps.iter_mut().enumerate() {
            *tap *= 0.5 + 0.5 * (PI * k as f32 / HALF as f32).cos();
        }
        taps
    }

    pub fn process(&mut self, block: &mut Block, pitch: &Pitch, semitones: f32) {
        self.consonants(block, pitch);
        let taps = Self::correction(block, semitones);
        let mut pcm = [0.; FRAME + 2 * HALF];
        pcm[..2 * HALF].copy_from_slice(&self.history);
        pcm[2 * HALF..].copy_from_slice(block);
        self.history.copy_from_slice(&pcm[FRAME..]);
        for (n, x) in block.iter_mut().enumerate() {
            // Ease into the new filter so block edges stay inaudible.
            let fade = (n as f32 / 300.).min(1.);
            let tap = |k: usize| self.coefficients[k] + fade * (taps[k] - self.coefficients[k]);
            let centre = n + HALF;
            let mut y = pcm[centre] * (1. + tap(0));
            for k in 1..=HALF {
                y += (pcm[centre - k] + pcm[centre + k]) * tap(k);
            }
            *x = y;
        }
        self.coefficients = taps;
    }
}
