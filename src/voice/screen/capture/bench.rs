use super::*;

#[test]
#[ignore = "manual desktop capture and VP8 benchmark"]
fn bench_realtime_share() {
    #[derive(Clone, Copy)]
    enum Scene {
        Still,
        Horizontal,
        Vertical,
    }
    let ctx = eg::Context::default();
    for (case, scene, detail) in [
        ("desktop", Scene::Still, false),
        ("motion", Scene::Horizontal, false),
        ("all_rows", Scene::Vertical, false),
        ("desktop_hd", Scene::Still, true),
        ("motion_hd", Scene::Horizontal, true),
        ("all_rows_hd", Scene::Vertical, true),
    ] {
        let source = Source::new().unwrap();
        let mut rx = source.subscribe().unwrap();
        let mut pump = Pump::default();
        let (w, h) = if detail { (2560, 1440) } else { (1920, 1080) };
        let mut input = frame::fixture(w, h);
        pump.step(&source, Some(input.clone()), &ctx).unwrap();
        source.start(detail);
        source.peers(1);
        pump.step(&source, None, &ctx).unwrap();
        assert!(frame::keyframe(&rx.try_recv().unwrap().data).unwrap());
        let mut times = vec![];
        let mut sent = 0;
        let mut since = Duration::ZERO;
        // Advance one capture tick per step. Copy the OS-owned input before
        // timing. Strips either touch a few lines or change every row.
        for n in 0..135 {
            let line = w as usize * 4;
            let colour = (n + 10) as u8;
            match scene {
                Scene::Still => {}
                Scene::Horizontal => {
                    let row = (n * 7 + 60) % (h as usize - 32);
                    input.vframe[row * line..(row + 32) * line].fill(colour);
                }
                Scene::Vertical => {
                    let left = (n * 7 + 60) % (w as usize - 32);
                    for row in input.vframe.chunks_exact_mut(line) {
                        row[left * 4..(left + 32) * 4].fill(colour);
                    }
                }
            }
            input.ts += 1;
            let frame = input.clone();
            since += Duration::from_nanos(1_000_000_000_u64.div_ceil(FPS.into()));
            let now = Instant::now();
            pump.last = Some(now - since);
            pump.step(&source, Some(frame), &ctx).unwrap();
            let elapsed = now.elapsed();
            if let Ok(sample) = rx.try_recv() {
                assert!(!sample.data.is_empty());
                since = Duration::ZERO;
                sent += usize::from(n >= 15);
            } else {
                assert!(matches!(scene, Scene::Still) && since < Duration::from_secs(1));
            }
            if n >= 15 {
                times.push(elapsed);
            }
        }
        eprintln!("share case={case} sent={sent}");
        crate::bench::report(case, times);
    }
}
