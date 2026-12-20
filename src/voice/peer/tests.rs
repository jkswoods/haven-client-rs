use super::*;
#[test]
fn must_respect_relay_policy() {
    assert!(config(&json!({"iceServers":[],"iceTransportPolicy":"relay"})).is_err());
    let cfg=config(&json!({"iceServers":[{"urls":"stun:example.invalid"},{"urls":["turn:example.invalid"],"username":"u","credential":"p"}],"iceTransportPolicy":"relay"})).unwrap();
    assert_eq!(cfg.ice_transport_policy(), RTCIceTransportPolicy::Relay);
    assert_eq!(cfg.ice_servers().len(), 1);
}

use crate::{eg, protocol::Command, voice::audio::FRAME};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

struct Client {
    room: Room,
    commands: mpsc::Receiver<Command>,
    encoder: opus::Encoder,
    tone: [f32; FRAME],
}

impl Client {
    fn new(id: i64) -> Self {
        let (tx, commands) = mpsc::channel();
        let wire = Wire {
            local_id: id,
            code: "test".into(),
            tx,
        };
        let room = Room::new(
            config(&json!({"iceServers":[]})).unwrap(),
            wire,
            Status::default(),
            Arc::default(),
            track(),
            true,
            screen::Sink::default(),
        );
        Self {
            room,
            commands,
            encoder: opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip)
                .unwrap(),
            tone: std::array::from_fn(|n| {
                (n as f32 * std::f32::consts::TAU * (5 + id) as f32 / FRAME as f32).sin() * 0.35
            }),
        }
    }
    fn audible(&self) -> u64 {
        self.room.state.lock().unwrap().audible
    }

    fn transmit(&mut self) {
        let data = self.encoder.encode_vec_float(&self.tone, 1500).unwrap();
        let _ = self.room.local.send(Arc::new(Sample {
            data: data.into(),
            duration: Duration::from_millis(20),
            ..Sample::new(Instant::now())
        }));
    }
}

async fn check_latency(room: &Room, id: i64) {
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        let (reply, result) = tokio::sync::oneshot::channel();
        room.measure((id, reply));
        if let Some(sample) = result.await.unwrap() {
            assert!(sample.replies > 0 && sample.ms > 0. && sample.ms < 6000.);
            return;
        }
        assert!(Instant::now() < deadline, "No latency for a connected peer");
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
}

