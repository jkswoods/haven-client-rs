use super::*;
use crate::voice::{
    audio::FRAME,
    process::Suppression,
    words::tests::{phrase, word},
};
use serde_json::json;

fn clip(path: &str) -> Clip {
    Clip {
        name: "Victory".into(),
        path: format!("/sounds/{path}.wav"),
        level: 1.,
    }
}

fn setup() -> Triggers {
    let mut t = Triggers::load("trigger-setup");
    t.edit(None, Some(&clip("first")));
    t.draft.as_mut().unwrap().typed = false;
    t.draft.as_mut().unwrap().name = "Drum roll".into();
    for n in [6, 7, 8] {
        assert!(!t.finish_take(Ok(phrase(n, false))));
    }
    assert_eq!(t.draft.as_ref().unwrap().takes.len(), 3);
    t
}

#[test]
fn private_training_is_explicit_and_saved_patterns_can_be_removed() {
    let mut t = setup();
    assert!(!t.enabled());
    assert!(!t.file.as_ref().unwrap().exists());
    t.testing = true;
    assert!(!t.finish_take(Ok(phrase(7, true))));
    t.testing = true;
    assert!(t.finish_take(Ok(phrase(7, false))));
    assert!(!t.enabled());
    t.commit(&[clip("first")]).unwrap();
    assert!(t.enabled());
    let mut saved = Triggers::load("trigger-setup");
    assert!(
        saved.enabled()
            && saved.book.rules[0]
                .word
                .matches(&Take::learn(&phrase(8, false)).unwrap())
    );
    assert_eq!(saved.book.rules[0].path, clip("first").path);
    assert!(saved.book.validate_name(" DRUM   roll ", None).is_err());
    saved.edit(None, Some(&clip("second")));
    let d = saved.draft.as_mut().unwrap();
    d.name = "Also drum roll".into();
    d.typed = false;
    d.takes = word(false).takes().cloned().collect();
    assert!(saved.commit(&[clip("second")]).is_err());
    saved.edit(Some(0), None);
    saved.draft.as_mut().unwrap().path = clip("second").path;
    assert!(saved.commit(&[clip("first")]).is_err());
    saved.commit(&[clip("second")]).unwrap();
    assert_eq!(saved.book.rules[0].path, clip("second").path);
    let mut paused = saved.book.clone();
    paused.paused = true;
    assert!(saved.save(paused));
    assert!(!Triggers::load("trigger-setup").enabled());
    assert!(saved.save(Book::default()));
    assert!(!saved.file.unwrap().exists());
}

#[test]
fn pausing_is_persistent_and_only_interrupts_automatic_playback() {
    let mut b = Board::default();
    b.triggers = Triggers::load("trigger-pause");
    assert_eq!(b.trigger_pause_option(), None);
    assert!(b.triggers.save(Book {
        paused: false,
        rules: vec![Rule {
            name: "Victory".into(),
            path: clip("first").path,
            enabled: true,
            word: word(false),
        }],
    }));
    assert_eq!(b.trigger_pause_option(), Some(true));
    b.playback = Some((0, Instant::now(), 1., false));
    b.pause_triggers(true, None);
    assert!(b.playing());
    assert_eq!(b.trigger_pause_option(), Some(false));
    assert!(!Triggers::load("trigger-pause").enabled());
    b.pause_triggers(false, None);
    assert!(Triggers::load("trigger-pause").enabled());
    b.triggers.automatic = Some(0);
    b.pause_triggers(true, None);
    assert!(!b.playing());
    b.triggers.edit(Some(0), None);
    assert_eq!(b.trigger_pause_option(), None);
    assert!(b.triggers.save(Book::default()));
}

#[test]
fn a_failed_write_stops_matching_and_preserves_the_draft_for_retry() {
    let mut t = Triggers::load("trigger-save-retry");
    let path = t.file.clone().unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Attempting to create a child of a regular file fails on every desktop.
    let blocked = path.with_extension("test");
    std::fs::write(&blocked, []).unwrap();
    t.file = Some(blocked.join("book.json"));
    t.edit(None, Some(&clip("first")));
    let draft = t.draft.as_mut().unwrap();
    draft.name = "Victory".into();
    draft.takes = word(false).takes().cloned().collect();
    assert!(t.commit(&[clip("first")]).is_err());
    assert!(!t.enabled() && t.draft.is_some() && t.problem.is_some());
    t.file = Some(path);
    t.commit(&[clip("first")]).unwrap();
    assert!(t.enabled() && t.draft.is_none() && t.problem.is_none());
    assert!(t.save(Book::default()));
    std::fs::remove_file(blocked).unwrap();
}

