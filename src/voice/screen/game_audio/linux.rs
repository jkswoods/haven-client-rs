//! PulseAudio's single-stream monitor, also provided by pipewire-pulse.
//! Bind both ends explicitly. No system, default or microphone fallback.
use super::Application;
use serde_json::Value;
use std::{
    io::{ErrorKind, Read},
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Child, Command, Stdio},
};

fn pactl<T: serde::de::DeserializeOwned>(args: &[&str]) -> Option<T> {
    let output = Command::new("/usr/bin/timeout")
        .args(["-k", "0.2s", "1s", "/usr/bin/pactl", "--format=json"])
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}
fn rows(kind: &str) -> Option<Vec<Value>> {
    pactl(&["list", kind])
}

#[derive(PartialEq, Eq, Copy, Clone, Debug)]
enum Server {
    Pulse,
    PipeWire,
}
fn server(info: &Value) -> Option<Server> {
    // Pulse protocol 13 introduced direct monitoring of a sink input.
    // Do not offer a remote daemon or an unknown emulation.
    if info["is_local"] != "yes" || number(&info["server_protocol_version"])? < 13 {
        return None;
    }
    match info["server_name"].as_str()?.to_ascii_lowercase().as_str() {
        "pulseaudio" => Some(Server::Pulse),
        v if v.starts_with("pulseaudio (on pipewire ") => Some(Server::PipeWire),
        _ => None,
    }
}

