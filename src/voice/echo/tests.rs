use super::super::process::{Input, Processor, Suppression};
use super::*;
use std::sync::atomic::Ordering::Relaxed;
fn signal(mut seed: u32, n: usize) -> Vec<f32> {
    let mut last = 0.;
    (0..n)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = seed as f32 / u32::MAX as f32 - 0.5;
            last = 0.71 * last + 0.29 * noise;
            last
        })
        .collect()
}
fn error(a: &Block, b: &Block) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>() / dot(b, b).max(1e-9)
}
#[test]
fn arbitrary_delays_and_reflections_survive_ring_wrap_and_volume_changes() {
    let samples = signal(275, SPAN + FRAME * 4 + 199);
    let mut reference = History::new();
    for part in samples.chunks(387) {
        reference.push(part, 0.8);
    }
    let mut filter = Filter::new();
    assert!(filter.snapshot(&reference));
    assert!(!filter.snapshot(&reference));
    for delay in [0, 1, 8, 13, 115, 1234, 5903, 13994, SPAN - FRAME] {
        let start = samples.len() - FRAME - delay;
        let mut echoed = std::array::from_fn(|i| samples[start + i] * 0.47);
        let energy = dot(&echoed, &echoed);
        filter.cancel(&mut echoed);
        assert!(dot(&echoed, &echoed) < energy * 0.001, "delay {delay}");
    }
    let mut reflection = std::array::from_fn(|i| {
        samples[samples.len() - FRAME - 307 + i] * 0.44
            + samples[samples.len() - FRAME - 821 + i] * 0.19
    });
    let power = dot(&reflection, &reflection);
    filter.cancel(&mut reflection);
    assert!(dot(&reflection, &reflection) < power * 0.03);
}
#[test]
fn independent_near_speech_is_preserved_and_silence_never_plays_the_reference() {
    let far = signal(123, SPAN);
    let local: Block = signal(58395, FRAME).try_into().unwrap();
    let mut r = History::new();
    r.push(&far, 1.);
    let mut f = Filter::new();
    f.snapshot(&r);
    let mut alone = local;
    f.cancel(&mut alone);
    assert_eq!(alone, local);
    let mut silent = [0.; FRAME];
    f.cancel(&mut silent);
    assert_eq!(silent, [0.; FRAME]);
    let mut both = std::array::from_fn(|i| local[i] * 0.4 + far[i + 555] * 0.68);
    let target = local.map(|x| x * 0.4);
    f.cancel(&mut both);
    assert!(error(&both, &target) < 0.015);
    r.clear();
    assert!(!f.snapshot(&r));
}
#[test]
fn reference_is_opt_in_post_gain_live_only_and_dropped_on_disable() {
    let c = Controls::default();
    assert!(c.mixer.lock().unwrap().echo.is_none());
    let mut settings = Input {
        echo_cancel: true,
        high_pass: false,
        suppression: Suppression::Off,
        automatic: false,
        threshold: -80,
        ..Default::default()
    };
    c.set_input(settings);
    let block: Block = signal(987, FRAME).try_into().unwrap();
    c.volume.store(50, Relaxed);
    c.mixer.lock().unwrap().preview.extend(block);
    let mut sound = [0.; FRAME];
    super::super::audio::render_output::<f32>(&c, None, &mut sound, 1, 48000);
    let mut processor = Processor::default();
    let mut echo = block.map(|x| x * 0.5);
    processor.render(&mut echo, &c, false);
    assert!(dot(&echo, &echo) < 1e-5);
    c.mute.store(true, Relaxed);
    let mut mic = block;
    processor.render(&mut mic, &c, false);
    assert_eq!(mic, [0.; FRAME]);
    settings.echo_cancel = false;
    c.set_input(settings);
    assert!(c.mixer.lock().unwrap().echo.is_none());
}
#[test]
#[ignore = "reports local voice processing time with synthetic echo"]
fn echo_worker_budget() {
    let far = signal(111, SPAN);
    let mut reference = History::new();
    reference.push(&far, 1.);
    let mut filter = Filter::new();
    filter.snapshot(&reference);
    let now = std::time::Instant::now();
    let mut peak = std::time::Duration::ZERO;
    for i in 0..100 {
        let mut block =
            std::array::from_fn(|j| far[i * 101 + j] * 0.5 + far[i * 101 + 485 + j] * 0.23);
        let began = std::time::Instant::now();
        filter.cancel(std::hint::black_box(&mut block));
        peak = peak.max(began.elapsed());
        std::hint::black_box(block);
    }
    eprintln!(
        "100 synthetic 20 ms blocks · mean {:?} · worst {:?}",
        now.elapsed() / 100,
        peak
    );
}
