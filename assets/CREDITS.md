# Artwork and fonts

- Inter Regular and Semibold from [Inter](https://github.com/rsms/inter) by the Inter Project Authors, under the [SIL Open Font Licence](Inter-OFL.txt).
- [Lucide](https://lucide.dev/) icon font from lucide-static 1.94.0 by Lucide Contributors and Cole Bemis, with [ISC and MIT terms](Lucide-LICENSE.txt).
- [Twemoji](https://github.com/jdecked/twemoji) 16.0.1 by Twitter, Inc. and contributors, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The [licence](Twemoji-LICENSE.txt) is included. This is the unmodified 32-pixel Twitter-only sheet from emoji-datasource-twitter 16.0.0.
- The compact emoji lookup table was derived from Cal Henderson's [emoji-data](https://github.com/iamcal/emoji-data), [MIT](EmojiData-MIT.txt). It includes names, categories, Unicode sequences, skin variants and positions from the same release.

## Sound effects

The notification sounds in [sounds](sounds/) were created with [ElevenLabs](https://elevenlabs.io) and edited, layered, levelled and converted to mono PCM for Haven Native. The application ships the finished cues and plays them offline. It does not use the ElevenLabs service at runtime.

## Offline speech matching

The quantized English [sherpa-onnx keyword model](https://github.com/k2-fsa/sherpa-onnx/releases/download/kws-models/sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01.tar.bz2) and test sentence are distributed under the Apache License 2.0 by the model authors. The upstream archive has SHA-256 `f170013b4716e41b62b9bfd809687c207cef798ef9bc6534d524e17af9b6561a`.

- `speech/` contains the original three INT8 ONNX files with shorter names, the vocabulary and a table of unigram log scores extracted from `bpe.model` in token ID order.
- `tests/sound/light-up.wav` is the unmodified `test_wavs/0.wav` from that archive. It is used only in tests.
- [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx/tree/v2.0.4) runs the model locally. The release workflow verifies each platform's native archive before linking it.

## Local voice synthesis and pronunciation

The neural presets use the bundled [Opus](https://opus-codec.org/) LPCNet feature analyser and [FARGAN](https://jmvalin.ca/papers/valin_fargan.pdf) synthesiser. Copyright and redistribution terms are in [the desktop notices](../THIRD-PARTY-NOTICES.txt).

Haven Native’s `speech/english-phones.bin` contains normalisation values, acoustic averages and classifier weights trained from the following sources. The training process resampled speech, computed 10 ms feature frames, grouped labels, estimated British alignments and varied the training features. No recordings from these collections ship with this classifier.

- [LibriSpeech ASR corpus](https://www.openslr.org/12/), Vassil Panayotov, Guoguo Chen, Daniel Povey and Sanjeev Khudanpur, 2015. The clean development set is under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
- [LibriSpeech Alignments](https://doi.org/10.5281/zenodo.2619474), Loren Lugosch, 2019, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Training uses the phone boundaries from Montreal Forced Aligner.
- [ARU speech corpus (University of Liverpool)](https://datacat.liverpool.ac.uk/681/), Carl Hopkins, Simone Graetzer and Gary Seiffert, 2019, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/). A subset provides British English speech. The dataset does not label Liverpool accents.
- [CMU Pronouncing Dictionary](https://github.com/cmusphinx/cmudict), Carnegie Mellon University, used to derive training pronunciations. See the [dictionary terms](../THIRD-PARTY-NOTICES.txt).

See [training and evaluation](../tools/pronunciation/README.md) for the source archives, preparation scripts and limitations.

## Appearance

The [built-in themes](themes/) use Haven Native colour and spacing variables. The editor-inspired palettes adapt colours for chat, status and focus indicators. Their references are [Darcula](https://www.jetbrains.com/help/idea/user-interface-themes.html), [Dracula](https://draculatheme.com/spec), [Nord](https://www.nordtheme.com/docs/colors-and-palettes), [Gruvbox](https://github.com/morhetz/gruvbox) and [Solarized](https://ethanschoonover.com/solarized/). The picker paints its sample conversations with native widgets.
