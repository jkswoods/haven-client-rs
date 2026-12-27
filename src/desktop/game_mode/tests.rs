use super::*;
use serde_json::json;

#[test]
fn only_an_enabled_unfocused_call_enters_game_mode_and_quick_switches_are_cheap() {
    use GameMode::*;
    let mut since = None;
    let now = Instant::now();
    let mut step = |enabled, call, away, seconds| {
        GameMode::for_window(
            enabled,
            call,
            away,
            &mut since,
            now + Duration::from_secs(seconds),
        )
    };
    assert_eq!(step(false, true, true, 0), Off);
    assert_eq!(step(true, false, true, 1), Off);
    assert_eq!(step(true, true, false, 2), Off);
    assert_eq!(step(true, true, true, 3), Background);
    assert_eq!(step(true, true, false, 4), Off);
    assert_eq!(step(true, true, true, 5), Background);
    assert_eq!(step(true, true, true, 6), Background);
    assert_eq!(step(true, true, true, 7), Parked);
    assert_eq!(step(true, true, true, 80), Parked);
    assert_eq!(step(true, false, true, 81), Off);
    assert_eq!(step(true, true, true, 82), Background);
    assert_eq!(step(false, true, true, 83), Off);
    assert_eq!(since, None);
}

#[test]
fn suspending_is_idempotent_and_does_not_touch_the_session_draft_or_network() {
    let (tx, mut rx) = protocol::commands();
    let mut app = App {
        connected: true,
        tx: Some(tx),
        active: json!({"id":8,"code":"orchard","name":"Orchard"}),
        messages: vec![json!({"id":12,"content":"Only in chat"})],
        draft: "Still editing".into(),
        ..Default::default()
    };
    let key = app.session_id.0;
    app.feedback.focused = true;
    app.nav
        .drafts
        .insert("another".into(), "One more draft".into());
    let wheel = app.addons.wheel();
    for next in [
        GameMode::Background,
        GameMode::Parked,
        GameMode::Parked,
        GameMode::Off,
    ] {
        app.set_game_mode(next);
        assert_eq!(app.session_id.0, key);
        assert!(!app.feedback.focused);
        assert_eq!(app.addons.wheel(), wheel);
        assert_eq!(app.draft, "Still editing");
        assert_eq!(app.nav.drafts["another"], "One more draft");
        assert_eq!(app.messages[0]["content"], "Only in chat");
        assert_eq!(app.active["code"], "orchard");
        assert!(protocol::drain(&mut rx).next().is_none());
    }
}

fn desktop(ctx: &eg::Context) -> Desktop {
    let badge = ctx.load_texture(
        "test",
        eg::ColorImage::filled([2, 2], C::WHITE),
        Default::default(),
    );
    let mut d = Desktop::with_bookmarks(badge, Bookmarks::default(), Default::default());
    d.prefs = Default::default();
    d
}

