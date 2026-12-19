//! Speaker-trained keyword spotting. Every 20 ms we keep just the shape of
//! the speech spectrum. No dictionary, language model, transcript or PCM
//! recording is needed to compare new speech with the local examples.
use crate::voice::audio::{Block, FRAME, RATE};
use realfft::{num_complex::Complex32, RealFftPlanner, RealToComplex};
use serde::{Deserialize, Serialize};
use std::{f32::consts::PI, sync::Arc};

const BANDS: usize = 25;
const DIM: usize = 16;
pub const PAUSE_FRAMES: u8 = 21;
const MIN: usize = 12;
const MAX: usize = 125;
// A near match may arrive just before the right one. Wait another 100 ms
// before choosing a clip so neighboring alignments compete with each other.
const DECISION_FRAMES: u8 = 6;
pub const TAKES: usize = 3;
pub const MAX_TAKES: usize = TAKES + 2;

#[derive(Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    Strict,
    #[default]
    Balanced,
    More,
}
type Feature = [i8; DIM];
const QUIET: Feature = [0; DIM];

struct Features {
    previous: [f32; DIM],
    window: Block,
    bands: Vec<(usize, f32)>,
    cosines: [[f32; BANDS]; DIM],
    fft: Arc<dyn RealToComplex<f32>>,
    scratch: Vec<Complex32>,
    spectrum: Vec<Complex32>,
}
impl Default for Features {
    fn default() -> Self {
        let fft = RealFftPlanner::new().plan_fft_forward(FRAME);
        // Triangular filters spaced on the mel scale, from 100 to 7200 Hz.
        let mel = |hz: f32| (1. + hz / 700.).ln();
        let bands = (0..)
            .map(|n| mel(n as f32 * RATE as f32 / FRAME as f32))
            .take_while(|&m| m < mel(7200.))
            .map(|m| {
                let pos = ((m - mel(100.)) / (mel(7200.) - mel(100.))).max(0.) * (BANDS + 1) as f32;
                (pos as usize, pos.fract())
            })
            .collect();
        let cosines = std::array::from_fn(|k| {
            std::array::from_fn(|n| {
                // Skip the DC coefficient so that microphone gain drops out.
                (PI * (n as f32 + 0.5) * (k + 1) as f32 / BANDS as f32).cos()
            })
        });
        Self {
            previous: [0.; DIM],
            window: std::array::from_fn(|i| 0.5 - 0.5 * (2. * PI * i as f32 / FRAME as f32).cos()),
            bands,
            cosines,
            scratch: fft.make_scratch_vec(),
            spectrum: fft.make_output_vec(),
            fft,
        }
    }
}
impl Features {
    fn frame(&mut self, pcm: &Block) -> Feature {
        let energy = pcm.iter().map(|v| v * v).sum::<f32>();
        if !energy.is_finite() || energy < 0.0015_f32.powi(2) * FRAME as f32 {
            self.previous.fill(0.);
            return QUIET;
        }
        let mut buf = [0.; FRAME];
        let mut prev = 0.;
        for ((x, &sample), w) in buf.iter_mut().zip(pcm).zip(&self.window) {
            *x = (sample - 0.96 * prev) * w;
            prev = sample;
        }
        if self
            .fft
            .process_with_scratch(&mut buf, &mut self.spectrum, &mut self.scratch)
            .is_err()
        {
            return QUIET;
        }
        let mut power = [0.; BANDS + 2];
        for (&(i, frac), bin) in self.bands.iter().zip(&self.spectrum) {
            let p = bin.norm_sqr();
            power[i] += (1. - frac) * p;
            power[i + 1] += frac * p;
        }
        let mel = &mut power[1..=BANDS];
        let floor = mel.iter().copied().fold(1e-9, f32::max) * 0.0001;
        for x in mel.iter_mut() {
            *x = (*x + floor).ln();
        }
        let mut coeffs = [0.; DIM];
        for (c, weights) in coeffs.iter_mut().zip(&self.cosines) {
            *c = mel.iter().zip(weights).map(|(x, w)| x * w).sum::<f32>();
        }
        // Smooth adjacent frames a little without losing short consonants.
        for (c, prev) in coeffs.iter_mut().zip(&mut self.previous) {
            *c = 0.2 * *prev + 0.8 * *c;
            *prev = *c;
        }
        let scale = 96. / coeffs.iter().map(|c| c * c).sum::<f32>().max(1e-6).sqrt();
        coeffs.map(|x| (x * scale).round() as i8)
    }
}