#[test]
fn wrong_server_account_order_or_removed_clip_cannot_retarget_a_rule() {
    let ctx = eg::Context::default();
    let mut app = App {
        host: "https://first.invalid".into(),
        identity: json!({"id":601}),
        ..Default::default()
    };
    app.pump_board(&ctx);
    let rule = Rule {
        name: "Drum roll".into(),
        path: clip("first").path,
        enabled: true,
        word: word(false),
    };
    assert!(app.board.triggers.save(Book {
        paused: false,
        rules: vec![rule]
    }));
    for (server, account, enabled) in [
        ("first", 602, false),
        ("second", 601, false),
        ("first", 601, true),
    ] {
        app.host = format!("https://{server}.invalid");
        app.identity = json!({"id":account});
        app.pump_board(&ctx);
        assert_eq!(app.board.triggers.enabled(), enabled);
    }
    let b = &mut app.board;
    b.list = vec![clip("second"), clip("first")];
    assert!(b.trigger_cache(true));
    assert_eq!(b.trigger_sounds().collect::<Vec<_>>(), vec![1]);
    b.list.reverse();
    assert_eq!(b.trigger_sounds().collect::<Vec<_>>(), vec![0]);
    b.list.remove(0);
    assert_eq!(b.trigger_sounds().count(), 0);
    b.triggers
        .replace(&clip("first").path, &clip("second").path);
    assert_eq!(b.trigger_sounds().collect::<Vec<_>>(), vec![0]);
    assert!(!b.trigger_cache(false));
    assert_eq!(b.trigger_sounds().count(), 0);
    b.triggers.save(Book::default());
}

#[test]
fn incomplete_or_corrupt_training_never_arms() {
    let mut t = Triggers::load("trigger-corrupt");
    t.edit(None, Some(&clip("first")));
    t.draft.as_mut().unwrap().typed = false;
    t.draft.as_mut().unwrap().name = "Victory".into();
    assert!(!t.finish_take(Ok(phrase(6, false))));
    assert!(!t.finish_take(Ok(phrase(6, true))));
    assert_eq!(t.draft.as_ref().unwrap().takes.len(), 1);
    assert!(t.commit(&[clip("first")]).is_err());
    t.close();
    assert!(!t.enabled());
    let path = t.file.unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path,br#"{"paused":false,"rules":[{"name":"oops","path":"/sounds/example.wav","enabled":true,"word":[[],[],[]]}]}"#).unwrap();
    let bad = Triggers::load("trigger-corrupt");
    assert!(!bad.enabled() && bad.problem.is_some());
}

