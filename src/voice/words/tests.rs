use super::*;
use crate::voice::{
    audio::{FRAME, RATE},
    effects::Preset,
    process::{Processor, Suppression},
};
use std::f32::consts::TAU;

// Deliberately synthetic formant sweeps. No person's microphone recording
// or trained voice pattern is needed to run the CI tests.
pub(crate) fn phrase(width: usize, backwards: bool) -> Vec<f32> {
    let mut vowels = [
        (310., 2380.),
        (720., 1120.),
        (350., 890.),
        (470., 1870.),
        (660., 1450.),
    ];
    if backwards {
        vowels.reverse();
    }
    let mut pcm = vec![0.; FRAME * 3];
    for (a, b) in vowels {
        for n in 0..width * FRAME {
            let t = n as f32 * TAU / RATE as f32;
            let envelope = (n.min(width * FRAME - n) as f32 / 140.).min(1.);
            pcm.push(
                envelope * (0.10 * (a * t).sin() + 0.07 * (b * t).sin() + 0.04 * (t * 131.).sin()),
            );
        }
    }
    pcm.resize(pcm.len() + FRAME * 5, 0.);
    pcm
}

pub(crate) fn word(backwards: bool) -> Word {
    let word = Word::trained(
        &[6, 7, 8].map(|n| Take::learn(&phrase(n, backwards)).unwrap()),
        Sensitivity::Balanced,
    )
    .unwrap();
    assert!(word.valid());
    word
}

#[test]
fn old_three_take_profiles_still_work_and_corrections_must_belong_to_the_phrase() {
    let original = word(false);
    let takes = original.takes().cloned().collect::<Vec<_>>();
    let old = serde_json::json!({"word":takes});
    let restored: Word = serde_json::from_value(old).unwrap();
    assert!(restored.valid());
    assert_eq!(restored.sensitivity, Sensitivity::Balanced);
    let good = Take::learn(&phrase(9, false)).unwrap();
    let wrong = Take::learn(&phrase(7, true)).unwrap();
    assert!(restored.can_learn(&good));
    assert!(!restored.can_learn(&wrong));
    let mut examples = takes;
    examples.extend([good.clone(), good.clone()]);
    let expanded = Word::trained(&examples, Sensitivity::More).unwrap();
    assert!(expanded.valid() && expanded.matches(&good));
    assert!(!expanded.can_learn(&good));
    assert!(!expanded.matches(&wrong));
    examples.push(good);
    assert!(Word::trained(&examples, Sensitivity::More).is_none());
}

#[test]
fn detects_multiple_phrases_at_different_speeds_and_levels() {
    let word_a = word(false);
    let word_b = word(true);
    let candidate = phrase(9, false)
        .into_iter()
        .map(|x| x * 0.2)
        .collect::<Vec<_>>();
    let take = Take::learn(&candidate).unwrap();
    assert!(word_a.matches(&take));
    assert!(!word_b.matches(&take));
    let mut detector = Detector::new(vec![word_b, word_a]);
    for block in candidate.as_chunks::<FRAME>().0 {
        if let Some(index) = detector.push(block) {
            assert_eq!(index, 1);
            return;
        }
    }
    panic!("the trained phrase was not found");
}

#[test]
fn matching_can_start_inside_continuous_mic_speech() {
    let mut detector = Detector::new(vec![word(false)]);
    let before = phrase(7, true);
    let target = phrase(7, false);
    // No intervening silence. The first, different phrase must finish
    // without activating the clip, then the trained one must fire.
    for f in &before.as_chunks::<FRAME>().0[3..38] {
        assert_eq!(detector.push(f), None);
    }
    assert_eq!(
        target.as_chunks::<FRAME>().0[3..]
            .iter()
            .find_map(|f| detector.push(f)),
        Some(0)
    );
}

#[test]
fn a_shorter_word_cannot_shadow_an_existing_longer_phrase() {
    let short = word(false);
    let long = Word::trained(
        &[6, 7, 8].map(|n| {
            let mut joined = phrase(n, false);
            joined.extend(phrase(n, true));
            Take::learn(&joined).unwrap()
        }),
        Sensitivity::Balanced,
    )
    .unwrap();
    assert!(long.valid());
    assert!(long.overlaps(&short) && short.overlaps(&long));
    assert!(!short.overlaps(&word(true)));
}

#[test]
fn closing_the_mic_cancels_a_match_still_being_decided() {
    let mut detector = Detector::new(vec![word(false)]);
    let pcm = phrase(7, false);
    let frames = pcm.as_chunks::<FRAME>().0;
    let at = frames
        .iter()
        .position(|f| detector.push(f).is_some())
        .unwrap();
    detector.reset();
    assert!(frames[..at].iter().all(|f| detector.push(f).is_none()));
    detector.reset();
    assert!(frames[at..].iter().all(|f| detector.push(f).is_none()));
}

#[test]
fn no_trigger_from_silence_tones_fragments_or_ambiguous_words() {
    let tone: Block = std::array::from_fn(|i| (TAU * i as f32 / 96.).sin() * 0.2);
    for input in [
        vec![0.; FRAME * 30],
        vec![f32::NAN; FRAME * 30],
        tone.repeat(28),
        phrase(2, false),
        phrase(30, false),
    ] {
        assert!(Take::learn(&input).is_err());
    }
    let mut detector = Detector::new(vec![word(false), word(false)]);
    assert!(!phrase(7, false)
        .as_chunks::<FRAME>()
        .0
        .iter()
        .any(|f| detector.push(f).is_some()));
    let mut one = Detector::new(vec![word(false)]);
    let pcm = phrase(7, false);
    let frames = pcm.as_chunks::<FRAME>().0;
    for f in &frames[..20] {
        assert!(one.push(f).is_none());
    }
    one.reset();
    for f in &frames[20..] {
        assert!(one.push(f).is_none());
    }
    for _ in 0..200 {
        assert!(one.push(&[0.; FRAME]).is_none());
    }
}

