//! English sound recognition and pronunciation changes for Neural Scouser.
//! The classifier sees one short window of LPCNet features. It has no word
//! decoder, text vocabulary, or access to the incoming audio from a call.
//! Model provenance and reproduction are in tools/pronunciation/.
use super::{
    phones::{model, Classifier, Model, PHONES},
    Features, BANDS,
};

pub(super) const DELAY: u8 = 3;
const FRAMES: usize = 1 + DELAY as usize;

// ARPAbet indices in tools/pronunciation/prepare.py. The last class is
// the non-rhotic British NURSE vowel, learned separately from /ɝ/.
const STRUT: usize = 3;
const SCHWA: usize = 4;
const DRESS: usize = 12;
const RHOTIC_NURSE: usize = 13;
const RHOTIC_SCHWA: usize = 14;
const H: usize = 18;
const K: usize = 22;
const GOAT: usize = 27;
const R: usize = 30;
const S: usize = 31;
const T: usize = 33;
const FOOT: usize = 35;
const NURSE: usize = 42;

#[derive(Default)]
pub(super) struct Accent {
    net: Box<Classifier>,
    history: [Features; FRAMES],
    filled: u8,
    vowel_hold: u8,
    vowel_energy: f32,
    smooth: [f32; 7],
    previous_vowel: Option<Features>,
    pub(super) shape: Shape,
}

/// Adjust the resonances of a sound inside the existing spectral transform.
/// Each factor fades in and out across frames to avoid a jump at boundaries.
#[derive(Default, Clone, Copy)]
pub(super) struct Shape {
    front: f32,
    rounded: f32,
    dorsal: f32,
}

impl Shape {
    pub(super) fn offset(self, hz: f32) -> f32 {
        // The output band reads a lower input frequency to move a
        // resonance up. Move F2 up for NURSE, or F1 down for STRUT.
        let peak = |centre: f32, span: f32| (1. - ((hz - centre) / span).abs()).max(0.);
        -self.front * (0.17 * peak(2000., 1550.) + 0.055 * peak(600., 450.))
            + self.rounded * (0.28 * peak(600., 650.) + 0.075 * peak(1400., 950.))
    }

    pub(super) fn frication(self, hz: f32) -> f32 {
        // Give a released /k/ the darker, more concentrated noise of a
        // dorsal fricative. Avoid lifting sibilance in the highest bands.
        self.dorsal * (0.72 * (1. - ((hz - 2000.) / 1650.).abs()).max(0.) - 0.16)
    }
}

impl Accent {
    pub(super) fn empty(&self) -> bool {
        self.filled == 0
    }

    pub(super) fn push(&mut self, input: Features, strength: f32) -> Option<Features> {
        if self.empty() {
            self.history.fill(input);
        } else {
            self.history.copy_within(1.., 0);
            self.history[FRAMES - 1] = input;
        }
        let model = model();
        let scores = self.net.predict(model, input);
        if self.filled < DELAY {
            self.filled += 1;
            return None;
        }
        Some(self.pronounce(model, self.history[0], scores, strength))
    }

