"""Fit a short-context aligner. Shared training helpers for the streaming model."""
import math
from pathlib import Path
import time

import numpy as np

from prepare import PHONES

TAPS = np.array([-12, -8, -5, -3, -2, -1, 0, 1, 2, 3], dtype=np.int32)
SHAPE = (len(TAPS) * 20, 128, 96, len(PHONES))
BATCH = 2048
SEED = 271828


def matrix(rng, n, m):
    return rng.standard_normal((n, m), dtype=np.float32) * np.float32(math.sqrt(2 / n))


def forward(x, weights):
    w1, b1, w2, b2, w3, b3 = weights
    a = np.maximum(0, x @ w1 + b1)
    b = np.maximum(0, a @ w2 + b2)
    out = b @ w3 + b3
    out -= out.max(axis=1, keepdims=True)
    np.exp(out, out=out)
    out /= out.sum(axis=1, keepdims=True)
    return a, b, out


def gradient(x, y, weights):
    a, b, err = forward(x, weights)
    err[np.arange(len(y)), y] -= 1
    err /= len(y)
    db = (err @ weights[4].T) * (b > 0)
    da = (db @ weights[2].T) * (a > 0)
    return [x.T @ da, da.sum(axis=0), a.T @ db, db.sum(axis=0), b.T @ err, err.sum(axis=0)]


def transform(x, amount):
    # Perturb vocal tract length while preserving log energy, pitch and
    # voicing. The basis and frequency bands match the client's renderer.
    freq = np.array([0, 200, 400, 600, 800, 1000, 1200, 1400, 1600, 2000, 2400, 2800,
                     3200, 4000, 4800, 5600, 6800, 8000])
    target = freq * (1 + amount * (1 - np.maximum(0, freq - 3000) / 5000))
    k = np.searchsorted(freq, target).clip(1, len(freq) - 1)
    w = (target - freq[k-1]) / (freq[k] - freq[k-1])
    basis = np.cos(np.pi * (np.arange(18)[:, None] + 0.5) * np.arange(1, 18) / 18) / 3
    shifted = basis[k-1] * (1 - w[:, None]) + basis[k] * w[:, None]
    return x[:, 1:18] @ (shifted.T @ basis - np.eye(17)).astype(np.float32)


def features(british=False):
    """The final model also uses UK recordings labelled with the aligner."""
    with np.load("aligned.npz", allow_pickle=False) as data:
        x, y, valid, offsets = (data[k] for k in ("x", "y", "valid", "offsets"))
    first = len(x)
    if british:
        with np.load("uk-aligned.npz", allow_pickle=False) as data:
            offsets = np.concatenate([offsets, first + data["offsets"][1:]])
            valid = np.concatenate([valid, data["valid"]])
            x = np.vstack([x, data["x"]])
            y = np.concatenate([y, data["y"]])
    train = np.flatnonzero(~valid)
    mean = x[train].mean(axis=0, dtype=np.float64).astype(np.float32)
    inv = 1 / x[train].std(axis=0, dtype=np.float64).astype(np.float32)
    # Use the middle of each sound to estimate envelope differences.
    centers = train[(y[train] == y[(train - 1).clip(0)]) &
                    (y[train] == y[(train + 1).clip(max=len(y)-1)])]
    templates = np.stack([x[centers[y[centers] == i]].mean(axis=0)
                          for i in range(len(PHONES)+british)])
    assert np.isfinite(templates).all()
    return x, y, valid, offsets, first, (mean, inv, templates)


def jitter_level(blocks, rng):
    jitter = rng.standard_normal((len(blocks), 1, 18), dtype=np.float32)
    jitter *= 0.095
    jitter[:, :, 0] *= 4
    blocks[:, :, :18] += jitter


