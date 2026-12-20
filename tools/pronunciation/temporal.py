"""Train the causal, 30 ms lookahead network used for Neural Scouser."""
import numpy as np

from prepare import PHONES
from train import evaluate, features, fit, jitter_level, save, transform

# (channels out, taps, dilation). Keep in sync with neural/phones.rs.
LAYERS = [(80, 5, 1), (96, 3, 2), (96, 3, 4), (96, 3, 8), (len(PHONES) + 1, 1, 1)]
CONTEXT = sum((taps-1) * dilation for _, taps, dilation in LAYERS)
DELAY = 3
LENGTH = 96
BATCH = 24


def forward(x, weights):
    """Temporal convolution across neighbouring 10 ms frames."""
    cache = []
    for i, (out, taps, stride) in enumerate(LAYERS):
        n, width, channels = x.shape
        size = width - (taps-1)*stride
        if taps > 1:
            x = np.concatenate([x[:, j*stride:j*stride+size] for j in range(taps)], axis=2)
        rows = x.reshape(n*size, taps*channels)
        f = rows @ weights[2*i]
        f += weights[2*i+1]
        if i+1 == len(LAYERS):
            f -= f.max(axis=1, keepdims=True)
            np.exp(f, out=f)
            f /= f.sum(axis=1, keepdims=True)
        else:
            np.maximum(0, f, out=f)
        cache.append((rows, f))
        x = f.reshape(n, size, out)
    return cache


def gradient(x, y, weights):
    cache = forward(x, weights)
    z = cache[-1][1]
    z[np.arange(len(z)), y] -= 1
    z /= len(z)
    grad = [None] * len(weights)
    for i in reversed(range(len(LAYERS))):
        _, taps, stride = LAYERS[i]
        rows, out = cache[i]
        if i+1 < len(LAYERS):
            z *= (out > 0)
        grad[2*i] = rows.T @ z
        grad[2*i+1] = z.sum(axis=0)
        if i == 0:
            break
        delta = z @ weights[2*i].T
        if taps == 1:
            z = delta
            continue
        # Undo the temporal stacking. Each input frame contributes to
        # multiple output frames, so their gradients must be summed.
        n = len(x)
        size = len(z) // n
        delta = delta.reshape(n, size, taps, -1)
        prev = np.zeros((n, size+(taps-1)*stride, delta.shape[-1]), np.float32)
        for j in range(taps):
            prev[:, j*stride:j*stride+size] += delta[:, :, j]
        z = prev.reshape(-1, prev.shape[-1])
    return grad


def infer(x, stats, weights):
    mean, inv, _ = stats
    inputs = np.clip((x - mean)*inv, -5, 5)
    padded = np.pad(inputs, ((CONTEXT-DELAY, DELAY), (0, 0)), mode="edge")
    return forward(padded[None], weights)[-1][1]


def main():
    x, y, valid, offsets, first, stats = features(british=True)
    mean, inv, _ = stats
    front = transform(x, -0.105) * inv[1:18]
    back = transform(x, 0.105) * inv[1:18]
    data = np.clip((x - mean) * inv, -5, 5)
    start = np.repeat(offsets[:-1], np.diff(offsets))
    end = np.repeat(offsets[1:] - 1, np.diff(offsets))
    train = np.flatnonzero(~valid)
    # Give each British frame twice the sampling weight of a LibriSpeech frame.
    train = np.concatenate([train, train[train >= first]])

    def batches(rng):
        shape = (len(train) // (BATCH * LENGTH), BATCH)
        selections = train[rng.integers(0, len(train), size=shape)]
        for ids in selections:
            # Each row contains 96 consecutive labels, plus enough past
            # and future frames to match streaming inference exactly.
            hi, lo = end[ids, None], start[ids, None]
            mid = np.clip(ids[:, None] - LENGTH//2, lo, np.maximum(lo, hi-LENGTH+1))
            pos = (mid - CONTEXT + DELAY + np.arange(LENGTH + CONTEXT)).clip(lo, hi)
            blocks = data[pos]
            # Vary vocal tract length and pitch together across a segment.
            choice = rng.uniform(-1, 1, len(ids)).astype(np.float32)
            delta = np.where((choice > 0)[:, None, None], front[pos], back[pos])
            blocks[:, :, 1:18] += delta * np.abs(choice[:, None, None])
            noise = rng.standard_normal((len(ids), 1), dtype=np.float32)
            blocks[:, :, 18] += noise * 0.10 + 0.20 * choice[:, None]
            jitter_level(blocks, rng)
            yield blocks, y[pos[:, CONTEXT-DELAY:-DELAY]].ravel()

    channels = 20
    shapes = []
    for out, taps, _ in LAYERS:
        shapes.append((taps*channels, out))
        channels = out
    weights = fit(shapes, batches, gradient, 22, 0.00012, 0.0012)
    save(stats, weights, "phones.bin", b"HVP2")
    pred = np.concatenate([infer(x[i:j], stats, weights)
                           for i, j in zip(offsets, offsets[1:]) if valid[i]])
    evaluate(pred, y[valid])


if __name__ == "__main__":
    main()
