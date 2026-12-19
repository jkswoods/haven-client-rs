//! Speech colour for the character presets. These filters work on the
//! speaker's own syllables. They never synthesize words or replace speech.
use super::{Block, Delay, RATE};

// Constant-peak bandpass biquad. Compute coefficients once per block and
// carry the two state values across the 20 ms microphone boundaries.
struct Band {
    gain: f32,
    a1: f32,
    a2: f32,
}
impl Band {
    fn new(hz: f32, q: f32) -> Self {
        let (s, c) = (std::f32::consts::TAU * hz / RATE as f32).sin_cos();
        let alpha = s / (2. * q);
        let scale = (1. + alpha).recip();
        Self {
            gain: alpha * scale,
            a1: -2. * c * scale,
            a2: (1. - alpha) * scale,
        }
    }
    #[inline]
    fn sample(&self, x: f32, [z1, z2]: &mut [f32; 2]) -> f32 {
        let input = x * self.gain;
        let y = input + *z1;
        *z1 = *z2 - self.a1 * y;
        *z2 = -input - self.a2 * y;
        y
    }
}

#[derive(Default)]
pub(super) struct Timbre {
    first: [f32; 2],
    second: [f32; 2],
    low: f32,
    fast: f32,
    slow: f32,
    curve: f32,
}
impl Timbre {
    pub fn helium(&mut self, block: &mut Block) {
        for x in block {
            self.low += 0.055 * (*x - self.low);
            *x = 1.12 * (*x - 0.46 * self.low);
        }
    }

    pub fn girl(&mut self, block: &mut Block) {
        let warmth = Band::new(270., 0.85);
        let presence = Band::new(2_850., 1.);
        for x in block {
            // Reduce chest resonance, lift the upper mids and soften
            // sibilants that the upward pitch shift would exaggerate.
            let light = *x - 0.27 * warmth.sample(*x, &mut self.first)
                + 0.32 * presence.sample(*x, &mut self.second);
            self.low += 0.58 * (light - self.low);
            *x = 1.09 * self.low;
        }
    }

    pub fn shrek(&mut self, block: &mut Block) {
        let chest = Band::new(155., 0.95);
        let throat = Band::new(640., 1.65);
        for x in block {
            let round = *x
                + 0.42 * chest.sample(*x, &mut self.first)
                + 0.26 * throat.sample(*x, &mut self.second);
            // Asymmetric drive gives voiced vowels a rough edge. Remove
            // the resulting DC component before rolling off the top end.
            let driven = round * 1.38 / (1. + round.abs() * if round < 0. { 2.7 } else { 1.3 });
            self.slow += 0.004 * (driven - self.slow);
            self.low += 0.4 * (driven - self.slow - self.low);
            *x = 0.86 * self.low;
        }
    }

    pub fn scouser(&mut self, block: &mut Block, delay: &mut Delay, strength: f32) {
        let vowel = Band::new(960., 1.45);
        let edge = Band::new(2_450., 1.1);
        for x in block {
            // The difference between the short and long envelopes bends
            // the pitch up at a syllable onset and relaxes it as it ends.
            // Smooth the delay so individual glottal pulses can't retrigger it.
            self.fast += 0.0025 * (x.abs() - self.fast);
            self.slow += 0.00029 * (x.abs() - self.slow);
            let rise = (self.fast - self.slow) / (self.fast + self.slow + 0.003);
            // Bound the time derivative of the read position to keep the
            // strongest accents within about four semitones.
            self.curve += (0.001 * (rise - self.curve)).clamp(-0.0003, 0.0004);
            let value = delay.read_ms(14. - 12. * strength * self.curve);
            delay.push(*x);
            self.low += 0.042 * (value - self.low);
            let colour = 0.75 * vowel.sample(value, &mut self.first)
                + 0.49 * edge.sample(value, &mut self.second)
                - 0.54 * self.low;
            *x = value + strength * colour;
        }
    }
}
