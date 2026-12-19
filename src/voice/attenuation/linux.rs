//! PulseAudio and PipeWire's Pulse server. Only playback *streams* have
//! their gains adjusted. Do not change the default sink or its mute state.
use super::sessions::{Mixer, Stream};
use serde_json::Value;
use std::process::{Command, Stdio};

pub(super) struct Platform;
impl Platform {
    pub fn new() -> Option<Self> {
        std::path::Path::new("/usr/bin/pactl")
            .is_file()
            .then_some(Self)
    }
}
fn pactl() -> Command {
    // A stalled server cannot leave the call worker waiting indefinitely.
    let mut command = Command::new("/usr/bin/timeout");
    command
        .args(["-k", "0.2s", "0.8s", "/usr/bin/pactl"])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}
fn number(value: &Value) -> Option<u32> {
    value
        .as_u64()
        .and_then(|v| v.try_into().ok())
        .or_else(|| value.as_str()?.parse().ok())
}
fn stream(row: &Value, own: u32) -> Option<Stream> {
    let props = &row["properties"];
    let pid = number(&props["application.process.id"])?;
    if pid == 0
        || pid == own
        || matches!(
            props["media.role"].as_str(),
            Some("phone" | "communication" | "event" | "notification" | "accessibility")
        )
    {
        return None;
    }
    let index = number(&row["index"])?;
    let client = number(&row["client"])?;
    let volume = row["volume"].as_object()?;
    // JSON object ordering is unrelated to the actual speaker order. Pass
    // one absolute (non-percent) Pulse volume per channel, in map order.
    let map = row["channel_map"].as_str()?;
    let levels = map
        .split(',')
        .map(|channel| {
            let v = number(&volume.get(channel.trim())?["value"])?;
            (v <= 0xff_ffff).then_some(v as f32)
        })
        .collect::<Option<Vec<_>>>()?;
    if levels.is_empty() || levels.len() != volume.len() || levels.len() > 32 {
        return None;
    }
    Some(Stream {
        id: format!("{index}/{client}/{pid}/{map}"),
        active: !row["mute"].as_bool()? && !row["corked"].as_bool().unwrap_or(false),
        levels,
    })
}

impl Mixer for Platform {
    fn streams(&mut self, _: bool) -> Option<Vec<Stream>> {
        let output = pactl()
            .args(["--format=json", "list", "sink-inputs"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let rows: Vec<Value> = serde_json::from_slice(&output.stdout).ok()?;
        let pid = std::process::id();
        Some(rows.iter().filter_map(|row| stream(row, pid)).collect())
    }
    fn write(&self, id: &str, levels: &[f32]) -> Option<Vec<f32>> {
        let index = id.split_once('/')?.0.parse::<u32>().ok()?;
        let applied: Vec<_> = levels.iter().map(|v| v.round()).collect();
        let ok = pactl()
            .arg("set-sink-input-volume")
            .arg(index.to_string())
            .args(applied.iter().map(|v| (*v as u32).to_string()))
            .stdout(Stdio::null())
            .status()
            .ok()?
            .success();
        ok.then_some(applied)
    }
}

#[cfg(test)]
mod tests {
    use super::super::sessions::Guard;
    use super::*;
    use serde_json::json;
    #[test]
    fn keep_channel_order_and_skip_own_and_system_streams() {
        let mut row = json!({
            "index":17,"client":"223","corked":false,"mute":false,
            "properties":{"application.process.id":"815","media.role":"game"},
            "channel_map":"front-right, front-left",
            "volume":{"front-left":{"value":32768},"front-right":{"value":65536}}
        });
        assert!(stream(&row, 815).is_none());
        let game = stream(&row, 822).unwrap();
        assert_eq!(game.levels, [65536., 32768.]);
        assert!(game.active);
        row["mute"] = json!(true);
        assert!(!stream(&row, 822).unwrap().active);
        row["properties"]["media.role"] = json!("phone");
        assert!(stream(&row, 822).is_none());
        row["properties"]["media.role"] = json!("game");
        row["channel_map"] = json!("mono");
        assert!(stream(&row, 822).is_none());
    }
    #[test]
    #[ignore = "requires the isolated null sink from tests/app-volume.sh"]
    fn isolated_game_volume_and_manual_override() {
        let server = std::env::var("PULSE_SERVER").unwrap();
        assert!(server.starts_with("unix:/tmp/haven-volume-") && server.ends_with("/pulse"));
        let mut backend = Platform::new().unwrap();
        let streams = backend.streams(true).unwrap();
        assert_eq!(streams.len(), 1);
        let id = &streams[0].id;
        let read = || Platform.streams(true).unwrap()[0].levels.clone();
        let mut guard = Guard::new(Platform);
        backend.write(id, &[65536., 32768.]).unwrap();
        assert!(guard.update(50, true));
        assert_eq!(read(), [32768., 16384.]);
        assert!(guard.update(0, true));
        assert_eq!(read(), [65536., 32768.]);
        assert!(guard.update(50, true));
        backend.write(id, &[25000., 12000.]).unwrap();
        assert!(guard.update(0, true));
        assert_eq!(read(), [25000., 12000.]);
        assert!(guard.update(60, true));
        drop(guard);
        assert_eq!(read(), [25000., 12000.]);
    }
}