fn number(n: &Value) -> Option<u32> {
    n.as_u64()
        .and_then(|v| v.try_into().ok())
        .or_else(|| n.as_str()?.parse().ok())
}
fn playback(item: &Value, server: Server) -> Option<Application> {
    let props = &item["properties"];
    let pid = number(&props["application.process.id"])?;
    if pid == std::process::id()
        || pid == 0
        || matches!(
            props["media.role"].as_str(),
            Some("event" | "phone" | "communication" | "notification" | "accessibility")
        )
    {
        return None;
    }
    let stream = number(&item["index"])?;
    // An index of 0 is valid for native PulseAudio. In pipewire-pulse
    // it can hit the device-wide monitor instead of a specific object.
    if server == Server::PipeWire
        && (stream == 0 || number(&props["object.serial"]) != Some(stream))
    {
        return None;
    }
    let client = number(&item["client"])?;
    if stream == u32::MAX || client == u32::MAX {
        return None;
    }
    let sink = number(&item["sink"])?;
    let instance = ((sink as u64) << 32) | (client as u64 + 1);
    let label = props["application.name"]
        .as_str()
        .or_else(|| props["application.process.binary"].as_str())?
        .to_owned();
    Some(Application {
        pid,
        stream,
        instance,
        label,
        active: false,
    })
}
pub(super) fn list() -> Vec<Application> {
    if !std::path::Path::new("/usr/bin/parec").is_file() {
        return Vec::new();
    }
    let Some(server) = pactl::<Value>(&["info"]).as_ref().and_then(server) else {
        return Vec::new();
    };
    rows("sink-inputs")
        .unwrap_or_default()
        .iter()
        .filter_map(|item| playback(item, server))
        .collect()
}
pub(super) struct Input {
    cmd: Child,
    socket: UnixStream,
    pending: Option<u8>,
}
impl Input {
    pub(super) fn open(app: &Application) -> Option<Self> {
        let sinks = rows("sinks")?;
        let sink = sinks
            .iter()
            .find(|s| number(&s["index"]) == Some((app.instance >> 32) as u32))?;
        let monitor = sink["monitor_source"].as_str()?.strip_suffix(".monitor")?;
        let server = server(&pactl(&["info"])?)?;
        if monitor.is_empty()
            || monitor != sink["name"].as_str()?
            || !rows("sink-inputs")?
                .iter()
                .any(|row| playback(row, server).as_ref() == Some(app))
        {
            return None;
        }
        let (socket, write) = UnixStream::pair().ok()?;
        socket.set_nonblocking(true).ok()?;
        let cmd = Command::new("/usr/bin/parec")
            .args([
                "--raw",
                "--rate=48000",
                "--format=s16le",
                "--channels=1",
                "--latency-msec=30",
                "--client-name=Haven Native",
                "--property=node.dont-fallback=true",
                "--property=node.dont-move=true",
                "--property=node.dont-reconnect=true",
                "--property=node.follow-default-target=false",
            ])
            .arg(format!("--device={monitor}.monitor"))
            .arg(format!("--monitor-stream={}", app.stream))
            .stdin(Stdio::null())
            .stdout(Stdio::from(OwnedFd::from(write)))
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut recording = Self {
            cmd,
            socket,
            pending: None,
        };
        if server == Server::PipeWire {
            // Check the server's target before reading a single byte. A
            // missing object must never turn into a speaker or mic capture.
            for _ in 0..12 {
                std::thread::sleep(std::time::Duration::from_millis(20));
                if recording.cmd.try_wait().ok()?.is_some() {
                    return None;
                }
                let outputs = rows("source-outputs")?;
                if let Some(rec) = outputs
                    .iter()
                    .map(|r| &r["properties"])
                    .find(|p| number(&p["application.process.id"]) == Some(recording.cmd.id()))
                {
                    return directed(rec, app.stream).then_some(recording);
                }
            }
            return None;
        }
        Some(recording)
    }
    pub(super) fn read(&mut self, buf: &mut [f32]) -> Option<usize> {
        if self.cmd.try_wait().ok()?.is_some() {
            return None;
        }
        let mut raw = [0; super::FRAME * 2];
        let start = usize::from(self.pending.is_some());
        if let Some(b) = self.pending {
            raw[0] = b
        }
        let len = match self.socket.read(&mut raw[start..2 * buf.len()]) {
            Ok(0) => return None,
            Ok(n) => n + start,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Some(0),
            Err(_) => return None,
        };
        self.pending = (len % 2 == 1).then(|| raw[len - 1]);
        for (sample, b) in buf.iter_mut().zip(raw[..len].as_chunks::<2>().0) {
            *sample = i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.;
        }
        Some(len / 2)
    }
}
fn directed(props: &Value, stream: u32) -> bool {
    let enabled = |key: &str| props[key] == true || props[key] == "true";
    stream != 0
        && number(&props["target.object"]) == Some(stream)
        && [
            "node.dont-fallback",
            "node.dont-move",
            "node.dont-reconnect",
        ]
        .iter()
        .all(|k| enabled(k))
        && !enabled("stream.capture.sink")
}
impl Drop for Input {
    fn drop(&mut self) {
        let _ = self.cmd.kill();
        let _ = self.cmd.wait();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_concrete_external_playback_streams_are_candidates() {
        let mut v = serde_json::json!({"index":4,"client":23,"sink":1,"properties":{"application.name":"Example","application.process.id":"12345"}});
        let a = playback(&v, Server::Pulse).unwrap();
        v["client"] = 5.into();
        assert_ne!(a, playback(&v, Server::Pulse).unwrap());
        v["properties"]["media.role"] = "phone".into();
        assert!(playback(&v, Server::Pulse).is_none());
        v["properties"]["media.role"] = "game".into();
        v["properties"]["application.process.id"] = std::process::id().into();
        assert!(playback(&v, Server::Pulse).is_none());
    }

    #[test]
    fn direct_monitor_has_no_device_fallback_and_no_ambiguous_stream_index() {
        use serde_json::json;
        let mut info = json!({"is_local":"yes","server_name":"PulseAudio (on PipeWire 1.0.5)","server_protocol_version":35});
        assert_eq!(server(&info), Some(Server::PipeWire));
        info["is_local"] = json!("no");
        assert_eq!(server(&info), None);
        let mut stream = json!({"index":0,"client":"12","sink":1,"properties":{"application.name":"App","application.process.id":"3333","object.serial":"0"}});
        assert!(playback(&stream, Server::Pulse).is_some());
        assert!(playback(&stream, Server::PipeWire).is_none());
        stream["index"] = json!(2);
        assert!(playback(&stream, Server::PipeWire).is_none());
        stream["properties"]["object.serial"] = json!("2");
        assert!(playback(&stream, Server::PipeWire).is_some());
        let mut props = json!({"target.object":"2","node.dont-fallback":"true","node.dont-move":true,"node.dont-reconnect":"true"});
        assert!(directed(&props, 2));
        assert!(!directed(&props, 3));
        props["stream.capture.sink"] = json!("true");
        assert!(!directed(&props, 2));
        props["stream.capture.sink"] = json!("false");
        props["node.dont-fallback"] = json!("false");
        assert!(!directed(&props, 2));
    }
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires the isolated null sink from tests/app-volume.sh"]
    fn isolated_game_capture_cannot_include_another_stream() {
        use std::{
            io::Write,
            time::{Duration, Instant},
        };
        let pulse = std::env::var("PULSE_SERVER").unwrap();
        assert!(pulse.starts_with("unix:/tmp/haven-volume-") && pulse.ends_with("/pulse"));
        // The script runs a silent playback stream in the private null sink.
        let blank = list().into_iter().next().expect("missing fixture");
        let mut other = Command::new("/usr/bin/pacat")
            .args([
                "--playback",
                "--raw",
                "--latency-msec=40",
                "--channels=1",
                "--rate=48000",
                "--format=s16le",
                "--device=test_game",
                "--property=media.role=game",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut tx = other.stdin.take().unwrap();
        let writer = std::thread::spawn(move || {
            // A constant, nonzero test buffer. No physical output is involved.
            let data = [0x20; 1920];
            for _ in 0..500 {
                if tx.write_all(&data).is_err() {
                    break;
                }
            }
        });
        let start = Instant::now();
        let signal = loop {
            if let Some(a) = list().into_iter().find(|a| a.pid == other.id()) {
                break a;
            }
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut silence = Input::open(&blank).unwrap();
        let mut tested = Input::open(&signal).unwrap();
        let mut silent = 0;
        let mut present = 0;
        let until = Instant::now() + Duration::from_secs(4);
        while Instant::now() < until && (silent < 9600 || present < 9600) {
            let mut samples = [0.; super::super::FRAME];
            let n = silence.read(&mut samples).unwrap();
            assert!(samples[..n].iter().all(|s| s.abs() < 0.01));
            silent += n;
            let n = tested.read(&mut samples).unwrap();
            present += samples[..n].iter().filter(|s| s.abs() > 0.05).count();
            std::thread::sleep(Duration::from_millis(3));
        }
        let _ = other.kill();
        let _ = other.wait();
        let _ = writer.join();
        assert!(silent >= 9600 && present >= 9600);
        assert!(Input::open(&signal).is_none());
    }
}
