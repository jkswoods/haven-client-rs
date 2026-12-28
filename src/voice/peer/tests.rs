use super::*;
mod relay;
#[test]
fn must_respect_relay_policy() {
    assert!(config(&json!({"iceServers":[],"iceTransportPolicy":"relay"})).is_err());
    let cfg=config(&json!({"iceServers":[{"urls":"stun:example.invalid"},{"urls":["turn:example.invalid"],"username":"u","credential":"p"}],"iceTransportPolicy":"relay"})).unwrap();
    assert_eq!(cfg.ice_transport_policy(), RTCIceTransportPolicy::Relay);
    assert_eq!(cfg.ice_servers().len(), 1);
}

use crate::{eg, protocol::CommandReceiver, voice::audio::FRAME};
use std::time::{Duration, Instant};

struct Client {
    room: Room,
    commands: CommandReceiver,
    encoder: opus::Encoder,
    tone: [f32; FRAME],
}

impl Client {
    fn new(id: i64) -> Self {
        let (tx, commands) = crate::protocol::commands();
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

// A stream offer from an existing caller can cross a new joiner's first
// voice offer. Haven gives the larger user ID priority, even on first contact.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn crossed_first_offers_establish_two_way_audio() {
    let mut clients = [Client::new(1), Client::new(2)];
    let share = screen::Source::synthetic();
    share.start(false);
    clients[1]
        .room
        .sink
        .watch(1, share.id.clone(), eg::Context::default())
        .unwrap();
    clients[0].room.set_share(Some(share)).await.unwrap();
    clients[0].room.offer(2).await.unwrap();
    clients[1].room.offer(1).await.unwrap();
    exchange(&mut clients, "crossed first offers", |all| {
        all[1].room.sink.decoded_frames() >= 2
            && all
                .iter()
                .all(|c| c.audible() >= 4 && c.room.offers.is_empty())
    })
    .await;
    for client in &mut clients {
        client.room.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn late_joiner_repeats_only_the_missing_offer() {
    let mut clients = [Client::new(1), Client::new(2), Client::new(3)];
    clients[1].room.offer(1).await.unwrap();
    exchange(&mut clients[..2], "existing callers", |all| {
        all.iter().all(|c| c.audible() >= 4)
    })
    .await;
    clients[2].room.offer(1).await.unwrap();
    // Lose the initial offer and any candidates already sent to caller 1.
    let original = crate::protocol::drain(&mut clients[2].commands)
        .find(|(event, _)| *event == "voice-offer")
        .unwrap()
        .1;
    clients[2].room.offer(2).await.unwrap();
    exchange(&mut clients, "one missing link", |all| {
        all[1].room.state.lock().unwrap().last_sound.len() == 2 && all[2].audible() >= 4
    })
    .await;
    let newcomer = &mut clients[2];
    let healthy = newcomer.room.peers[&2].pc.clone();
    assert_eq!(newcomer.room.state.lock().unwrap().last_sound.len(), 1);
    let sent = newcomer.room.offers[&1].sent;
    newcomer
        .room
        .recover(sent + Duration::from_secs(4))
        .await
        .unwrap();
    assert!(newcomer.commands.try_recv().is_err());
    newcomer
        .room
        .recover(sent + Duration::from_secs(6))
        .await
        .unwrap();
    let (name, mut body) = newcomer.commands.try_recv().unwrap();
    assert_eq!(name, "voice-offer");
    assert_eq!(body["targetUserId"], 1);
    assert_eq!(body["offerId"], original["offerId"]);
    body["from"] = json!({"id":3});
    clients[0].room.signal(name, &body).await.unwrap();
    exchange(&mut clients, "all three callers", |all| {
        all.iter()
            .all(|c| c.room.state.lock().unwrap().last_sound.len() == 2)
    })
    .await;
    assert!(Arc::ptr_eq(&healthy, &clients[2].room.peers[&2].pc));
    for client in &mut clients {
        client
            .room
            .recover(sent + Duration::from_secs(60))
            .await
            .unwrap();
        assert!(client.room.offers.is_empty());
        client.room.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retries_stop_at_the_limit_and_when_a_caller_leaves() {
    let mut client = Client::new(1);
    client.room.offer(2).await.unwrap();
    let at = client.room.offers[&2].sent;
    let old_offer = client.room.offers[&2].id.clone();
    for seconds in [5, 15, 30, 50, 90] {
        client
            .room
            .recover(at + Duration::from_secs(seconds))
            .await
            .unwrap();
    }
    assert_eq!(
        crate::protocol::drain(&mut client.commands)
            .filter(|(name, _)| *name == "voice-offer")
            .count(),
        4
    );
    assert_eq!(client.room.state.lock().unwrap().links[&2], "unavailable");
    client.room.remove(2).await;
    client.room.offer(2).await.unwrap();
    // A late answer from the previous call must not satisfy the new offer.
    let stale = json!({"from":{"id":2},"offerId":old_offer,"answer":{"sdp":"stale"}});
    client.room.signal("voice-answer", &stale).await.unwrap();
    assert_ne!(client.room.offers[&2].id, old_offer);
    client
        .room
        .recover(at + Duration::from_secs(100))
        .await
        .unwrap();
    assert_eq!(client.room.state.lock().unwrap().links[&2], "retrying");
    client.room.remove(2).await;
    assert!(client.room.state.lock().unwrap().links.is_empty());
    client.room.offer(3).await.unwrap();
    client.room.audio.stop.store(true, Relaxed);
    client
        .room
        .recover(at + Duration::from_secs(120))
        .await
        .unwrap();
    assert_eq!(
        crate::protocol::drain(&mut client.commands)
            .filter(|(name, _)| *name == "voice-offer")
            .map(|(_, data)| data["targetUserId"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [2, 2, 3]
    );
    client.room.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_after_ice_candidates_are_lost_keeps_both_microphones() {
    let mut clients = [Client::new(1), Client::new(2)];
    clients[1].room.offer(1).await.unwrap();
    // Exchange descriptions successfully, but lose both sides' initial
    // candidates. No working network route exists for either microphone.
    for (index, event) in [(1, "voice-offer"), (0, "voice-answer")] {
        let source = &mut clients[index];
        let mut dropped = false;
        let mut description = None;
        while !dropped || description.is_none() {
            let (name, mut data) =
                tokio::time::timeout(Duration::from_secs(3), source.commands.recv())
                    .await
                    .unwrap()
                    .unwrap();
            if name == "voice-ice-candidate" {
                dropped = true;
            } else {
                assert_eq!(name, event);
                data["from"] = json!({"id":index + 1});
                description = Some(data);
            }
        }
        clients[1 - index]
            .room
            .signal(event, &description.unwrap())
            .await
            .unwrap();
    }
    let pc = clients[1].room.peers[&1].pc.clone();
    let old = pc.current_local_description().await.unwrap();
    clients[1]
        .room
        .recover(Instant::now() + Duration::from_secs(16))
        .await
        .unwrap();
    let restart = pc.pending_local_description().await.unwrap();
    let ufrag = |d: &RTCSessionDescription| {
        d.sdp
            .lines()
            .find(|line| line.starts_with("a=ice-ufrag:"))
            .unwrap()
            .to_owned()
    };
    assert_ne!(ufrag(&old), ufrag(&restart));
    exchange(&mut clients, "ICE restart", |all| {
        all.iter().all(|c| c.audible() >= 4)
    })
    .await;
    for client in &mut clients {
        assert_eq!(client.room.local.receiver_count(), 1);
        client.room.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connected_mic_survives_dropped_media_offers_and_the_retry_budget_resets() {
    let mut clients = [Client::new(1), Client::new(2)];
    clients[1].room.offer(1).await.unwrap();
    exchange(&mut clients, "healthy microphone", |all| {
        all.iter()
            .all(|c| c.audible() >= 4 && c.room.offers.is_empty())
    })
    .await;
    let pc = clients[0].room.peers[&2].pc.clone();
    let share = screen::Source::synthetic();
    let _game = share.sound.fixture();
    share.start(false);
    clients[1]
        .room
        .sink
        .watch(1, share.id.clone(), eg::Context::default())
        .unwrap();
    let host = &mut clients[0];
    host.room.set_share(Some(share.clone())).await.unwrap();
    // The browser ignored the follow-up offer while applying our first
    // answer. The same description must be safe to accept after a retry.
    let original = crate::protocol::drain(&mut host.commands)
        .find(|(name, _)| *name == "voice-offer")
        .unwrap()
        .1;
    let at = host.room.offers[&2].sent;
    for (ms, due) in [
        (500, false),
        (1000, true),
        (2500, false),
        (3000, true),
        (7000, true),
        (14000, false),
    ] {
        host.room
            .recover(at + Duration::from_millis(ms))
            .await
            .unwrap();
        let sent = crate::protocol::drain(&mut host.commands)
            .filter(|(name, _)| *name == "voice-offer")
            .collect::<Vec<_>>();
        assert_eq!(sent.len(), usize::from(due));
        if due {
            assert_eq!(sent[0].1, original);
        }
    }
    host.room
        .recover(at + Duration::from_secs(15))
        .await
        .unwrap();
    assert!(host.room.offers.is_empty());
    assert!(!host.room.peers[&2].recovery.lock().unwrap().exhausted());
    host.room.reoffer_share(2).await.unwrap();
    let next = crate::protocol::drain(&mut host.commands)
        .find(|(name, _)| *name == "voice-offer")
        .unwrap()
        .1;
    assert_ne!(next["offerId"], original["offerId"]);
    host.room
        .signal(
            "voice-answer",
            &json!({"from":{"id":2}, "offerId":original["offerId"], "answer":{"sdp":"stale"}}),
        )
        .await
        .unwrap();
    host.room
        .recover(host.room.offers[&2].sent + Duration::from_secs(1))
        .await
        .unwrap();
    let before = clients[1].audible();
    exchange(
        &mut clients,
        "successful retry over the original microphone",
        |all| {
            all[1].room.sink.decoded_frames() >= 2
                && all[1].audible() >= before + 3
                && all[0].room.offers.is_empty()
        },
    )
    .await;
    assert!(Arc::ptr_eq(&pc, &clients[0].room.peers[&2].pc));
    clients[0]
        .room
        .recover(at + Duration::from_secs(120))
        .await
        .unwrap();
    assert!(crate::protocol::drain(&mut clients[0].commands).all(|(name, _)| name != "voice-offer"));
    for client in &mut clients {
        client.room.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn game_track_follows_screen_and_never_replaces_the_microphone() {
    let mut clients = [Client::new(1), Client::new(2)];
    clients[0].room.offer(2).await.unwrap();
    exchange(&mut clients, "voice", |p| {
        p.iter().all(|c| c.audible() >= 3)
    })
    .await;
    let share = screen::Source::synthetic();
    let game = share.sound.fixture();
    share.start(false);
    {
        let mut mix = clients[1].room.audio.mixer.lock().unwrap();
        mix.shared.roster([(1, share.id.clone())].into());
        mix.watch_audio(1, &share.id);
    }
    clients[1]
        .room
        .sink
        .watch(1, share.id.clone(), eg::Context::default())
        .unwrap();
    clients[0]
        .room
        .set_share(Some(share.clone()))
        .await
        .unwrap();
    let repeated = game.clone();
    let sample = clients[0]
        .encoder
        .encode_vec_float(&clients[1].tone, 1500)
        .unwrap();
    let sender = tokio::spawn(async move {
        for _ in 0..560 {
            let _ = repeated.send(Arc::new(Sample {
                data: sample.clone().into(),
                duration: Duration::from_millis(20),
                ..Sample::new(Instant::now())
            }));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    let before = clients[1].audible();
    exchange(&mut clients, "two audio tracks and video", |p| {
        p[1].room.sink.decoded_frames() >= 2
            && p[1].audible() >= before + 3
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
    clients[0].room.set_share(None).await.unwrap();
    assert!(share.closed());
    let now = clients[1].audible();
    exchange(&mut clients, "voice after share", |p| {
        p[1].audible() >= now + 3 && game.receiver_count() == 0
    })
    .await;
    for c in &mut clients {
        c.room.close().await
    }
}

// Real ICE, DTLS, RTP, Opus and VP8 on loopback. A single microphone feeds
// two connections. Changing the set of video tracks must preserve both.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn camera_and_screen_have_distinct_tracks_and_stop_independently() {
    let mut peers = [Client::new(1), Client::new(2)];
    peers[0].room.offer(2).await.unwrap();
    exchange(&mut peers, "connect both microphones", |p| {
        p.iter().all(|c| c.audible() > 2)
    })
    .await;
    let screen = screen::Source::synthetic();
    let camera = screen::Source::fixture("camera");
    let sink = peers[1].room.sink.clone();
    sink.watch(1, screen.id.clone(), eg::Context::default())
        .unwrap();
    sink.add_camera(1, camera.id.clone());
    camera.start(false);
    peers[0]
        .room
        .set_camera(Some(camera.clone()))
        .await
        .unwrap();
    exchange(&mut peers, "camera only", |_| sink.track_frames(1).1 >= 2).await;
    let before = sink.track_frames(1);
    assert_eq!(before.0, 0);
    screen.start(false);
    peers[0].room.set_share(Some(screen.clone())).await.unwrap();
    exchange(&mut peers, "camera plus screen", |_| {
        let (desktop, lens) = sink.track_frames(1);
        desktop >= 3 && lens > before.1 + 2
    })
    .await;
    peers[0].room.set_camera(None).await.unwrap();
    assert!(camera.closed() && screen.live());
    let before = sink.track_frames(1);
    let counts = [peers[0].audible(), peers[1].audible()];
    exchange(&mut peers, "stop camera and keep screen", |p| {
        sink.track_frames(1).0 >= before.0 + 4
            && p.iter().zip(counts).all(|(c, n)| c.audible() >= n + 3)
    })
    .await;
    let camera2 = screen::Source::fixture("camera");
    camera2.start(false);
    sink.add_camera(1, camera2.id.clone());
    peers[0]
        .room
        .set_camera(Some(camera2.clone()))
        .await
        .unwrap();
    exchange(&mut peers, "restart camera", |_| {
        sink.track_frames(1).1 >= 2
    })
    .await;
    peers[0].room.set_share(None).await.unwrap();
    assert!(screen.closed() && camera2.live());
    let before = sink.track_frames(1);
    let counts = [peers[0].audible(), peers[1].audible()];
    exchange(&mut peers, "stop screen and keep camera", |p| {
        sink.track_frames(1).1 >= before.1 + 3
            && p.iter().zip(counts).all(|(c, n)| c.audible() >= n + 3)
    })
    .await;
    for client in &mut peers {
        client.room.close().await;
    }
    assert!(camera2.closed());
}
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

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Node.js and Google Chrome with a disposable browser profile"]
async fn chrome_media_round_trip() {
    for scenario in [
        "simultaneous",
        "added",
        "late",
        "delayed",
        "late-id",
        "retry",
        "camera",
    ] {
        eprintln!("Browser screen share: {scenario}");
        chrome_share(scenario).await;
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn chrome_share(scenario: &str) {
    let mut browser = crate::loopback::browser::Chrome::start(scenario);
    let mut client = Client::new(1);
    let (mut screens, media) =
        screen::Screens::new(client.room.wire.clone(), true, client.room.audio.clone());
    client.room.sink = media.sink;
    let ctx = eg::Context::default();
    if scenario == "simultaneous" {
        let share = screen::Source::synthetic();
        share.start(false);
        client.room.set_share(Some(share)).await.unwrap();
    } else if scenario != "added" {
        client.room.offer(2).await.unwrap();
    }
    let mut stats = Value::Null;
    let mut phase = if scenario == "simultaneous" { 1 } else { 0 };
    let mut baseline = 0;
    let mut stopped = false;
    let mut requested = false;
    let mut announcement = None;
    let check_picture = |screens: &screen::Screens| {
        crate::loopback::browser::check_game_frame(&screens.latest().unwrap().1);
    };
    let start = Instant::now();
    loop {
        while let Ok((event, mut body)) = browser.events.try_recv() {
            match event.as_str() {
                "stats" => stats = body,
                "stop-confirmed" => stopped = true,
                "webcam-started" => screens.receive(&event, &body),
                "active-screen-sharers" | "screen-share-started" | "screen-share-stopped" => {
                    if scenario == "late-id" && phase == 1 && event == "screen-share-started" {
                        announcement = Some(body);
                        continue;
                    }
                    screens.receive(&event, &body);
                    if event == "screen-share-stopped" {
                        assert!(screens.watching().is_none() && screens.latest().is_none());
                    } else {
                        assert!(screens.remote.contains_key(&2));
                        if scenario != "delayed" || phase == 3 {
                            screens.watch(2, &ctx);
                        }
                    }
                }
                "error" => panic!("Chrome {scenario} stage {phase} reported {body}"),
                "voice-offer" | "voice-answer" | "voice-ice-candidate" => {
                    body["from"] = json!({"id":2});
                    client.room.signal(&event, &body).await.unwrap();
                }
                _ => panic!("Unexpected browser event"),
            }
        }
        while let Ok(command) = client.commands.try_recv() {
            if command.0 == "request-screen-renegotiate" {
                assert_eq!(command.1["sharerId"], 2);
                requested = true;
            }
            browser.send(json!(command));
        }
        client.transmit();
        let audible = client.audible();
        let frames = client.room.sink.decoded_frames();
        let game = client
            .room
            .audio
            .mixer
            .lock()
            .unwrap()
            .shared
            .buffered()
            .len();
        if screens.watching().is_none() {
            assert_eq!(game, 0, "unwatched game audio");
        }
        if phase == 1
            && matches!(scenario, "delayed" | "late-id")
            && screens.watching().is_none()
            && stats["sent"].as_u64().unwrap_or_default() >= 18
        {
            assert_eq!(frames, 0, "unselected video must not be decoded");
            client.room.audio.check_browser_audio(scenario, false);
            if scenario == "late-id" {
                screens.receive("screen-share-started", &announcement.take().unwrap());
            }
            screens.watch(2, &ctx);
        }
        screens.poll(&ctx, true);
        if stats["audible"] == true && audible >= baseline + 12 {
            match phase {
                0 => {
                    browser.send(json!(["add-share", {}]));
                    baseline = audible;
                    phase = 1;
                }
                1 if scenario == "simultaneous"
                    && frames >= 3
                    && stats["frames"].as_u64().unwrap_or_default() >= 3 =>
                {
                    check_picture(&screens);
                    break;
                }
                1 if scenario != "simultaneous" && frames >= 5 && game >= 2 * FRAME => {
                    check_picture(&screens);
                    client.room.audio.check_browser_audio(scenario, true);
                    assert!(scenario != "retry" || requested);
                    browser.send(json!(["stop-share", {}]));
                    baseline = audible;
                    phase = 2;
                }
                2 if screens.remote.is_empty() && stopped => {
                    browser.send(json!(["add-share", {}]));
                    baseline = audible;
                    phase = 3;
                }
                3 if frames >= 5 && game >= 2 * FRAME => {
                    check_picture(&screens);
                    client.room.audio.check_browser_audio(scenario, true);
                    break;
                }
                _ => {}
            }
        }
        assert!(
            browser.running() && start.elapsed() < Duration::from_secs(24),
            "{scenario} stage {phase}, Chrome {stats}, native audible {audible} game {game} video {frames} error {:?}, links {:?}",
            screens.video_error(), client.room.state.lock().unwrap().links
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    check_latency(&client.room, 2).await;
    client.room.close().await;
    client.room.sink.stop();
}
