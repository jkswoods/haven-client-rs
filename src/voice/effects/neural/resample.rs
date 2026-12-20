//! 3:1 polyphase FIR for 48 kHz microphone audio and a 16 kHz vocoder.
//! Both directions retain the filter tail between consecutive 10 ms hops.
use super::vocoder::SAMPLES;
use std::{f32::consts::PI, sync::OnceLock};

const TAPS: usize = 63;
const STRIDE: usize = TAPS / 3;
pub(super) const HOP: usize = SAMPLES * 3;

fn coefficients() -> &'static [f32; TAPS] {
    static COEFFICIENTS: OnceLock<[f32; TAPS]> = OnceLock::new();
    COEFFICIENTS.get_or_init(|| {
        let mut kernel = std::array::from_fn(|i| {
            let t = (i as isize - (TAPS / 2) as isize) as f32;
            let a = 2. * PI * t / (TAPS - 1) as f32;
            let window = 0.42 + 0.5 * a.cos() + 0.08 * (2. * a).cos();
            let cutoff = 2. * 7000. / 48000.;
            if t == 0. {
                cutoff
            } else {
                window * (PI * t * cutoff).sin() / (PI * t)
            }
        });
        let energy = kernel.iter().sum::<f32>();
        for w in &mut kernel {
            *w /= energy;
        }
        kernel
    })
}

pub(super) struct Filter {
    source: [f32; HOP + TAPS - 1],
    output: [f32; SAMPLES + STRIDE - 1],
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            source: [0.; HOP + TAPS - 1],
            output: [0.; SAMPLES + STRIDE - 1],
        }
    }
}

impl Filter {
    pub(super) fn down(&mut self, x: &[f32; HOP]) -> [i16; SAMPLES] {
        let k = coefficients();
        self.source.copy_within(HOP.., 0);
        self.source[TAPS - 1..].copy_from_slice(x);
        std::array::from_fn(|i| {
            let mut sample = 0.;
            for (tap, &w) in k.iter().enumerate() {
                sample += self.source[i * 3 + tap] * w;
            }
            (sample * 32768.).round() as i16
        })
    }
    pub(super) fn up(&mut self, x: &[f32; SAMPLES], y: &mut [f32; HOP]) {
        let k = coefficients();
        self.output.copy_within(SAMPLES.., 0);
        self.output[STRIDE - 1..].copy_from_slice(x);
        for (i, triple) in y.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let mut sum = [0.; 3];
            for (j, taps) in k.as_chunks::<3>().0.iter().enumerate() {
                let sample = self.output[i + STRIDE - 1 - j];
                for phase in 0..3 {
                    sum[phase] += sample * taps[phase];
                }
            }
            *triple = sum.map(|v| (3. * v).clamp(-1., 1.));
        }
    }
}
