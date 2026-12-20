# Neural Scouser pronunciation

Only maintainers rebuilding the embedded classifier need these scripts. A regular Haven build uses [the checked-in weights](../../assets/speech/english-phones.bin). The app runs the classifier only for **Scouser → Neural → Change pronunciation**. Python, the corpora and the training tools are absent from the runtime.

## What the voice effect does

The [Rust renderer](../../src/voice/effects/neural.rs) uses the local Opus feature analyser and FARGAN synthesis model. For each 10 ms step it changes the vocal tract resonances and pitch contour before synthesising a new waveform. The optional [time-delay network](../../src/voice/effects/neural/phones.rs) uses 33 frames of context. It reuses previous activations and waits for just three future frames, adding 30 ms of lookahead. It doesn't identify the speaker, decode words or keep a transcript.

The [pronunciation rules](../../src/voice/effects/neural/pronunciation.rs) approximate a selection of features described in Kevin Watson’s [Liverpool English](https://www.cambridge.org/core/journals/journal-of-the-international-phonetic-association/article/liverpool-english/992DEF3999B0F2F20952870B188A77A5). **Strength** defaults to 90%. Moving towards 100% gradually broadens the vowel changes and pitch rise. Turning pronunciation off retains the base neural voice and lilt.

- Move NURSE towards a front vowel and STRUT towards FOOT. Hold a likely NURSE vowel through brief uncertainty between neighbouring sounds. Apply smaller shifts to GOAT and GOOSE.
- Reduce some r-colouring after vowels. Use a brief tap for some *r* sounds before a vowel, a short closure for voiced *th* as in *then* and a lighter [*l* sound](https://samkirkham.com/pdf/kirkham_etal2019.pdf).
- Soften *t* and *k* after vowels. The [release of *k*](../../src/voice/effects/neural/release.rs) has a lower, rougher sound after *a* in *back* and a higher, lighter one in *week* and *take*. The preceding vowel matters for [Liverpool English](https://www.cambridge.org/core/journals/journal-of-linguistics/article/palatalisation-can-be-quantitysensitive-dorsal-fricative-assimilation-in-liverpool-english/18400895F7CDBFEBB4C7E7723D82548A). The renderer requires evidence across several frames and limits added friction using the preceding vowel’s level and the strength of the existing release.
- Start a [pitch rise](https://pubmed.ncbi.nlm.nih.gov/33225835/) on a likely stressed vowel. Estimate stress from the vowel class and use the existing lookahead to finish the rise earlier when the sound fades. No additional frames are buffered.

To check timing, we measured 456 automatically aligned clips (about 34 minutes) from one [Common Voice 17](https://huggingface.co/datasets/fsicoli/common_voice_17_0) contributor who listed both Liverpool and Lancashire English. This was a limited reference for the sound changes. The recordings are absent from the training set and the app. No classifier weights changed during tuning.

**Limits.** The classifier estimates English speech sounds. The Liverpool-style transformations use hand-written rules. The training sources do not label Scouse speakers or provide paired accent conversions. The system can miss a vowel, soften the wrong consonant or make two words sound alike. A phrase test and keyword recognition check intelligibility on a small example. They cannot establish how authentic a speaker sounds.

## Data and measurements

[Credits and licence links](../../assets/CREDITS.md#local-voice-synthesis-and-pronunciation) cover the source material and modifications. Neither call audio nor user recordings were used in training.

| Material | Training clips | Validation clips | Split |
| --- | ---: | ---: | --- |
| LibriSpeech `dev-clean` with [Lugosch alignments](https://doi.org/10.5281/zenodo.2619474) | 2,081 | 622 | 32 readers for training, 8 for validation |
| [ARU speech corpus](https://datacat.liverpool.ac.uk/681/) | 2,400 | 100 | 10 readers, then readers 2 and 9 on different sentences |

The first network aligns the UK audio to dictionary pronunciations with a duration prior. Those UK boundaries are estimates. The final model includes a separate non-rhotic NURSE label, double sampling weight for British frames, microphone and level perturbation, and small pitch and vocal tract changes. No validation speakers contribute to normalisation, acoustic averages or training batches.

The embedded model correctly classified 63.3% of 416,539 development frames across 43 labels including silence. On the 30,067 British frames that figure was 69.0% (59.5% excluding silence). This split helped select the model. These scores measure the classifier’s ability to label individual sounds. They do not measure word accuracy or how authentic an accent sounds. Short and unstressed vowels remain difficult. Listen to the same private take with pronunciation off and on to evaluate it for a particular voice.

## Rebuild from source

Use an empty working directory outside the checkout for downloads and intermediate data. Allow about 3 GB there, in addition to the Rust build. The reference run used CPython 3.12, NumPy 2.3.5, pypdf 6.21.4, FFmpeg 8.0.1, curl and a native Rust toolchain on Apple silicon. Different floating point libraries and CPU architectures can give slightly different weights.

From the project root, complete [the normal build prerequisites](../../README.md) and build the feature extractor against the bundled `opusic-sys` with DRED. Use a clean build directory so that the selected archive has the same features as the client.

```sh
set -eu
repo="$PWD"
work=$(mktemp -d)
export CARGO_TARGET_DIR="$work/target"
cargo build --locked
lib=$(find "$CARGO_TARGET_DIR/debug" -name 'libopusic_sys-*.rlib' -print | head -1)
test -n "$lib"
rustc --edition 2021 -O tools/pronunciation/analyse.rs --extern opusic_sys="$lib" -o "$work/analyse"
cd "$work"
python3 -m venv env
. env/bin/activate
python -m pip install 'numpy==2.3.5' 'pypdf==6.21.4'
export PYTHONPATH="$repo/tools/pronunciation"
export PYTHONDONTWRITEBYTECODE=1 VECLIB_MAXIMUM_THREADS=3 OMP_NUM_THREADS=3
```

Download the three inputs below. The British preparation script also requests the archive index and the relevant byte ranges of the ARU recordings. The scripts check the input hashes before processing. The dictionary wheel is read as a ZIP archive.

```sh
curl --proto '=https' -fLsS --retry 3 'https://www.openslr.org/resources/12/dev-clean.tar.gz' -o dev-clean.tar.gz
curl --proto '=https' -fLsS --retry 3 'https://zenodo.org/api/records/2619474/files/librispeech_alignments.zip/content' -o librispeech_alignments.zip
curl --proto '=https' -fLsS --retry 3 'https://files.pythonhosted.org/packages/27/5d/b14b1d8319c977771e8e94eb7f34404dd116f1d7d78dd9e0f2da87ac4609/cmudict-1.1.1-py3-none-any.whl' -o cmudict.whl
python -m prepare
python -m train
python -m british
python -m temporal
shasum -a 256 phones.bin
```

The final `phones.bin` should be 367,104 bytes. The checked-in file has SHA-256 `5d3776366e32c76857c79e45494c5e30fecfcc3aee96dba61edb2526842e31b9`. The `HVP2` header is followed by little-endian float32 means, inverse standard deviations, 43 acoustic templates and five output-major weight matrices with biases. Four temporal layers use 5, 3, 3 and 3 taps with dilations of 1, 2, 4 and 8 frames respectively. Their widths are 80, 96, 96 and 96. The final layer predicts the 42 labels listed in `prepare.py` plus the British NURSE class.

When deliberately changing the model, compare the validation metrics and sample audio before replacing the checked-in weights. Update the reference posteriors and run `cargo test --locked voice::effects` in the checkout. The Rust tests check output probabilities against the Python export, pronunciation direction, quiet gaps, delay, intelligibility and clearing state when muted. The optional `native_neural_call_and_muted_reminder` test uses disposable users on a local Haven fixture.

## Alignment references

- Loren Lugosch, Mirco Ravanelli, Patrick Ignoto, Vikrant Singh Tomar and Yoshua Bengio. *Speech Model Pre-training for End-to-End Spoken Language Understanding*. Interspeech 2019.
- Michael McAuliffe, Michaela Socolof, Sarah Mihuc, Michael Wagner and Morgan Sonderegger. *Montreal Forced Aligner: trainable text-speech alignment using Kaldi*. Interspeech 2017.
