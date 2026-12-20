//! Offline dataset preparation. Use exactly the same speech features as
//! the client. Input is a sequence of length-prefixed 16 kHz mono clips.
#![allow(dead_code)]
#[path = "../../src/voice/effects/neural/vocoder.rs"]
mod vocoder;

use std::io::{self, Read, Write};

fn main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut size = [0; 4];
    while input.read_exact(&mut size).is_ok() {
        let count = u32::from_le_bytes(size);
        assert!(count <= 12_000);
        let mut model = vocoder::Vocoder::default();
        // Drain one complete request before replying. A long utterance can
        // fill both pipe buffers if the two processes write simultaneously.
        let mut clip = vec![0; count as usize * 2 * vocoder::SAMPLES];
        input.read_exact(&mut clip)?;
        for pcm in clip.chunks_exact(2 * vocoder::SAMPLES) {
            let frame = std::array::from_fn(|n| i16::from_le_bytes([pcm[n * 2], pcm[n * 2 + 1]]));
            for value in model.analyse(&frame) {
                output.write_all(&value.to_le_bytes())?;
            }
        }
        output.flush()?;
    }
    Ok(())
}
