use super::*;
use crate::voice::{
    audio::{Controls, FRAME},
    process::{Input, Processor, Suppression},
};
use std::sync::atomic::Ordering::Relaxed;
fn tone(frame: usize, hz: f32) -> Block {
    std::array::from_fn(|n| {
        0.23 * (std::f32::consts::TAU * hz * (frame * FRAME + n) as f32 / RATE as f32).sin()
    })
}

#[test]
fn pitch_changes_frequency_not_duration_or_level() {
    for preset in [Preset::Deep, Preset::Bright] {
        for semitones in [1, 5, 8] {
            let mut effects = Effects::default();
            let mut settings = Settings {
                preset,
                ..Default::default()
            };
            *settings.amount_mut() = semitones;
            for hz in [98., 193., 375.] {
                effects.clear();
                let mut previous = 0.;
                let mut crosses = 0_usize;
                let mut power = 0.;
                let mut peak_delta = 0_f32;
                for frame in 0..55 {
                    let mut x = tone(frame, hz);
                    effects.apply(&mut x, settings);
                    for value in x {
                        if frame >= 5 {
                            if previous <= 0. && value > 0. {
                                crosses += 1;
                            }
                            power += value * value;
                            peak_delta = peak_delta.max((previous - value).abs());
                        }
                        previous = value;
                    }
                }
                let step = if preset == Preset::Deep {
                    -(semitones as f32)
                } else {
                    semitones as f32
                };
                let expected = hz * (step / 12.).exp2();
                let rms = (power / RATE as f32).sqrt();
                assert!(
                    (crosses as f32 - expected).abs() < 2.0,
                    "{preset:?} {semitones} {hz}, got {crosses} for {expected}"
                );
                assert!((0.145..0.178).contains(&rms), "RMS {rms}");
                assert!(peak_delta < 0.05, "Discontinuity {peak_delta}");
            }
        }
    }
}

#[test]
fn changing_or_disabling_an_effect_drops_its_buffer() {
    let mut fx = Effects::default();
    for preset in Preset::ALL {
        let opt = Settings {
            preset,
            ..Default::default()
        };
        let mut silence = [0.; FRAME];
        fx.apply(&mut silence, opt);
        assert!(silence.iter().all(|x| *x == 0.));
        let mut changed = false;
        for n in 0..20 {
            let before = tone(n, 214.);
            let mut after = before;
            fx.apply(&mut after, opt);
            assert!(after.iter().all(|s| s.is_finite()));
            changed |= before != after;
        }
        assert_eq!(changed, preset != Preset::Off);
        // Switching to Off must immediately bypass even a full echo buffer.
        let mut dry = tone(20, 214.);
        fx.apply(&mut dry, Settings::default());
        assert_eq!(dry, tone(20, 214.));
        assert!(
            fx.pitch.is_none()
                && fx.delay.is_none()
                && fx.envelope.is_none()
                && fx.speech.is_none()
        );
    }
}

#[test]
fn only_neural_scouser_uses_the_classifier_and_switching_discards_lookahead() {
    let mut fx = Effects::default();
    for preset in Preset::ALL {
        let mut options = settings(preset);
        for enabled in [true, false, true] {
            options.pronunciation = enabled;
            let mut first = [0.; FRAME];
            fx.apply(&mut first, options);
            assert_eq!(
                fx.speech.as_ref().is_some_and(|s| s.pronunciation()),
                enabled && preset == Preset::NeuralScouser
            );
            if preset == Preset::NeuralScouser {
                assert_eq!(first, [0.; FRAME]);
                for n in 0..8 {
                    fx.apply(&mut tone(n, 172.), options);
                }
            }
        }
    }
}

