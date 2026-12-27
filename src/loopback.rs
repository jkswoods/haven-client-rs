//! Optional smoke test for a disposable, pre-seeded local Haven instance.
//! Requires a test account that can post, edit and delete its own messages.
use super::protocol::*;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) mod browser;
mod relay;
use serde_json::{json, Value};
use std::{
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

/// Stock Haven accepts 15 Socket.IO connections per IP per minute.
/// Wait between scenarios so a multi-user call is never split across
/// windows, and the wait stays outside each scenario's own deadline.
pub(crate) fn reserve_sockets(count: usize) {
    use std::sync::Mutex;
    static WINDOW: Mutex<(Option<Instant>, usize)> = Mutex::new((None, 0));
    const INTERVAL: Duration = Duration::from_secs(62);
    let mut window = WINDOW.lock().unwrap();
    if let Some(since) = window.0 {
        if window.1 + count > 15 {
            std::thread::sleep(INTERVAL.saturating_sub(since.elapsed()));
            window.0 = None;
        } else if since.elapsed() >= INTERVAL {
            window.0 = None;
        }
    }
    if window.0.is_none() {
        *window = (Some(Instant::now()), 0);
    }
    window.1 += count;
}

pub(crate) fn wait(rx: &Receiver<Event>, event: &str, matches: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        match rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|_| panic!("Timed out waiting for {event}"))
        {
            Event::Failure(msg) => panic!("{msg}"),
            Event::Packet(v) if v[0] == "error-msg" => panic!(
                "Fixture server returned an error while waiting for {event}: {}",
                v[1]
            ),
            Event::Packet(v) if v[0] == event && matches(&v[1]) => return v[1].clone(),
            _ => {}
        }
    }
}

#[test]
#[ignore = "requires a disposable Haven server on loopback"]
fn native_text_round_trip() {
    reserve_sockets(1);
    let port = std::env::var("HAVEN_TEST_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let host = format!("http://127.0.0.1:{port}");
    let auth = account(&host, "HAVEN_TEST_LOGIN");
    let token = auth["token"].as_str().unwrap().to_owned();
    let (tx, rx) = mpsc::channel();
    let (cmd, commands) = commands();
    let join = std::thread::spawn(move || session(&host, token, tx, commands));
    let channels = wait(&rx, "channels-list", |_| true);
    let code = &channels
        .as_array()
        .unwrap()
        .iter()
        .find(|c| !super::flag(c, "is_dm") && !super::flag(c, "read_only"))
        .unwrap()["code"];
    let send = |name, body| cmd.send((name, body)).unwrap();
    send("enter-channel", json!({"code":code}));
    send("get-messages", json!({"code":code,"limit":20}));
    let history = wait(&rx, "message-history", |d| d["channelCode"] == *code);
    assert!(history["messages"].is_array());
    let hello = format!("Native round trip {}", std::process::id());
    send("send-message", json!({"code":code,"content":hello}));
    let msg = wait(&rx, "new-message", |d| d["message"]["content"] == hello);
    let id = &msg["message"]["id"];
    assert!(id.is_number());
    send(
        "edit-message",
        json!({"channelCode":code,"messageId":id,"content":"Updated"}),
    );
    let edited = wait(&rx, "message-edited", |d| d["messageId"] == *id);
    assert_eq!(edited["content"], "Updated");
    for event in ["add-reaction", "remove-reaction"] {
        send(event, json!({"messageId":id,"emoji":"👍"}));
        wait(&rx, "reactions-updated", |d| d["messageId"] == *id);
    }
    send("delete-message", json!({"channelCode":code,"messageId":id}));
    wait(&rx, "message-deleted", |d| d["messageId"] == *id);
    drop(cmd);
    join.join().unwrap().unwrap();
}

use super::voice::{Devices, Voice};
pub(crate) struct Endpoint {
    pub(crate) voice: Voice,
    pub(crate) rx: Receiver<Event>,
}
impl Endpoint {
    pub(crate) fn join(login_file: &str) -> Self {
        Self::join_with_relay(login_file, false)
    }
    fn join_with_relay(login_file: &str, server_relay: bool) -> Self {
        let port = std::env::var("HAVEN_TEST_PORT")
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let host = format!("http://127.0.0.1:{port}");
        let auth = account(&host, login_file);
        let token = auth["token"].as_str().unwrap().to_owned();
        assert_eq!(
            get_json(&host, "/api/ice-servers", Some(&token)).unwrap()["iceServers"],
            json!([]),
            "Use an isolated test server with external ICE services disabled"
        );
        let (tx, rx) = mpsc::channel();
        let (cmd, commands) = commands();
        let h = host.clone();
        let t = token.clone();
        std::thread::spawn(move || session(&h, t, tx, commands));
        let channels = wait(&rx, "channels-list", |_| true);
        let ch = channels
            .as_array()
            .unwrap()
            .iter()
            .find(|c| !super::flag(c, "is_dm") && c["voice_enabled"] != 0)
            .unwrap();
        cmd.send(("enter-channel", json!({"code":ch["code"]})))
            .unwrap();
        let voice = Voice::start(
            host,
            token,
            ch,
            auth["user"]["id"].as_i64().unwrap(),
            cmd,
            Devices {
                test_tone: true,
                server_relay,
                ..Default::default()
            },
            100,
        );
        Self { voice, rx }
    }
    fn pump_for(&mut self, other: &mut Self, ms: u64, hold: bool) -> u64 {
        let deadline = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < deadline {
            self.voice.audio.hold(hold);
            self.poll();
            other.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        other.voice.snapshot().audible
    }
    pub(crate) fn poll(&mut self) {
        self.poll_if(|_, _| true);
    }
    fn poll_if(&mut self, mut deliver: impl FnMut(&str, &Value) -> bool) {
        for evt in self.rx.try_iter() {
            match evt {
                Event::Packet(v) if v[0] == "error-msg" => {
                    panic!("Voice rejected by fixture: {}", v[1])
                }
                Event::ScreenAck(ack) => self.voice.screen.acknowledge(ack),
                Event::Reply(id, value) => {
                    self.voice.relay_reply(id, &value);
                }
                Event::Packet(v) => {
                    let event = v[0].as_str().unwrap_or_default();
                    if deliver(event, &v[1]) {
                        self.voice.receive(event, &v[1]);
                    }
                }
                Event::Failure(msg) => panic!("{msg}"),
                _ => {}
            }
        }
        let snap = self.voice.snapshot();
        assert!(
            snap.error.is_empty() && snap.warning.is_empty(),
            "{} {}",
            snap.error,
            snap.warning
        );
    }
}
#[test]
#[ignore = "requires two disposable accounts and a loopback-only Haven voice server"]
fn native_neural_call_and_muted_reminder() {
    use crate::voice::{
        audio::FRAME,
        effects::Preset,
        process::Suppression,
        words::{tests::reference_sentence, Model, Sensitivity},
    };
    reserve_sockets(2);
    let mut a = Endpoint::join("HAVEN_TEST_LOGIN");
    let mut b = Endpoint::join("HAVEN_TEST_SECOND");
    let deadline = Instant::now() + Duration::from_secs(15);
    while b.voice.snapshot().audible < 10 {
        a.pump_for(&mut b, 50, false);
        assert!(Instant::now() < deadline);
    }
    let mut settings = Devices {
        test_tone: true,
        warn_muted: true,
        ..Default::default()
    };
    settings.input.effect.preset = Preset::NeuralScouser;
    settings.input.suppression = Suppression::Off;
    a.voice.apply(&settings, 100, false);
    a.voice.mute(true);
    let input = a.voice.audio.clone();
    let output = b.voice.audio.clone();
    let phrase = || {
        *input.simulated_mic.lock().unwrap() = Some(
            reference_sentence()
                .as_chunks::<FRAME>()
                .0
                .iter()
                .copied()
                .collect(),
        );
    };
    let quiet = a.pump_for(&mut b, 400, false);
    phrase();
    let start = Instant::now();
    while !input.muted_speech() {
        assert_eq!(a.pump_for(&mut b, 50, false), quiet);
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "missed local reminder"
        );
    }
    assert!(input.silent());
    println!(
        "Local reminder at {} ms, no audible packets received",
        start.elapsed().as_millis()
    );
    input.dismiss_muted_speech();
    assert_eq!(a.pump_for(&mut b, 400, false), quiet);
    assert!(!input.muted_speech() && input.silent());
    output.mixer.lock().unwrap().drain_loopback(&mut Vec::new());
    phrase();
    a.voice.mute(false);
    let mut received = Vec::new();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
        a.pump_for(&mut b, 25, false);
        output.mixer.lock().unwrap().drain_loopback(&mut received);
    }
    assert!(b.voice.snapshot().audible > quiet + 60);
    assert!(Model::default()
        .test("Light up", Sensitivity::More, &received)
        .unwrap());
    println!("Recognised the phrase after Neural Scouser, Opus and WebRTC");
}

