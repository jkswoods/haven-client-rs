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
// Expire both the vowel context and its measured level after 160 ms.
pub(super) const VOWEL_HOLD: u8 = 16;

// ARPAbet indices in tools/pronunciation/prepare.py. The last class is
// the non-rhotic British NURSE vowel, learned separately from /ɝ/.
const SILENCE: usize = 0;
const PALM: usize = 1;
const TRAP: usize = 2;
const STRUT: usize = 3;
const SCHWA: usize = 4;
const PRICE: usize = 7;
const D: usize = 10;
const DH: usize = 11;
const DRESS: usize = 12;
const RHOTIC_NURSE: usize = 13;
const RHOTIC_SCHWA: usize = 14;
const FACE: usize = 15;
const KIT: usize = 19;
const FLEECE: usize = 20;
const K: usize = 22;
const L: usize = 23;
const GOAT: usize = 27;
const R: usize = 30;
const T: usize = 33;
const FOOT: usize = 35;
const GOOSE: usize = 36;
const NURSE: usize = 42;

const VOWELS: [usize; 18] = [
    PALM,
    TRAP,
    STRUT,
    SCHWA,
    5,
    6,
    PRICE,
    DRESS,
    RHOTIC_NURSE,
    RHOTIC_SCHWA,
    FACE,
    KIT,
    FLEECE,
    GOAT,
    28,
    FOOT,
    GOOSE,
    NURSE,
];

#[derive(Default)]
pub(super) struct Accent {
    net: Box<Classifier>,
    history: [Features; FRAMES],
    filled: u8,
    stops: Stops,
    tap: u8,
    dental_stop: u8,
    nurse_evidence: f32,
    rise: Rise,
    smooth: [f32; 9],
    previous_vowel: Option<Features>,
    pub(super) shape: Shape,
}

// Track a potential stressed vowel. The model predicts sounds, not word
// stress, so use the non-reduced vowels as a cue. Start low and approach
// the peak faster if the existing lookahead shows a falling energy level.
#[derive(Default)]
struct Rise {
    length: u8,
    gap: u8,
    focus: f32,
    progress: f32,
    pitch: f32,
}

impl Rise {
    fn observe(&mut self, stressed: f32, current: f32, tail: f32) {
        if stressed < 0.39 || current < -3.5 {
            self.gap = self.gap.saturating_add(1);
            if self.gap >= 3 {
                self.length = 0;
                self.progress = 0.;
                self.focus = 0.;
                self.pitch *= 0.68;
            }
            return;
        }
        self.gap = 0;
        self.length = self.length.saturating_add(1);
        self.focus = self.focus.max(stressed);
        let elapsed = f32::from(self.length);
        let time = ((elapsed - 1.) / 11.).clamp(0., 1.);
        let approaching_end = ((current - tail) / 3.5).clamp(0., 1.);
        let approach = approaching_end * ((elapsed - 1.) / 5.).clamp(0., 1.);
        self.progress = self.progress.max(time + (1. - time) * approach);
        let t = self.progress;
        self.pitch = self.focus * (-0.19 + 0.47 * t * t * (3. - 2. * t));
    }
}

struct Vowel {
    mass: f32,
    stressed: f32,
    periodic: f32,
    voicing: f32,
}

impl Vowel {
    fn new(f: &Features, p: &[f32; PHONES]) -> Self {
        let mass: f32 = VOWELS.iter().map(|&i| p[i]).sum();
        let periodic = ((f[BANDS + 1] + 0.30) * 3.5).clamp(0., 1.);
        // A quiet or creaky vowel can have little periodicity. Keep a
        // confident vowel even when the pitch tracker loses the last cycles.
        let voicing = if f[0] > -3.5 {
            periodic.max(((mass - 0.5) * 2.).clamp(0., 1.))
        } else {
            0.
        };
        Self {
            mass,
            stressed: mass - p[SCHWA] - p[RHOTIC_SCHWA],
            periodic,
            voicing,
        }
    }

    fn present(&self) -> bool {
        self.mass > 0.58 && self.voicing > 0.32
    }
}

#[derive(Default)]
struct Stops {
    remaining: u8,
    energy: f32,
    prominence: f32,
    high_front: f32,
    confidence: [f32; 2],
}