#[test]
fn the_setting_is_opt_in_persists_and_can_be_turned_back_off() {
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    let mut d = desktop(&ctx);
    let mut click = |enabled| {
        let mut pos = None;
        for pressed in [None, Some(true), Some(false)] {
            let mut events = vec![];
            if let (Some(pressed), Some(pos)) = (pressed, pos) {
                events.push(eg::Event::PointerMoved(pos));
                events.push(eg::Event::PointerButton {
                    pos,
                    button: eg::PointerButton::Primary,
                    pressed,
                    modifiers: eg::Modifiers::NONE,
                });
            }
            let out = ctx.run_ui(
                eg::RawInput {
                    screen_rect: Some(eg::Rect::from_min_size(
                        eg::Pos2::ZERO,
                        eg::vec2(320., 460.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    d.game_mode_setting(ui, Palette::default());
                },
            );
            pos = out.shapes.iter().find_map(|s| match &s.shape {
                eg::Shape::Text(t) if t.galley.text() == "Haven Game Mode" => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            });
            assert!(pos.is_some());
        }
        assert_eq!(d.prefs.game_mode, enabled);
        assert_eq!(crate::preferences::Preferences::load().game_mode, enabled);
        assert!(!d.prefs_error);
    };
    assert!(!crate::preferences::Preferences::default().game_mode);
    click(true);
    click(false);
}

#[test]
fn the_away_window_is_private_fits_both_sizes_and_does_not_animate_at_rest() {
    for size in [eg::vec2(520., 480.), eg::vec2(1260., 810.)] {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        crate::motion::set_reduced(&ctx);
        let screen = eg::Rect::from_min_size(eg::Pos2::ZERO, size);
        for (mic, label) in [
            (Mic::On, "Mic on"),
            (Mic::Push, "Push to talk"),
            (Mic::Muted, "Mic muted"),
            (Mic::Deaf, "Deafened"),
            (Mic::Fault, "Check devices"),
        ] {
            let status = Status {
                mic,
                sharing: true,
                camera: true,
            };
            let draw = || {
                ctx.run_ui(
                    eg::RawInput {
                        screen_rect: Some(screen),
                        focused: false,
                        ..Default::default()
                    },
                    |root| {
                        assert!(!status.show(root, Palette::default(), Default::default()));
                    },
                )
            };
            for _ in 0..4 {
                draw();
            }
            let frame = draw();
            assert_eq!(
                frame.viewport_output[&eg::ViewportId::ROOT].repaint_delay,
                Duration::MAX
            );
            let labels = frame
                .shapes
                .iter()
                .filter_map(|s| {
                    let eg::Shape::Text(t) = &s.shape else {
                        return None;
                    };
                    let bounds = t.visual_bounding_rect();
                    assert!(screen.expand(1.).contains_rect(bounds));
                    Some(t.galley.text())
                })
                .collect::<Vec<_>>();
            for expected in [
                "Haven Game Mode",
                label,
                "Sharing screen · Camera on",
                "Return to Haven",
            ] {
                assert!(
                    labels.contains(&expected),
                    "{expected} missing from {labels:?}"
                );
            }
        }
    }
}

#[test]
fn background_view_draws_less_than_chat_and_omits_its_contents() {
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    crate::motion::set_reduced(&ctx);
    let mut d = desktop(&ctx);
    let p = Palette::default();
    p.apply(&ctx);
    d.active.connected = true;
    d.active.identity = json!({"id":1, "username":"Maple"});
    d.active.channels = (1..=40)
        .map(|id| json!({"id":id,"code":format!("channel{id:03}"),"name":format!("garden-{id}")}))
        .collect();
    d.active.active = d.active.channels[0].clone();
    d.active.messages = (1..=100)
        .map(|id| json!({"id":id,"userId":2,"username":"Robin","content":"Garden photos", "channelId":1}))
        .collect();
    let mut draw = |away| {
        let mut frame = eg::FullOutput::default();
        for _ in 0..4 {
            frame = ctx.run_ui(
                eg::RawInput {
                    screen_rect: Some(eg::Rect::from_min_size(
                        eg::Pos2::ZERO,
                        eg::vec2(1260., 810.),
                    )),
                    focused: false,
                    ..Default::default()
                },
                |root| {
                    if away {
                        Status {
                            mic: Mic::On,
                            sharing: false,
                            camera: false,
                        }
                        .show(root, p, Default::default());
                    } else {
                        d.bar(root, p);
                        d.rail(root, p);
                        d.workspace(root, p);
                    }
                },
            );
        }
        let has_text = frame.shapes.iter().any(
            |s| matches!(&s.shape, eg::Shape::Text(t) if t.galley.text().contains("Garden photos")),
        );
        assert_eq!(has_text, !away);
        ctx.tessellate(frame.shapes, frame.pixels_per_point)
            .iter()
            .map(|item| match &item.primitive {
                eg::epaint::Primitive::Mesh(mesh) => mesh.vertices.len(),
                eg::epaint::Primitive::Callback(_) => 0,
            })
            .sum::<usize>()
    };
    let full = draw(false);
    let paused = draw(true);
    println!("Main window vertices per frame: chat {full}, Game Mode {paused}");
    assert!(paused > 0 && paused < full);
}

#[test]
#[ignore = "requires two disposable accounts on a loopback-only Haven voice server"]
fn native_game_mode_round_trip() {
    use crate::loopback::{reserve_sockets, Endpoint};
    reserve_sockets(2);
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    let mut d = desktop(&ctx);
    let mut a = Endpoint::join("HAVEN_TEST_LOGIN");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !a.voice.joined() {
        a.poll();
        assert!(
            Instant::now() < deadline,
            "first participant could not join"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut b = Endpoint::join("HAVEN_TEST_SECOND");
    let host = "https://orchard.example";
    let started = a.voice.start;
    d.parked.insert(
        host.into(),
        App {
            connected: true,
            host: host.into(),
            call: Some(a.voice),
            rx: Some(a.rx),
            draft: "Keep this draft".into(),
            ..Default::default()
        },
    );
    d.prefs.game_mode = true;
    let mut pump = |d: &mut Desktop, focused: bool| {
        let _ = ctx.run_ui(
            eg::RawInput {
                focused,
                ..Default::default()
            },
            |ui| {
                let ctx = ui.ctx().clone();
                d.apply_preferences(&ctx);
                let gaming = d.sync_game_mode(&ctx);
                let app = d.parked.get_mut(host).unwrap();
                app.pump(&ctx);
                app.voice_keys(&ctx, false);
                assert_eq!(app.call.as_ref().unwrap().start, started);
                assert_eq!(app.draft, "Keep this draft");
                if gaming {
                    d.game_mode_window(ui, Palette::default());
                }
            },
        );
        b.poll();
        let local = d.parked[host].call.as_ref().unwrap().snapshot();
        assert!(local.error.is_empty() && local.warning.is_empty());
        (local.audible, b.voice.snapshot().audible)
    };
    let mut hear_both = |d: &mut Desktop, focused: bool| {
        let before = pump(d, focused);
        let deadline = Instant::now() + Duration::from_secs(16);
        loop {
            let heard = pump(d, focused);
            if heard.0 > before.0 + 15 && heard.1 > before.1 + 15 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "two-way audio stalled at {heard:?}"
            );
            std::thread::sleep(Duration::from_millis(12));
        }
    };
    hear_both(&mut d, true);
    assert_eq!(d.active.game_mode, GameMode::Off);
    hear_both(&mut d, false);
    d.game_since = Some(Instant::now() - PARK_AFTER);
    hear_both(&mut d, false);
    assert_eq!(d.active.game_mode, GameMode::Parked);
    assert_eq!(d.parked[host].game_mode, GameMode::Parked);
    let voice = d.parked[host].call.as_ref().unwrap();
    assert_eq!(GameMode::Off.call_tick_ms(voice), 90);
    assert_eq!(GameMode::Parked.call_tick_ms(voice), 250);
    voice.audio.push_mode.store(true, Relaxed);
    assert_eq!(GameMode::Parked.call_tick_ms(voice), 90);
    voice.audio.push_mode.store(false, Relaxed);
    voice.mute(true);
    assert!(voice.audio.silent());
    voice.deafen(true);
    assert!(voice.audio.deaf.load(Relaxed));
    let _ = ctx.run_ui(
        eg::RawInput {
            focused: true,
            ..Default::default()
        },
        |ui| {
            assert!(!d.sync_game_mode(ui.ctx()));
        },
    );
    let voice = d.parked[host].call.as_ref().unwrap();
    assert!(voice.audio.deaf.load(Relaxed) && voice.audio.silent());
    voice.deafen(false);
    voice.mute(false);
    hear_both(&mut d, true);
    assert_eq!(d.parked[host].game_mode, GameMode::Off);
    assert_eq!(d.active.game_mode, GameMode::Off);
    assert!(d.parked[host].addons.wheel());
    assert_eq!(d.parked[host].call.as_ref().unwrap().start, started);
    d.parked.get_mut(host).unwrap().call = None;
    let _ = ctx.run_ui(
        eg::RawInput {
            focused: false,
            ..Default::default()
        },
        |ui| {
            assert!(!d.sync_game_mode(ui.ctx()));
        },
    );
}
