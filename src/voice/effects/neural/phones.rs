//! Streaming time-delay network for speech sounds. Cache the hidden
//! activations so that each 10 ms step only needs one pass per layer.
//! The receptive field spans 33 frames, including three future frames.
use super::{Features, BANDS};
use std::sync::OnceLock;

pub(super) const PHONES: usize = 43;
const CHANNELS: usize = BANDS + 2;
const FIRST: usize = 80;
const HIDDEN: usize = 96;
const FLOATS: usize = (PHONES + 2) * CHANNELS
    + (5 * CHANNELS + 1) * FIRST
    + (3 * FIRST + 1) * HIDDEN
    + 2 * (3 * HIDDEN + 1) * HIDDEN
    + (HIDDEN + 1) * PHONES;
const WEIGHTS: &[u8; 4 + 4 * FLOATS] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/speech/english-phones.bin"
));

pub(super) struct Model {
    mean: Features,
    inverse: Features,
    pub(super) center: [Features; PHONES],
    layers: Box<[f32]>,
}

pub(super) fn model() -> &'static Model {
    static MODEL: OnceLock<Model> = OnceLock::new();
    MODEL.get_or_init(|| {
        assert_eq!(&WEIGHTS[..4], b"HVP2");
        let mut values = WEIGHTS[4..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b));
        let mut vector = || std::array::from_fn(|_| values.next().unwrap());
        Model {
            mean: vector(),
            inverse: vector(),
            center: std::array::from_fn(|_| vector()),
            layers: values.collect(),
        }
    })
}

fn dense<const N: usize, const M: usize>(
    input: &[f32; N],
    layers: &mut &[f32],
    relu: bool,
) -> [f32; M] {
    let (weights, rest) = layers.split_at(N * M);
    let (bias, rest) = rest.split_at(M);
    *layers = rest;
    std::array::from_fn(|i| {
        let mut total = [0.; 4];
        let row = &weights[i * N..(i + 1) * N];
        for (x, w) in input.as_chunks::<4>().0.iter().zip(row.as_chunks::<4>().0) {
            for j in 0..4 {
                total[j] += x[j] * w[j];
            }
        }
        let v = total.into_iter().sum::<f32>() + bias[i];
        if relu {
            v.max(0.)
        } else {
            v
        }
    })
}

const _: () =
    assert!(CHANNELS.is_multiple_of(4) && FIRST.is_multiple_of(4) && HIDDEN.is_multiple_of(4));

struct Window<const L: usize, const C: usize> {
    rows: [[f32; C]; L],
    started: bool,
}

impl<const L: usize, const C: usize> Default for Window<L, C> {
    fn default() -> Self {
        Self {
            rows: [[0.; C]; L],
            started: false,
        }
    }
}

impl<const L: usize, const C: usize> Window<L, C> {
    fn push<const N: usize>(&mut self, frame: [f32; C], stride: usize) -> [f32; N] {
        if self.started {
            self.rows.copy_within(1.., 0);
            self.rows[L - 1] = frame;
        } else {
            // Repeat the initial frame to match left padding during training.
            self.rows.fill(frame);
            self.started = true;
        }
        let mut stacked = [0.; N];
        debug_assert_eq!(N, L.div_ceil(stride) * C);
        for (dst, src) in stacked
            .as_chunks_mut::<C>()
            .0
            .iter_mut()
            .zip(self.rows.iter().step_by(stride))
        {
            *dst = *src;
        }
        stacked
    }
}

#[derive(Default)]
pub(super) struct Classifier {
    raw: Window<5, CHANNELS>,
    first: Window<5, FIRST>,
    second: Window<9, HIDDEN>,
    third: Window<17, HIDDEN>,
}

impl Classifier {
    pub(super) fn predict(&mut self, m: &Model, frame: Features) -> [f32; PHONES] {
        let normalised =
            std::array::from_fn(|i| ((frame[i] - m.mean[i]) * m.inverse[i]).clamp(-5., 5.));
        let mut weights = &m.layers[..];
        let a = dense(
            &self.raw.push::<{ 5 * CHANNELS }>(normalised, 1),
            &mut weights,
            true,
        );
        let b = dense(&self.first.push::<{ 3 * FIRST }>(a, 2), &mut weights, true);
        let c = dense(
            &self.second.push::<{ 3 * HIDDEN }>(b, 4),
            &mut weights,
            true,
        );
        let d: [f32; HIDDEN] = dense(&self.third.push::<{ 3 * HIDDEN }>(c, 8), &mut weights, true);
        let logits: [f32; PHONES] = dense(&d, &mut weights, false);
        debug_assert!(weights.is_empty());
        let max = logits.into_iter().fold(f32::NEG_INFINITY, f32::max);
        let scores = logits.map(|v| (v - max).exp());
        let total = scores.iter().sum::<f32>();
        scores.map(|v| v / total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifier_stays_finite() {
        let m = model();
        assert!(m.layers.iter().all(|x| x.is_finite()));
        let mut net = Classifier::default();
        for &f in &m.center {
            let prediction = net.predict(m, f);
            assert!(prediction.iter().all(|x| (0.0..=1.).contains(x)));
            assert!((prediction.iter().sum::<f32>() - 1.).abs() < 0.0001);
        }
    }

    #[test]
    fn exported_model_matches_training_inference() {
        // Reference probabilities from temporal.infer, including the
        // three-frame output delay. Check temporal taps and left padding.
        let m = model();
        let mut net = Classifier::default();
        let mut scores = [0.; PHONES];
        for i in 0..50 {
            scores = net.predict(m, m.center[i * 2 % PHONES]);
        }
        assert!((scores[4] - 0.257161).abs() < 0.0001);
        assert!((scores[33] - 0.243908).abs() < 0.0001);
        let held = Classifier::default().predict(m, m.center[42]);
        assert!((held[42] - 0.992693).abs() < 0.0001);
    }
}
