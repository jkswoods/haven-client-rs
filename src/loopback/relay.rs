//! Exercise normal Socket.IO acknowledgements and mixed call routing with
//! Haven's optional relay listening on loopback. No physical devices.
use super::{feature_room, get_json, json, Duration, Event, Instant};
use crate::{eg, voice::Voice, App};

fn voice(app: &App) -> &Voice {
    app.call.as_ref().expect("call ended")
}

fn caller(login: &str, relay: bool) -> App {
    let mut app = feature_room(login, "clubhouse");
    assert_eq!(
        get_json(&app.host, "/api/ice-servers", Some(&app.token)).unwrap()["iceServers"],
        json!([])
    );
    app.devices.devices.test_tone = true;
    app.join_call(relay);
    app
}

fn pump(group: &mut [App], ctx: &eg::Context, stage: &str, test: impl Fn(&[App]) -> bool) {
    let start = Instant::now();
    loop {
        for app in group.iter_mut() {
            for _ in 0..80 {
                let Some(event) = app.rx.as_ref().and_then(|rx| rx.try_recv().ok()) else {
                    break;
                };
                if matches!(&event,Event::Packet(v) if v[0]=="error-msg") {
                    panic!("Haven refused {stage}")
                }
                app.receive(event);
            }
            app.call.as_mut().unwrap().screen.poll(ctx, true);
            let snap = voice(app).snapshot();
            assert!(
                snap.error.is_empty() && snap.warning.is_empty(),
                "{stage} {} {}",
                snap.error,
                snap.warning
            );
        }
        if test(group) {
            return;
        }
        if start.elapsed() > Duration::from_secs(20) {
            for app in group.iter() {
                let state = voice(app).snapshot();
                eprintln!(
                    "joined={} relay={} peers={} forwarded={} decoded={}",
                    state.joined,
                    state.server_relay,
                    state.links.len(),
                    state.forwarded.len(),
                    state.received
                );
            }
            panic!("Timed out at {stage}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "requires dev.py fixture relay and the matching local Haven media engine"]
fn native_mixed_relay_round_trip() {
    assert_eq!(
        std::env::var("HAVEN_TEST_EPHEMERAL_SERVER").as_deref(),
        Ok("1")
    );
    assert_eq!(std::env::var("HAVEN_TEST_RELAY").as_deref(), Ok("1"));
    let ctx = eg::Context::default();
    let mut group = vec![caller("HAVEN_TEST_LOGIN", true)];
    pump(&mut group, &ctx, "first relay join", |g| {
        voice(&g[0]).snapshot().server_relay
    });
    group.push(caller("HAVEN_TEST_SECOND", true));
    pump(&mut group, &ctx, "two relayed speakers", |g| {
        g.iter().all(|a| {
            let s = voice(a).snapshot();
            s.server_relay && s.audible >= 10 && s.forwarded.len() == 1
        })
    });
    let sender = group[0].identity["id"].as_i64().unwrap();
    group[0].call.as_mut().unwrap().screen.synthetic();
    pump(&mut group, &ctx, "preview", |g| {
        voice(&g[0]).screen.preview().is_some()
    });
    group[0].call.as_mut().unwrap().screen.confirm();
    pump(&mut group, &ctx, "announcement", |g| {
        voice(&g[1]).screen.remote.contains_key(&sender)
    });
    group[1].call.as_mut().unwrap().screen.watch(sender, &ctx);
    pump(&mut group, &ctx, "relay screen", |g| {
        voice(&g[1]).screen.latest().is_some_and(|(n, _)| n >= 4)
    });
    group.push(caller("HAVEN_TEST_THIRD", false));
    pump(&mut group, &ctx, "late direct speaker", |g| {
        g.iter().all(|a| {
            let s = voice(a).snapshot();
            s.quality.len() == 2
                && s.quality
                    .values()
                    .all(|peer| peer.recent() && peer.packets >= 8)
        }) && voice(&g[2]).screen.remote.contains_key(&sender)
    });
    let before = voice(&group[1]).screen.latest().unwrap().0;
    assert!(!voice(&group[2]).snapshot().server_relay);
    for app in &group[..2] {
        assert_eq!(voice(app).snapshot().forwarded.len(), 1);
    }
    group[2].call.as_mut().unwrap().screen.watch(sender, &ctx);
    pump(&mut group, &ctx, "two simultaneous viewers", |g| {
        voice(&g[1])
            .screen
            .latest()
            .is_some_and(|(n, _)| n > before + 3)
            && voice(&g[2]).screen.latest().is_some_and(|(n, _)| n >= 5)
    });
    group[0].call.as_mut().unwrap().screen.stop();
    pump(&mut group, &ctx, "stop", |g| {
        g[1..].iter().all(|a| voice(a).screen.remote.is_empty())
    });
    group.pop();
    let heard = voice(&group[0]).snapshot().audible;
    pump(&mut group, &ctx, "relay after direct peer leaves", |g| {
        g.iter().all(|a| voice(a).snapshot().quality.len() == 1)
            && voice(&g[0]).snapshot().audible >= heard + 6
    });
}