#[test]
#[ignore = "requires two disposable users and a local Haven voice channel with a soundboard"]
fn only_the_owners_mic_plays_the_clip_on_the_wire() {
    use crate::loopback::{desktop_fixture, reserve_sockets, until};
    reserve_sockets(2);
    let ctx = eg::Context::default();
    let mut owner = desktop_fixture("HAVEN_TEST_LOGIN");
    let mut peer = desktop_fixture("HAVEN_TEST_SECOND");
    for app in [&mut owner, &mut peer] {
        until(app, "soundboard users", |a| {
            a.connected && !a.channels.is_empty()
        });
        assert_eq!(
            protocol::get_json(&app.host, "/api/ice-servers", Some(&app.token)).unwrap()
                ["iceServers"],
            json!([])
        );
        let ch = app
            .channels
            .iter()
            .find(|ch| {
                !crate::flag(ch, "is_dm")
                    && ch["voice_enabled"] != 0
                    && ch["soundboard_enabled"] != 0
            })
            .unwrap()
            .clone();
        app.select(ch);
        app.devices.devices.test_tone = true;
        app.devices.devices.input.suppression = Suppression::Off;
        app.devices.devices.input.high_pass = false;
        app.join_voice();
        until(app, "soundboard call", |a| {
            a.call.as_ref().is_some_and(Voice::joined)
        });
    }
    assert_eq!(
        owner.call.as_ref().unwrap().code,
        peer.call.as_ref().unwrap().code
    );
    let a = owner.call.as_ref().unwrap().audio.clone();
    let b = peer.call.as_ref().unwrap().audio.clone();
    let run = |owner: &mut App, peer: &mut App, ms: u64| {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            for app in [&mut *owner, &mut *peer] {
                until(app, "poll soundboard call", |_| true);
                app.pump_board(&ctx);
                let c = app.call.as_ref().unwrap();
                assert!(c.error().is_none());
            }
            std::thread::sleep(Duration::from_millis(12));
        }
    };
    let send = |controls: &Controls, samples: Vec<f32>| {
        *controls.simulated_mic.lock().unwrap() =
            Some(samples.as_chunks::<FRAME>().0.iter().copied().collect());
    };
    owner.board.open_list();
    run(&mut owner, &mut peer, 2200);
    assert!(peer.call.as_ref().unwrap().snapshot().audible > 0);
    let path = owner.board.list.first().unwrap().path.clone();
    // A headless test never paints a visible row. Request the clip
    // explicitly, just like selecting it in the library would.
    owner.board.select(0);
    let start = Instant::now();
    while owner.board.audio(0).is_none() && start.elapsed() < Duration::from_secs(3) {
        run(&mut owner, &mut peer, 30);
        if let Some(Sample::Failed(error)) = owner.board.sample(0) {
            panic!("Could not load the fixture sound: {error:?}");
        }
    }
    assert!(owner.board.audio(0).is_some());
    // A known frequency distinguishes an actual clip from the spoken trigger.
    let samples = (0..RATE * 2)
        .map(|n| 0.25 * (std::f32::consts::TAU * (n % 48) as f32 / 48.).sin())
        .collect();
    owner.board.list[0].level = 1.;
    owner
        .board
        .cache
        .insert(path.clone(), Sample::Ready(Audio::decode(samples)));
    owner.board.open = false;
    assert!(!owner.board.enabled());
    send(&a, vec![]);
    let rule = Rule {
        name: "Victory".into(),
        path,
        enabled: true,
        word: word(false),
    };
    assert!(owner.board.triggers.save(Book {
        paused: false,
        rules: vec![rule]
    }));
    run(&mut owner, &mut peer, 190);
    assert!(owner.board.triggers.live.is_some());
    let voice = owner.call.as_ref().unwrap();
    let account = owner.identity["id"].as_i64().unwrap();
    assert!(voice.owned_by(&owner.host, account));
    assert!(!voice.owned_by("https://other.invalid", account));
    assert!(!voice.owned_by(&owner.host, account + 1));
    send(&b, phrase(7, false));
    run(&mut owner, &mut peer, 1050);
    assert!(!owner.board.playing());
    assert!(owner.call.as_ref().unwrap().snapshot().audible > 0);

    let privacy = owner.call.as_ref().unwrap().private_input();
    owner.call.as_ref().unwrap().mute(false);
    assert!(a.silent());
    drop(privacy);
    assert!(a.silent());
    send(&a, phrase(7, false));
    run(&mut owner, &mut peer, 1050);
    assert!(owner.board.triggers.live.is_none() && !owner.board.playing());
    owner.call.as_ref().unwrap().mute(false);
    send(&a, phrase(7, true));
    run(&mut owner, &mut peer, 1050);
    assert!(!owner.board.playing());
    let start = Instant::now();
    send(&a, phrase(7, false));
    while !owner.board.playing() && start.elapsed() < Duration::from_secs(2) {
        run(&mut owner, &mut peer, 20);
    }
    assert!(owner
        .board
        .playback
        .is_some_and(|(id, _, _, private)| id == 0 && !private));
    assert!(owner.board.triggers.cooling());
    run(&mut owner, &mut peer, 700);
    let pcm = b.mixer.lock().unwrap().loopback_samples();
    assert!(pcm.len() >= FRAME * 2);
    let (mut re, mut im) = (0., 0.);
    for (n, x) in pcm.iter().enumerate() {
        let (s, c) = (std::f32::consts::TAU * (n % 48) as f32 / 48.).sin_cos();
        re += c * x;
        im += s * x;
    }
    let power = 2. * re.hypot(im) / pcm.len() as f32;
    println!("Voice triggered a 1 kHz clip, remote Opus amplitude {power:.3}");
    assert!(power > 0.025);
    assert_eq!(owner.board.triggers.automatic, Some(0));
    owner.board.pause_triggers(true, owner.call.as_ref());
    assert!(!owner.board.playing() && !owner.board.triggers.enabled());
    owner.board.pause_triggers(false, owner.call.as_ref());
    send(&a, phrase(7, false));
    run(&mut owner, &mut peer, 1100);
    assert!(!owner.board.playing() && owner.board.triggers.cooling());
    owner.board.triggers.until = None;
    owner.pump_board(&ctx);
    assert!(owner.board.triggers.live.is_some());
    owner.prefs.streamer = true;
    owner.pump_board(&ctx);
    assert!(owner.board.triggers.live.is_none());
    owner.prefs.streamer = false;
    owner.pump_board(&ctx);
    assert!(owner.board.triggers.live.is_some());
    let code = owner.call.as_ref().unwrap().code.clone();
    owner
        .channels
        .iter_mut()
        .find(|ch| ch["code"] == code)
        .unwrap()["soundboard_enabled"] = json!(false);
    owner.pump_board(&ctx);
    assert!(owner.board.triggers.live.is_none());
    owner.board.triggers.save(Book::default());
}

