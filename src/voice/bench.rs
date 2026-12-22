use super::*;
use std::hint::black_box;

#[test]
#[ignore = "manual microphone processing and Opus send benchmark"]
fn bench_realtime_voice() {
    // Exercise the same input path with and without a WebRTC subscriber.
    let speech = words::tests::phrase(7, false);
    let blocks = &speech.as_chunks::<FRAME>().0[3..38];
    for (case, muted, listener) in [
        ("alone", false, false),
        ("alone_muted", true, false),
        ("with_listener", false, true),
    ] {
        let controls = Controls::default();
        controls.mute.store(muted, Relaxed);
        let track = peer::track();
        let mut rx = listener.then(|| track.subscribe());
        let mut outgoing = OutgoingVoice::new().unwrap();
        outgoing
            .encoder
            .set_bitrate(opus::Bitrate::Bits(48_000))
            .unwrap();
        let mut processor = process::Processor::default();
        let mut times = vec![];
        for n in 0..550 {
            let mut block = blocks[n % blocks.len()];
            let start = Instant::now();
            processor.render(&mut block, &controls, false);
            outgoing.send(black_box(&track), &block, &controls).unwrap();
            let elapsed = start.elapsed();
            if let Some(rx) = &mut rx {
                assert!(!rx.try_recv().unwrap().data.is_empty());
            }
            if n >= 50 {
                times.push(elapsed);
            }
        }
        crate::bench::report(case, times);
    }
}