    fn pronounce(
        &mut self,
        model: &Model,
        mut f: Features,
        p: [f32; PHONES],
        strength: f32,
    ) -> Features {
        let vowels: f32 = [
            1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 19, 20, 27, 28, 35, 36, 42,
        ]
        .iter()
        .map(|&i| p[i])
        .sum();
        if vowels > 0.58 && f[BANDS + 1] > -0.20 && f[0] > -3.5 {
            self.vowel_energy = if self.vowel_hold == 0 {
                f[0]
            } else {
                f[0].max(self.vowel_energy - 0.25)
            };
            self.vowel_hold = 13;
        } else {
            self.vowel_hold = self.vowel_hold.saturating_sub(1);
        }
        // A vowel must precede a softened stop. Look ahead through its
        // closure for an actual release. A pause must stay a pause.
        let voiced = ((f[BANDS + 1] + 0.30) * 3.5).clamp(0., 1.);
        let follows_vowel = self.vowel_hold > 0
            && f[0] > -9.
            && self
                .history
                .iter()
                .any(|h| h[0] > -3.5 && h[BANDS + 1] < -0.02);
        let release = if follows_vowel { 1. - voiced } else { 0. };
        let vowel = if f[0] > -3.5 { voiced } else { 0. };
        // A consonantal /r/ immediately after a vowel often covers the
        // tail of its nucleus. Carry the preceding vowel's resonance into
        // that tail. Preserve an onset (red, try) or a rising next syllable.
        if self.vowel_hold == 0 || vowel < 0.2 || p[R] + vowels < 0.45 {
            self.previous_vowel = None;
        }
        if let Some(previous) = self.previous_vowel {
            let rise = self.history[FRAMES - 1][0] - f[0];
            let blend = strength
                * vowel
                * ((p[R] - 0.2) * 1.8).clamp(0., 0.78)
                * (1. - rise * 0.38).clamp(0., 1.);
            for i in 1..BANDS {
                f[i] += blend * (previous[i] - f[i]);
            }
        }
        let mappings = [
            (RHOTIC_NURSE, DRESS, vowel, 0.78),
            (NURSE, DRESS, vowel, 1.10),
            (STRUT, FOOT, vowel, 1.10),
            (T, S, release, 0.79),
            (K, H, release, 0.96),
            (RHOTIC_SCHWA, SCHWA, vowel, 0.75),
            (GOAT, DRESS, vowel, 0.55),
        ];
        let mut changes = [0.; BANDS];
        for (weight, (src, dst, gate, amount)) in self.smooth.iter_mut().zip(mappings) {
            let threshold = if src == GOAT { 0.46 } else { 0.22 };
            let confidence = ((p[src] - threshold) / 0.44).clamp(0., 1.);
            *weight += (confidence - *weight) * if confidence > *weight { 0.66 } else { 0.29 };
            let factor = strength * *weight * gate * amount;
            if factor < 0.005 {
                continue;
            }
            for (band, change) in changes.iter_mut().enumerate().skip(1) {
                *change += factor * (model.center[dst][band] - model.center[src][band]);
            }
        }
        for (x, adjustment) in f.iter_mut().zip(changes) {
            *x += adjustment.clamp(-2.8, 2.8);
        }
        let [er, nurse, strut, t, k, _, goat] = self.smooth;
        self.shape = Shape {
            front: strength * vowel * (er + nurse + 0.65 * goat).min(1.),
            rounded: strength * vowel * strut,
            dorsal: strength * release * k,
        };
        if vowel > 0.8 && vowels > 0.7 {
            self.previous_vowel = Some(f);
        }
        // Spread some energy into the closure instead of just colouring
        // the short burst. Bound it relative to the preceding vowel.
        let soften = strength * release * (t + k).min(1.);
        f[0] += soften * (self.vowel_energy - 5. - f[0]).clamp(0., 6.);
        f[BANDS + 1] += soften * (-0.42 - f[BANDS + 1]);
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(index: usize) -> [f32; PHONES] {
        let mut scores = [0.; PHONES];
        scores[index] = 1.;
        scores
    }

    #[test]
    fn classifier_adds_exactly_three_hops() {
        let m = model();
        let mut a = Accent::default();
        for i in 0..20 {
            let mut f = m.center[STRUT];
            f[BANDS] = i as f32 / 20.;
            let out = a.push(f, 0.);
            if i < 3 {
                assert!(out.is_none());
            } else {
                assert_eq!(out.unwrap()[BANDS], (i - 3) as f32 / 20.);
            }
        }
    }

    #[test]
    fn carry_resonance_into_a_trailing_r_but_never_an_initial_r() {
        let m = model();
        let mut a = Accent::default();
        let mut consonant = m.center[R];
        consonant[0] = 4.;
        consonant[BANDS + 1] = 0.25;
        let mut vowel = m.center[DRESS];
        vowel[0] = 6.;
        vowel[BANDS + 1] = 0.25;
        assert_eq!(a.pronounce(m, consonant, class(R), 1.), consonant);
        a.pronounce(m, vowel, class(DRESS), 1.);
        let trailing = a.pronounce(m, consonant, class(R), 1.);
        assert_ne!(trailing[1..BANDS], consonant[1..BANDS]);
        assert_eq!(trailing[BANDS..], consonant[BANDS..]);
        a.pronounce(m, m.center[0], class(0), 1.);
        assert_eq!(a.pronounce(m, consonant, class(R), 1.), consonant);
    }

    #[test]
    fn vowels_move_towards_the_target_without_changing_pitch_or_level() {
        let m = model();
        for (from, to) in [(RHOTIC_NURSE, DRESS), (NURSE, DRESS), (STRUT, FOOT)] {
            let mut a = Accent::default();
            let mut input = m.center[from];
            input[BANDS + 1] = 0.3;
            let distance = |x: Features| {
                (1..BANDS)
                    .map(|i| (x[i] - m.center[to][i]).powi(2))
                    .sum::<f32>()
            };
            let mut output = a.pronounce(m, input, class(from), 1.);
            super::super::envelope(&mut output, 1., 0., a.shape);
            assert_eq!(input[0], output[0]);
            assert_eq!(input[BANDS..], output[BANDS..]);
            assert!(distance(output) < distance(input), "{from} to {to}");
            if from == STRUT {
                assert!(a.shape.offset(600.) > 0.);
            } else {
                assert!(a.shape.offset(2000.) < 0.);
            }
        }
    }

    #[test]
    fn soften_released_stops_after_vowels_only_and_leave_pauses_quiet() {
        let m = model();
        for stop in [T, K] {
            let mut consonant = m.center[stop];
            consonant[0] = -2.;
            consonant[BANDS + 1] = -0.4;
            let mut a = Accent {
                history: [consonant; FRAMES],
                ..Default::default()
            };
            assert_eq!(a.pronounce(m, consonant, class(stop), 1.), consonant);
            let mut vowel = m.center[DRESS];
            vowel[0] = 6.;
            vowel[BANDS + 1] = 0.3;
            assert_eq!(a.pronounce(m, vowel, class(DRESS), 1.), vowel);
            let released = a.pronounce(m, consonant, class(stop), 1.);
            assert!(released[0] > consonant[0] && released[0] <= 1.);
            assert_ne!(released[1..BANDS], consonant[1..BANDS]);
            let mut pause = consonant;
            pause[0] = -8.;
            a.history.fill(pause);
            assert_eq!(a.pronounce(m, pause, class(stop), 1.), pause);
        }
    }
}