async fn exchange(clients: &mut [Client], phase: &str, done: impl Fn(&[Client]) -> bool) {
    let start = Instant::now();
    loop {
        for i in 0..clients.len() {
            while let Ok((event, mut body)) = clients[i].commands.try_recv() {
                let target = body["targetUserId"].as_u64().unwrap() as usize - 1;
                body["from"] = json!({"id":clients[i].room.wire.local_id});
                if event == "voice-ice-candidate" {
                    assert!(body["candidate"]["candidate"]
                        .as_str()
                        .unwrap()
                        .contains("127.0.0.1"));
                }
                clients[target]
                    .room
                    .signal(event, &body)
                    .await
                    .unwrap_or_else(|e| panic!("{phase} {event}: {e}"));
            }
            clients[i].transmit();
        }
        if done(clients) {
            return;
        }
        if start.elapsed() > Duration::from_secs(12) {
            for c in clients.iter() {
                let status = c.room.state.lock().unwrap();
                eprintln!(
                    "links {:?} audible {} frames {}",
                    status.links,
                    status.audible,
                    c.room.sink.decoded_frames()
                );
            }
            panic!("No media during {phase}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// Real ICE, DTLS, RTP, Opus and VP8 on loopback. A single microphone feeds
// two connections. Changing the set of video tracks must preserve both.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_and_screen_survive_join_share_restart_and_leave() {
    let mut clients = [Client::new(1), Client::new(2), Client::new(3)];
    clients[0].room.offer(2).await.unwrap();
    exchange(&mut clients[..2], "initial audio", |all| {
        all.iter().all(|c| c.audible() >= 4)
    })
    .await;
    let first = clients[1].audible();
    clients[2].room.offer(1).await.unwrap();
    exchange(&mut clients, "second listener", |all| {
        all[1].audible() >= first + 4
            && all[2].audible() >= 4
            && all[0].room.state.lock().unwrap().last_sound.len() == 2
    })
    .await;
    check_latency(&clients[0].room, 2).await;
    check_latency(&clients[1].room, 1).await;
    for _ in 0..2 {
        let source = screen::Source::synthetic();
        source.start(false);
        for client in &clients[1..] {
            client
                .room
                .sink
                .watch(1, source.id.clone(), eg::Context::default())
                .unwrap();
        }
        clients[0].room.set_share(Some(source)).await.unwrap();
        let before = clients[1].audible();
        exchange(&mut clients, "video with audio", |all| {
            all[1..].iter().all(|c| c.room.sink.decoded_frames() >= 2)
                && all[1].audible() >= before + 3
        })
        .await;
        clients[0].room.set_share(None).await.unwrap();
        for client in &clients[1..] {
            client.room.sink.stop();
        }
        exchange(&mut clients, "stop video", |all| {
            all[0].room.offers.is_empty()
        })
        .await;
    }
    clients[2].room.close().await;
    clients[0].room.remove(3).await;
    let (reply, result) = tokio::sync::oneshot::channel();
    clients[0].room.measure((3, reply));
    assert!(result.await.unwrap().is_none());
    let before = clients[1].audible();
    exchange(&mut clients[..2], "remaining listener", |all| {
        all[1].audible() >= before + 5
    })
    .await;
    assert_eq!(clients[0].room.local.receiver_count(), 1);
    for c in &mut clients[..2] {
        c.room.close().await;
    }
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Node.js and Google Chrome on a disposable Linux runner"]
async fn chrome_media_round_trip() {
    use std::{
        io::{BufRead, BufReader, Write},
        process::{Command as Process, Stdio},
    };
    let mut browser = Process::new("node")
        .arg("tests/webrtc.cjs")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = browser.stdin.take().unwrap();
    let reader = BufReader::new(browser.stdout.take().unwrap());
    let (tx, rx) = mpsc::channel();
    let stream = std::thread::spawn(move || {
        for line in reader.lines().map_while(Result::ok) {
            if tx
                .send(serde_json::from_str::<(String, Value)>(&line).unwrap())
                .is_err()
            {
                break;
            }
        }
    });
    let mut client = Client::new(1);
    let share = screen::Source::synthetic();
    share.start(false);
    client.room.set_share(Some(share)).await.unwrap();
    let mut stats = Value::Null;
    let start = Instant::now();
    loop {
        while let Ok((event, mut body)) = rx.try_recv() {
            match event.as_str() {
                "stats" => stats = body,
                "screen" => client
                    .room
                    .sink
                    .watch(
                        2,
                        body["id"].as_str().unwrap().into(),
                        eg::Context::default(),
                    )
                    .unwrap(),
                "error" => panic!("Chrome reported {body}"),
                "voice-offer" | "voice-answer" | "voice-ice-candidate" => {
                    body["from"] = json!({"id":2});
                    client.room.signal(&event, &body).await.unwrap();
                }
                _ => panic!("Unexpected browser event"),
            }
        }
        while let Ok(command) = client.commands.try_recv() {
            writeln!(output, "{}", json!(command)).unwrap();
        }
        client.transmit();
        let audible = client.audible();
        let frames = client.room.sink.decoded_frames();
        if stats["audible"] == true
            && stats["frames"].as_u64().unwrap_or_default() >= 3
            && audible >= 12
            && frames >= 3
        {
            break;
        }
        assert!(
            browser.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(28),
            "Chrome {stats}, native audible {audible} video {frames}, links {:?}",
            client.room.state.lock().unwrap().links
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    check_latency(&client.room, 2).await;
    client.room.close().await;
    client.room.sink.stop();
    drop(output);
    assert!(browser.wait().unwrap().success());
    stream.join().unwrap();
}