impl Stops {
    // Track the vowel that preceded a potential /t/ or /k/. A brief
    // uncertainty is fine. A new syllable starts fresh.
    fn observe(&mut self, vowel: &Vowel, f: &Features, p: &[f32; PHONES], burst: f32) -> f32 {
        if vowel.present() {
            self.confidence = [0.; 2];
            if self.remaining < VOWEL_HOLD - 2 {
                self.high_front = 0.;
                self.prominence = 0.;
            }
            self.prominence = (0.82 * self.prominence + 0.27 * vowel.stressed).min(1.);
            let front = p[FLEECE] + p[PRICE] + p[FACE];
            self.high_front = (0.84 * self.high_front + 0.24 * front).min(1.);
            self.energy = if self.remaining == 0 {
                f[0]
            } else {
                f[0].max(self.energy - 0.18)
            };
            self.remaining = VOWEL_HOLD;
            return p[K];
        }
        // Closures can be labelled as silence right up to a final /k/.
        // Reconsider the non-silence hypotheses only with evidence of
        // both a preceding vowel and a distinct upcoming burst.
        let k = if self.remaining > 0
            && p[SILENCE] > 0.45
            && p[K] >= 0.08
            && burst > -2.
            && burst - f[0] > 4.
        {
            p[K] / (1. - p[SILENCE]).max(0.20)
        } else {
            p[K]
        };
        for (value, score) in self.confidence.iter_mut().zip([p[T], k]) {
            *value = (*value * 0.87 + score).min(3.);
        }
        self.remaining = self.remaining.saturating_sub(1);
        k
    }

    fn soften(&self, f: &mut Features, shape: &mut Shape, t: f32, k: f32, burst: f32, amount: f32) {
        // No isolated click, tentative one-frame label, or quiet gap
        // should create an audible consonant.
        if self.remaining == 0 || f[0] <= -10. || burst <= -3.5 || amount <= 0. {
            return;
        }
        let t = t * ((self.confidence[0] - 1.45) * 1.1).clamp(0., 1.) * (0.51 + 0.03 * shape.broad);
        let k = k * ((self.confidence[1] - 1.05) * 1.1).clamp(0., 1.) * self.prominence;
        let total = t + k;
        let soften = amount * total.min(1.);
        let blend = soften / total.max(0.001);
        shape.dorsal = blend * k * 0.82;
        shape.alveolar = blend * t * 0.40;
        shape.palatal = self.high_front;
        // Fill part of the closure, relative to both the previous vowel
        // and the release. Never lift a long silence up to speech level.
        let level = (self.energy - 0.3).min(burst + 4.5);
        f[0] += soften * (level - f[0]).clamp(0., 8.5);
        f[BANDS + 1] += soften * (-0.42 - f[BANDS + 1]);
    }
}

/// Adjust the resonances of a sound inside the existing spectral transform.
/// Each factor fades in and out across frames to avoid a jump at boundaries.
#[derive(Default, Clone, Copy)]
pub(super) struct Shape {
    broad: f32,
    front: f32,
    rounded: f32,
    open: f32,
    glide: f32,
    voice: f32,
    alveolar: f32,
    dorsal: f32,
    palatal: f32,
    pub(super) vowel: bool,
}

fn peak(hz: f32, centre: f32, span: f32) -> f32 {
    (1. - ((hz - centre) / span).abs()).max(0.)
}

impl Shape {
    pub(super) fn turbulence(self) -> [f32; 2] {
        let air = self.dorsal * 0.92;
        [air * (1. - self.palatal) * 0.46, air * self.palatal * 0.19]
    }

    pub(super) fn offset(self, hz: f32) -> f32 {
        // The output band reads a lower input frequency to move a
        // resonance up. Move F2 up for NURSE, or F1 down for STRUT.
        let mouth = self.open * (0.18 * peak(hz, 800., 600.) + 0.14 * peak(hz, 1550., 1100.));
        let raise = self.rounded * (0.32 * peak(hz, 600., 650.) + 0.095 * peak(hz, 1400., 950.))
            + self.front * 0.075 * peak(hz, 600., 425.);
        let advance =
            self.front * 0.15 * peak(hz, 2050., 1400.) + self.glide * 0.18 * peak(hz, 1600., 1250.);
        (raise - advance - mouth).clamp(-0.24, 0.32)
    }

