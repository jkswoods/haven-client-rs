use super::*;

fn take() -> Vec<Block> {
    let mut frames = vec![[0.; FRAME]; FRAMES];
    let tone: Block = std::array::from_fn(|n| (n as f32 * std::f32::consts::TAU / 96.).sin());
    for (step, volume) in [0., 0.00016, 0.055, 0.00025, 0.046, 0.009, 0.42]
        .into_iter()
        .enumerate()
        .skip(1)
    {
        frames[window(step)].fill(tone.map(|sample| sample * volume));
    }
    frames
}

#[test]
fn same_take_goes_through_both_gates_and_the_call_codec() {
    let dry = take();
    let prefs = Input {
        high_pass: false,
        suppression: Suppression::Off,
        threshold: -32,
        automatic: false,
        ..Default::default()
    };
    let report = analyse(&dry, prefs, "Desk".into(), &AtomicBool::default()).unwrap();
    assert!(report.soft_at_risk);
    assert!(!report.clipping && !report.keyboard);
    assert!(report.proposed.gain > 100 && report.proposed.gain <= 215);
    assert!(report.proposed.threshold < -45);
    assert_eq!(report.proposed.suppression, Suppression::Off);
    let [before, after] = &report.previews;
    assert_eq!(before.len(), 10 * RATE as usize);
    assert_eq!(before.len(), after.len());
    assert!(after.iter().all(|v| v.is_finite()));
    let quiet = |samples: &[f32]| {
        samples[(7 * RATE as usize)..(8 * RATE as usize)]
            .iter()
            .fold(0_f32, |m, v| m.max(v.abs()))
    };
    assert!(quiet(before) < 0.001);
    assert!(quiet(after) > 0.004);
    assert!(after.iter().any(|x| x.abs() > 0.2));
}

#[test]
fn room_noise_key_taps_and_soft_speech_affect_separate_decisions() {
    let mut r = Readings {
        room: -65.,
        speech: -24.,
        soft: -44.,
        typing: -25.,
        keys: -62.,
    };
    assert!(r.clear());
    assert_eq!(r.suppression(Suppression::Off), Suppression::Off);
    r.keys = -38.;
    assert!(r.keyboard());
    assert_eq!(r.suppression(Suppression::Off), Suppression::Balanced);
    r.keys = -32.;
    assert_eq!(r.suppression(Suppression::Off), Suppression::Strong);
    let prefs = Input::default();
    let profile = recommend(prefs, &r, 0.5, false);
    assert!(!profile.automatic);
    assert!(profile.threshold <= -46, "keep soft words above the gate");
    assert!(profile.gain > 100);
    assert!(recommend(prefs, &r, 0.5, true).gain <= 100);
    r.room = -30.;
    assert!(!r.clear());
}

#[test]
fn an_interrupted_or_silent_take_cannot_suggest_settings() {
    let stop = AtomicBool::default();
    let mut dry = take();
    let test = |x: &[Block]| analyse(x, Input::default(), "Mic".into(), &stop);
    assert!(test(&dry[..FRAMES - 1]).is_err());
    stop.store(true, Relaxed);
    assert!(test(&dry).is_err());
    stop.store(false, Relaxed);
    dry.fill([0.; FRAME]);
    assert!(test(&dry).is_err());
    dry[window(2).start][0] = 1.;
    assert!(test(&dry).is_err(), "a single tap is not a spoken passage");
}

#[test]
fn clipped_capture_and_push_to_talk_never_force_an_open_mic() {
    let mut input = Input {
        high_pass: false,
        suppression: Suppression::Off,
        push: true,
        threshold: -53,
        hold_ms: 440,
        ..Default::default()
    };
    input.effect.preset = crate::voice::effects::Preset::Robot;
    let mut dry = take();
    dry[window(6).start].fill(1.);
    let report = analyse(&dry, input, "Headset".into(), &AtomicBool::default()).unwrap();
    assert!(report.clipping && report.peak_db == 0);
    assert!(!report.soft_at_risk);
    assert!(report.proposed.gain <= 100);
    let mut next = input;
    report.proposed.apply(&mut next);
    assert_eq!(
        Input {
            gain: next.gain,
            ..input
        },
        next
    );
}

#[test]
fn guided_capture_handles_stopped_inputs_and_invalid_samples() {
    use super::super::{collect, Progress};
    for fault in [false, true] {
        let state = Progress::default();
        state.controls.stop.store(!fault, Relaxed);
        state.controls.mic_fault.store(fault, Relaxed);
        let (_tx, rx) = tokio::sync::mpsc::channel(1);
        assert!(collect(&state, rx).is_err());
        assert_eq!(state.frames.load(Relaxed), 0);
    }
    let state = Progress::default();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    tx.try_send([f32::NAN; FRAME]).unwrap();
    drop(tx);
    assert!(collect(&state, rx).is_err());
    assert_eq!(state.frames.load(Relaxed), 1);
    assert_eq!(state.controls.db.load(Relaxed), -90);
}

#[test]
fn normal_speech_with_key_taps_survives_the_default_filters_and_local_playback() {
    use super::super::{collect, Progress};
    use crate::voice::{test_audio, words, Devices};
    let speech = words::tests::reference_sentence();
    let room = 0.0007;
    let mut seed = 27139_u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed as i32 as f32 / i32::MAX as f32
    };
    let state = Progress::default();
    let (tx, rx) = tokio::sync::mpsc::channel(FRAMES);
    for n in 0..FRAMES {
        let step = STEPS.partition_point(|s| s.end * HZ <= n);
        let gain = [0., 0., 0.7, 0., 0.7, 0.12, 1.25][step];
        let start = if step > 0 {
            STEPS[step - 1].end * HZ
        } else {
            0
        };
        let keys = if matches!(step, 3 | 4) && n % 7 == 0 {
            0.08
        } else {
            0.
        };
        let block = std::array::from_fn(|i| {
            let t = (n - start) * FRAME + i;
            speech[t] * gain + (room + keys * (1. - i as f32 / FRAME as f32)) * noise()
        });
        tx.try_send(block).unwrap();
    }
    drop(tx);
    let samples = collect(&state, rx).unwrap();
    assert_eq!(state.frames.load(Relaxed), FRAMES);
    let report = analyse(
        &samples,
        Input::default(),
        "Headset".into(),
        &state.controls.stop,
    )
    .unwrap();
    assert!(report.keyboard && !report.clipping);
    assert_ne!(report.proposed.suppression, Suppression::Off);
    assert!(!report.still_at_risk, "quiet speech should get through");
    for preview in &report.previews {
        assert_eq!(preview.len(), PREVIEW_SECS * RATE as usize);
        for (n, clip) in preview
            .as_chunks::<{ EXCERPT_SECS * RATE as usize }>()
            .0
            .iter()
            .enumerate()
        {
            assert_eq!(clip[0], 0.);
            assert_eq!(*clip.last().unwrap(), 0.);
            if matches!(n, 0 | 2 | 4) {
                assert!(clip.iter().any(|sample| sample.abs() > 0.01));
            }
        }
        let devices = Devices {
            test_tone: true,
            ..Default::default()
        };
        let playback = test_audio::Test::soundcheck(preview.clone(), devices, 100, None);
        assert!(!playback.microphone && !playback.recording());
        playback
            .done
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap()
            .unwrap();
        assert!(playback.take.try_recv().is_err());
        assert!(playback
            .controls
            .mixer
            .lock()
            .unwrap()
            .preview
            .iter()
            .eq(preview.iter()));
    }
}
