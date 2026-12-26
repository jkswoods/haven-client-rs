//! The soundboard fetches the same authenticated library as Haven. A private
//! preview never enters the capture queue. Sharing requires manual playback
//! or an explicitly trained local voice trigger.
mod control;
pub(crate) use control::Surface;
mod deck;
mod decoder;
pub(crate) fn listen_file(bytes: Vec<u8>, extension: &str) -> Result<Vec<f32>, &'static str> {
    decoder::decode_limit(bytes, &format!("local.{extension}"), 300).map_err(|e| e.message())
}
#[cfg(test)]
pub use decoder::audio_file;
use decoder::{decode, decode_limit, Problem};
mod editor;
pub use editor::Note;
mod folders;
use folders::{Item, Page};
mod overlay;
mod panel;
pub(crate) mod platform;
mod radial;
mod talk;
mod toggles;
mod triggers;
mod upload;
use crate::{
    eg, icons as i, protocol, s,
    theme::{bold, Palette},
    voice::{
        audio::{self, Controls, RATE},
        ClipAudio, Voice,
    },
    widgets as w, App, C, R,
};
use std::{
    collections::HashMap,
    sync::{
        atomic::Ordering::Relaxed,
        mpsc::{self, Receiver},
        Arc,
    },
    time::{Duration, Instant},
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

pub fn decode_attachment(data: Vec<u8>, name: &str) -> Result<Vec<f32>, String> {
    decode_limit(data, name, 300).map_err(|e| e.message().to_owned())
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
    fn browser_recordings_work_in_the_library_and_editor() {
        // Mono 523 Hz Ogg and stereo 659 Hz WebM tones encoded with Opus.
        for (name, raw) in [
            (
                "note.ogg",
                include_bytes!("../tests/sound/note.ogg").as_slice(),
            ),
            (
                "note.webm",
                include_bytes!("../tests/sound/note.webm").as_slice(),
            ),
        ] {
            let pcm = decode(raw.to_vec(), name).expect(name);
            assert!((7200..10200).contains(&pcm.len()), "{name} {}", pcm.len());
            assert!(pcm.iter().all(|s| s.is_finite() && s.abs() <= 1.));
            assert!(pcm.iter().any(|s| s.abs() > 0.07));
            assert_eq!(pcm, decode_limit(raw.to_vec(), "audio.bin", 300).unwrap());
        }
    }
    #[test]
    fn bad_audio_is_rejected() {
        assert!(decode(vec![5u8; 2048], "invalid.mp3").is_err())
    }
}
