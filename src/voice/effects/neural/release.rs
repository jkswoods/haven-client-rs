//! Add the brief friction in a softened /k/ only when the vocoder leaves
//! a quiet closure. Both resonators run at 16 kHz before interpolation.
use super::pronunciation::{Shape, VOWEL_HOLD};
use super::vocoder::SAMPLES;

#[derive(Default)]
pub(super) struct Release {
    previous: Shape,
    level: f32,
    state: u32,
    filters: [Band; 2],
    gains: [f32; 2],
    smoothing: f32,
    gap: u8,
}

#[derive(Default)]
struct Band {
    first: f32,
    second: f32,
}

impl Band {
    fn apply(&mut self, x: f32, a: f32, b: f32, gain: f32) -> f32 {
        let y = x + self.first * a - self.second * b;
        let out = gain * (y - self.second);
        self.second = self.first;
        self.first = y;
        out
    }
}

impl Release {
    pub(super) fn apply(&mut self, shape: Shape, out: &mut [f32; SAMPLES]) {
        // FARGAN consumes the following feature vector while producing
        // this hop. Follow the same timing as the pitch conditioning.
        let active = std::mem::replace(&mut self.previous, shape);
        self.gap = if active.vowel {
            0
        } else {
            self.gap.saturating_add(1)
        };
        // A new utterance must never borrow level from an earlier vowel.
        self.level = if self.gap >= VOWEL_HOLD {
            0.
        } else {
            self.level * 0.966
        };
        let energy = out.iter().map(|v| v * v).sum::<f32>() / SAMPLES as f32;
        let rms = energy.sqrt();
        if active.vowel {
            self.level = self.level.max(rms.min(0.135));
        }
        // Do not add air over an already strong burst. At peak speech
        // level the vowel reference is capped at about -17 dBFS.
        let mut target = active.turbulence();
        for g in &mut target {
            *g *= (self.level - 1.8 * rms).max(0.);
        }
        if target == [0.; 2] && self.gains == [0.; 2] {
            return;
        }
        for (i, sample) in out.iter_mut().enumerate() {
            // A turbulent, unpitched excitation for this short release.
            self.state = self
                .state
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            let x = self.state as i32 as f32 * (1.732_050_8 / 2_147_483_648.);
            // Two band-pass sections centred near 1.3 and 3.3 kHz.
            // Dampen the upper part of the back release.
            let back = self.filters[0].apply(x, 1.53, 0.76, 0.3464);
            self.smoothing += 0.57 * (back - self.smoothing);
            let bands = [self.smoothing, self.filters[1].apply(x, 0.43, 0.49, 0.505)];
            let mix = (i + 1) as f32 / SAMPLES as f32;
            for ((input, from), to) in bands.into_iter().zip(self.gains).zip(target) {
                *sample += input * (from * (1. - mix) + to * mix);
            }
        }
        self.gains = target;
        if target == [0.; 2] {
            self.filters = Default::default();
            self.smoothing = 0.;
        }
    }
}
