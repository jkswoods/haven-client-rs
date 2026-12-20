//! Only the selected PCM is exported. The original filename, file contents
//! outside the cut, and metadata never enter the multipart request.
use super::*;
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

pub(super) const DEFAULT_KIB: u32 = 1024;
const DENIED: &str = "You need Manage Soundboard permission on this server.";
pub(super) fn allowed(user: &Value) -> bool {
    crate::flag(user, "isAdmin")
        || crate::flag(user, "is_admin")
        || user["globalPermissions"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == "*" || v == "manage_soundboard"))
}
pub(super) fn clean_name(raw: &str) -> String {
    static INVALID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[^\p{L}\p{N}\p{M}\p{Extended_Pictographic}\p{Emoji_Modifier}\p{Regional_Indicator}\u{200D}\u{FE0F}#* _-]").unwrap()
    });
    let normalized = raw.nfc().collect::<String>();
    INVALID
        .replace_all(&normalized, "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(30)
        .collect::<String>()
        .trim()
        .to_string()
}

pub(super) fn max_ms(kib: u32, divisor: u32) -> u32 {
    let bytes = kib.clamp(1, 10240) * 1024 - 44;
    (bytes / (96 / divisor.clamp(1, 3))).min(30_000)
}
pub(super) fn size(ms: u32, divisor: u32) -> u32 {
    44 + ms * (96 / divisor.clamp(1, 3))
}

/// Smallest downsampling factor (highest rate) that fits the upload limit.
/// The editor limits its selection to max_ms(kib, 3).
pub(super) fn best_rate(ms: u32, kib: u32) -> u32 {
    (1..=3)
        .find(|&factor| ms <= max_ms(kib, factor))
        .unwrap_or(3)
}

/// Write mono signed PCM without tags. Short ramps prevent clicks at a cut.
/// A lower rate allows longer clips on servers with small upload limits.
pub(super) fn wave(samples: &[f32], divisor: u32) -> Result<Vec<u8>, String> {
    if !matches!(divisor, 1..=3) || samples.len() > 30 * RATE as usize || samples.is_empty() {
        return Err("Select up to 30 seconds of audio.".into());
    }
    let rate = RATE / divisor;
    let bytes = (samples.len() / divisor as usize * 2) as u32;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    let count = bytes as usize / 2;
    let edge = (rate as f32 * 0.003).max(1.);
    let mut audible = false;
    for (n, block) in samples.chunks_exact(divisor as usize).enumerate() {
        let x = block.iter().sum::<f32>() / divisor as f32;
        let fade = (n.min(count - n - 1) as f32 / edge).min(1.);
        let value = (x.clamp(-1., 1.) * fade * 32767.).round() as i16;
        audible |= value.unsigned_abs() > 3;
        out.extend_from_slice(&value.to_le_bytes());
    }
    if !audible {
        return Err("This selection is silent. Move the trim handles and try again.".into());
    }
    Ok(out)
}