#[test]
#[ignore = "requires two disposable accounts and a loopback-only Haven voice server"]
fn native_voice_round_trip() {
    reserve_sockets(2);
    let mut a = Endpoint::join("HAVEN_TEST_LOGIN");
    let start = Instant::now();
    while !a.voice.snapshot().joined {
        a.poll();
        std::thread::sleep(Duration::from_millis(10));
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "First participant could not join"
        );
    }
    assert!(!a.voice.audio.clipping());
    a.voice.audio.enable_clips(true);
    let mut b = Endpoint::join("HAVEN_TEST_SECOND");
    assert_eq!(a.voice.code, b.voice.code);
    loop {
        a.poll();
        b.poll();
        let x = a.voice.snapshot();
        let y = b.voice.snapshot();
        if x.audible >= 20 && y.audible >= 20 {
            for snapshot in [&x, &y] {
                assert!(snapshot
                    .quality
                    .values()
                    .any(|q| q.recent() && q.packets >= 20));
            }
            println!(
                "Received {} and {} decoded samples, with {} and {} audible packets",
                x.received, y.received, x.audible, y.audible
            );
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(24),
            "Links {:?} {:?}, audio {} {}",
            x.links,
            y.links,
            x.received,
            y.received
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    // Silencing this participant affects only local playout. Their incoming
    // packets continue and our own outgoing voice stays audible.
    assert!(
        !a.voice.audio.clipping(),
        "a new participant must disarm clips"
    );
    assert!(a.voice.audio.recent_audio().is_err());
    let id = *a.voice.snapshot().quality.keys().next().unwrap();
    let before = (a.voice.snapshot().audible, b.voice.snapshot().audible);
    a.voice.set_level(
        id,
        crate::voice::Level {
            volume: 70,
            muted: true,
        },
    );
    a.pump_for(&mut b, 400, true);
    assert!(a.voice.snapshot().audible > before.0 + 4);
    assert!(b.voice.snapshot().audible > before.1 + 4);
    assert!(a
        .voice
        .audio
        .mixer
        .lock()
        .unwrap()
        .loopback_samples()
        .is_empty());
    a.voice.set_level(id, Default::default());
    a.pump_for(&mut b, 180, true);
    assert!(!a
        .voice
        .audio
        .mixer
        .lock()
        .unwrap()
        .loopback_samples()
        .is_empty());
    a.voice.mute(true);
    assert!(crate::sounds::Board::fixture_playback(&a.voice, false).is_err());
    let mut run = |ms| {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            a.poll();
            b.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        (a.voice.snapshot(), b.voice.snapshot())
    };
    let (first, second) = run(300);
    let (third, fourth) = run(420);
    assert_eq!(
        second.audible, fourth.audible,
        "muted peer sent non-silent frames"
    );
    assert!(
        third.audible > first.audible + 5,
        "other speaker was inadvertently muted"
    );
    let mut prefs = Devices {
        test_tone: true,
        ..Default::default()
    };
    // The separate local recorder must not become an input to the call.
    // Try to unmute via the same API as the keyboard shortcut while it runs.
    prefs.input.suppression = crate::voice::process::Suppression::Off;
    let take = crate::voice::recording::Recording::start(prefs.clone(), Some(&a.voice));
    a.voice.mute(false);
    assert!(a.voice.audio.private() && a.voice.audio.silent());
    let quiet = a.pump_for(&mut b, 300, true);
    assert_eq!(quiet, a.pump_for(&mut b, 530, true));
    take.stop();
    let deadline = Instant::now() + Duration::from_secs(2);
    let clip = loop {
        if let Some(result) = take.poll() {
            break result.unwrap();
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(clip.iter().any(|v| v.abs() > 0.03));
    assert!(!a.voice.audio.private() && a.voice.audio.silent());
    assert_eq!(quiet, a.pump_for(&mut b, 250, true));
    let audition = |sender: &mut Endpoint, listener: &mut Endpoint, sample, preset| {
        let mut devices = prefs.clone();
        devices.input.effect.preset = preset;
        let preview =
            crate::voice::test_audio::Test::audition(sample, devices, 75, Some(&sender.voice));
        preview
            .done
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert!(preview
            .controls
            .mixer
            .lock()
            .unwrap()
            .preview
            .iter()
            .any(|x| x.abs() > 0.03));
        assert!(!sender.voice.audio.private() && sender.voice.audio.silent());
        assert_eq!(quiet, sender.pump_for(listener, 300, true));
        preview.take.try_recv().ok()
    };
    let sample = audition(&mut a, &mut b, None, Preset::Bright).unwrap();
    assert!(audition(&mut a, &mut b, Some(sample), Preset::Robot).is_none());
    prefs.input.push = true;
    prefs.input.suppression = crate::voice::process::Suppression::Strong;
    a.voice.apply(&prefs, 65, true);
    a.voice.mute(false);
    let quiet = a.pump_for(&mut b, 320, false);
    assert_eq!(quiet, a.pump_for(&mut b, 420, false));
    assert!(
        a.pump_for(&mut b, 600, true) > quiet + 5,
        "push-to-talk did not open"
    );
    let quiet = a.pump_for(&mut b, 400, false);
    assert_eq!(quiet, a.pump_for(&mut b, 320, false));
    // Check the frequencies actually received after mic processing, Opus
    // encode, WebRTC delivery, jitter buffering and decode on the other end.
    use crate::voice::effects::Preset;
    prefs.input.suppression = crate::voice::process::Suppression::Off;
    for (preset, expected) in [
        (Preset::Deep, 374.58_f32),
        (Preset::Bright, 667.42),
        (Preset::Girl, 707.11),
        (Preset::Shrek, 374.58),
        (Preset::Helium, 1000.),
        (Preset::Monster, 314.98),
        (Preset::Ghost, 749.15),
        (Preset::Scouser, 500.),
        (Preset::EightBit, 500.),
        (Preset::Echo, 500.),
        (Preset::Robot, 571.),
        (Preset::Radio, 500.),
        (Preset::Alien, 0.),
        (Preset::Chorus, 0.),
        (Preset::Underwater, 0.),
        (Preset::Off, 500.),
    ] {
        prefs.input.effect.preset = preset;
        a.voice.apply(&prefs, 65, false);
        a.pump_for(&mut b, 620, true);
        let packets = b.voice.audio.mixer.lock().unwrap().loopback_samples();
        assert!(packets.len() >= 1920);
        let power = |samples: &[f32], hz: f32| {
            let angle = std::f32::consts::TAU * hz / 48000.;
            let (mut re, mut im) = (0., 0.);
            for (n, x) in samples.iter().enumerate() {
                let (s, c) = (n as f32 * angle).sin_cos();
                re += c * *x;
                im -= s * *x;
            }
            re.hypot(im) / samples.len() as f32
        };
        // A moving pitch has no single reference frequency. Check the
        // decoded speech band over short windows to avoid phase cancellation.
        if matches!(preset, Preset::Alien | Preset::Chorus | Preset::Underwater) {
            let mut peak = 0_f32;
            for frame in packets.as_chunks::<960>().0 {
                for hz in (300..=700).step_by(25) {
                    peak = peak.max(power(frame, hz as f32));
                }
            }
            assert!(peak > 0.015, "Missing {preset:?} after decode");
            println!("Remote {preset:?} moving pitch measured {peak:.3}");
            continue;
        }
        let level = power(&packets, expected);
        assert!(level > 0.015, "Missing {preset:?} at {expected} Hz");
        if preset.pitch_range().is_some() {
            assert!(
                level > power(&packets, 500.) * 3.,
                "Pitch not shifted for {preset:?}"
            );
        }
        println!("Remote {preset:?} {expected} Hz measured {level:.3}");
    }
    // Separate tones let us check the *received* soundboard volume even
    // while the 500 Hz synthetic mic is speaking. No OS device is opened.
    let clip: Vec<_> = (0..48_000 * 6)
        .map(|i| 0.24 * (std::f32::consts::TAU * (i % 48) as f32 / 48.).sin())
        .collect();
    let received = |listener: &Endpoint, hz: f32| {
        let samples = listener
            .voice
            .audio
            .mixer
            .lock()
            .unwrap()
            .loopback_samples();
        assert!(samples.len() >= 1920);
        let mut energy = 0.;
        for frame in samples.as_chunks::<960>().0 {
            let (mut re, mut im) = (0., 0.);
            for (i, x) in frame.iter().enumerate() {
                let (s, c) = (std::f32::consts::TAU * hz * i as f32 / 48_000.).sin_cos();
                re += x * c;
                im += x * s;
            }
            energy += re.hypot(im);
        }
        energy / samples.len() as f32
    };
    b.voice.mute(true);
    assert!(a.voice.play(clip.into()));
    a.pump_for(&mut b, 1000, false);
    let full = received(&b, 1000.);
    assert!(
        full > 0.075,
        "No unducked clip reached the listener: {full}"
    );
    b.voice.mute(false);
    a.pump_for(&mut b, 600, false);
    let remote = received(&b, 1000.) / full;
    assert!(
        (0.15..0.40).contains(&remote),
        "Remote speech ratio {remote}"
    );
    b.voice.mute(true);
    a.pump_for(&mut b, 1000, false);
    assert!(received(&b, 1000.) / full > 0.8, "Clip did not recover");
    a.pump_for(&mut b, 640, true);
    let local = received(&b, 1000.) / full;
    assert!((0.15..0.40).contains(&local), "Mic speech ratio {local}");
    assert!(received(&b, 500.) > 0.04, "The mic was also attenuated");
    prefs.playback.duck_soundboard = false;
    a.voice.apply(&prefs, 65, false);
    a.pump_for(&mut b, 790, true);
    let off = received(&b, 1000.) / full;
    assert!(off > 0.8, "Disabling ducking did not restore full level");
    println!("Received clip gain during remote speech {remote:.2}, mic speech {local:.2}, disabled {off:.2}");
    a.voice.stop_sound();
    b.voice.mute(false);
    prefs.playback.duck_soundboard = true;
    prefs.input.effect.preset = Preset::Robot;
    a.voice.apply(&prefs, 65, false);
    let quiet = a.pump_for(&mut b, 380, false);
    // Private playback cannot reach the peer. A deliberate share bypasses
    // the mic gate and denoiser, but never mute or deafen.
    crate::sounds::Board::fixture_playback(&a.voice, true).unwrap();
    assert_eq!(
        quiet,
        a.pump_for(&mut b, 660, false),
        "private preview leaked into the call"
    );
    crate::sounds::Board::fixture_playback(&a.voice, false).unwrap();
    assert!(
        a.pump_for(&mut b, 660, false) > quiet + 6,
        "soundboard never reached the peer"
    );
    a.voice.deafen(true);
    assert!(crate::sounds::Board::fixture_playback(&a.voice, false).is_err());
    a.voice.deafen(false);
    assert_eq!(
        a.voice
            .audio
            .volume
            .load(std::sync::atomic::Ordering::Relaxed),
        65
    );
    // Trigger the same callback as a lost output during a real connection.
    // Recovery may restore playout, but never reopens the mic automatically.
    prefs.input.push = false;
    prefs.input.effect.preset = Preset::Off;
    prefs.playback.deafen_on_disconnect = true;
    a.voice.apply(&prefs, 65, false);
    let before = b.voice.snapshot().audible;
    assert!(a.pump_for(&mut b, 440, false) > before + 5);
    a.voice.audio.simulate_output_loss();
    assert!(a.voice.audio.unavailable() && a.voice.audio.silent());
    let after = a.pump_for(&mut b, 520, false);
    assert!(b
        .voice
        .roster
        .iter()
        .any(|u| u["isMuted"] == true && u["isDeafened"] == true));
    a.voice.mute(false);
    assert_eq!(after, a.pump_for(&mut b, 350, true));
    a.voice
        .audio
        .output_fault
        .store(false, std::sync::atomic::Ordering::Release);
    assert!(a.voice.audio.device_notice().is_some());
    a.voice.deafen(false);
    assert_eq!(after, a.pump_for(&mut b, 400, true));
    a.voice.mute(false);
    assert!(a.voice.audio.device_notice().is_none());
    assert!(a.pump_for(&mut b, 500, false) > after + 5);
    drop(b);
    let leave = Instant::now();
    while !a.voice.snapshot().links.is_empty() {
        a.poll();
        std::thread::sleep(Duration::from_millis(15));
        assert!(
            leave.elapsed() < Duration::from_secs(5),
            "peer leak after leaving"
        );
    }
}

#[test]
#[ignore = "requires the standard themes and timestamp plugin from a local Haven fixture"]
fn native_haven_extensions() {
    use super::extensions::{catalog, runtime::Engine};
    let port = std::env::var("HAVEN_TEST_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let host = format!("http://127.0.0.1:{port}");
    let all = catalog::server_items(&host, true).unwrap();
    assert!(!all.is_empty());
    let mut applied = 0;
    for t in all.iter().filter(|t| !t.blocked) {
        let css = catalog::download(&host, &t.file).unwrap();
        if css.contains("--bg-primary") {
            super::theme::Palette::from_css(&css).unwrap();
            applied += 1;
        }
    }
    assert!(applied > 0);
    let scripts = catalog::server_items(&host, false).unwrap();
    let plugin = scripts
        .iter()
        .find(|p| p.file == "MessageTimestamps.plugin.js")
        .unwrap();
    let body = catalog::download(&host, &plugin.file).unwrap();
    let vm = Engine::new().unwrap();
    let result=vm.evaluate(&json!({"name":"MessageTimestamps","source":body,"snapshot":{"messages":[{"id":1,"content":"Sample","created_at":"2024-01-01T01:20:16Z"}]}}).to_string()).unwrap();
    let label = result["badges"]["1"].as_str().unwrap();
    assert!(label.ends_with(" ago"));
    println!("Applied {applied} server palettes. Unmodified plugin wrote a relative time label.");
    assert_eq!(
        vm.evaluate(r#"{"stop":true}"#).unwrap()["badges"],
        json!({})
    );
}

#[test]
#[ignore = "requires a local Haven sound library"]
fn soundboard_offline_playback() {
    use super::sounds;
    let port = std::env::var("HAVEN_TEST_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let host = format!("http://127.0.0.1:{port}");
    let auth = account(&host, "HAVEN_TEST_LOGIN");
    let token = auth["token"].as_str().unwrap();
    let list = sounds::library(&host, token).unwrap();
    assert!(!list.is_empty());
    for clip in &list {
        let pcm = sounds::audio_file(&host, token, &clip.path).unwrap();
        assert!(pcm.iter().any(|x| x.abs() > 0.001));
    }
    println!(
        "Decoded {} soundboard clips without opening audio devices",
        list.len()
    );
}

#[test]
#[ignore = "requires a disposable Haven server with uploads enabled"]
fn native_attachment_round_trip() {
    use super::files;
    let host = format!(
        "http://127.0.0.1:{}",
        std::env::var("HAVEN_TEST_PORT")
            .unwrap()
            .parse::<u16>()
            .unwrap()
    );
    let auth = account(&host, "HAVEN_TEST_LOGIN");
    let token = auth["token"].as_str().unwrap();
    let file = std::path::Path::new("assets/icon.png");
    let msg = files::upload(&host, token, file).unwrap();
    let meta = files::parse(&msg).unwrap();
    let download = files::download(&host, token, &meta.path).unwrap();
    let result = image::load_from_memory(&download).unwrap();
    assert_eq!(result.width(), 512);
    assert_eq!(result.height(), 512);
}

// One authenticated session per fixture account, shared across tests in this
// process. Repeated test cases should not consume extra sign-in attempts.
pub(crate) fn account(host: &str, name: &str) -> Value {
    use std::sync::OnceLock;
    static ONE: OnceLock<Value> = OnceLock::new();
    static TWO: OnceLock<Value> = OnceLock::new();
    static THREE: OnceLock<Value> = OnceLock::new();
    let slot = match name {
        "HAVEN_TEST_LOGIN" => &ONE,
        "HAVEN_TEST_SECOND" => &TWO,
        "HAVEN_TEST_THIRD" => &THREE,
        _ => panic!("Unknown fixture account"),
    };
    slot.get_or_init(|| {
        let body: Value =
            serde_json::from_slice(&std::fs::read(std::env::var_os(name).unwrap()).unwrap())
                .unwrap();
        login(host, false, body).unwrap()
    })
    .clone()
}

// Drive the application state machines with actual Socket.IO packets. Test
// builds use their own temporary preferences and never reach an installed app.
pub(crate) fn desktop_fixture(account_var: &str) -> super::App {
    let host = format!(
        "http://127.0.0.1:{}",
        std::env::var("HAVEN_TEST_PORT")
            .unwrap()
            .parse::<u16>()
            .unwrap()
    );
    let auth = account(&host, account_var);
    let token = auth["token"].as_str().unwrap().to_owned();
    let body: Value =
        serde_json::from_slice(&std::fs::read(std::env::var_os(account_var).unwrap()).unwrap())
            .unwrap();
    let (tx, rx) = mpsc::channel();
    let (cmd, commands) = commands();
    let mut app = super::App {
        host: host.clone(),
        identity: auth["user"].clone(),
        token: token.clone(),
        user: super::s(&body, "username").into(),
        rx: Some(rx),
        tx: Some(cmd),
        ..Default::default()
    };
    app.dm.derive(super::s(&body, "password").into());
    std::thread::spawn(move || session(&host, token, tx, commands));
    app
}
pub(crate) fn until(
    a: &mut super::App,
    label: &str,
    mut condition: impl FnMut(&mut super::App) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        for _ in 0..60 {
            let Some(event) = a.rx.as_ref().and_then(|rx| rx.try_recv().ok()) else {
                break;
            };
            if let Event::Packet(v) = &event {
                if v[0] == "error-msg" {
                    panic!("Fixture refused {label}: {}", v[1])
                }
            }
            a.receive(event);
        }
        a.unlock_messages();
        a.poll_files();
        if condition(a) {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "Timed out waiting for {label}. {} {} {}",
                a.status,
                a.dm.reason(&a.active),
                a.files.note
            )
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
#[test]
#[ignore = "requires two disposable accounts with DM and key storage enabled"]
fn native_dm_round_trip() {
    reserve_sockets(3);
    use super::{dm, files};
    let mut a = desktop_fixture("HAVEN_TEST_LOGIN");
    let mut b = desktop_fixture("HAVEN_TEST_SECOND");
    until(&mut a, "first account and keys", |c| {
        c.connected && c.dm.fixture_key()
    });
    until(&mut b, "second account and keys", |c| {
        c.connected && c.dm.fixture_key()
    });
    let aid = a.identity["id"].as_i64().unwrap();
    let bid = b.identity["id"].as_i64().unwrap();
    assert_ne!(aid, bid);
    a.start_dm(bid);
    until(&mut a, "DM creation", |a| {
        a.active["dm_target"]["id"] == bid && a.can_post() && !a.nav.loading
    });
    b.start_dm(aid);
    until(&mut b, "DM recipient", |b| {
        b.active["dm_target"]["id"] == aid && b.can_post() && !b.nav.loading
    });
    assert_eq!(a.active["code"], b.active["code"]);
    let original = format!("private hello 👋 {}", std::process::id());
    a.draft = original.clone();
    a.submit();
    until(&mut a, "encrypted message confirmed", |a| {
        !a.outbox.has_work()
    });
    until(&mut b, "decrypted text", |b| {
        b.messages.iter().any(|m| dm::readable(m) == original)
    });
    let msg = b
        .messages
        .iter()
        .find(|m| dm::readable(m) == original)
        .unwrap()
        .clone();
    assert_eq!(msg["_opened"], true);
    let message_id = msg["id"].as_i64().unwrap();
    let mut edit =
        json!({"channelCode":a.active["code"],"messageId":message_id,"content":"amended 🔑"});
    a.protect(&mut edit).unwrap();
    assert!(!edit["content"].as_str().unwrap().contains("amended"));
    a.emit("edit-message", edit);
    until(&mut b, "encrypted edit", |b| {
        b.messages
            .iter()
            .any(|m| m["id"] == message_id && dm::readable(m) == "amended 🔑")
    });
    b.draft = "picture attached".into();
    b.nav.reply = b.messages.iter().find(|m| m["id"] == message_id).cloned();
    b.files.pending = Some(files::Pending::Disk("assets/icon.png".into()));
    b.submit();
    until(&mut b, "private upload", |b| !b.files.busy());
    assert!(b.files.note.is_empty(), "{}", b.files.note);
    until(&mut b, "encrypted file confirmed", |b| !b.outbox.has_work());
    let sent = |m: &&Value| {
        m["reply_to"] == message_id && dm::readable(m).starts_with("picture attached\n")
    };
    until(&mut a, "encrypted reply", |a| {
        a.messages.iter().any(|m| sent(&m))
    });
    let reply = a.messages.iter().find(sent).unwrap();
    assert_eq!(dm::readable(&reply["replyContext"]), "amended 🔑");
    let file = files::parse(dm::readable(reply).lines().nth(1).unwrap()).unwrap();
    assert!(file.image && file.encrypted);
    let blob = files::download(&a.host, &a.token, &file.path).unwrap();
    assert!(!blob.starts_with(b"\x89PNG"));
    let data = a.dm.cipher(&a.active).unwrap().open(&blob).unwrap();
    assert_eq!(
        data.as_slice(),
        include_bytes!("../assets/icon.png").as_slice()
    );
    let reply_id = reply["id"].clone();
    drop(a);
    let mut restored = desktop_fixture("HAVEN_TEST_LOGIN");
    until(&mut restored, "restored key backup", |c| {
        c.connected && c.dm.fixture_key()
    });
    restored.start_dm(bid);
    until(&mut restored, "unlocked history", |c| {
        c.messages
            .iter()
            .any(|m| m["id"] == reply_id && m["_opened"] == true)
    });
    let entry = restored
        .messages
        .iter()
        .find(|m| m["id"] == reply_id)
        .unwrap();
    assert_eq!(dm::readable(&entry["replyContext"]), "amended 🔑");
    assert!(!restored.addons.enabled());
}

#[test]
#[ignore = "requires a loopback channel with full member visibility, server art, a custom emoji and two test accounts"]
fn native_member_and_media_round_trip() {
    reserve_sockets(2);
    use super::{eg, media::Load, people::Status};
    let ctx = eg::Context::default();
    let mut a = desktop_fixture("HAVEN_TEST_LOGIN");
    let mut b = desktop_fixture("HAVEN_TEST_SECOND");
    until(&mut a, "member list and server art", |a| {
        a.connected && !a.people.is_empty() && !a.nav.icon.is_empty()
    });
    until(&mut b, "second member", |b| b.connected);
    let id = b.identity["id"].clone();
    until(&mut a, "online member", |a| {
        a.person(&id)
            .is_some_and(|v| a.status_of(v) == Status::Online)
    });
    assert!(a.people.iter().any(|u| a.status_of(u) == Status::Offline));
    assert!(a.people.iter().any(|u| u["role"]["name"].is_string()));
    b.emit(
        "set-status",
        json!({"status":"away","statusText":"Away for the test"}),
    );
    until(&mut a, "away member", |a| {
        a.person(&id)
            .is_some_and(|v| a.status_of(v) == Status::Away)
    });
    a.open_profile(id.as_i64().unwrap());
    until(&mut a, "profile detail", |a| {
        a.profiles
            .card
            .as_ref()
            .is_some_and(|u| u["roles"].is_array() && u["avatar"].is_string())
    });
    b.emit("set-status", json!({"status":"invisible","statusText":""}));
    until(&mut a, "invisible member", |a| {
        a.person(&id)
            .is_some_and(|v| a.status_of(v) == Status::Offline)
    });
    b.emit("set-status", json!({"status":"online","statusText":""}));
    until(&mut a, "online again", |a| {
        a.person(&id)
            .is_some_and(|v| a.status_of(v) == Status::Online)
    });
    until(&mut a, "server media", |a| {
        a.media.poll(&ctx);
        let Some((_, path)) = a.media.emojis.first() else {
            return false;
        };
        let profile = a.profiles.card.as_ref().unwrap();
        a.profile_picture(&ctx, &a.nav.icon, 128).is_some()
            && a.profile_picture(&ctx, super::s(profile, "avatar"), 128)
                .is_some()
            && matches!(a.media.image(&ctx, path, None, 96, true), Load::Ready(_))
    });
    drop(b);
    until(&mut a, "signed out member", |a| {
        a.person(&id)
            .is_some_and(|v| a.status_of(v) == Status::Offline)
    });
}

#[test]
#[ignore = "needs three disposable loopback accounts with group DMs enabled"]
fn native_group_round_trip() {
    reserve_sockets(4);
    use super::{dm, files, flag, s};
    let mut a = desktop_fixture("HAVEN_TEST_LOGIN");
    let mut b = desktop_fixture("HAVEN_TEST_SECOND");
    let mut c = desktop_fixture("HAVEN_TEST_THIRD");
    for app in [&mut a, &mut b, &mut c] {
        until(app, "encryption and signing keys", |c| {
            c.connected && c.dm.fixture_key() && c.fixture_signer()
        });
    }
    let name = "Weekend crew";
    a.emit(
        "start-group-dm",
        json!({"userIds":[b.identity["id"],c.identity["id"]],"name":name}),
    );
    until(&mut a, "created group", |c| {
        flag(&c.active, "is_group") && s(&c.active, "name") == name
    });
    let code = a.active["code"].clone();
    for app in [&mut b, &mut c] {
        if let Some(ch) = app.channels.iter().find(|ch| ch["code"] == code).cloned() {
            app.select(ch);
        } else {
            app.emit("accept-group-dm", json!({"code":code}));
        }
        until(app, "joined group", |app| app.active["code"] == code);
    }
    a.request_partner();
    until(&mut a, "joined membership", |a| {
        a.active["group_members"]
            .as_array()
            .is_some_and(|v| v.len() >= 2)
    });
    until(&mut a, "group epoch", |a| {
        a.fixture_share();
        a.can_post()
    });
    for app in [&mut b, &mut c] {
        app.request_partner();
        until(app, "verified group key", |app| {
            app.can_post() && !app.nav.loading
        });
    }
    let text = format!("Signed message 🔐 {}", std::process::id());
    a.draft = text.clone();
    a.submit();
    for app in [&mut b, &mut c] {
        until(app, "signed message", |app| {
            app.messages.iter().any(|m| dm::readable(m) == text)
        });
    }
    b.nav.reply = b.messages.iter().find(|m| dm::readable(m) == text).cloned();
    let reply = b.nav.reply.as_ref().unwrap()["id"].clone();
    b.draft = "Group photo".into();
    b.files.pending = Some(files::Pending::Disk("assets/icon.png".into()));
    b.submit();
    until(&mut b, "group upload", |b| !b.files.busy());
    assert!(b.files.note.is_empty(), "{}", b.files.note);
    let matches =
        |m: &&Value| m["reply_to"] == reply && dm::readable(m).starts_with("Group photo\n");
    until(&mut c, "group reply", |c| {
        c.messages.iter().any(|m| matches(&m))
    });
    let msg = c.messages.iter().find(matches).unwrap();
    assert_eq!(dm::readable(&msg["replyContext"]), text);
    let file = files::parse(dm::readable(msg).lines().nth(1).unwrap()).unwrap();
    let blob = files::download(&c.host, &c.token, &file.path).unwrap();
    assert_eq!(blob.first(), Some(&b'G'));
    let data =
        c.dm.file_key(&c.active, Some(msg["_epoch"].as_u64().unwrap() as u32))
            .unwrap()
            .open(&blob)
            .unwrap();
    assert_eq!(
        data.as_slice(),
        include_bytes!("../assets/icon.png").as_slice()
    );
    let mut restored = desktop_fixture("HAVEN_TEST_THIRD");
    until(&mut restored, "restored signing identity", |app| {
        app.connected && app.fixture_signer()
    });
    restored.select(
        restored
            .channels
            .iter()
            .find(|ch| ch["code"] == code)
            .cloned()
            .unwrap(),
    );
    until(&mut restored, "verified group history", |app| {
        app.can_post() && app.messages.iter().any(|m| matches(&m))
    });
}

/// Two real native WebRTC endpoints, a generated moving pattern and a
/// disposable Haven server. The test never opens a screen or microphone.
#[test]
#[ignore = "needs two loopback accounts and screen sharing enabled in the test voice channel"]
fn native_screen_round_trip() {
    reserve_sockets(2);
    let ctx = crate::eg::Context::default();
    let mut host = Endpoint::join("HAVEN_TEST_LOGIN");
    let start = Instant::now();
    while !host.voice.joined() {
        host.poll();
        assert!(start.elapsed() < Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut guest = Endpoint::join("HAVEN_TEST_SECOND");
    let until = |a: &mut Endpoint,
                 b: &mut Endpoint,
                 what: &str,
                 condition: fn(&Endpoint, &Endpoint) -> bool| {
        let start = Instant::now();
        while !condition(a, b) {
            a.poll();
            b.poll();
            a.voice.screen.poll(&ctx, true);
            b.voice.screen.poll(&ctx, true);
            assert!(start.elapsed()<Duration::from_secs(14),
                "Timed out at {what}, peers {:?} {:?}, live {} {}, remote {} {}, video errors {:?} {:?}, notices {:?} {:?}",
                a.voice.snapshot().links,b.voice.snapshot().links,a.voice.screen.live(),b.voice.screen.live(),a.voice.screen.remote.len(),b.voice.screen.remote.len(),
                a.voice.screen.video_error(),b.voice.screen.video_error(),a.voice.screen.message,b.voice.screen.message);
            std::thread::sleep(Duration::from_millis(9));
        }
    };
    until(&mut host, &mut guest, "audio", |a, b| {
        a.voice.snapshot().audible >= 8 && b.voice.snapshot().audible >= 8
    });
    for i in 0..2 {
        host.voice.screen.synthetic();
        until(&mut host, &mut guest, "preview", |a, _| {
            a.voice.screen.preview().is_some()
        });
        assert!(guest.voice.screen.remote.is_empty());
        let before = guest.voice.snapshot().audible;
        host.voice.screen.confirm();
        until(&mut host, &mut guest, "announce", |a, b| {
            a.voice.screen.live() && !b.voice.screen.remote.is_empty()
        });
        assert!(guest.voice.screen.latest().is_none());
        let author = *guest.voice.screen.remote.keys().next().unwrap();
        guest.voice.screen.watch(author, &ctx);
        until(&mut host, &mut guest, "video", |_, b| {
            b.voice.screen.latest().is_some_and(|v| v.0 >= 7)
        });
        let (count, picture) = guest.voice.screen.latest().unwrap();
        assert_eq!(picture.size, [320, 180]);
        assert!(picture[(100, 144)].r() > 200 && picture[(270, 144)].b() > 200);
        assert!(guest.voice.snapshot().audible > before + 4);
        println!(
            "Round {} delivered {count} video frames with continuous audio",
            i + 1
        );
        host.voice.screen.stop();
        until(&mut host, &mut guest, "stop", |_, b| {
            b.voice.screen.remote.is_empty()
        });
        assert!(guest.voice.screen.latest().is_none() && guest.voice.screen.watching().is_none());
        assert!(!host.voice.screen.live());
    }
}

/// Exercise crossed offers, a late join, changing the selected stream and
/// two overlapping stop requests. The third participant never captures.
#[test]
#[ignore = "uses three disposable loopback accounts and generated media"]
fn native_concurrent_screens() {
    reserve_sockets(3);
    let ctx = crate::eg::Context::default();
    let mut group = vec![Endpoint::join("HAVEN_TEST_LOGIN")];
    let pump = |group: &mut [Endpoint], stage: &str, test: fn(&[Endpoint]) -> bool| {
        let start = Instant::now();
        loop {
            for peer in group.iter_mut() {
                peer.poll();
                peer.voice.screen.poll(&ctx, true);
            }
            if test(group) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "Timeout at {stage}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    pump(&mut group, "join", |p| p[0].voice.joined());
    group.push(Endpoint::join("HAVEN_TEST_SECOND"));
    pump(&mut group, "audio", |p| {
        p.iter().all(|c| c.voice.snapshot().audible >= 8)
    });
    for p in &mut group {
        p.voice.screen.synthetic();
    }
    pump(&mut group, "previews", |p| {
        p.iter().all(|c| c.voice.screen.preview().is_some())
    });
    for p in &mut group {
        p.voice.screen.confirm();
    }
    pump(&mut group, "announcements", |p| {
        p.iter()
            .all(|c| c.voice.screen.live() && c.voice.screen.remote.len() == 1)
    });
    for p in &mut group {
        let share = &mut p.voice.screen;
        share.watch(*share.remote.keys().next().unwrap(), &ctx);
    }
    pump(&mut group, "both watching", |p| {
        p.iter()
            .all(|c| c.voice.screen.latest().is_some_and(|(n, _)| n >= 4))
    });
    println!("Both senders are receiving each other’s video.");
    group.push(Endpoint::join("HAVEN_TEST_THIRD"));
    pump(&mut group, "late join", |p| {
        p[2].voice.screen.remote.len() == 2 && p[2].voice.snapshot().audible >= 6
    });
    let authors = group[2]
        .voice
        .screen
        .remote
        .keys()
        .copied()
        .collect::<Vec<_>>();
    for author in authors {
        group[2].voice.screen.watch(author, &ctx);
        pump(&mut group, "switch streams", |p| {
            p[2].voice.screen.latest().is_some_and(|(n, _)| n >= 5)
        });
    }
    println!("A late joiner watched both screens.");
    let before = group
        .iter()
        .map(|c| c.voice.snapshot().audible)
        .collect::<Vec<_>>();
    for p in &mut group[..2] {
        p.voice.screen.stop();
    }
    pump(&mut group, "stop", |p| {
        p.iter()
            .all(|c| c.voice.screen.remote.is_empty() && c.voice.screen.watching().is_none())
    });
    for _ in 0..100 {
        for p in &mut group {
            p.poll();
        }
        std::thread::sleep(Duration::from_millis(9));
    }
    for (p, was) in group.iter().zip(before) {
        assert!(p.voice.snapshot().audible > was + 6);
        assert_eq!(p.voice.snapshot().links.len(), 2);
    }
}

#[test]
#[ignore = "requires two disposable accounts with voice DMs and no external ICE"]
fn native_incoming_call_and_cues() {
    reserve_sockets(2);
    use super::notifications::Cue;
    let mut a = desktop_fixture("HAVEN_TEST_LOGIN");
    let mut b = desktop_fixture("HAVEN_TEST_SECOND");
    for app in [&mut a, &mut b] {
        until(app, "connected for incoming test", |c| c.connected);
        assert_eq!(
            get_json(&app.host, "/api/ice-servers", Some(&app.token)).unwrap()["iceServers"],
            json!([])
        );
        app.devices.devices.test_tone = true;
    }
    let id = b.identity["id"].as_i64().unwrap();
    a.start_dm(id);
    until(&mut a, "open voice DM", |c| {
        c.active["dm_target"]["id"] == id
    });
    let code = super::s(&a.active, "code").to_owned();
    b.emit("get-channels", json!({}));
    until(&mut b, "other end has DM", |c| {
        c.channels.iter().any(|ch| ch["code"] == code)
    });
    a.join_voice();
    until(&mut a, "joined voice DM", |c| {
        c.call.as_ref().is_some_and(Voice::joined)
    });
    a.notice_changes();
    assert!(a.feedback.drain().any(|cue| cue == Cue::Join));
    until(&mut b, "incoming call", |c| {
        c.notice_changes();
        c.feedback.drain().any(|event| event == Cue::Incoming)
    });
    assert!(b.call.is_none());
    assert_eq!(b.feedback.incoming().unwrap().code, code);
    let dm = b
        .channels
        .iter()
        .find(|ch| ch["code"] == code)
        .unwrap()
        .clone();
    b.select(dm);
    b.join_voice();
    until(&mut b, "answered", |c| {
        c.notice_changes();
        c.feedback.incoming().is_none() && c.call.as_ref().is_some_and(Voice::joined)
    });
    until(&mut a, "audible arrival", |c| {
        c.feedback.drain().any(|event| event == Cue::Arrive)
    });
    let call = b.call.as_ref().unwrap();
    call.mute(true);
    b.notice_changes();
    assert!(b.feedback.drain().any(|event| event == Cue::Mute));
    b.call = None;
    b.notice_changes();
    assert!(b.feedback.drain().any(|event| event == Cue::Leave));
    until(&mut a, "audible departure", |c| {
        c.feedback.drain().any(|event| event == Cue::Depart)
    });
    a.call = None;
}

#[test]
#[ignore = "requires two disposable loopback accounts with uploads and DMs"]
fn native_edited_image_uploads_and_voice_notes() {
    reserve_sockets(2);
    use super::{dm, files, picture};
    let mut a = desktop_fixture("HAVEN_TEST_LOGIN");
    let mut b = desktop_fixture("HAVEN_TEST_SECOND");
    for app in [&mut a, &mut b] {
        until(app, "signed in for images", |c| {
            c.connected && c.dm.fixture_key() && !c.nav.loading
        });
    }
    let aid = a.identity["id"].as_i64().unwrap();
    let bid = b.identity["id"].as_i64().unwrap();
    let common = a
        .channels
        .iter()
        .find(|ch| {
            !super::flag(ch, "is_dm")
                && !super::flag(ch, "read_only")
                && b.channels.iter().any(|other| other["code"] == ch["code"])
        })
        .unwrap()
        .clone();
    a.select(common.clone());
    b.select(common);
    for private in [false, true] {
        if private {
            a.start_dm(bid);
            b.start_dm(aid);
        }
        until(&mut a, "ready to send picture", |app| {
            app.can_post() && !app.nav.loading && super::flag(&app.active, "is_dm") == private
        });
        until(&mut b, "ready to receive picture", |app| {
            app.can_post() && !app.nav.loading && super::flag(&app.active, "is_dm") == private
        });
        assert_eq!(a.active["code"], b.active["code"]);
        let text = format!("Local photo check {} {}", std::process::id(), private);
        a.draft = text.clone();
        let file = picture::fixture();
        let edited = file.bytes().unwrap();
        a.files.pending = Some(file);
        a.submit();
        until(&mut a, "image upload", |app| !app.files.busy());
        assert!(a.files.note.is_empty(), "{}", a.files.note);
        until(&mut a, "edited picture confirmed", |app| {
            !app.outbox.has_work()
        });
        until(&mut b, "edited picture received", |app| {
            app.messages
                .iter()
                .any(|m| dm::readable(m).starts_with(&text))
        });
        let message = b
            .messages
            .iter()
            .find(|m| dm::readable(m).starts_with(&text))
            .unwrap();
        let payload = files::parse(dm::readable(message).lines().nth(1).unwrap()).unwrap();
        assert!(payload.image);
        assert_eq!(payload.encrypted, private);
        let blob = files::download(&b.host, &b.token, &payload.path).unwrap();
        let plain = if private {
            assert!(!blob.starts_with(b"\x89PNG"));
            b.dm.cipher(&b.active).unwrap().open(&blob).unwrap()
        } else {
            blob
        };
        let rgba = image::load_from_memory(&plain).unwrap().into_rgba8();
        assert_eq!(rgba.dimensions(), (160, 240));
        assert_eq!(rgba.get_pixel(112, 36).0, [19, 22, 29, 255]);
        if private {
            assert_eq!(plain, edited);
        }
        let id = message["id"].clone();
        a.emit(
            "delete-message",
            json!({"channelCode":a.active["code"],"messageId":id}),
        );
        until(&mut b, "remove picture", |app| {
            !app.messages.iter().any(|m| m["id"] == id)
        });
        let caption = format!("Local note {} {}", std::process::id(), private);
        let note = super::sounds::Note::fixture(super::voice::test_audio::chime());
        let expected = note.bytes().unwrap();
        a.draft = caption.clone();
        a.files.pending = Some(note);
        a.submit();
        until(&mut a, "voice note upload", |app| !app.files.busy());
        assert!(a.files.note.is_empty(), "{}", a.files.note);
        until(&mut a, "voice note confirmed", |app| !app.outbox.has_work());
        until(&mut b, "voice note received", |app| {
            app.messages
                .iter()
                .any(|m| dm::readable(m).starts_with(&caption))
        });
        let message = b
            .messages
            .iter()
            .find(|m| dm::readable(m).starts_with(&caption))
            .unwrap()
            .clone();
        let attachment = files::parse(dm::readable(&message).lines().nth(1).unwrap()).unwrap();
        assert!(super::notes::audio(&attachment.name));
        assert_eq!(attachment.encrypted, private);
        let wire = files::download(&b.host, &b.token, &attachment.path).unwrap();
        if private {
            assert!(!wire.starts_with(b"RIFF"));
            assert_eq!(
                b.dm.cipher(&b.active).unwrap().open(&wire).unwrap(),
                expected
            );
        } else {
            assert_eq!(wire, expected);
        }
        let ctx = super::eg::Context::default();
        b.play_audio(&ctx, &message, attachment, super::notes::Button::Toggle);
        until(&mut b, "private player", |app| {
            app.player.tick(&ctx);
            let track = app.player.active.as_ref().unwrap();
            assert!(track.error.is_none(), "{:?}", track.error);
            track
                .overview
                .as_ref()
                .is_some_and(|o| o.duration > 0.1 && !o.peaks.is_empty())
        });
        a.emit(
            "delete-message",
            json!({"channelCode":a.active["code"],"messageId":message["id"]}),
        );
        until(&mut b, "voice note deleted", |app| {
            app.player.active.is_none()
        });
    }
}

#[test]
#[ignore = "needs a disposable local Haven account"]
fn native_reconnects_with_the_same_session_and_draft() {
    reserve_sockets(2);
    let mut app = desktop_fixture("HAVEN_TEST_LOGIN");
    until(&mut app, "first channel", |a| a.connected && !a.nav.loading);
    let room = app.active["code"].clone();
    let id = app.identity["id"].clone();
    assert!(room.is_string() && id.is_number());
    app.draft = "do not send".into();
    app.receive(Event::Failure("Connection lost.".into()));
    app.draft.push_str(" while offline");
    app.submit();
    assert!(app.retry.is_some() && app.tx.is_none());
    let ctx = super::eg::Context::default();
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        app.pump(&ctx);
        assert!(app.connected, "{}", app.status);
        if app.retry.is_none() && !app.nav.loading {
            break;
        }
        assert!(Instant::now() < deadline, "Timed out reconnecting");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(app.identity["id"], id);
    assert_eq!(app.active["code"], room);
    assert_eq!(app.draft, "do not send while offline");
    assert!(!app.messages.iter().any(|m| m["content"] == app.draft));
    assert!(app.call.is_none() && app.tx.is_some());
}
#[test]
#[ignore = "requires two disposable accounts, the first an admin, on a loopback Haven server"]
fn alpha5_composer_round_trip() {
    use super::{composer::Delivery, dm, flag, messages::Action, s};
    assert_eq!(std::env::var("HAVEN_TEST_ADMIN").as_deref(), Ok("1"));
    reserve_sockets(2);
    let mut a = desktop_fixture("HAVEN_TEST_LOGIN");
    let mut b = desktop_fixture("HAVEN_TEST_SECOND");
    for client in [&mut a, &mut b] {
        until(client, "fixture channel", |c| {
            c.connected
                && c.can_post()
                && !flag(&c.active, "is_dm")
                && !c.nav.loading
                && c.dm.fixture_key()
        });
    }
    assert!(a.can_admin() && a.access_rights.owner);
    assert!(!b.can_admin());
    assert_eq!(a.active["code"], b.active["code"]);
    let ctx = crate::eg::Context::default();
    let tag = format!("Haven test {}", std::process::id());
    let first = format!("{tag} limited");
    b.draft = first.clone();
    b.options.delivery = Delivery {
        silent: true,
        disappear: 4,
        ..Default::default()
    };
    b.submit();
    assert!(b.draft.is_empty(), "{}", b.status);
    until(&mut a, "silent timed message", |c| {
        c.messages
            .iter()
            .any(|m| m["content"] == first && m["destruct_at"].is_string() && flag(m, "silent"))
    });
    until(&mut b, "timed delivery", |c| !c.outbox.has_work());
    let second = format!("{tag} official");
    a.draft = second.clone();
    a.options.delivery.highlight = true;
    a.submit();
    until(&mut b, "official message", |c| {
        c.messages
            .iter()
            .any(|m| m["content"] == second && m["highlight"].is_object())
    });
    let question = format!("Which option? {tag}");
    a.emit(
        "create-poll",
        json!({"question":question,"options":["First","Second"],"anonymous":true,"multiVote":true}),
    );
    until(&mut b, "poll", |b| {
        b.messages.iter().any(|m| m["poll"]["question"] == question)
    });
    let poll = b
        .messages
        .iter()
        .find(|m| m["poll"]["question"] == question)
        .unwrap()
        .clone();
    b.action(&ctx, poll.clone(), Action::Vote(1, false));
    until(&mut b, "vote", |c| {
        c.messages.iter().any(|m| {
            m["id"] == poll["id"] && m["poll"]["votes"]["1"][0]["user_id"] == c.identity["id"]
        })
    });
    until(&mut a, "anonymous tally", |c| {
        c.messages
            .iter()
            .any(|m| m["id"] == poll["id"] && m["poll"]["votes"]["1"][0]["user_id"] == 0)
    });
    b.action(&ctx, poll.clone(), Action::Vote(1, true));
    until(&mut a, "remove vote", |c| {
        c.messages
            .iter()
            .any(|m| m["id"] == poll["id"] && m["poll"]["totalVotes"] == 0)
    });
    a.draft = format!("/me waves {tag}");
    a.submit();
    until(&mut b, "public slash command", |c| {
        c.messages
            .iter()
            .any(|m| s(m, "content").contains(&format!("waves {tag}_")))
    });
    a.draft = format!("/tts {tag}");
    a.submit();
    until(&mut b, "text to speech flag", |c| {
        c.messages
            .iter()
            .any(|m| m["content"] == tag && flag(m, "tts"))
    });
    until(&mut a, "server expiry", |c| {
        !c.messages.iter().any(|m| m["content"] == first)
    });
    let aid = a.identity["id"].as_i64().unwrap();
    let bid = b.identity["id"].as_i64().unwrap();
    a.start_dm(bid);
    until(&mut a, "DM ready", |c| {
        c.active["dm_target"]["id"] == bid && c.can_post() && !c.nav.loading
    });
    b.start_dm(aid);
    until(&mut b, "second DM", |c| {
        c.active["dm_target"]["id"] == aid && c.can_post() && !c.nav.loading
    });
    a.draft = format!("/spoiler {tag}");
    a.options.delivery = Delivery {
        burn: 2,
        silent: true,
        ..Default::default()
    };
    a.submit();
    until(&mut b, "burn envelope", |b| {
        b.messages.iter().any(|m| {
            m["burn_seconds"] == 2 && !m["burning_started_at"].is_string() && m["user_id"] == aid
        })
    });
    let msg = b
        .messages
        .iter()
        .rev()
        .find(|m| m["burn_seconds"] == 2 && m["user_id"] == aid)
        .unwrap()
        .clone();
    assert!(dm::protected(&msg) && !s(&msg, "content").contains(&tag) && flag(&msg, "silent"));
    b.action(&ctx, msg.clone(), Action::Reveal);
    until(&mut b, "authenticated reveal", |c| {
        c.messages.iter().any(|m| {
            m["id"] == msg["id"]
                && dm::readable(m) == format!("||{tag}||")
                && m["burning_started_at"].is_string()
        })
    });
    until(&mut b, "local burn deadline", |b| {
        b.expire_messages(&ctx);
        !b.messages.iter().any(|m| m["id"] == msg["id"])
    });
}

// The feature fixtures write to disposable rooms. Require an explicit
// opt-in in addition to loopback, and never pick a room by position.
pub(crate) fn feature_room(login: &str, name: &str) -> crate::App {
    assert_eq!(std::env::var("HAVEN_TEST_FEATURES").as_deref(), Ok("1"));
    reserve_sockets(1);
    let mut app = desktop_fixture(login);
    until(&mut app, "feature fixture channels", |a| {
        a.connected
            && a.channels
                .iter()
                .any(|c| c["name"] == name && !crate::flag(c, "is_dm"))
    });
    let ch = app
        .channels
        .iter()
        .find(|c| c["name"] == name && !crate::flag(c, "is_dm"))
        .unwrap()
        .clone();
    let is_calendar = crate::flag(&ch, "is_calendar");
    app.select(ch);
    until(&mut app, "feature room", |a| {
        a.active["name"] == name && (is_calendar || !a.nav.loading)
    });
    app
}

// Prepare or inspect synthetic server state through the regular, authenticated
// request path. Do not log response bodies, which can contain credentials.
pub(crate) fn feature_request(app: &mut crate::App, event: &'static str, body: Value) -> Value {
    assert_eq!(std::env::var("HAVEN_TEST_FEATURES").as_deref(), Ok("1"));
    assert!(app.host.starts_with("http://127.0.0.1:"));
    let id = app.request(event, body);
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let msg = app
            .rx
            .as_ref()
            .unwrap()
            .recv_timeout(end.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|_| panic!("No confirmation for {event}"));
        match msg {
            Event::Reply(key, value) if key == id => {
                assert!(
                    value["error"].is_null() && value["ok"] != false && value["success"] != false,
                    "Haven refused {event}"
                );
                return value;
            }
            other => app.receive(other),
        }
    }
}

pub(crate) fn scratch_room(label: &str) -> String {
    assert_eq!(
        std::env::var("HAVEN_TEST_EPHEMERAL_SERVER").as_deref(),
        Ok("1")
    );
    assert_eq!(std::env::var("HAVEN_TEST_ADMIN").as_deref(), Ok("1"));
    format!("qa-{label}-{}", std::process::id())
}
/// Only operate on rooms created by this process on an explicitly
/// disposable server. Do not reuse an existing room by name.
pub(crate) fn create_scratch_room(app: &mut crate::App, label: &str, invite: bool) -> i64 {
    let name = scratch_room(label);
    assert!(app.host.starts_with("http://127.0.0.1:") && app.access_rights.owner);
    assert!(!app.channels.iter().any(|c| c["name"] == name));
    app.emit(
        "create-channel",
        json!({"name":name,"addAllMembers":invite}),
    );
    until(app, "created a fresh room", |a| {
        a.active["name"] == name
            && !a.nav.loading
            && a.channels
                .iter()
                .any(|c| c["name"] == name && c["id"] == a.active["id"])
    });
    let id = app.active["id"].as_i64().unwrap();
    assert!(id > 0);
    id
}
