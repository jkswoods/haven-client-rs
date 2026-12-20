//! Speech-to-speech presets. PitchDNN analyses the input at 100 Hz, then
//! FARGAN synthesises a new waveform from the remapped speech features.
//! The input waveform is never mixed into the result.
mod phones;
mod pronunciation;
mod release;
mod resample;
mod vocoder;
use super::{Block, Preset};
use resample::{Filter, HOP};
use std::{f32::consts::PI, sync::OnceLock};
use vocoder::{Features, Vocoder, BANDS};

struct Voice {
    centre_hz: f32,
    contour: f32,
    length: f32,
    colour: f32,
    trim_db: f32,
    rising: bool,
}

impl Voice {
    fn new(preset: Preset) -> Self {
        // Pitch, variation around a moving reference, vocal tract length
        // and spectral tilt vary independently, including on unvoiced sounds.
        // Fixed trims compensate for the level change when the formants
        // move. Unlike automatic gain they don't amplify a quiet pause.
        let (centre_hz, contour, length, colour, trim_db) = match preset {
            Preset::Ember => (108., 0.86, 1.10, -0.12, -0.6),
            Preset::Iris => (218., 1.10, 0.88, 0.14, 2.3),
            Preset::Titan => (78., 0.46, 1.24, -0.30, -2.2),
            Preset::Pixie => (292., 1.28, 0.77, 0.27, 4.2),
            Preset::NeuralScouser => (155., 1.14, 0.935, 0.22, 1.8),
            _ => unreachable!(),
        };
        Self {
            centre_hz,
            contour,
            length,
            colour,
            trim_db,
            rising: preset == Preset::NeuralScouser,
        }
    }
}

/// Track the voiced part of a syllable in 10 ms hops. Start below the
/// speaker's reference and lift as the vowel trails off. An online effect
/// can't know sentence boundaries, so this is a stylistic approximation of
/// a low rise, with no word recognition, transcript, or extra lookahead.
#[derive(Default)]
struct Lilt {
    voiced: u8,
    gap: u8,
    peak: f32,
}

impl Lilt {
    fn observe(&mut self, energy: f32, confidence: f32) -> f32 {
        if energy <= -4.5 || confidence < 0.38 {
            self.gap = self.gap.saturating_add(1);
            if self.gap >= 4 {
                self.voiced = 0;
            }
            return 0.;
        }
        self.gap = 0;
        self.peak = if self.voiced == 0 {
            energy
        } else {
            (self.peak - 0.08).max(energy)
        };
        self.voiced = self.voiced.saturating_add(1);
        let progress = ((f32::from(self.voiced) - 5.) / 15.).clamp(0., 1.);
        let release = ((self.peak - energy - 0.45) / 2.4).clamp(0., 1.);
        let t = (progress + 0.58 * release).min(1.);
        -0.13 + 0.33 * t * t * (3. - 2. * t)
    }
}

const HZ: [f32; BANDS] = [
    0., 200., 400., 600., 800., 1000., 1200., 1400., 1600., 2000., 2400., 2800., 3200., 4000.,
    4800., 5600., 6800., 8000.,
];

fn basis() -> &'static [[f32; BANDS]; BANDS] {
    static TABLE: OnceLock<[[f32; BANDS]; BANDS]> = OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                let n = BANDS as f32;
                if j == 0 {
                    n.sqrt().recip()
                } else {
                    (2. / n).sqrt() * (PI * (i as f32 + 0.5) * j as f32 / n).cos()
                }
            })
        })
    })
}

// Work in log band energies, not pitch-shifted samples. Move the peaks of
// the vocal tract independently of the glottal pitch. Ease the warp back
// to unity at high frequencies to preserve the timing and clarity of S/T.
fn envelope(f: &mut Features, length: f32, colour: f32, shape: pronunciation::Shape) {
    let dct = basis();
    let energy: [f32; BANDS] =
        std::array::from_fn(|i| dct[i].iter().zip(f.iter()).map(|(x, y)| x * y).sum());
    let mean = f[0] * dct[0][0];
    let mut cepstrum = [0.; BANDS];
    for (i, hz) in HZ.into_iter().enumerate() {
        let taper = (1. - (hz - 3000.).max(0.) / 5000.).max(0.);
        let target = hz * (1. + (length - 1.) * taper + shape.offset(hz));
        let b = HZ.partition_point(|v| *v < target).clamp(1, BANDS - 1);
        let mix = (target - HZ[b - 1]) / (HZ[b] - HZ[b - 1]);
        let warped = energy[b - 1]
            + mix * (energy[b] - energy[b - 1])
            + colour * ((hz - 1500.) / 1650.).tanh();
        let shaped = warped + shape.frication(i, warped - mean) + shape.resonance(hz);
        for (x, w) in cepstrum.iter_mut().zip(dct[i]) {
            *x += w * shaped;
        }
    }
    // Keep the input log energy. LPCNet centres coefficient 0 by a fixed
    // offset, which does not affect any of the other basis components.
    f[1..BANDS].copy_from_slice(&cepstrum[1..]);
}