pub(super) struct Receipt {
    pub added: bool,
    pub path: String,
    pub replaces: Option<String>,
    pub note: String,
}
pub(super) enum Change {
    Add {
        name: String,
        wav: Vec<u8>,
        level: u32,
        limit: u32,
    },
    Edit {
        original: Clip,
        name: String,
        level: u32,
        /// Omitted for rename and level-only changes. Preserve the original codec.
        wav: Option<Vec<u8>>,
        limit: u32,
    },
}
fn response(
    result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<Value, String> {
    let mut response =
        result.map_err(|_| "Connection lost. Refresh the sound list before trying again.")?;
    let code = response.status().as_u16();
    let value = response
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_json::<Value>()
        .unwrap_or(Value::Null);
    match code {
        200..=299 => Ok(value),
        401 => Err("Your session expired. Sign in and try again.".into()),
        403 => Err(DENIED.into()),
        409 => Err("That name is already taken.".into()),
        413 => Err("This file exceeds the server limit. Choose a shorter clip.".into()),
        507 => Err("The server is low on disk space. Ask an admin to free space, then try uploading again.".into()),
        _ if value["code"] == "LIMIT_FILE_SIZE" => {
            Err("This file exceeds the server limit. Choose a shorter clip.".into())
        }
        _ => Err(format!(
            "The server couldn’t save this sound (HTTP {code})."
        )),
    }
}
fn set_level(host: &str, token: &str, name: &str, level: u32) -> Result<(), String> {
    if name.is_empty() || matches!(name, "." | "..") || level > 100 {
        return Err("Invalid sound or volume.".into());
    }
    let mut url = url::Url::parse(host).map_err(|_| "Invalid server.")?;
    url.path_segments_mut()
        .map_err(|_| "Invalid server.")?
        .extend(["api", "sounds", name, "volume"]);
    let v = response(
        protocol::http()
            .put(url.as_str())
            .header("Authorization", format!("Bearer {token}"))
            .send_json(json!({"volume":level})),
    )?;
    if v["ok"] != true || v["name"] != name || v["volume"] != level {
        return Err("Haven didn’t confirm the volume change.".into());
    }
    Ok(())
}
fn send_wave(
    host: &str,
    token: &str,
    name: &str,
    wav: &[u8],
    limit: u32,
    replacing: Option<&Clip>,
) -> Result<String, String> {
    if name.is_empty() || clean_name(name) != name {
        return Err("Choose a valid sound name.".into());
    }
    if wav.len() > limit.clamp(1, 10240) as usize * 1024 || !wav.starts_with(b"RIFF") {
        return Err("Choose a shorter clip.".into());
    }
    // The Haven endpoint replaces an existing sound of the same name.
    // Recheck the full server list right before submitting an addition.
    let v = protocol::get_json(host, "/api/sounds", Some(token))?;
    let existing = v["sounds"]
        .as_array()
        .ok_or("Couldn’t check the sound library.")?;
    let normalized = name.to_lowercase();
    let mut matches = existing
        .iter()
        .filter(|c| clean_name(s(c, "name")).to_lowercase() == normalized);
    let first = matches.next();
    if let Some(original) = replacing {
        if !original.path.starts_with("/uploads/")
            || original.name != name
            || matches.next().is_some()
            || !first.is_some_and(|c| s(c, "name") == name && s(c, "url") == original.path)
        {
            return Err(CHANGED.into());
        }
    } else if first.is_some() {
        return Err("That name is already in use. Choose another to keep the original.".into());
    }
    let hash = Sha256::digest(wav)
        .iter()
        .take(16)
        .map(|v| format!("{v:02x}"))
        .collect::<String>();
    let boundary = format!("----Haven{hash}");
    let mut body=format!("--{boundary}\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\n{name}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"sound\"; filename=\"sound.wav\"\r\nContent-Type: audio/wav\r\n\r\n").into_bytes();
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let reply = response(
        protocol::http_for(Duration::from_secs(60))
            .post(format!("{host}/api/upload-sound"))
            .header("Authorization", format!("Bearer {token}"))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .send(&body),
    )?;
    let path = s(&reply, "url");
    if s(&reply, "name") != name || !path.starts_with("/uploads/") || !valid(path) {
        return Err("Upload not confirmed. Refresh the sound list before trying again.".into());
    }
    Ok(path.into())
}
const CHANGED: &str = "This sound changed. Refresh and try again.";
fn rename(host: &str, token: &str, old: &str, new: &str) -> Result<(), String> {
    if old.is_empty() || matches!(old, "." | "..") || new.is_empty() || clean_name(new) != new {
        return Err("Choose a valid sound name.".into());
    }
    let mut url = url::Url::parse(host).map_err(|_| "Invalid server.")?;
    url.path_segments_mut()
        .map_err(|_| "Invalid server.")?
        .extend(["api", "sounds", old]);
    let v = response(
        protocol::http()
            .patch(url.as_str())
            .header("Authorization", format!("Bearer {token}"))
            .send_json(json!({"newName":new})),
    )?;
    if v["ok"] != true || v["name"] != new {
        return Err("Haven didn’t confirm the new name. Refresh the list.".into());
    }
    Ok(())
}
impl Change {
    pub fn send(self, host: &str, token: &str) -> Result<Receipt, String> {
        match self {
            Self::Add {
                name,
                wav,
                level,
                limit,
            } => {
                let path = send_wave(host, token, &name, &wav, limit, None)?;
                let note = if level != 100 && set_level(host, token, &name, level).is_err() {
                    "Uploaded, but volume didn’t save. Check the level before playing.".to_owned()
                } else {
                    format!("Added {name} to server sounds.")
                };
                Ok(Receipt {
                    added: true,
                    path,
                    note,
                    replaces: None,
                })
            }
            Self::Edit {
                mut original,
                name,
                level,
                wav,
                limit,
            } => {
                let renaming = name != original.name;
                if level > 100 || name.is_empty() || !valid(&original.path) {
                    return Err(CHANGED.into());
                }
                if (renaming || wav.is_some()) && !original.path.starts_with("/uploads/") {
                    return Err("Save a copy to change built-in audio.".into());
                }
                let current = library(host, token)?;
                let mut same = current.iter().filter(|c| c.name == original.name);
                if !same.next().is_some_and(|c| {
                    c.path == original.path && (c.level - original.level).abs() < 0.001
                }) || same.next().is_some()
                {
                    return Err(CHANGED.into());
                }
                if renaming {
                    if current.iter().any(|c| {
                        c.path != original.path && c.name.to_lowercase() == name.to_lowercase()
                    }) {
                        return Err("That name is already taken.".into());
                    }
                    rename(host, token, &original.name, &name)?;
                    original.name = name.clone();
                }
                let mut path = original.path.clone();
                let mut replaces = None;
                if let Some(bytes) = wav {
                    path = send_wave(host, token, &name, &bytes, limit, Some(&original)).map_err(
                        |e| {
                            if renaming {
                                format!(
                                    "Renamed to {name}. Check the audio before trying again. {e}"
                                )
                            } else {
                                e
                            }
                        },
                    )?;
                    replaces = Some(original.path);
                }
                if level != (original.level * 100.).round() as u32 {
                    if let Err(e) = set_level(host, token, &name, level) {
                        if !renaming && replaces.is_none() {
                            return Err(e);
                        }
                        return Ok(Receipt {
                            added: false,
                            path,
                            replaces,
                            note: format!("Saved {name}. Volume did not save. {e}"),
                        });
                    }
                }
                Ok(Receipt {
                    added: false,
                    path,
                    replaces,
                    note: format!("Saved {name} for everyone at {level}%."),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adaptive_rate_changes_only_when_the_higher_rate_would_exceed_the_limit() {
        for limit in [256, 512, 1024, 2048, 10240] {
            for ms in 50..=max_ms(limit, 3) {
                let d = best_rate(ms, limit);
                assert!(size(ms, d) <= limit * 1024);
                assert!(d == 1 || size(ms, d - 1) > limit * 1024);
            }
        }
    }

    #[test]
    fn server_name_rules_and_permissions() {
        assert_eq!(
            clean_name("  cafe\u{301}    🏝️#1.wav \r\n "),
            "café 🏝️#1wav"
        );
        assert_eq!(clean_name("long".repeat(30).as_str()).chars().count(), 30);
        assert_eq!(clean_name("/.,:"), "");
        assert!(allowed(&json!({"isAdmin":true})));
        assert!(allowed(&json!({"globalPermissions":["manage_soundboard"]})));
        assert!(!allowed(&json!({"permissions":["manage_soundboard"]})));
        assert!(!allowed(&json!({"permissions":["use_soundboard"]})));
    }
    #[test]
    fn trim_size_header_and_edges_match_the_actual_file() {
        for limit in [256, 1024, 10240] {
            for divisor in [1, 2, 3] {
                let ms = max_ms(limit, divisor);
                let bytes = wave(&vec![0.6; ms as usize * 48], divisor).unwrap();
                assert_eq!(bytes.len(), size(ms, divisor) as usize);
                assert!(bytes.len() <= limit as usize * 1024);
                if ms < 30_000 {
                    assert!(size(ms + 1, divisor) > limit * 1024);
                }
                assert_eq!(&bytes[44..46], &[0, 0]);
                assert_eq!(&bytes[bytes.len() - 2..], &[0, 0]);
                let decoded = decode(bytes, "sound.wav").unwrap();
                assert!(decoded.len().abs_diff(ms as usize * 48) < 4);
                assert!((decoded[decoded.len() / 2] - 0.6).abs() < 0.001);
            }
        }
        assert!(wave(&[0.; 960], 1).is_err());
    }
}

#[test]
#[ignore = "requires a disposable local Manage Soundboard account and a regular member"]
fn native_sound_upload_round_trip() {
    let port = std::env::var("HAVEN_TEST_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let host = format!("http://127.0.0.1:{port}");
    let auth = crate::loopback::account(&host, "HAVEN_TEST_LOGIN");
    let token = s(&auth, "token");
    let other = crate::loopback::account(&host, "HAVEN_TEST_SECOND");
    let name = format!(
        "Chime 🎵 {}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    );
    let samples = crate::voice::test_audio::chime();
    let wav = wave(&samples[4800..19200], 1).unwrap();
    let add = || Change::Add {
        name: name.clone(),
        wav: wav.clone(),
        limit: DEFAULT_KIB,
        level: 61,
    };
    let receipt = add().send(&host, token).unwrap();
    let path = &receipt.path;
    let clip = || {
        library(&host, token)
            .unwrap()
            .into_iter()
            .find(|c| c.path == *path && c.name == name)
            .unwrap()
    };
    assert!((clip().level - 0.61).abs() < 0.001);
    let decoded = audio_file(&host, token, path).unwrap();
    assert_eq!(decoded.len(), 14400);
    assert!(add().send(&host, token).is_err());
    let initial = clip();
    let level = || Change::Edit {
        original: initial.clone(),
        name: name.clone(),
        level: 72,
        wav: None,
        limit: DEFAULT_KIB,
    };
    assert!(matches!(level().send(&host,s(&other,"token")),Err(e) if e==DENIED));
    assert!((clip().level - 0.61).abs() < 0.001);
    level().send(&host, token).unwrap();
    assert!((clip().level - 0.72).abs() < 0.001);
    assert!(path.starts_with("/uploads/"));
    assert_eq!(level().send(&host, token).err().as_deref(), Some(CHANGED));
    let renamed = format!("Tone {}", name.split_whitespace().last().unwrap());
    let edited = Change::Edit {
        original: clip(),
        name: renamed.clone(),
        level: 43,
        wav: Some(wave(&samples[7200..14400], 1).unwrap()),
        limit: DEFAULT_KIB,
    }
    .send(&host, token)
    .unwrap();
    assert_eq!(edited.replaces.as_ref(), Some(path));
    assert_ne!(edited.path, *path);
    let latest = library(&host, token).unwrap();
    assert!(latest
        .iter()
        .any(|c| c.name == renamed && c.path == edited.path && (c.level - 0.43).abs() < 0.001));
    assert!(!latest.iter().any(|c| c.name == name));
    assert_eq!(audio_file(&host, token, &edited.path).unwrap().len(), 7200);
    let mut url = url::Url::parse(&host).unwrap();
    url.path_segments_mut()
        .unwrap()
        .extend(["api", "sounds", &renamed]);
    let result = response(
        protocol::http()
            .delete(url.as_str())
            .header("Authorization", format!("Bearer {token}"))
            .call(),
    )
    .unwrap();
    assert_eq!(result["ok"], true);
    assert!(!library(&host, token)
        .unwrap()
        .iter()
        .any(|c| c.path == edited.path));
}
