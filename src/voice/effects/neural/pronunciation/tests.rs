use super::*;

fn class(index: usize) -> [f32; PHONES] {
    let mut scores = [0.; PHONES];
    scores[index] = 1.;
    scores
}

#[test]
fn classifier_adds_exactly_three_hops() {
    let m = model();
    let mut a = Accent::default();
    for i in 0..20 {
        let mut f = m.center[STRUT];
        f[BANDS] = i as f32 / 20.;
        let out = a.push(f, 0.);
        if i < 3 {
            assert!(out.is_none());
        } else {
            assert_eq!(out.unwrap()[BANDS], (i - 3) as f32 / 20.);
        }
    }
}

#[test]
fn carry_resonance_into_a_trailing_r_but_never_an_initial_r() {
    let m = model();
    let mut a = Accent::default();
    let mut consonant = m.center[R];
    consonant[0] = 4.;
    consonant[BANDS + 1] = 0.25;
    let mut vowel = m.center[DRESS];
    vowel[0] = 6.;
    vowel[BANDS + 1] = 0.25;
    assert_eq!(a.pronounce(m, consonant, class(R), 1.), consonant);
    a.pronounce(m, vowel, class(DRESS), 1.);
    let trailing = a.pronounce(m, consonant, class(R), 1.);
    assert_ne!(trailing[1..BANDS], consonant[1..BANDS]);
    assert_eq!(trailing[BANDS..], consonant[BANDS..]);
    a.pronounce(m, m.center[0], class(0), 1.);
    assert_eq!(a.pronounce(m, consonant, class(R), 1.), consonant);
}

#[test]
fn vowels_move_towards_the_target_without_changing_pitch_or_level() {
    let m = model();
    for (from, to) in [(RHOTIC_NURSE, DRESS), (NURSE, DRESS), (STRUT, FOOT)] {
        let mut a = Accent::default();
        let mut input = m.center[from];
        input[BANDS + 1] = 0.3;
        let distance = |x: Features| {
            (1..BANDS)
                .map(|i| (x[i] - m.center[to][i]).powi(2))
                .sum::<f32>()
        };
        let mut output = a.pronounce(m, input, class(from), 1.);
        super::super::envelope(&mut output, 1., 0., a.shape);
        assert_eq!(input[0], output[0]);
        assert_eq!(input[BANDS..], output[BANDS..]);
        assert!(distance(output) < distance(input), "{from} to {to}");
        if from == STRUT {
            assert!(a.shape.offset(600.) > 0.);
        } else {
            assert!(a.shape.offset(2000.) < 0.);
        }
    }
}

fn voiced(a: &mut Accent, phone: usize, strength: f32) -> Features {
    let m = model();
    let mut v = m.center[phone];
    v[0] = 6.;
    v[BANDS + 1] = 0.3;
    a.history.fill(v);
    for _ in 0..10 {
        a.pronounce(m, v, class(phone), strength);
    }
    v
}

fn consonant(stop: usize) -> Features {
    let mut f = model().center[stop];
    f[0] = -2.;
    f[BANDS + 1] = -0.4;
    f
}

#[test]
fn soften_confirmed_releases_after_vowels_only_and_leave_pauses_quiet() {
    let m = model();
    for stop in [T, K] {
        let c = consonant(stop);
        let mut a = Accent::default();
        a.history.fill(c);
        for _ in 0..5 {
            assert_eq!(a.pronounce(m, c, class(stop), 1.), c);
        }
        voiced(&mut a, DRESS, 1.);
        a.history.fill(c);
        // A single-frame guess must not add a hiss.
        assert_eq!(a.pronounce(m, c, class(stop), 1.), c);
        let mut f = c;
        for _ in 0..4 {
            f = a.pronounce(m, c, class(stop), 1.);
        }
        assert!(f[0] > c[0] && f[0] <= c[0] + 4.5);
        super::super::envelope(&mut f, 1., 0., a.shape);
        assert_ne!(f[1..BANDS], c[1..BANDS]);
        let mut pause = c;
        pause[0] = -8.;
        a.history.fill(pause);
        for _ in 0..20 {
            assert_eq!(a.pronounce(m, pause, class(stop), 1.), pause);
            assert_eq!(a.shape.turbulence(), [0.; 2]);
        }
        a.history.fill(c);
        assert_eq!(a.pronounce(m, c, class(stop), 1.), c);
    }
}

#[test]
fn a_confirmed_stop_does_not_reshape_the_next_fricative() {
    const S: usize = 31;
    for stop in [T, K] {
        let mut a = Accent::default();
        voiced(&mut a, FOOT, 1.);
        let c = consonant(stop);
        a.history.fill(c);
        for _ in 0..6 {
            a.pronounce(model(), c, class(stop), 1.);
        }
        assert!(a.shape.alveolar + a.shape.dorsal > 0.);
        let mut scores = class(S);
        scores[S] = 0.88;
        scores[stop] = 0.12;
        let next = consonant(S);
        a.history.fill(next);
        assert_eq!(a.pronounce(model(), next, scores, 1.), next);
        assert_eq!(a.shape.alveolar + a.shape.dorsal, 0.);
    }
}

