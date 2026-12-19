//! Browser recordings are often WebM/Opus or Ogg/Opus. Symphonia reads
//! both containers, but has no bundled Opus decoder. Reuse the voice
//! decoder and keep all soundboard data at the mixer's mono 48 kHz rate.
use super::{protocol, valid, RATE};
use std::io::Cursor;
use symphonia::{
    core::{
        audio::SampleBuffer,
        codecs::{CodecParameters, CODEC_TYPE_NULL, CODEC_TYPE_OPUS},
        errors::Error,
        formats::{FormatOptions, FormatReader},
        io::MediaSourceStream,
        probe::Hint,
    },
    default,
};
pub(super) const PLAY_LIMIT: usize = 30 * RATE as usize;
const MAX_FILE: u64 = 10 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Transient(&'static str),
    Invalid(&'static str),
}
use Problem::{Invalid, Transient};
const CORRUPT: Problem = Invalid("This file has no readable audio. Ask a manager to replace it.");
const UNSUPPORTED: Problem =
    Invalid("Unsupported audio format. Use MP3, WAV, Ogg or WebM with Opus.");
const TOO_LONG: Problem = Invalid("Choose a recording up to five minutes long.");
const TOO_LARGE: Problem = Invalid("Sound exceeds the 10 MiB download limit.");
impl Problem {
    pub(super) fn message(self) -> &'static str {
        match self {
            Transient(s) | Invalid(s) => s,
        }
    }
    pub(super) fn retryable(self) -> bool {
        matches!(self, Transient(_))
    }
}

pub(super) fn download(
    host: &str,
    token: &str,
    path: &str,
    editing: bool,
) -> Result<Vec<f32>, Problem> {
    if !valid(path) {
        return Err(Invalid("Invalid sound address."));
    }
    let mut res = protocol::http()
        .get(format!("{host}{path}"))
        .header("Authorization", format!("Bearer {token}"))
        .call()
        .map_err(|_| Transient("Couldn’t reach the sound library."))?;
    match res.status().as_u16() {
        200 => {}
        401 | 403 => return Err(Invalid("You no longer have access to this sound.")),
        404 | 410 => return Err(Invalid("Sound removed. Refresh the soundboard.")),
        429 => return Err(Transient("Server is busy. Try again in a moment.")),
        _ => return Err(Transient("The server didn’t return this sound.")),
    }
    let length = res
        .headers()
        .get("content-length")
        .and_then(|n| n.to_str().ok()?.parse::<u64>().ok());
    if length.is_some_and(|n| n > MAX_FILE) {
        return Err(TOO_LARGE);
    }
    let raw = res
        .body_mut()
        .with_config()
        .limit(MAX_FILE + 1)
        .read_to_vec()
        .map_err(|e| match e {
            ureq::Error::BodyExceedsLimit(_) => TOO_LARGE,
            _ => Transient("Download interrupted. Try again."),
        })?;
    if raw.len() as u64 > MAX_FILE {
        return Err(TOO_LARGE);
    }
    if raw.is_empty() {
        return Err(Transient("The server returned an empty sound."));
    }
    if editing {
        decode_limit(raw, path, 300)
    } else {
        read(raw, path, PLAY_LIMIT + 1, true)
    }
}

