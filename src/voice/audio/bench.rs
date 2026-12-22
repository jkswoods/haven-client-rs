use super::*;
use std::{hint::black_box, time::Instant};

impl Controls {
    pub(crate) fn output_block(&self) -> Block {
        let mut out = [0.; FRAME];
        self.mixer.lock().unwrap().render(&mut out, 1, RATE, 1.);
        out
    }
}

#[test]
#[ignore = "manual native input callback benchmark"]
fn bench_realtime_input() {
    for (case, channels) in [("mic_mono", 1), ("mic_stereo", 2)] {
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let mut capture = Capture::new(tx);
        let data = (0..FRAME * channels)
            .map(|i| (i as f32 * 0.1).sin() * 0.4)
            .collect::<Vec<_>>();
        let mut times = vec![];
        for n in 0..2100 {
            let start = Instant::now();
            for chunk in data.chunks(128 * channels) {
                capture.write(black_box(chunk), black_box(channels), black_box(RATE));
            }
            let elapsed = start.elapsed();
            black_box(rx.try_recv().unwrap());
            if n >= 100 {
                times.push(elapsed);
            }
        }
        crate::bench::report(case, times);
    }
}