// Squared distance between unit vectors, scaled so that unrelated frames
// average around one. Keep quiet frames distinct from consonants.
fn distance(a: &Feature, b: &Feature) -> f32 {
    let mut d = 0;
    for i in 0..DIM {
        let delta = i32::from(a[i]) - i32::from(b[i]);
        d += delta * delta;
    }
    d as f32 / (2. * 96. * 96.)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Take(Vec<Feature>);
impl Take {
    pub fn learn(pcm: &[f32]) -> Result<Self, &'static str> {
        let mut features = Features::default();
        let mut frames = pcm
            .as_chunks::<FRAME>()
            .0
            .iter()
            .map(|f| features.frame(f))
            .collect::<Vec<_>>();
        let silent = "No speech detected. Check your microphone and try again.";
        let last = frames.iter().rposition(|f| *f != QUIET).ok_or(silent)?;
        let first = frames.iter().position(|f| *f != QUIET).ok_or(silent)?;
        frames.truncate(last + 1);
        frames.drain(..first);
        if frames.len() > MAX {
            return Err("Keep the phrase under 2½ seconds. Try again in a quiet room.");
        }
        let take = Self(frames);
        if !take.valid() {
            return Err("Say a distinct word or short phrase, at least a quarter second long.");
        }
        Ok(take)
    }
    fn valid(&self) -> bool {
        if !(MIN..=MAX).contains(&self.0.len()) {
            return false;
        }
        let mut voiced = self.0.iter().filter(|f| **f != QUIET);
        let Some(initial) = voiced.next() else {
            return false;
        };
        let mut count = 1;
        let mut different = 0;
        for f in voiced {
            count += 1;
            if distance(initial, f) > 0.18 {
                different += 1;
            }
        }
        count >= MIN && count * 2 >= self.0.len() && different >= 3
    }
    pub fn consistent(&self, other: &Self) -> bool {
        self.compare(other) < 0.37
    }
    fn compare(&self, other: &Self) -> f32 {
        let mut walk = Walk::new(self);
        let mut score = f32::INFINITY;
        for f in &other.0 {
            score = walk.step(f, None);
        }
        score
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum Pattern {
    // The original on-disk array is still a recording-based trigger.
    Examples([Take; TAKES]),
    Phrase(String),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Word {
    #[serde(rename = "word")]
    pattern: Pattern,
    #[serde(default)]
    pub sensitivity: Sensitivity,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    variations: Vec<Take>,
}
impl Word {
    pub fn typed(phrase: &str, sensitivity: Sensitivity) -> Result<Self, &'static str> {
        Ok(Self {
            pattern: Pattern::Phrase(super::normalize(phrase)?),
            sensitivity,
            variations: Vec::new(),
        })
    }
    pub fn phrase(&self) -> Option<&str> {
        match &self.pattern {
            Pattern::Phrase(text) => Some(text),
            Pattern::Examples(_) => None,
        }
    }
    fn examples(&self) -> &[Take] {
        match &self.pattern {
            Pattern::Examples(examples) => examples,
            Pattern::Phrase(_) => &[],
        }
    }
    pub fn trained(takes: &[Take], sensitivity: Sensitivity) -> Option<Self> {
        let (examples, variations) = takes.split_first_chunk::<TAKES>()?;
        (takes.len() <= MAX_TAKES).then(|| Self {
            pattern: Pattern::Examples(examples.clone()),
            sensitivity,
            variations: variations.to_vec(),
        })
    }
    pub fn takes(&self) -> impl Iterator<Item = &Take> {
        self.examples().iter().chain(&self.variations)
    }
    pub fn can_learn(&self, take: &Take) -> bool {
        self.variations.len() < MAX_TAKES - TAKES && self.related(take)
    }
    fn related(&self, take: &Take) -> bool {
        // An additional example must agree with the original phrase.
        // Never let a chain of corrections drift to a different word.
        take.valid() && self.examples().iter().any(|old| old.consistent(take))
    }
    pub fn valid(&self) -> bool {
        let Pattern::Examples([a, b, c]) = &self.pattern else {
            return self.variations.is_empty()
                && self
                    .phrase()
                    .is_some_and(|s| super::normalize(s).is_ok_and(|t| t == s));
        };
        self.examples().iter().all(Take::valid)
            && a.consistent(b)
            && a.consistent(c)
            && b.consistent(c)
            && self.variations.len() <= MAX_TAKES - TAKES
            && self.variations.iter().all(|take| self.related(take))
    }
    fn threshold(&self) -> f32 {
        let Pattern::Examples([a, b, c]) = &self.pattern else {
            return 0.;
        };
        let typical = (a.compare(b) + b.compare(c) + a.compare(c)) / 3.;
        // Allow some natural variation, with a ceiling on how permissive
        // three inconsistent examples can make the live recognizer.
        let balanced = (typical * 1.15 + 0.047).clamp(0.135, 0.224);
        match self.sensitivity {
            Sensitivity::Strict => balanced * 0.88,
            Sensitivity::Balanced => balanced,
            Sensitivity::More => (balanced * 1.11).min(0.248),
        }
    }
    pub fn matches(&self, take: &Take) -> bool {
        if self.phrase().is_some() {
            return false;
        }
        // Private testing follows exactly the same sliding alignment as a call.
        let mut tracker = Tracker::new(self);
        take.0
            .iter()
            .chain(&[QUIET; PAUSE_FRAMES as usize])
            .any(|frame| tracker.step(frame) <= 1.)
    }
    pub fn overlaps(&self, other: &Self) -> bool {
        match (self.phrase(), other.phrase()) {
            (Some(a), Some(b)) => {
                // A shorter phrase inside a longer one can claim the clip
                // before the rest of the words arrive. Compare whole words.
                let key = |s: &str| format!(" {} ", s.replace('\'', ""));
                let (a, b) = (key(a), key(b));
                return a.contains(&b) || b.contains(&a);
            }
            (Some(_), None) | (None, Some(_)) => return false,
            _ => {}
        }
        // Test both directions. A shorter trigger can be a prefix of a
        // longer one even when the longer one was taught first.
        let recognizes = |word: &Self, examples: &Self| {
            examples.takes().filter(|t| word.matches(t)).take(2).count() >= 2
        };
        recognizes(self, other) || recognizes(other, self)
    }
}

// Streaming subsequence dynamic time warping. An example can start anywhere
// in a sentence. Only the last row of alignment costs is kept, even if the
// caller speaks continuously for hours.
#[derive(Clone, Copy)]
struct Cost {
    cost: f32,
    onset: f32,
    span: usize,
    stretch: i8,
}
const START: Cost = Cost {
    cost: 0.,
    onset: f32::INFINITY,
    span: 0,
    stretch: 0,
};
const NONE: Cost = Cost {
    cost: f32::INFINITY,
    onset: f32::INFINITY,
    span: 0,
    stretch: 0,
};
struct Walk {
    costs: Vec<Cost>,
    reference: Vec<Feature>,
    center: [f32; DIM],
    previous_score: f32,
    context_gain: f32,
}
// Partially remove the constant coloration of the owner's mic. Use the
// same fixed reference for live speech so there is no running voice profile.
fn centered(frame: &Feature, center: &[f32; DIM]) -> Feature {
    if *frame == QUIET {
        return QUIET;
    }
    let x: [f32; DIM] = std::array::from_fn(|k| frame[k] as f32 - center[k]);
    let scale = 96. / x.iter().map(|v| v * v).sum::<f32>().max(35. * 35.).sqrt();
    x.map(|v| (v * scale).round() as i8)
}

impl Walk {
    fn new(take: &Take) -> Self {
        let mut center = [0.; DIM];
        let mut n = 0;
        for frame in take.0.iter().filter(|f| **f != QUIET) {
            for (total, &x) in center.iter_mut().zip(frame) {
                *total += x as f32;
            }
            n += 1;
        }
        center = center.map(|v| 0.72 * v / n.max(1) as f32);
        let reference = take.0.iter().map(|f| centered(f, &center)).collect();
        let mut costs = vec![NONE; take.0.len() + 1];
        costs[0] = START;
        Self {
            costs,
            reference,
            center,
            previous_score: f32::INFINITY,
            context_gain: 1.,
        }
    }
    fn step(&mut self, input: &Feature, spoken: Option<usize>) -> f32 {
        let sliding = spoken.is_some();
        let input = centered(input, &self.center);
        let mut diagonal = self.costs[0];
        self.costs[0] = if sliding { START } else { NONE };
        let mut left = NONE;
        let n = self.reference.len();
        for (i, (slot, trained)) in self.costs[1..].iter_mut().zip(&self.reference).enumerate() {
            // Adjacent speech affects the edges most. Penalize larger
            // internal differences so a shared vowel can't hide a wrong word.
            // A pause should cost the same against any voiced frame,
            // even when that frame happens to be close to the mic mean.
            let d = if (input == QUIET) != (*trained == QUIET) {
                0.53
            } else {
                distance(&input, trained)
            };
            let mut d = d * (1. + 0.5 * d) * if i.min(n - i - 1) < 3 { 0.39 } else { 1. };
            // In connected speech the next word can change the last 100 ms.
            // Limit that penalty only for longer phrases with prior speech.
            // Keep the onset strict so a shared last word isn't enough.
            if self.context_gain > 1.
                && n >= 24
                && n - i <= 5
                && spoken.is_some_and(|frames| frames > i + 12)
                && input != QUIET
                && *trained != QUIET
            {
                d = d.min(0.17);
            }
            let mut best = Cost {
                cost: diagonal.cost + 2. * d,
                onset: diagonal.onset,
                span: diagonal.span + 1,
                stretch: 0,
            };
            // Limit consecutive skips. A shared prefix must not let a single vowel
            // stretch to cover the entire end of a different word.
            let stretch = d + 0.11;
            if slot.stretch < 2 && slot.cost + stretch < best.cost {
                best = Cost {
                    cost: slot.cost + stretch,
                    onset: slot.onset,
                    span: slot.span + 1,
                    stretch: slot.stretch.max(0) + 1,
                };
            }
            if left.stretch > -2 && left.cost + stretch < best.cost {
                best = Cost {
                    cost: left.cost + stretch,
                    onset: left.onset,
                    span: left.span,
                    stretch: left.stretch.min(0) - 1,
                };
            }
            if i == n / 3 {
                best.onset = best.cost / (i + 1 + best.span) as f32;
            }
            diagonal = *slot;
            *slot = best;
            left = best;
        }
        // Speech in a sentence is often faster than an isolated recording.
        // Keep the original consistency test for enrollment and old profiles.
        let (low, high) = if sliding && (n < 30 || self.context_gain > 1.) {
            (3, 5)
        } else {
            (2, 3)
        };
        if left.span * high < n * low || left.span * low > n * high {
            return f32::INFINITY;
        }
        let mut score = left.cost / (n + left.span) as f32;
        // Words run together in a sentence. Allow more variation only after
        // another 240 ms of speech and a convincing first third. A common
        // ending alone (e.g. two phrases ending in "game") cannot qualify.
        if n > 24
            && (self.context_gain < 1. || left.onset < 0.17)
            && spoken.is_some_and(|frames| frames >= left.span + 12)
        {
            score /= self.context_gain;
        }
        // Sliding a partly matched ending into silence needs stronger evidence.
        if sliding && input == QUIET {
            score + 0.03
        } else {
            score
        }
    }
}

struct Tracker {
    rows: Vec<Walk>,
    threshold: f32,
    best: f32,
    spoken: usize,
}
impl Tracker {
    fn new(word: &Word) -> Self {
        let threshold = word.threshold();
        // An inconsistent set of recordings already has a wider tolerance.
        // Avoid increasing that tolerance a second time in connected speech.
        let context_gain = (0.1755 / threshold).clamp(0.96, 1.30);
        let rows = word
            .takes()
            .map(|take| Walk {
                context_gain,
                ..Walk::new(take)
            })
            .collect();
        Self {
            rows,
            threshold,
            best: f32::INFINITY,
            spoken: 0,
        }
    }
    fn clear(&mut self) {
        self.spoken = 0;
        self.best = f32::INFINITY;
        for row in &mut self.rows {
            row.previous_score = f32::INFINITY;
            row.costs.fill(NONE);
            row.costs[0] = START;
        }
    }
    fn step(&mut self, input: &Feature) -> f32 {
        self.spoken = self.spoken.saturating_add(usize::from(*input != QUIET));
        let mut best = f32::INFINITY;
        let mut second = f32::INFINITY;
        for row in &mut self.rows {
            // The final consonant can land one 20 ms frame earlier in one
            // recording. Let two *different* examples agree across that edge.
            let score = row.step(input, Some(self.spoken));
            let cost = score.min(row.previous_score + 0.012);
            row.previous_score = score;
            second = second.min(best.max(cost));
            best = best.min(cost);
        }
        (0.58 * best + 0.42 * second) / self.threshold
    }
}

pub(super) struct Detector {
    features: Features,
    words: Vec<Tracker>,
    quiet: u8,
    pending: u8,
}
impl Detector {
    pub(super) fn new(words: Vec<Word>) -> Self {
        Self {
            features: Features::default(),
            words: words.iter().map(Tracker::new).collect(),
            quiet: 0,
            pending: 0,
        }
    }
    pub(super) fn reset(&mut self) {
        self.quiet = 0;
        self.pending = 0;
        self.features.previous.fill(0.);
        for tracker in &mut self.words {
            tracker.clear();
        }
    }
    pub(super) fn push(&mut self, frame: &Block) -> Option<usize> {
        let feature = self.features.frame(frame);
        // Training ends on a 420 ms pause. Discard partial matches at the
        // same boundary and skip alignment altogether while the gate is shut.
        if feature == QUIET {
            self.quiet = self.quiet.saturating_add(1);
            if self.quiet == PAUSE_FRAMES {
                self.reset();
                self.quiet = PAUSE_FRAMES;
            }
            if self.quiet >= PAUSE_FRAMES {
                return None;
            }
        } else {
            self.quiet = 0;
        }
        let mut best = (f32::INFINITY, 0);
        let mut next = f32::INFINITY;
        for (id, tracker) in self.words.iter_mut().enumerate() {
            let score = tracker.step(&feature);
            tracker.best = if self.pending == 0 {
                score
            } else {
                tracker.best.min(score)
            };
            let score = tracker.best;
            if score < best.0 {
                next = best.0;
                best = (score, id);
            } else {
                next = next.min(score);
            }
        }
        if best.0 > 1. {
            return None;
        }
        self.pending += 1;
        // A clear match should complete before a quick push-to-talk release.
        // Close competitors still get the full 100 ms to disambiguate.
        let clear = best.0 <= 0.68 && next > best.0 + 0.30;
        if self.pending < DECISION_FRAMES && !(clear && self.pending >= 3) {
            return None;
        }
        self.pending = 0;
        (next > best.0 + 0.12).then_some(best.1)
    }
}
