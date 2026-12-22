use super::*;
use std::hint::black_box;

#[test]
#[ignore = "manual cached clip launch and playback benchmark"]
fn bench_realtime_board() {
    let mut board = Board::default();
    let path = "/uploads/fixture.wav".to_string();
    board.list.push(Clip {
        path: path.clone(),
        name: "Fixture".into(),
        level: 0.8,
    });
    let data = vec![0.5; 30 * RATE as usize];
    board
        .cache
        .insert(path.clone(), Sample::Ready(Audio::decode(data)));
    let controls = Controls::default();
    let mut times = vec![];
    // Include the path lookup, personal/server gain and handoff to the mixer.
    for n in 0..130 {
        let now = Instant::now();
        controls.monitor_sound(black_box(&board).pcm(0).unwrap());
        let elapsed = now.elapsed();
        if n >= 10 {
            times.push(elapsed);
        }
    }
    crate::bench::report("board_start", times);
    let mut times = vec![];
    for n in 0..1500 {
        let now = Instant::now();
        let out = black_box(controls.output_block());
        let elapsed = now.elapsed();
        assert!((out[100] - 0.28).abs() < 1e-5);
        if n >= 30 {
            times.push(elapsed);
        }
    }
    crate::bench::report("board_mix", times);
}