#[test]
fn effects_never_leak_audio_after_mute_or_ptt_release() {
    for preset in Preset::ALL {
        let controls = Controls::default();
        *controls.input.lock().unwrap() = Input {
            effect: Settings {
                preset,
                ..Default::default()
            },
            push: true,
            suppression: Suppression::Off,
            ..Default::default()
        };
        let mut processor = Processor::default();
        for mute in [true, false] {
            for i in 0..20 {
                controls.hold(true);
                processor.render(&mut tone(i, 313.), &controls, false);
                assert!(controls.gate_open.load(Relaxed));
            }
            controls.mute.store(mute, Relaxed);
            controls.hold(mute);
            let mut x = tone(20, 313.);
            processor.render(&mut x, &controls, false);
            assert!(!controls.gate_open.load(Relaxed));
            assert!(x.iter().all(|sample| *sample == 0.));
            controls.mute.store(false, Relaxed);
            for _ in 0..16 {
                controls.hold(true);
                processor.render(&mut x, &controls, false);
                assert!(controls.gate_open.load(Relaxed));
                assert!(x.iter().all(|s| *s == 0.));
            }
        }
    }
}

#[test]
fn live_effects_are_not_reenabled_by_saved_settings() {
    let mut options = Input::default();
    options.effect.preset = Preset::Robot;
    let encoded = serde_json::to_string(&options).unwrap();
    assert_eq!(
        serde_json::from_str::<Input>(&encoded)
            .unwrap()
            .effect
            .preset,
        Preset::Off
    );
}

fn settings(preset: Preset) -> Settings {
    Settings {
        preset,
        ..Default::default()
    }
}

fn rendered(opts: Settings, hz: f32) -> Vec<f32> {
    let mut fx = Effects::default();
    (0..45)
        .flat_map(|frame| {
            let mut audio = tone(frame, hz);
            fx.apply(&mut audio, opts);
            audio
        })
        .skip(15 * FRAME)
        .collect()
}

fn rms(data: &[f32]) -> f32 {
    (data.iter().map(|v| v * v).sum::<f32>() / data.len() as f32).sqrt()
}

fn amplitude(samples: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0., 0.);
    let step = std::f32::consts::TAU * hz / RATE as f32;
    for (n, x) in samples.iter().enumerate() {
        let (s, c) = (n as f32 * step).sin_cos();
        re += c * x;
        im -= s * x;
    }
    re.hypot(im) * 2. / samples.len() as f32
}

#[test]
fn neural_voices_resynthesise_a_recognisable_phrase_with_similar_level() {
    use crate::voice::words::{self, Model, Sensitivity};
    let original = words::tests::reference_sentence();
    let model = Model::default();
    let mut recognised = Vec::new();
    for preset in Preset::ALL.into_iter().filter(|p| p.neural()) {
        let mut fx = Effects::default();
        let opts = settings(preset);
        let mut speech = original.clone();
        for block in speech.as_chunks_mut::<FRAME>().0 {
            fx.apply(block, opts);
        }
        let change_db = 20. * (rms(&speech) / rms(&original)).log10();
        let found = model.test("Light up", Sensitivity::More, &speech).unwrap();
        eprintln!("{preset:?} {change_db:.1} dB, recognised: {found}");
        if found {
            recognised.push(preset);
        }
        assert!(change_db.abs() < 2., "{preset:?} {change_db}");
        assert!(
            speech
                .iter()
                .zip(&original)
                .filter(|(a, b)| (*a - *b).abs() > 0.01)
                .count()
                > RATE as usize
        );
        for _ in 0..10 {
            let mut quiet = [0.; FRAME];
            fx.apply(&mut quiet, opts);
        }
        let mut tail = [0.; FRAME];
        fx.apply(&mut tail, opts);
        assert_eq!(tail, [0.; FRAME]);
    }
    assert_eq!(recognised.len(), 5, "{recognised:?}");
}

#[test]
fn broad_scouser_keeps_the_phrase_recognisable_through_call_audio() {
    use crate::voice::words::{self, Model, Sensitivity};
    let mut effect = settings(Preset::NeuralScouser);
    *effect.amount_mut() = 100;
    assert!(effect.pronunciation);
    let controls = Controls::default();
    *controls.input.lock().unwrap() = Input {
        effect,
        push: true,
        ..Default::default()
    };
    let mut mic = Processor::default();
    let mut encoder = crate::voice::call_encoder().unwrap();
    encoder.set_bitrate(opus::Bitrate::Bits(48_000)).unwrap();
    let mut decoder = opus::Decoder::new(RATE, opus::Channels::Mono).unwrap();
    let original = words::tests::reference_sentence();
    let mut received = Vec::with_capacity(original.len());
    for mut block in original.as_chunks::<FRAME>().0.iter().copied() {
        // The UI renews push-to-talk while the key is down. A single
        // press expires after 280 ms on slower debug or CI builds.
        controls.hold(true);
        mic.render(&mut block, &controls, false);
        let packet = encoder.encode_vec_float(&block, 1500).unwrap();
        let len = decoder.decode_float(&packet, &mut block, false).unwrap();
        assert_eq!(len, FRAME);
        received.extend_from_slice(&block);
    }
    assert!(Model::default()
        .test("Light up", Sensitivity::More, &received)
        .unwrap());
}