    pub(super) fn resonance(self, hz: f32) -> f32 {
        self.voice
            * (1. + 0.22 * self.broad)
            * (0.16 * peak(hz, 2650., 1200.) - 0.13 * peak(hz, 1040., 615.))
            + self.front * (0.26 * peak(hz, 2060., 610.) - 0.22 * peak(hz, 1320., 430.))
    }

    pub(super) fn frication(self, band: usize, original: f32) -> f32 {
        // Relative log energies on the vocoder's 18 bands. A released /t/
        // concentrates higher than /k/. The latter moves forward after a
        // long front vowel (week) or a close-front offglide (like, take).
        const T_RELEASE: [f32; BANDS] = [
            -1.2, -1., -1.1, -1.2, -1.3, -1.3, -1.2, -1., -0.8, -0.5, -0.1, 0.4, 1., 1.6, 2., 2.,
            1.8, 1.2,
        ];
        const BACK: [f32; BANDS] = [
            -1.2, -1., -0.9, -0.8, -0.55, -0.2, 0.15, 0.65, 1.05, 1.5, 1.2, 0.85, 0.55, 0.35, 0.05,
            -0.15, -0.55, -1.,
        ];
        const FRONT: [f32; BANDS] = [
            -1.2, -1., -1., -1., -1., -0.9, -0.8, -0.55, -0.3, 0.35, 0.8, 1.05, 1.35, 1.4, 1.2,
            0.85, 0.5, 0.05,
        ];
        let k = BACK[band] + self.palatal * (FRONT[band] - BACK[band]);
        self.dorsal * (k - original) + self.alveolar * (T_RELEASE[band] - original)
    }
}

impl Accent {
    pub(super) fn pitch(&self) -> f32 {
        self.rise.pitch * (1. + 0.22 * self.shape.broad)
    }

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
        // Keep fine control over everyday speech, with a smooth transition
        // to a broader delivery above the 90% default.
        let top = ((strength - 0.90) * 10.).clamp(0., 1.);
        let broad = top * top * (3. - 2. * top);
        let vowel = Vowel::new(&f, &p);
        let tail = self.history[FRAMES - 1][0];
        self.rise.observe(vowel.stressed, f[0], tail);
        let burst = self
            .history
            .iter()
            .filter(|h| h[BANDS + 1] < -0.02)
            .map(|h| h[0])
            .fold(-12., f32::max);
        let k_score = self.stops.observe(&vowel, &f, &p, burst);
        self.trailing_r(&mut f, &vowel, p[R], strength, tail);
        self.track(&p, k_score, vowel.voicing);
        let weight = vowel.voicing * strength * vowel.mass.clamp(0., 1.);
        self.shift_vowels(model, &mut f, weight);
        self.articulate(model, &mut f, &p, strength, broad, tail);