#[cfg(test)]
pub fn audio_file(host: &str, token: &str, path: &str) -> Result<Vec<f32>, Problem> {
    let mut samples = download(host, token, path, false)?;
    samples.truncate(PLAY_LIMIT);
    Ok(samples)
}
pub(super) fn decode(raw: Vec<u8>, path: &str) -> Result<Vec<f32>, Problem> {
    decode_limit(raw, path, 30)
}
pub(super) fn decode_limit(raw: Vec<u8>, path: &str, seconds: usize) -> Result<Vec<f32>, Problem> {
    read(raw, path, seconds.min(300) * RATE as usize, false)
}
fn read(raw: Vec<u8>, path: &str, limit: usize, clip: bool) -> Result<Vec<f32>, Problem> {
    let mut hint = Hint::new();
    if let Some((_, ext)) = path.rsplit_once('.') {
        hint.with_extension(&ext.to_ascii_lowercase());
    }
    let stream = MediaSourceStream::new(Box::new(Cursor::new(raw)), Default::default());
    let format = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let mut reader = default::get_probe()
        .format(&hint, stream, &format, &Default::default())
        .map_err(|_| UNSUPPORTED)?
        .format;
    // The first track in a WebM file may be video or an unsupported track.
    let track = reader
        .tracks()
        .iter()
        .find(|t| {
            let codec = t.codec_params.codec;
            codec == CODEC_TYPE_OPUS
                || (codec != CODEC_TYPE_NULL && default::get_codecs().get_codec(codec).is_some())
        })
        .ok_or(UNSUPPORTED)?;
    let id = track.id;
    if track.codec_params.codec == CODEC_TYPE_OPUS {
        let params = track.codec_params.clone();
        return read_opus(&mut *reader, &params, id, limit, clip);
    }
    let mut codec = default::get_codecs()
        .make(&track.codec_params, &Default::default())
        .map_err(|_| UNSUPPORTED)?;
    let mut pcm = Vec::new();
    let mut rate = 0;
    let mut seen = 0usize;
    let mut previous = 0.;
    let mut buffer = None;
    for _ in 0..60000 {
        let Ok(packet) = reader.next_packet() else {
            break;
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded = match codec.decode(&packet) {
            Ok(x) => x,
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *decoded.spec();
        let count = spec.channels.count();
        if count == 0
            || count > 8
            || !(8_000..=192_000).contains(&spec.rate)
            || decoded.capacity() > 384_000
        {
            return Err(UNSUPPORTED);
        }
        if rate != 0 && rate != spec.rate {
            return Err(CORRUPT);
        }
        rate = spec.rate;
        if buffer
            .as_ref()
            .is_none_or(|b: &SampleBuffer<f32>| b.capacity() < decoded.capacity() * count)
        {
            buffer = Some(SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        }
        let buf = buffer.as_mut().ok_or(CORRUPT)?;
        buf.copy_interleaved_ref(decoded);
        for frame in buf.samples().chunks_exact(count) {
            let sample = finite(frame.iter().sum::<f32>() / count as f32);
            // Keep only one mixed output, even for high-rate stereo files.
            while pcm.len() as u64 * rate as u64 <= seen as u64 * RATE as u64 {
                if pcm.len() >= limit {
                    return if clip { Ok(pcm) } else { Err(TOO_LONG) };
                }
                let gap = seen as u64 * RATE as u64 - pcm.len() as u64 * rate as u64;
                pcm.push(sample + (previous - sample) * (gap as f32 / RATE as f32));
            }
            previous = sample;
            seen += 1;
        }
    }
    if pcm.is_empty() {
        Err(CORRUPT)
    } else {
        Ok(pcm)
    }
}
fn finite(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(-1., 1.)
    } else {
        0.
    }
}

fn read_opus(
    reader: &mut dyn FormatReader,
    params: &CodecParameters,
    id: u32,
    limit: usize,
    clip: bool,
) -> Result<Vec<f32>, Problem> {
    let header = params
        .extra_data
        .as_deref()
        .filter(|d| d.len() >= 19 && d.starts_with(b"OpusHead"));
    if header.is_some_and(|d| d[9] == 0 || d[9] > 2 || d[18] != 0) {
        return Err(Invalid("Choose a mono or stereo Opus recording."));
    }
    let mut skip = header.map_or(params.delay.unwrap_or(0) as usize, |d| {
        u16::from_le_bytes([d[10], d[11]]) as usize
    });
    let mut decoder = opus::Decoder::new(RATE, opus::Channels::Mono).map_err(|_| UNSUPPORTED)?;
    if let Some(d) = header {
        let gain = i16::from_le_bytes([d[16], d[17]]);
        decoder.set_gain(gain as i32).map_err(|_| CORRUPT)?;
    }
    // A single Opus packet can represent at most 120 ms at 48 kHz.
    let mut frame = [0_f32; 5760];
    let mut pcm = Vec::new();
    for _ in 0..60000 {
        let Ok(packet) = reader.next_packet() else {
            break;
        };
        if packet.track_id() != id || packet.data.is_empty() {
            continue;
        }
        let Ok(n) = decoder.decode_float(&packet.data, &mut frame, false) else {
            continue;
        };
        let first = skip.min(n).max((packet.trim_start as usize).min(n));
        skip = skip.saturating_sub(n);
        let end = n.saturating_sub(packet.trim_end as usize).max(first);
        let remaining = limit.saturating_sub(pcm.len());
        if !clip && end - first > remaining {
            return Err(TOO_LONG);
        }
        pcm.extend(
            frame[first..end]
                .iter()
                .copied()
                .take(remaining)
                .map(finite),
        );
        if clip && pcm.len() == limit {
            break;
        }
    }
    if pcm.is_empty() {
        Err(CORRUPT)
    } else {
        Ok(pcm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lengthy_files_can_be_previewed_without_unbounded_decoding() {
        let raw = crate::sounds::upload::wave(&vec![0.1; RATE as usize * 2], 1).unwrap();
        assert_eq!(read(raw.clone(), "audio", 1000, true).unwrap().len(), 1000);
        assert_eq!(read(raw, "audio", 1000, false).unwrap_err(), TOO_LONG);
    }
    #[test]
    fn invalid_audio_is_distinct_from_connection_errors() {
        assert!(!decode(b"<!DOCTYPE html>".to_vec(), "ding.wav")
            .unwrap_err()
            .retryable());
        assert!(Transient("timeout").retryable());
    }
}