#[test]
fn presets_have_independent_controls_until_reset() {
    let mut active = Settings::default();
    for (index, &preset) in Preset::ALL.iter().enumerate() {
        assert!(!Preset::ALL[..index].contains(&preset));
        active.preset = preset;
        assert_eq!(active.amount(), preset.initial());
        if preset != Preset::Off {
            let range = preset.pitch_range().unwrap_or(5..=100);
            assert!(range.contains(&active.amount()));
            *active.amount_mut() = *range.start();
        }
    }
    for preset in Preset::ALL.into_iter().skip(1) {
        active.preset = preset;
        assert_eq!(
            active.amount(),
            *preset.pitch_range().unwrap_or(5..=100).start()
        );
    }
    assert_eq!(Settings::default().preset, Preset::Off);
}

#[test]
fn all_character_voices_keep_their_intended_pitch_on_a_sustained_note() {
    // At 500 Hz an older Ghost mix put all three reflections nearly
    // opposite the shifted note and almost cancelled it.
    for (preset, steps) in [
        (Preset::Girl, 6_f32),
        (Preset::Shrek, -5.),
        (Preset::Helium, 12.),
        (Preset::Monster, -8.),
        (Preset::Ghost, 7.),
    ] {
        let samples = rendered(settings(preset), 500.);
        let target = 500. * (steps / 12.).exp2();
        let level = amplitude(&samples, target);
        assert!(level > 0.08, "{preset:?} {target} Hz, peak {level}");
        if preset.pitch_range().is_some() {
            assert!(level > 4. * amplitude(&samples, 500.));
        }
        assert!((0.07..0.3).contains(&rms(&samples)), "{preset:?}");
    }
}

#[test]
fn matching_pitch_does_not_turn_character_voices_into_plain_pitch_shifters() {
    let energy = |preset, value, hz| {
        let mut opt = settings(preset);
        *opt.amount_mut() = value;
        rms(&rendered(opt, hz))
    };
    assert!(energy(Preset::Girl, 4, 220.) < energy(Preset::Bright, 4, 220.) * 0.9);
    assert!(energy(Preset::Girl, 4, 2_100.) > energy(Preset::Bright, 4, 2_100.) * 1.15);
    // Asymmetric saturation adds a second harmonic to the lowered pitch.
    assert!(amplitude(&rendered(settings(Preset::Shrek), 500.), 749.15) > 0.005);
    assert!(energy(Preset::Scouser, 100, 960.) > energy(Preset::Scouser, 100, 170.) * 1.55);
}

#[test]
fn echo_has_two_finite_repeats_even_across_frame_boundaries() {
    let mut options = settings(Preset::Echo);
    *options.amount_mut() = 100;
    let mut fx = Effects::default();
    let mut pcm = vec![];
    for n in 0..38 {
        let mut block = [0.; FRAME];
        if n == 0 {
            block[FRAME - 1] = 0.5;
        }
        fx.apply(&mut block, options);
        pcm.extend_from_slice(&block);
    }
    let events: Vec<_> = pcm
        .into_iter()
        .enumerate()
        .filter(|(_, x)| *x != 0.)
        .collect();
    assert_eq!(events.len(), 3);
    for ((sample, x), (ms, level)) in events.iter().zip([(0, 0.41), (104, 0.29), (208, 0.14)]) {
        assert_eq!(*sample, FRAME - 1 + ms * RATE as usize / 1_000);
        assert!((x - level).abs() < 1e-5);
    }
}

