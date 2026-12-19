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