        let [er, nurse, strut, t, k, _, goat, open, goose] = self.smooth;
        self.shape = Shape {
            broad,
            front: weight * (er + nurse).min(1.) * (1. + 0.03 * broad),
            rounded: (0.56 + 0.04 * broad) * weight * strut,
            open: (0.06 + 0.03 * broad) * weight * open,
            glide: (0.08 + 0.03 * broad) * weight * (goat + goose).min(1.)
                + strength * vowel.periodic * p[L] * 0.78,
            voice: weight,
            vowel: vowel.present(),
            ..Default::default()
        };
        if vowel.voicing > 0.8 && vowel.mass > 0.7 {
            self.previous_vowel = Some(f);
        }
        let unvoiced = (1. - vowel.voicing) * (1. - vowel.mass).clamp(0., 1.);
        // A confirmed /k/ can be followed immediately by /s/ in “books”.
        // Require evidence on this frame too, so the smoothed release
        // cannot obscure the next consonant.
        let confidence = ((p[T] + k_score - 0.15) / 0.48).clamp(0., 1.);
        self.stops.soften(
            &mut f,
            &mut self.shape,
            t,
            k,
            burst,
            strength * unvoiced * confidence,
        );
        f
    }

    fn trailing_r(&mut self, f: &mut Features, vowel: &Vowel, r: f32, strength: f32, tail: f32) {
        // Carry the vowel's resonance into a trailing /r/. A rising next
        // syllable or an /r/ with no preceding vowel keeps its own sound.
        if self.stops.remaining == 0 || vowel.voicing < 0.2 || r + vowel.mass < 0.45 {
            self.previous_vowel = None;
        }
        if let Some(previous) = self.previous_vowel {
            let blend = strength
                * vowel.voicing
                * ((r - 0.2) * 1.8).clamp(0., 0.78)
                * (1. - (tail - f[0]) * 0.38).clamp(0., 1.);
            for i in 1..BANDS {
                f[i] += blend * (previous[i] - f[i]);
            }
        }
    }

    fn track(&mut self, p: &[f32; PHONES], k_score: f32, voicing: f32) {
        // British NURSE can briefly sound like DRESS or KIT to the
        // classifier. Retain evidence within the nucleus without changing
        // an isolated DRESS vowel or carrying the shift to another word.
        let near = p[NURSE] + p[DRESS] + p[KIT];
        self.nurse_evidence = if near > 0.25 && voicing > 0.25 {
            (self.nurse_evidence * 0.90).max((p[NURSE] * 1.65).min(1.))
        } else {
            0.
        };
        let nurse = p[NURSE] + (p[DRESS] + p[KIT]) * self.nurse_evidence;
        let cues = [
            p[RHOTIC_NURSE],
            nurse,
            p[STRUT],
            p[T],
            k_score,
            p[RHOTIC_SCHWA],
            p[GOAT],
            p[PALM] + 0.5 * p[TRAP],
            p[GOOSE],
        ];
        for (weight, score) in self.smooth.iter_mut().zip(cues) {
            let confidence = ((score - 0.11) * 2.05).clamp(0., 1.);
            *weight += (confidence - *weight) * if confidence > *weight { 0.69 } else { 0.32 };
        }
    }

    fn shift_vowels(&self, model: &Model, f: &mut Features, weight: f32) {
        let [er, nurse, strut, _, _, unstressed_r, ..] = self.smooth;
        if weight == 0. {
            return;
        }
        // Combine the learnt contrasts. Keep overall energy and pitch
        // separate, and apply the same bound even for ambiguous vowels.
        for (i, value) in f.iter_mut().enumerate().take(BANDS).skip(1) {
            let delta = |src: usize, dst: usize| model.center[dst][i] - model.center[src][i];
            let adjust = 0.9 * er * delta(RHOTIC_NURSE, DRESS)
                + nurse * (0.72 * delta(NURSE, DRESS) + 0.23 * delta(NURSE, KIT))
                + 0.82 * strut * delta(STRUT, FOOT)
                + 0.75 * unstressed_r * delta(RHOTIC_SCHWA, SCHWA);
            *value += (weight * adjust).clamp(-2.8, 2.8);
        }
    }

    fn articulate(
        &mut self,
        model: &Model,
        f: &mut Features,
        p: &[f32; PHONES],
        strength: f32,
        broad: f32,
        tail: f32,
    ) {
        // A short closure and release for voiced th, as at the start
        // of “then”. Avoid restarting it on each frame of a long sound.
        self.dental_stop = if p[DH] > 0.43 {
            self.dental_stop.saturating_add(1)
        } else {
            0
        };
        let dental = if self.dental_stop > 0 && self.dental_stop <= 4 {
            strength * p[DH] * (1. + 0.14 * broad)
        } else {
            0.
        };
        if dental > 0. {
            for (i, x) in f.iter_mut().enumerate().take(BANDS).skip(1) {
                *x += dental * 0.72 * (model.center[D][i] - model.center[DH][i]);
            }
            f[0] += dental * if self.dental_stop <= 2 { -3.65 } else { 0.85 };
        }
        // A single brief interruption suggests a tap before a vowel.
        self.tap = if p[R] > 0.47 {
            self.tap.saturating_add(1)
        } else {
            0
        };
        if self.tap == 3 && tail >= f[0] - 0.5 {
            f[0] -= strength * (6. + 2. * broad);
        }
    }
}

#[cfg(test)]
mod tests;