def training_data():
    x, y, valid, offsets, _, stats = features()
    train, test = (np.flatnonzero(mask).astype(np.int32) for mask in (~valid, valid))
    mean, inv, _ = stats
    inputs = ((x - mean) * inv).clip(-5, 5)
    start = np.repeat(offsets[:-1], np.diff(offsets))
    end = np.repeat(offsets[1:] - 1, np.diff(offsets))

    def batch(ids, rng=None):
        # Never let a window include a frame from a neighbouring utterance.
        pos = (ids[:, None] + TAPS).clip(start[ids, None], end[ids, None])
        blocks = inputs[pos]
        if rng is not None:
            jitter_level(blocks, rng)
        return blocks.reshape(len(ids), -1)

    return batch, y, train, test, stats


def evaluate(pred, labels):
    print("Frame accuracy", round(float((pred.argmax(axis=1) == labels).mean()), 4))
    for phone in ("ER", "ER0", "AH", "K", "T", "EH", "UH", "HH", "S", "ER-GB"):
        i = (PHONES + ["ER-GB"]).index(phone)
        target = labels == i
        if not target.any():
            continue
        selected = pred[:, i] >= 0.45
        correct = (selected & target).sum()
        print(f"{phone:>3} n={target.sum():5} precision={correct / max(1, selected.sum()):.3f} "
              f"recall={correct / target.sum():.3f}")


def save(stats, weights, path, header):
    # Matrices are stored output-major for the client's dot products.
    with open(path, "wb") as output:
        output.write(header)
        for arr in (*stats, *(v.T for v in weights)):
            if not np.isfinite(arr).all():
                raise ValueError("Refusing to export invalid parameters")
            output.write(arr.astype("<f4").tobytes())


def load(path):
    # Only the small alignment model is reloaded in the training pipeline.
    size = len(PHONES)
    count = 20 * (2 + size) + sum((n + 1) * m for n, m in zip(SHAPE, SHAPE[1:]))
    with open(path, "rb") as f:
        if Path(path).stat().st_size != 4 + count * 4 or f.read(4) != b"HVP1":
            raise ValueError("Unexpected alignment model format")
        values = [np.fromfile(f, "<f4", n) for n in (20, 20, 20 * size)]
        values[2] = values[2].reshape(size, 20)
        for n, m in zip(SHAPE, SHAPE[1:]):
            values.append(np.fromfile(f, "<f4", n*m).reshape(m, n).T)
            values.append(np.fromfile(f, "<f4", m))
        if f.read() or not all(np.isfinite(v).all() for v in values):
            raise ValueError("Invalid model parameters")
    return values


def fit(layers, batches, grad, epochs, low, span):
    """Adam with a cosine schedule and a fixed random seed."""
    rng = np.random.default_rng(SEED)
    weights = []
    for n, m in layers:
        weights.extend([matrix(rng, n, m), np.zeros(m, dtype=np.float32)])
    first, second = ([np.zeros_like(v) for v in weights] for _ in range(2))
    step = 0
    for epoch in range(epochs):
        start = time.monotonic()
        lr = low + span * (1 + math.cos(math.pi * epoch / epochs)) / 2
        for x, labels in batches(rng):
            step += 1
            scale = lr * math.sqrt(1 - 0.999 ** step) / (1 - 0.9 ** step)
            for w, m, v, g in zip(weights, first, second, grad(x, labels, weights)):
                m *= 0.9
                m += 0.1 * g
                v *= 0.999
                v += 0.001 * g * g
                w -= scale * m / (np.sqrt(v) + 1e-8)
        print(f"Epoch {epoch + 1}/{epochs} in {time.monotonic()-start:.1f}s", flush=True)
    return weights


def main():
    batch, y, train, test, stats = training_data()

    def batches(rng):
        indices = rng.permutation(train)
        for j in range(0, len(train), BATCH):
            ids = indices[j:j+BATCH]
            yield batch(ids, rng), y[ids]

    weights = fit(zip(SHAPE, SHAPE[1:]), batches, gradient, 24, 0.00014, 0.0013)
    save(stats, weights, "baseline.bin", b"HVP1")
    pred = np.concatenate([forward(batch(test[k:k+BATCH]), weights)[2]
                           for k in range(0, len(test), BATCH)])
    evaluate(pred, y[test])


if __name__ == "__main__":
    main()
