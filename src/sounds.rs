//! The soundboard fetches the same authenticated library as Haven. A private
//! preview never enters the capture queue. Sharing is a separate user action.
mod deck;
mod editor;
mod overlay;
mod panel;
mod platform;
mod radial;
mod upload;
use crate::{
    eg, icons as i, protocol, s,
    theme::{bold, Palette},
    voice::{
        audio::{self, Controls, RATE},
        Voice,
    },
    widgets as w, App, C, R,
};
use std::{
    collections::HashMap,
    io::Cursor,
    sync::{
        atomic::Ordering::Relaxed,
        mpsc::{self, Receiver},
        Arc,
    },
    time::{Duration, Instant},
};
use symphonia::{
    core::{audio::SampleBuffer, errors::Error, io::MediaSourceStream, probe::Hint},
    default,
};
#[derive(Clone)]
pub struct Clip {
    pub name: String,
    pub path: String,
    pub level: f32,
}
pub fn library(host: &str, token: &str) -> Result<Vec<Clip>, String> {
    let v = protocol::get_json(host, "/api/sounds", Some(token))?;
    Ok(v["sounds"]
        .as_array()
        .ok_or("Bad server sound list.")?
        .iter()
        .take(2000)
        .filter_map(|entry| {
            let path = s(entry, "url");
            if !valid(path) {
                return None;
            }
            Some(Clip {
                name: crate::chat::preview(s(entry, "name").trim(), 80),
                path: path.into(),
                level: entry["volume"].as_f64().unwrap_or(100.).clamp(0., 100.) as f32 * 0.01,
            })
        })
        .collect())
}
fn valid(path: &str) -> bool {
    (path.starts_with("/sounds/") || path.starts_with("/uploads/"))
        && path.len() < 512
        && !path.contains("..")
        && !path.contains(['\\', '?', '#', '%'])
        && path.matches('/').count() == 2
}
pub fn audio_file(host: &str, token: &str, path: &str) -> Result<Vec<f32>, String> {
    if !valid(path) {
        return Err("Unsafe sound path.".into());
    }
    let mut res = protocol::http()
        .get(format!("{host}{path}"))
        .header("Authorization", format!("Bearer {token}"))
        .call()
        .map_err(|_| "Could not reach the sound library.")?;
    if !res.status().is_success() {
        return Err("Sound unavailable on this server.".into());
    }
    let raw = res
        .body_mut()
        .with_config()
        .limit(10 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| "Sound exceeds 10 MiB or is unavailable.")?;
    decode(raw, path)
        .map_err(|_| "Unable to decode this sound. Try an MP3 or WAV clip.".to_string())
}
fn decode(raw: Vec<u8>, path: &str) -> Result<Vec<f32>, ()> {
    decode_limit(raw, path, 30)
}
fn decode_limit(raw: Vec<u8>, path: &str, seconds: usize) -> Result<Vec<f32>, ()> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(raw)), Default::default());
    let mut hint = Hint::new();
    if let Some((_, ext)) = path.rsplit_once('.') {
        hint.with_extension(ext);
    }
    let mut reader = default::get_probe()
        .format(&hint, stream, &Default::default(), &Default::default())
        .map_err(|_| ())?
        .format;
    let track = reader.default_track().ok_or(())?;
    let id = track.id;
    let mut codec = default::get_codecs()
        .make(&track.codec_params, &Default::default())
        .map_err(|_| ())?;
    let mut pcm = vec![];
    let mut rate = 0;
    let mut seen = 0usize;
    let mut previous = 0.;
    let limit = seconds * RATE as usize;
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
            return Err(());
        }
        if rate != 0 && rate != spec.rate {
            return Err(());
        }
        rate = spec.rate;
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);
        for frame in buf.samples().chunks_exact(count) {
            let x = frame.iter().sum::<f32>() / count as f32;
            let sample = if x.is_finite() { x.clamp(-1., 1.) } else { 0. };
            // Resample while decoding so long, high-rate sources don't need
            // a second, full-length allocation at the original sample rate.
            while pcm.len() as u64 * rate as u64 <= seen as u64 * RATE as u64 {
                if pcm.len() >= limit {
                    return Err(());
                }
                let gap = seen as u64 * RATE as u64 - pcm.len() as u64 * rate as u64;
                pcm.push(sample + (previous - sample) * (gap as f32 / RATE as f32));
            }
            previous = sample;
            seen += 1;
        }
    }
    if pcm.is_empty() {
        return Err(());
    }
    Ok(pcm)
}

pub use deck::Board;
use deck::*;
pub use overlay::Overlay;
fn wheel_label(name: &str, limit: usize) -> String {
    if name.chars().count() <= limit {
        return name.to_string();
    }
    let words: Vec<_> = name.split_whitespace().collect();
    if words.len() > 1 {
        let i = (1..words.len())
            .min_by_key(|i| {
                let a = words[..*i].join(" ").chars().count();
                let b = words[*i..].join(" ").chars().count();
                a.abs_diff(b)
            })
            .unwrap_or(1);
        return format!(
            "{}\n{}",
            crate::chat::preview(&words[..i].join(" "), limit),
            crate::chat::preview(&words[i..].join(" "), limit)
        );
    }
    crate::chat::preview(name, limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_site_only() {
        assert!(valid("/sounds/ding.mp3"));
        assert!(valid("/uploads/demo.wav"));
        for path in [
            "//other.test/a",
            "/sounds/../api",
            "/uploads/%2e%2e/",
            "/api/test",
            "/sounds/ding?token=x",
        ] {
            assert!(!valid(path))
        }
    }
    #[test]
    fn bad_audio_is_rejected() {
        assert!(decode(vec![5u8; 2048], "invalid.mp3").is_err())
    }
}