#[test]
fn compact_soundboard_can_save_pause_resume_and_remove_without_manage_rights() {
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    let p = Palette::default();
    p.apply(&ctx);
    let mut app = App {
        identity: json!({"id":712}),
        ..App::default()
    };
    let board = &mut app.board;
    board.triggers = Triggers::load("trigger-compact");
    board.list = vec![clip("win")];
    board.list.extend((0..120).map(|n| Clip {
        name: format!("Sound {n}"),
        ..clip(&format!("clip-{n}"))
    }));
    board.open_list();
    board.select(0);
    let frame = |app: &mut App, events| {
        ctx.run_ui(
            eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(520., 480.),
                )),
                events,
                ..Default::default()
            },
            |root| app.show_board(root.ctx(), p),
        )
    };
    let click = |app: &mut App, label: &str| {
        for _ in 0..6 {
            frame(app, vec![]);
        }
        let pos = frame(app, vec![])
            .shapes
            .into_iter()
            .find_map(|shape| match shape.shape {
                eg::Shape::Text(t) if t.galley.text() == label => {
                    let bounds = eg::Rect::from_min_size(t.pos, t.galley.size());
                    assert!(
                        shape.clip_rect.expand(1.).contains_rect(bounds),
                        "{label} {bounds:?} clipped at {:?}",
                        shape.clip_rect
                    );
                    assert!(bounds.right() < 520. && bounds.bottom() < 480.);
                    Some(bounds.center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {label}"));
        for pressed in [true, false] {
            frame(
                app,
                vec![
                    eg::Event::PointerMoved(pos),
                    eg::Event::PointerButton {
                        pos,
                        button: eg::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    };
    click(&mut app, "Triggers");
    click(&mut app, "Add trigger");
    assert_eq!(
        app.board.triggers.draft.as_ref().unwrap().path,
        clip("win").path
    );
    assert!(app.board.triggers.draft.as_ref().unwrap().typed);
    click(&mut app, "Use recordings");
    assert!(!app.board.triggers.draft.as_ref().unwrap().typed);
    click(&mut app, "Victory");
    click(&mut app, "Find a sound");
    frame(&mut app, vec![eg::Event::Text("119".into())]);
    click(&mut app, "Sound 119");
    assert!(!eg::Popup::is_any_open(&ctx));
    let draft = app.board.triggers.draft.as_mut().unwrap();
    assert_eq!(draft.path, clip("clip-119").path);
    assert!(draft.filter.is_empty());
    draft.name = "Victory".into();
    for n in [6, 7, 8] {
        app.board.triggers.finish_take(Ok(phrase(n, false)));
    }
    click(&mut app, "More");
    app.board.triggers.testing = true;
    assert!(app.board.triggers.finish_take(Ok(phrase(8, false))));
    click(&mut app, "Keep example");
    click(&mut app, "Save & enable");
    assert!(app.board.triggers.enabled());
    let saved = Triggers::load("trigger-compact");
    assert_eq!(saved.book.rules[0].word.sensitivity, Sensitivity::More);
    assert_eq!(saved.book.rules[0].word.takes().count(), 4);
    click(&mut app, "Pause all");
    assert!(!app.board.triggers.enabled());
    click(&mut app, "Resume");
    assert!(app.board.triggers.enabled());
    app.board.triggers.remove = Some(0);
    click(&mut app, "Delete");
    assert!(!app.board.triggers.enabled());
    assert!(!app.board.triggers.file.as_ref().unwrap().exists());
    click(&mut app, "Add trigger");
    let draft = app.board.triggers.draft.as_mut().unwrap();
    assert!(draft.typed);
    draft.name = "good game".into();
    draft.path = clip("win").path;
    click(&mut app, "Save & enable");
    let saved = Triggers::load("trigger-compact");
    assert_eq!(saved.book.rules[0].word.phrase(), Some("GOOD GAME"));
    app.board.triggers.save(Book::default());
}

#[test]
fn typed_phrases_save_without_training_and_reject_ambiguous_or_invalid_rules() {
    let mut t = Triggers::load("trigger-typed");
    let clips = [clip("one"), clip("two")];
    t.edit(None, Some(&clips[0]));
    let draft = t.draft.as_mut().unwrap();
    assert!(draft.typed && !draft.ready());
    draft.name = "  Good-game! ".into();
    assert!(draft.ready());
    t.commit(&clips).unwrap();
    let mut t = Triggers::load("trigger-typed");
    assert!(t.enabled());
    let saved = &t.book.rules[0];
    assert_eq!(saved.word.phrase(), Some("GOOD GAME"));
    assert_eq!(saved.word.takes().count(), 0);
    t.edit(None, Some(&clips[1]));
    for invalid in [
        "Good GAME",
        "game",
        "that was a good game",
        "hey @play",
        "go / pause",
        "123",
    ] {
        t.draft.as_mut().unwrap().name = invalid.into();
        assert!(t.commit(&clips).is_err(), "{invalid}");
    }
    t.draft.as_mut().unwrap().name = "gameplay".into();
    t.commit(&clips).unwrap();
    t.edit(Some(0), None);
    let draft = t.draft.as_mut().unwrap();
    assert!(draft.typed);
    draft.name = "let’s go".into();
    draft.sensitivity = Sensitivity::Strict;
    t.commit(&clips).unwrap();
    let mut t = Triggers::load("trigger-typed");
    assert_eq!(t.book.rules[0].word.phrase(), Some("LET'S GO"));
    assert_eq!(t.book.rules[0].word.sensitivity, Sensitivity::Strict);
    let mut corrupt = t.book.clone();
    corrupt.rules[0].name = "something else".into();
    corrupt.write(t.file.as_ref().unwrap()).unwrap();
    assert!(Triggers::load("trigger-typed").problem.is_some());
    assert!(t.save(Book::default()));
}

#[test]
fn closing_by_shortcut_discards_a_pending_private_test_in_the_same_frame() {
    use crate::widgets::dialog::harness::Dialog;
    let mut app = App::default();
    app.board.open_list();
    app.board.tab = Tab::Triggers;
    app.board.triggers.edit(None, Some(&clip("one")));
    let (send, recv) = std::sync::mpsc::channel();
    app.board.triggers.checking = Some(recv);
    let mut ui = Dialog::new(app, eg::vec2(520., 480.), App::show_board);
    ui.key(eg::Key::S, eg::Modifiers::ALT | eg::Modifiers::SHIFT);
    assert!(!ui.item.board.open);
    assert!(!ui.item.board.recording());
    assert!(send.send(Ok(true)).is_err());
    assert!(ui.item.board.triggers.draft.is_none());
}

#[test]
fn cancelling_a_private_check_discards_a_queued_success() {
    let mut t = Triggers::default();
    t.edit(None, Some(&clip("one")));
    let (send, recv) = std::sync::mpsc::channel();
    t.checking = Some(recv);
    send.send(Ok(true)).unwrap();
    t.cancel();
    assert!(!t.recording());
    assert_eq!(t.poll_test(), None);
}
