//! Disposable Node fixture speaks only the Haven socket handlers on stdio.
//! The real DTLS, Opus and VP8 traffic must stay on numeric IPv4 loopback.
use super::{json, screen, Arc, Client, Duration, Instant, Sample, Value, FRAME};
use crate::voice::peer::relay::Replies;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc,
};

struct Fixture {
    child: Child,
    input: mpsc::Receiver<Value>,
    peers: Vec<Client>,
    replies: Vec<Replies>,
    calls: usize,
    video_requests: usize,
    paused: std::collections::HashSet<String>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}
impl Fixture {
    fn new() -> Self {
        assert!(
            std::env::var_os("HAVEN_RELAY_ROOT").is_some(),
            "Set HAVEN_RELAY_ROOT to a test Haven checkout with mediasoup installed"
        );
        let mut child = Command::new("node")
            .arg("tools/fixtures/relay.cjs")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = child.stdout.take().unwrap();
        let (send, input) = mpsc::sync_channel(64);
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(packet) = serde_json::from_str::<Value>(&line) {
                    if send.send(packet).is_err() {
                        return;
                    }
                }
            }
        });
        Self {
            child,
            input,
            peers: vec![],
            replies: vec![],
            calls: 0,
            video_requests: 0,
            paused: Default::default(),
        }
    }
    fn join(&mut self) {
        let id = self.peers.len() as i64 + 1;
        let mut next = Client::new(id);
        next.room.wire.code = "abcdef01".into();
        let mut users = vec![];
        for client in &mut self.peers {
            client
                .room
                .relay_event(
                    "voice-user-joined",
                    &json!({"user":{"id":id,"relayCapable":true}}),
                )
                .unwrap();
            users.push(json!({"id":client.room.wire.local_id,"relayCapable":true}));
        }
        let replies = Replies::default();
        next.room
            .begin_relay(replies.clone(), &json!(users))
            .unwrap();
        self.replies.push(replies);
        self.peers.push(next);
    }
    fn watch(&mut self, yes: bool) {
        writeln!(
            self.child.stdin.as_mut().unwrap(),
            "{}",
            json!([0,2,"fixture-watch",{"userId":1,"watching":yes}])
        )
        .unwrap();
    }
    async fn run(&mut self, phase: &str, ready: impl Fn(&[Client]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(14);
        let mut last = Instant::now() - Duration::from_millis(50);
        loop {
            let transmit = last.elapsed() >= Duration::from_millis(19);
            if transmit {
                last = Instant::now();
            }
            for client in &mut self.peers {
                if transmit {
                    client.transmit();
                }
                client.room.check_relay().await.unwrap_or_else(|e| {
                    panic!(
                        "{phase} for {} after {} calls: {e}",
                        client.room.wire.local_id, self.calls
                    )
                });
                while let Ok((cmd, v)) = client.commands.try_recv() {
                    assert_eq!(cmd, "__request");
                    self.calls += 1;
                    if v[1] == "relay:consume" {
                        self.video_requests += 1;
                    }
                    writeln!(
                        self.child.stdin.as_mut().unwrap(),
                        "{}",
                        json!([v[0], client.room.wire.local_id, v[1], v[2]])
                    )
                    .unwrap();
                }
            }
            for packet in self.input.try_iter() {
                let id = packet[0].as_u64().unwrap();
                if let Some(source) = packet[1]["fixturePaused"].as_str() {
                    self.paused.insert(source.into());
                }
                if id == 0 {
                    if let Some(event) = packet[2].as_str() {
                        for client in &mut self.peers {
                            if packet[1] != client.room.wire.local_id {
                                client.room.relay_event(event, &packet[3]).unwrap();
                            }
                        }
                    }
                } else {
                    assert!(self
                        .replies
                        .iter()
                        .any(|reply| reply.receive(id, &packet[1])));
                }
            }
            if ready(&self.peers) {
                return;
            }
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "relay fixture stopped"
            );
            assert!(
                Instant::now() < deadline,
                "timeout {phase} after {} requests, audio and frame counts {:?}",
                self.calls,
                self.peers
                    .iter()
                    .map(|c| (
                        c.audible(),
                        c.room.sink.track_frames(1),
                        c.room.state.lock().unwrap().links.clone()
                    ))
                    .collect::<Vec<_>>()
            );
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires Haven relay test checkout, mediasoup and Node"]
async fn haven_relay_round_trip() {
    let mut f = Fixture::new();
    f.join();
    f.join();
    f.run("two microphones", |p| p.iter().all(|c| c.audible() >= 6))
        .await;
    f.join();
    f.run("late join", |p| {
        p.iter()
            .all(|c| c.room.state.lock().unwrap().quality.len() == 2)
    })
    .await;
    let before = f.video_requests;
    let camera = screen::Source::fixture("camera");
    camera.start(false);
    f.peers[0]
        .room
        .set_camera(Some(camera.clone()))
        .await
        .unwrap();
    let n = f.peers[0].audible();
    f.run("private until selected", |p| p[0].audible() > n + 15)
        .await;
    assert_eq!(before, f.video_requests);
    let sink = f.peers[1].room.sink.clone();
    sink.add_camera(1, camera.id.clone());
    f.run("camera", |_| sink.track_frames(1).1 >= 2).await;
    let share = screen::Source::synthetic();
    let game = share.sound.fixture();
    share.start(false);
    {
        let mut mix = f.peers[1].room.audio.mixer.lock().unwrap();
        mix.shared.roster([(1, share.id.clone())].into());
        mix.watch_audio(1, &share.id);
    }
    f.peers[0]
        .room
        .set_share(Some(share.clone()))
        .await
        .unwrap();
    f.watch(true);
    sink.add_screen(1, share.id.clone());
    let tone = f.peers[1].tone;
    let sample = f.peers[0].encoder.encode_vec_float(&tone, 1500).unwrap();
    let sender = tokio::spawn(async move {
        for _ in 0..800 {
            let _ = game.send(Arc::new(Sample {
                data: sample.clone().into(),
                duration: Duration::from_millis(20),
                ..Sample::new(Instant::now())
            }));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    let before = sink.track_frames(1).1;
    f.run("camera, game, screen and voice", |p| {
        let (a, b) = sink.track_frames(1);
        a >= 2
            && b > before
            && p[1]
                .room
                .audio
                .mixer
                .lock()
                .unwrap()
                .shared
                .buffered()
                .len()
                >= FRAME * 2
    })
    .await;
    f.watch(false);
    sink.stop();
    f.peers[1].room.audio.mixer.lock().unwrap().shared.stop();
    // A closed tile must also stop receiving its separate tracks from
    // the server. Wait on the real worker's state while checking voice.
    for _ in 0..20 {
        let n = f.peers[1].audible();
        f.run("voice with hidden streams", |p| p[1].audible() >= n + 16)
            .await;
        if f.paused.len() == 2 {
            break;
        }
    }
    assert_eq!(f.paused.len(), 2);
    assert!(f.paused.contains("webcam") && f.paused.contains("screen-audio"));
    assert!(f.peers[1]
        .room
        .audio
        .mixer
        .lock()
        .unwrap()
        .shared
        .buffered()
        .is_empty());
    f.watch(true);
    sink.add_camera(1, camera.id.clone());
    sink.add_screen(1, share.id.clone());
    f.peers[1]
        .room
        .audio
        .mixer
        .lock()
        .unwrap()
        .watch_audio(1, &share.id);
    f.run("resume both tiles and the soundtrack", |p| {
        let (screen, camera) = sink.track_frames(1);
        screen >= 2
            && camera >= 2
            && p[1]
                .room
                .audio
                .mixer
                .lock()
                .unwrap()
                .shared
                .buffered()
                .len()
                >= FRAME * 2
    })
    .await;
    sender.abort();
    f.watch(false);
    f.peers[0].room.set_share(None).await.unwrap();
    f.peers[0].room.set_camera(None).await.unwrap();
    assert!(camera.closed() && share.closed());
    let n = f.peers[1].audible();
    f.run("audio after stop", |p| p[1].audible() >= n + 15)
        .await;
    let again = screen::Source::fixture("camera");
    again.start(false);
    sink.add_camera(1, again.id.clone());
    f.peers[0].room.set_camera(Some(again)).await.unwrap();
    f.run("camera restart", |_| sink.track_frames(1).1 >= 2)
        .await;
    assert!(f.peers[0]
        .room
        .relay_event("relay:lost", &json!({}))
        .is_err());
    for c in &mut f.peers {
        c.room.close().await;
    }
}
