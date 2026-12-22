use super::*;

#[test]
#[ignore = "manual soundboard trim window benchmark"]
fn bench_realtime_waveform() {
    for (case, seconds) in [("trim_call", 30), ("trim_file", 300)] {
        let pcm = (0..seconds * RATE)
            .map(|i| (i % 521) as f32 / 521.)
            .collect();
        let mut cut = Cut::new("example.wav".into(), "Example".into(), pcm, 1024).unwrap();
        let ctx = eg::Context::default();
        let palette = Palette::default();
        palette.apply(&ctx);
        let mut times = Vec::new();
        for n in 0..270 {
            let input = eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(666., 160.),
                )),
                time: Some(n as f64 / 60.),
                ..Default::default()
            };
            let now = Instant::now();
            let play = now - Duration::from_millis(n * 16);
            let output = ctx.run_ui(input, |ui| {
                cut.waveform(ui, palette, 5000, Some(play), false)
            });
            let shapes =
                std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
            let elapsed = now.elapsed();
            assert!(!shapes.is_empty());
            if n >= 30 {
                times.push(elapsed);
            }
        }
        crate::bench::report(case, times);
    }
}