#[test]
fn arcade_holds_quantized_samples_and_underwater_loses_high_frequencies() {
    let mut options = settings(Preset::EightBit);
    *options.amount_mut() = 100;
    let arcade = rendered(options, 193.);
    for group in arcade.as_chunks::<8>().0 {
        let expected = (group[0] * 127.).round() / 127.;
        assert!(group.iter().all(|x| (x - expected).abs() < 1e-6));
    }
    let options = settings(Preset::Underwater);
    assert!(rms(&rendered(options, 170.)) > 5. * rms(&rendered(options, 5_000.)));
}

#[test]
fn pitch_motion_and_chorus_are_distinguishable() {
    let crossings = |preset| {
        let samples = rendered(settings(preset), 500.);
        samples
            .as_chunks::<FRAME>()
            .0
            .iter()
            .map(|block| block.windows(2).filter(|s| s[0] <= 0. && s[1] > 0.).count())
            .collect::<Vec<_>>()
    };
    let alien = crossings(Preset::Alien);
    assert!(alien.iter().min() <= Some(&9) && alien.iter().max() >= Some(&11));
    let chorus = rendered(settings(Preset::Chorus), 500.);
    let levels = chorus
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|block| rms(block))
        .collect::<Vec<_>>();
    assert!(
        levels.iter().copied().fold(0., f32::max)
            > 2. * levels.iter().copied().fold(f32::MAX, f32::min)
    );
}

#[test]
fn character_presets_keep_unvoiced_consonants_near_their_original_frequency() {
    for preset in [Preset::Girl, Preset::Shrek] {
        let opts = settings(preset);
        let steps = f32::from(opts.amount()) * if preset.lower() { -1. } else { 1. };
        let sibilant = 7_500.;
        let samples = rendered(opts, sibilant);
        let original = amplitude(&samples, sibilant);
        let shifted = amplitude(&samples, sibilant * (steps / 12.).exp2());
        assert!(
            original > 0.04 && original > 4. * shifted,
            "{preset:?}: {original} {shifted}"
        );
    }
}

#[test]
fn switching_between_active_presets_or_closing_the_gate_drops_every_tail() {
    for preset in Preset::ALL.into_iter().skip(1) {
        let mut fx = Effects::default();
        let controls = Controls::default();
        *controls.input.lock().unwrap() = Input {
            effect: settings(preset),
            high_pass: false,
            suppression: Suppression::Off,
            automatic: false,
            hold_ms: 0,
            ..Default::default()
        };
        let mut processor = Processor::default();
        for i in 0..20 {
            let mut signal = tone(i, 270.);
            processor.render(&mut signal, &controls, false);
            fx.apply(&mut signal, settings(preset));
        }
        assert!(controls.gate_open.load(Relaxed));
        processor.render(&mut [0.; FRAME], &controls, false);
        assert!(!controls.gate_open.load(Relaxed));
        controls.input.lock().unwrap().push = true;
        let next = settings(if preset == Preset::Ghost {
            Preset::Echo
        } else {
            Preset::Ghost
        });
        for _ in 0..16 {
            let mut zero = [0.; FRAME];
            // A held key is renewed by the UI. A single press can expire
            // during this loop, which would hide a tail behind a closed gate.
            controls.hold(true);
            processor.render(&mut zero, &controls, false);
            assert!(controls.gate_open.load(Relaxed));
            assert_eq!(zero, [0.; FRAME], "gate reopened with {preset:?}");
            fx.apply(&mut zero, next);
            assert_eq!(zero, [0.; FRAME], "switched away from {preset:?}");
        }
    }
}

#[test]
fn changing_controls_with_loud_input_keeps_the_output_bounded() {
    let controls = Controls::default();
    let mut prefs = Input {
        gain: 250,
        suppression: Suppression::Off,
        ..Default::default()
    };
    let mut processor = Processor::default();
    for preset in Preset::ALL {
        prefs.effect.preset = preset;
        let range = preset.pitch_range().unwrap_or(5..=100);
        for frame in 0..28 {
            *prefs.effect.amount_mut() = if frame % 2 == 0 {
                *range.start()
            } else {
                *range.end()
            };
            *controls.input.lock().unwrap() = prefs;
            let mut speech = tone(frame, 198.).map(|x| x * 4.);
            processor.render(&mut speech, &controls, false);
            assert!(
                speech.iter().all(|x| x.is_finite() && x.abs() <= 1.),
                "{preset:?}"
            );
        }
    }
}