#[test]
fn tap_hears_the_unmodified_local_input_only() {
    let audio = Arc::new(Controls::default());
    let mut chain = Processor::default();
    let (sender, frames) = mpsc::sync_channel(1);
    *audio.words.input.lock().unwrap() = Some(sender);
    audio.words.armed.store(true, Release);
    let block = phrase(6, false).as_chunks::<FRAME>().0[5];
    {
        let mut prefs = audio.input.lock().unwrap();
        prefs.suppression = Suppression::Off;
        prefs.high_pass = false;
    }
    audio.enqueue(9, &block);
    audio.monitor_sound(block.to_vec());
    chain.render(&mut block.clone(), &audio, true);
    assert!(frames.try_recv().is_err());
    for preset in Preset::ALL {
        audio.input.lock().unwrap().effect.preset = preset;
        let mut changed = block;
        chain.render(&mut changed, &audio, false);
        assert_eq!(frames.try_recv().unwrap().samples, block);
        assert_eq!(changed != block, preset != Preset::Off);
    }
    for flag in [
        &audio.mute,
        &audio.deaf,
        &audio.mic_fault,
        &audio.output_fault,
        &audio.stop,
    ] {
        flag.store(true, Relaxed);
        chain.render(&mut block.clone(), &audio, false);
        flag.store(false, Relaxed);
    }
    {
        let _private = audio.private_input();
        chain.render(&mut block.clone(), &audio, false);
    }
    audio.mute.store(false, Relaxed);
    audio.input.lock().unwrap().push = true;
    chain.render(&mut block.clone(), &audio, false);
    assert!(frames.try_recv().is_err());
    audio.hold(true);
    chain.render(&mut block.clone(), &audio, false);
    assert_eq!(frames.try_recv().unwrap().samples, block);
}

#[test]
fn detections_expire_on_delay_call_change_overflow_mute_and_key_up() {
    let audio = Arc::new(Controls::default());
    let (send, hits) = mpsc::sync_channel(1);
    let listener = Listener {
        source: Arc::downgrade(&audio),
        ready: Arc::new(AtomicBool::new(true)),
        hits,
    };
    audio.words.armed.store(true, Release);
    let queue = |at| {
        send.send(Hit {
            epoch: audio.words.epoch.load(Acquire),
            at,
            index: 7,
        })
        .unwrap()
    };
    queue(Instant::now() - FRESH);
    assert_eq!(listener.poll(&audio).unwrap(), None);
    queue(Instant::now());
    assert_eq!(listener.poll(&Arc::new(Controls::default())).unwrap(), None);
    queue(Instant::now());
    audio.mute.store(true, Relaxed);
    assert_eq!(listener.poll(&audio).unwrap(), None);
    audio.mute.store(false, Relaxed);
    queue(Instant::now());
    *audio.words.input.lock().unwrap() = Some(mpsc::sync_channel(0).0);
    audio.words.push(&[0.; FRAME]);
    assert_eq!(listener.poll(&audio).unwrap(), None);
    audio.push_mode.store(true, Relaxed);
    audio.hold(true);
    queue(Instant::now());
    audio.hold(false);
    audio.hold(true);
    assert_eq!(listener.poll(&audio).unwrap(), None);
    queue(Instant::now());
    assert_eq!(listener.poll(&audio).unwrap(), Some(7));
    drop(listener);
    assert!(!audio.words.armed.load(Relaxed));
    assert!(audio.words.input.lock().unwrap().is_none());
}

pub(crate) fn reference_sentence() -> Vec<f32> {
    let sample = include_bytes!("../../../tests/sound/light-up.wav");
    // Official 16 kHz mono test sentence, presented at our call rate.
    sample[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|&b| [i16::from_le_bytes(b) as f32 / 32768.; 3])
        .collect()
}

#[test]
fn typed_triggers_use_the_local_model_and_preserve_mixed_clip_indices() {
    let model = Model::default();
    let typed = |s| Word::typed(s, Sensitivity::Balanced).unwrap();
    let mut matches = Matches::new(
        vec![typed("drum roll"), word(false), typed("Light up!")],
        &model,
    )
    .unwrap();
    let pcm = reference_sentence();
    let play = |m: &mut Matches, pcm: &[f32]| {
        pcm.as_chunks::<FRAME>()
            .0
            .iter()
            .filter_map(|frame| {
                let hit = m.push(frame)?;
                m.reset();
                Some(hit)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(play(&mut matches, &pcm), [2]);
    matches.reset();
    assert_eq!(play(&mut matches, &phrase(7, false)), [1]);
    // Treat the two halves of the phrase as separate push-to-talk bursts.
    matches.reset();
    let split = FRAME * 150;
    assert!(play(&mut matches, &pcm[..split]).is_empty());
    matches.reset();
    assert!(play(&mut matches, &pcm[split..]).is_empty());
    matches.reset();
    assert!(play(&mut matches, &[0.; FRAME * 5]).is_empty());
    assert!(model.test("Light up", Sensitivity::Balanced, &pcm).unwrap());
    assert!(!model
        .test("Light up", Sensitivity::Balanced, &phrase(6, true))
        .unwrap());
}
