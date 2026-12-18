//! Optional smoke test for a disposable, pre-seeded local Haven instance.
//! Requires a test account that can post, edit and delete its own messages.
use super::protocol::*;
use serde_json::{json, Value};
use std::{
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

fn wait(rx: &Receiver<Event>, event: &str, matches: impl Fn(&Value) -> bool) -> Value {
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
    let port = std::env::var("HAVEN_TEST_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let host = format!("http://127.0.0.1:{port}");
    let body: Value = serde_json::from_slice(
        &std::fs::read(std::env::var_os("HAVEN_TEST_LOGIN").unwrap()).unwrap(),
    )
    .unwrap();
    let auth = login(&host, false, body).unwrap();
    let token = auth["token"].as_str().unwrap().to_owned();
    let (tx, rx) = mpsc::channel();
    let (cmd, commands) = mpsc::channel();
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
struct Endpoint {
    voice: Voice,
    rx: Receiver<Event>,
}
impl Endpoint {
    fn join(login_file: &str) -> Self {
        let port = std::env::var("HAVEN_TEST_PORT")
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let host = format!("http://127.0.0.1:{port}");
        let body =
            serde_json::from_slice(&std::fs::read(std::env::var_os(login_file).unwrap()).unwrap())
                .unwrap();
        let auth = login(&host, false, body).unwrap();
        let token = auth["token"].as_str().unwrap().to_owned();
        assert_eq!(
            get_json(&host, "/api/ice-servers", Some(&token)).unwrap()["iceServers"],
            json!([]),
            "Use an isolated test server with external ICE services disabled"
        );
        let (tx, rx) = mpsc::channel();
        let (cmd, commands) = mpsc::channel();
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
            cmd,
            Devices {
                test_tone: true,
                ..Default::default()
            },
            100,
        );
        Self { voice, rx }
    }
    fn poll(&mut self) {
        for evt in self.rx.try_iter() {
            match evt {
                Event::Packet(v) if v[0] == "error-msg" => {
                    panic!("Voice rejected by fixture: {}", v[1])
                }
                Event::Packet(v) => self.voice.receive(v[0].as_str().unwrap_or_default(), &v[1]),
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
fn native_voice_round_trip() {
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
    let mut b = Endpoint::join("HAVEN_TEST_SECOND");
    assert_eq!(a.voice.code, b.voice.code);
    loop {
        a.poll();
        b.poll();
        let x = a.voice.snapshot();
        let y = b.voice.snapshot();
        if x.audible >= 20 && y.audible >= 20 {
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
    a.voice.mute(true);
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