#[test]
fn velar_release_follows_the_vowel_and_leaves_unstressed_schwa_alone() {
    let profile = |phone, strength| {
        let mut a = Accent::default();
        voiced(&mut a, phone, strength);
        let c = consonant(K);
        a.history.fill(c);
        for _ in 0..5 {
            a.pronounce(model(), c, class(K), strength);
        }
        a.shape
    };
    for back in [PALM, TRAP, KIT] {
        let dark = profile(back, 1.);
        assert!(dark.frication(9, 0.) > dark.frication(13, 0.));
        assert!(dark.turbulence()[0] > 0.);
    }
    for front in [FLEECE, PRICE, FACE] {
        let bright = profile(front, 1.);
        assert!(bright.frication(13, 0.) > bright.frication(9, 0.));
        assert!(bright.turbulence()[1] > 0.);
    }
    assert_eq!(profile(SCHWA, 1.).turbulence(), [0.; 2]);
    assert_eq!(profile(PALM, 0.).turbulence(), [0.; 2]);
    assert!(profile(TRAP, 1.).dorsal > profile(TRAP, 0.5).dorsal);
}

#[test]
fn quiet_closure_needs_a_real_burst_and_several_frames_of_evidence() {
    let mut a = Accent::default();
    voiced(&mut a, TRAP, 0.9);
    let mut pause = consonant(K);
    pause[0] = -5.;
    let mut p = class(SILENCE);
    p[SILENCE] = 0.8;
    p[K] = 0.2;
    a.history.fill(pause);
    for _ in 0..6 {
        assert_eq!(a.pronounce(model(), pause, p, 0.9), pause);
    }
    let mut burst = pause;
    burst[0] = 3.;
    a.history[FRAMES - 1] = burst;
    for _ in 0..3 {
        a.pronounce(model(), pause, p, 0.9);
    }
    assert!(a.shape.turbulence()[0] > 0.);
}

#[test]
fn carry_a_nurse_vowel_through_a_brief_ambiguous_frame_only() {
    let mut a = Accent::default();
    let v = voiced(&mut a, NURSE, 0.9);
    for alt in [DRESS, KIT, DRESS] {
        a.pronounce(model(), v, class(alt), 0.9);
        assert!(a.shape.front > 0.65);
    }
    let silent = model().center[SILENCE];
    for _ in 0..12 {
        a.pronounce(model(), silent, class(SILENCE), 0.9);
    }
    assert_eq!(a.nurse_evidence, 0.);
    voiced(&mut a, DRESS, 0.9);
    assert!(a.shape.front < 0.001);
}

#[test]
fn a_stressed_vowel_rises_once_and_a_gap_starts_a_new_contour() {
    let mut a = Accent::default();
    let m = model();
    let v = m.center[STRUT];
    a.history.fill(v);
    let mut track = Vec::new();
    for _ in 0..14 {
        a.pronounce(m, v, class(STRUT), 1.);
        track.push(a.pitch());
    }
    assert!(track[0] < 0. && track[13] > 0.25);
    assert!(track.windows(2).all(|ab| ab[1] >= ab[0]));
    for _ in 0..3 {
        a.pronounce(m, v, class(SCHWA), 1.);
    }
    a.pronounce(m, v, class(STRUT), 1.);
    assert_eq!(a.pitch(), track[0]);
    voiced(&mut a, STRUT, 0.9);
    let natural = a.pitch();
    voiced(&mut a, STRUT, 1.);
    assert!(a.pitch() > natural);
}

#[test]
fn dental_closure_and_r_tap_happen_once_per_consonant() {
    let m = model();
    let mut a = Accent::default();
    let mut levels = |phone: usize, tail: f32| {
        let mut f = m.center[phone];
        f[0] = 4.;
        a.history.fill(f);
        a.history[FRAMES - 1][0] = tail;
        std::array::from_fn::<_, 8, _>(|_| a.pronounce(m, f, class(phone), 1.)[0])
    };
    let dental = levels(DH, 6.);
    assert!(dental[0] < 4. && dental[1] < 4.);
    assert!(dental[2] > 4. && dental[3] > 4.);
    assert_eq!(dental[4..], [4.; 4]);
    let mut tap = levels(R, 6.);
    assert!(tap[2] < 4.);
    tap[2] = 4.;
    assert_eq!(tap, [4.; 8]);
    assert_eq!(levels(DH, 6.), dental);
    assert_eq!(levels(R, 0.), [4.; 8]);
}

#[test]
fn release_tracks_vocoder_delay_and_never_uses_stale_volume() {
    use super::super::{release::Release, vocoder::SAMPLES};
    let mut release = Release::default();
    let mut render = |next, level| {
        let mut out = [level; SAMPLES];
        release.apply(next, &mut out);
        out
    };
    let vowel = Shape {
        vowel: true,
        ..Shape::default()
    };
    let k = Shape {
        dorsal: 0.8,
        ..Shape::default()
    };
    let rest = Shape::default();
    let silence = [0.; SAMPLES];
    assert_eq!(render(k, 0.), silence);
    assert_eq!(render(vowel, 0.), silence);
    // The current block is still the vowel. A quiet /k/ follows it.
    assert_eq!(render(k, 0.08), [0.08; SAMPLES]);
    let air = render(rest, 0.);
    assert!(air.iter().all(|v| v.is_finite() && v.abs() < 0.15));
    assert!(air.iter().any(|v| v.abs() > 0.01));
    assert_eq!(render(rest, 0.)[SAMPLES - 1], 0.);
    assert_eq!(render(vowel, 0.), silence);
    render(k, 0.08);
    // An existing loud release needs no extra friction.
    assert_eq!(render(rest, 0.14), [0.14; SAMPLES]);
    for _ in 0..VOWEL_HOLD {
        assert_eq!(render(rest, 0.), silence);
    }
    render(k, 0.);
    assert_eq!(render(rest, 0.), silence);
}