#[derive(Default)]
pub(super) struct Speech {
    model: Vocoder,
    filter: Filter,
    reference: Option<f32>,
    change: Option<f32>,
    quiet: u8,
    lilt: Lilt,
    accent: Option<pronunciation::Accent>,
    release: release::Release,
}

impl Speech {
    pub(super) fn new(pronunciation: bool) -> Self {
        Self {
            accent: pronunciation.then(pronunciation::Accent::default),
            ..Self::default()
        }
    }

    pub(super) fn pronunciation(&self) -> bool {
        self.accent.is_some()
    }

    fn shape(&mut self, f: &mut Features, target: &Voice, amount: f32) {
        let pitch = f[BANDS].clamp(-1.49, 1.49);
        let certainty = ((f[BANDS + 1] + 0.32) * 2.).clamp(0., 1.);
        if f[0] > -4. && certainty > 0.48 {
            let reference = self.reference.get_or_insert(pitch);
            *reference += (pitch - *reference).clamp(-0.32, 0.32) * 0.024 * certainty;
        }
        let centre = self.reference.unwrap_or(pitch);
        let desired = (target.centre_hz / 62.5).log2() - 1.5;
        let mut shift = desired - centre;
        let mut contour = target.contour;
        if let Some(accent) = &self.accent {
            shift = 0.10 * shift + accent.pitch();
            contour = 0.76;
        } else if target.rising {
            shift = 0.28 * shift + self.lilt.observe(f[0], certainty);
        }
        let delta = (shift + (pitch - centre) * (contour - 1.)).clamp(-1.1, 1.1);
        let change = self.change.get_or_insert(delta * amount);
        *change += (delta * amount - *change)
            * if self.reference.is_none() {
                0.7
            } else if self.accent.is_some() {
                0.49
            } else {
                0.23
            };
        f[BANDS] = (pitch + *change).clamp(-1.47, 1.47);
        let warp = amount * (0.45 + 0.55 * certainty);
        let shape = self
            .accent
            .as_ref()
            .map(|accent| accent.shape)
            .unwrap_or_default();
        // Preserve the speaker's timbre where the accent already shapes
        // individual sounds. A full second warp makes sibilants harsh.
        let global_warp = if self.accent.is_some() { 0.16 } else { 1. };
        envelope(
            f,
            1. + (target.length - 1.) * warp * global_warp,
            target.colour * amount * global_warp,
            shape,
        );
    }

    pub(super) fn apply(&mut self, block: &mut Block, preset: Preset, amount: f32) {
        let target = Voice::new(preset);
        // Individual sound changes need less make-up gain than the
        // full-length vocal tract shift on the plain neural voice.
        let trim_db = if self.pronunciation() {
            0.4
        } else {
            target.trim_db
        };
        let gain = 10_f32.powf(trim_db * amount / 20.);
        for hop in block.as_chunks_mut::<HOP>().0 {
            let mic = self.filter.down(hop);
            if mic.iter().all(|v| v.unsigned_abs() <= 1) {
                if self.quiet == 0
                    && self.reference.is_none()
                    && self.change.is_none()
                    && self
                        .accent
                        .as_ref()
                        .is_none_or(pronunciation::Accent::empty)
                {
                    hop.fill(0.);
                    continue;
                }
                self.quiet = self.quiet.saturating_add(1);
            } else {
                self.quiet = 0;
            }
            let mut features = self.model.analyse(&mic);
            if let Some(accent) = &mut self.accent {
                let Some(adjusted) = accent.push(features, amount) else {
                    hop.fill(0.);
                    continue;
                };
                features = adjusted;
            }
            self.shape(&mut features, &target, amount);
            let mut out = self.model.render(features);
            if let Some(accent) = &self.accent {
                self.release.apply(accent.shape, &mut out);
            }
            let silence = if self.pronunciation() {
                5 + pronunciation::DELAY
            } else {
                5
            };
            for v in &mut out {
                if !v.is_finite() || self.quiet >= silence {
                    *v = 0.;
                } else {
                    *v *= gain;
                }
            }
            self.filter.up(&out, hop);
        }
    }
}
