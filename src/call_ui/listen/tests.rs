use super::*;
use crate::widgets::dialog::harness::Dialog;
const ROOM: &str = "testroom";
fn shared(id: &str) -> Value {
    json!({"channelCode":ROOM,"username":"Ada","userId":5,"trackId":id,
    "title":"Field recording","url":"https://example.invalid/not-loaded",
    "syncState":{"positionSeconds":0.5,"durationSeconds":2.0,"isPlaying":false}})
}
fn with_tracks() -> (Queue, Controls) {
    let mut q = Queue {
        open: true,
        ..Default::default()
    };
    let a = Controls::default();
    q.receive(ROOM, "music-shared", &shared("one"), &a);
    q.receive(
        ROOM,
        "music-queue-update",
        &json!({"channelCode":ROOM,"queue":[{"id":"2","title":"Rain"},{"id":"3","title":"Roads"}]}),
        &a,
    );
    (q, a)
}
#[test]
fn queue_rejects_duplicates_mismatched_rooms_and_stale_permissions() {
    let (mut q, a) = with_tracks();
    let owner = Rights {
        user: 5,
        manage: false,
    };
    let manager = Rights {
        user: 6,
        manage: true,
    };
    q.receive(
        ROOM,
        "music-queue-update",
        &json!({"channelCode":ROOM,"queue":[{"id":"2"},{"id":"2"}]}),
        &a,
    );
    q.receive(
        "otherone",
        "music-stopped",
        &json!({"channelCode":ROOM}),
        &a,
    );
    assert!(q.command(ROOM, owner, Action::Move(0, 1), &a).is_none());
    assert!(q.command(ROOM, owner, Action::Remove(0), &a).is_none());
    assert!(q.command(ROOM, manager, Action::Move(0, 2), &a).is_none());
    assert!(q.command(ROOM, manager, Action::Clear, &a).is_none());
    assert_eq!(
        q.command(ROOM, manager, Action::Move(0, 1), &a).unwrap(),
        (
            "music-queue-reorder",
            json!({"code":ROOM,"entryIds":["3","2"]})
        )
    );
    assert_eq!(q.next[0].id, "2");
    assert!(q.command(ROOM, manager, Action::Shuffle, &a).is_none());
    q.busy = None;
    q.confirm = Some("one".into());
    assert!(q
        .command(
            ROOM,
            Rights {
                user: 6,
                manage: false
            },
            Action::Clear,
            &a
        )
        .is_none());
    assert_eq!(
        q.command(ROOM, owner, Action::Clear, &a),
        Some(("music-stop", json!({"code":ROOM})))
    );
}
#[test]
fn only_a_chosen_file_follows_the_track_and_deafen_or_replacement_drops_it() {
    let (mut q, a) = with_tracks();
    let owner = Rights {
        user: 5,
        manage: false,
    };
    assert!(q.command(ROOM, owner, Action::Toggle, &a).is_none());
    let file = |q: &mut Queue| {
        let (tx, rx) = mpsc::sync_channel(1);
        tx.send(Ok(vec![0.; 2 * RATE as usize])).unwrap();
        q.pending = Some(rx);
    };
    file(&mut q);
    q.tick(&a, &eg::Context::default());
    let state = || {
        a.mixer
            .lock()
            .unwrap()
            .listening
            .as_ref()
            .map(|(f, _)| (f.position, f.playing))
    };
    assert_eq!(state(), Some((24_000, false)));
    assert_eq!(
        q.command(ROOM, owner, Action::Seek(1.), &a).unwrap().0,
        "music-seek"
    );
    assert_eq!(state(), Some((48_000, false)));
    assert!(q.command(ROOM, owner, Action::Seek(f64::NAN), &a).is_none());
    q.receive(
        ROOM,
        "music-control",
        &json!({"channelCode":ROOM,"syncState":{"positionSeconds":1.25,"isPlaying":true}}),
        &a,
    );
    assert!(state().is_some_and(|(i, playing)| playing && (60_000..61_000).contains(&i)));
    a.deaf.store(true, Relaxed);
    q.tick(&a, &eg::Context::default());
    assert!(state().is_none());
    a.deaf.store(false, Relaxed);
    file(&mut q);
    q.receive(ROOM, "music-shared", &shared("new"), &a);
    q.tick(&a, &eg::Context::default());
    assert!(state().is_none());
    assert!(q.pending.is_none() && !q.following);
}
#[test]
fn stop_for_everyone_needs_confirmation_and_can_be_cancelled_in_a_small_dialog() {
    for size in [eg::vec2(520., 480.), eg::vec2(1280., 800.)] {
        let (q, a) = with_tracks();
        let mut screen = Dialog::new(
            (q, a, Instant::now(), false),
            size,
            |(q, a, start, acted), ctx, p| {
                if q.open {
                    *acted |= q
                        .draw(
                            ctx,
                            p,
                            Rights {
                                user: 5,
                                manage: true,
                            },
                            a,
                            *start,
                            &Default::default(),
                        )
                        .is_some();
                }
            },
        );
        assert!(screen.visible("Sync my file…"));
        screen.click("Clear…");
        assert!(screen.visible("Stop and clear"));
        screen.click("Cancel");
        assert!(!screen.item.3);
        screen.click("Done");
        assert!(!screen.item.0.open);
    }
}

#[test]
fn local_choices_follow_exact_promotions_across_reorders_only_once() {
    let (mut q, a) = with_tracks();
    let ctx = eg::Context::default();
    let rain = json!({"id":"2","title":"Rain"});
    let roads = json!({"id":"3","title":"Roads"});
    let pick = q.next[0].clone();
    q.copies.example(&pick);
    q.receive(
        ROOM,
        "music-queue-update",
        &json!({"channelCode":ROOM,"queue":[roads,rain]}),
        &a,
    );
    assert!(!q.copies.has(&q.next[0]));
    assert!(q.copies.has(&q.next[1]));
    q.tick(&a, &ctx);
    assert!(q.pending.is_none());
    let active = json!({"channelCode":ROOM,"trackId":"2","title":"Rain","syncState":{"positionSeconds":0,"isPlaying":false}});
    q.media_keys = Some(Instant::now());
    q.receive(ROOM, "music-shared", &active, &a);
    assert!(q.media_keys.is_none());
    q.receive(
        ROOM,
        "music-queue-update",
        &json!({"channelCode":ROOM,"queue":[roads]}),
        &a,
    );
    let until = Instant::now() + std::time::Duration::from_secs(5);
    while !q.following && Instant::now() < until && q.note.is_empty() {
        q.tick(&a, &ctx);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(q.following && !q.copies.has(&pick), "{}", q.note);
    let length = q.local_duration.unwrap();
    let op = q
        .command(
            ROOM,
            Rights {
                user: 3,
                manage: true,
            },
            Action::Seek(length / 2.),
            &a,
        )
        .unwrap();
    assert_eq!(
        op,
        (
            "music-seek",
            json!({"code":ROOM,"positionSeconds":length/2.})
        )
    );
    q.receive(ROOM, "music-shared", &active, &a);
    assert!(q.following, "a repeated sync is still the same track");
    q.receive(ROOM, "music-shared", &shared("other"), &a);
    q.receive(ROOM, "music-shared", &active, &a);
    q.tick(&a, &ctx);
    assert!(!q.following && q.pending.is_none() && a.mixer.lock().unwrap().listening.is_none());
}

#[test]
fn future_choices_expire_on_removal_identity_change_stop_or_output_reset() {
    let ctx = eg::Context::default();
    for reason in 0..7 {
        let (mut q, a) = with_tracks();
        let pick = q.next[0].clone();
        q.output_epoch = Some(a.mixer.lock().unwrap().output_epoch);
        q.copies.example(&pick);
        match reason {
            0 => q.receive(
                ROOM,
                "music-queue-update",
                &json!({"channelCode":ROOM,"queue":[]}),
                &a,
            ),
            1 => q.receive(ROOM, "music-shared", &shared("2"), &a),
            2 => q.receive(ROOM, "music-stopped", &json!({"channelCode":ROOM}), &a),
            3 => q.stop(&a),
            4 => a.deaf.store(true, Relaxed),
            5 => a.mixer.lock().unwrap().clear(),
            _ => q.receive(
                ROOM,
                "music-queue-update",
                &json!({"channelCode":ROOM,"queue":[{"id":"2","title":"Rain","userId":42}]}),
                &a,
            ),
        }
        q.tick(&a, &ctx);
        assert!(
            !q.copies.has(&pick) && q.pending.is_none() && !q.following,
            "case {reason}"
        );
    }
}
#[test]
fn file_matching_is_private_and_separate_from_room_actions() {
    for size in [eg::vec2(520., 480.), eg::vec2(1280., 800.)] {
        let (mut q, a) = with_tracks();
        q.copies.example(&q.next[0]);
        let mut screen = Dialog::new((q, a, Instant::now()), size, |(q, a, t), ctx, p| {
            assert!(q
                .draw(
                    ctx,
                    p,
                    Rights {
                        user: 8,
                        manage: false
                    },
                    a,
                    *t,
                    &Default::default(),
                )
                .is_none());
        });
        screen.click("My files");
        assert!(screen.item.0.matching);
        assert!(!screen.visible("arrive.wav") && !screen.visible("Clear…"));
        screen.click("Forget upcoming");
        let q = &screen.item.0;
        assert!(!q.copies.has(&q.next[0]));
        assert_eq!(q.next.len(), 2);
    }
}
#[test]
fn activity_offers_only_the_track_being_heard_on_this_device() {
    let (mut q, _) = with_tracks();
    q.clock.as_mut().unwrap().playing = true;
    assert!(q.now_listening().is_none());
    q.local_duration = Some(3.);
    q.following = true;
    assert_eq!(q.now_listening(), Some(("one", "Field recording")));
    q.clock.as_mut().unwrap().playing = false;
    assert!(q.now_listening().is_none());
    q.clock.as_mut().unwrap().playing = true;
    q.local_duration = Some(0.2);
    assert!(q.now_listening().is_none());
}

#[test]
fn advance_needs_explicit_choice_a_matching_clock_and_live_ownership() {
    use super::advance::Advance;
    let (mut q, a) = with_tracks();
    let ctx = eg::Context::default();
    q.following = true;
    q.local_duration = Some(2.);
    q.clock.as_mut().unwrap().playing = true;
    assert!(q.natural_end(ROOM, 5, &ctx).is_none() && !q.advance.selected());
    q.advance = Advance::Ready;
    // Loading someone else's file, even as a moderator, can't move the queue.
    assert!(q.natural_end(ROOM, 6, &ctx).is_none() && q.advance == Advance::Ready);
    q.local_duration = Some(1.8);
    assert!(q.natural_end(ROOM, 5, &ctx).is_none() && q.advance == Advance::Ready);
    q.local_duration = Some(2.);
    assert!(q.natural_end(ROOM, 5, &ctx).is_none() && q.advance == Advance::Playing);
    q.clock.as_mut().unwrap().playing = false;
    assert!(q.natural_end(ROOM, 5, &ctx).is_none() && q.advance == Advance::Ready);
    q.clock.as_mut().unwrap().playing = true;
    // A stale clock or a jump to the end isn't playback.
    q.clock.as_mut().unwrap().seconds = 2.;
    assert!(q.natural_end(ROOM, 5, &ctx).is_none());
    q.clock.as_mut().unwrap().seconds = 0.;
    assert!(q.natural_end(ROOM, 5, &ctx).is_none());
    q.clock.as_mut().unwrap().seconds = 2.;
    assert_eq!(
        q.natural_end(ROOM, 5, &ctx),
        Some(json!({"code":ROOM,"trackId":"one","isSkip":false}))
    );
    q.busy = None;
    assert!(q.natural_end(ROOM, 5, &ctx).is_none());
    q.receive(ROOM, "music-shared", &shared("another"), &a);
    assert!(q.advance == Advance::Ready && !q.following);
    q.stop(&a);
    assert!(!q.advance.selected());
}

#[test]
fn queue_owner_can_opt_in_and_stop_clears_auto_advance() {
    for size in [eg::vec2(520., 480.), eg::vec2(1120., 840.)] {
        let (mut q, a) = with_tracks();
        q.following = true;
        q.local_duration = Some(2.);
        let mut ui = Dialog::new((q, a, Instant::now()), size, |(q, a, start), ctx, p| {
            assert!(q
                .draw(
                    ctx,
                    p,
                    Rights {
                        user: 5,
                        manage: false
                    },
                    a,
                    *start,
                    &Default::default(),
                )
                .is_none());
        });
        ui.click("Advance my tracks in this call");
        assert!(ui.item.0.advance.selected());
        ui.click("Stop listening");
        assert!(!ui.item.0.advance.selected());
    }
}

#[test]
#[ignore = "requires a disposable test Haven with two callers and music enabled"]
fn listen_together_round_trip() {
    use crate::loopback::{feature_room, until};
    fn caller(login: &str) -> App {
        let mut app = feature_room(login, "clubhouse");
        assert_eq!(
            crate::protocol::get_json(&app.host, "/api/ice-servers", Some(&app.token)).unwrap()
                ["iceServers"],
            json!([])
        );
        app.devices.devices.test_tone = true;
        app.join_voice();
        until(&mut app, "music room join", |a| a.music_allowed());
        app
    }
    fn apply(app: &mut App, op: Action) {
        let rights = app.listening_rights();
        let call = app.call.as_mut().unwrap();
        let (event, data) = call
            .queue
            .command(&call.code, rights, op, &call.audio)
            .expect("allowed queue command");
        app.emit(event, data)
    }
    fn queue(a: &mut App) -> &mut Queue {
        &mut a.call.as_mut().unwrap().queue
    }
    fn has(a: &mut App, title: &str) -> bool {
        queue(a).current.as_ref().is_some_and(|e| e.title == title)
    }
    let mut a = caller("HAVEN_TEST_LOGIN");
    let code = a.call.as_ref().unwrap().code.clone();
    // These metadata-only local references do not exist. The server and
    // client should never look up a provider or start playback from the URL.
    for title in ["First", "Second", "Third"] {
        a.emit(
            "music-share",
            json!({"code":code,"title":title,"url":format!("/uploads/{title}.wav")}),
        );
    }
    until(&mut a, "shared playlist", |a| {
        has(a, "First") && queue(a).next.len() == 2
    });
    let mut b = caller("HAVEN_TEST_SECOND");
    until(&mut b, "late queue sync", |a| {
        has(a, "First") && queue(a).next.len() == 2
    });
    assert!(!queue(&mut b).following && !queue(&mut a).following);
    apply(&mut a, Action::Move(1, 0));
    for app in [&mut a, &mut b] {
        until(app, "queue reorder", |a| {
            queue(a).next.first().is_some_and(|e| e.title == "Third")
        });
    }
    let ctx = eg::Context::default();
    let (tx, rx) = mpsc::sync_channel(1);
    tx.send(Ok(vec![0.; 10 * RATE as usize])).unwrap();
    queue(&mut a).pending = Some(rx);
    a.poll_listening(&ctx);
    assert!(queue(&mut a).following);
    apply(&mut a, Action::Toggle);
    until(&mut b, "room pause", |b| {
        queue(b).clock.as_ref().is_some_and(|c| !c.playing)
    });
    apply(&mut a, Action::Seek(8.));
    until(&mut b, "room seek", |b| {
        queue(b)
            .clock
            .as_ref()
            .is_some_and(|c| (c.seconds - 8.).abs() < 0.1)
    });
    queue(&mut a).advance = advance::Advance::Ready;
    apply(&mut a, Action::Toggle);
    until(&mut a, "finish owned selection", |a| {
        a.poll_listening(&ctx);
        has(a, "Third")
    });
    until(&mut b, "queued next selection", |b| has(b, "Third"));
    assert!(!queue(&mut b).following && !queue(&mut a).following);
    apply(&mut a, Action::Skip);
    until(&mut a, "manual skip", |a| has(a, "Second"));
    until(&mut b, "manual skip received", |b| has(b, "Second"));
    queue(&mut a).confirm = queue(&mut a).current.as_ref().map(|e| e.id.clone());
    apply(&mut a, Action::Clear);
    for app in [&mut a, &mut b] {
        until(app, "room stopped", |a| queue(a).current.is_none());
        assert!(queue(app).next.is_empty() && !queue(app).advance.selected());
    }
    // Only after a real post from its author and a listener's explicit
    // choice may this clip be read through Haven's attachment route.
    let name = "light-up.wav";
    let text = crate::files::upload(
        &a.host,
        &a.token,
        std::path::Path::new("tests/sound/light-up.wav"),
    )
    .unwrap();
    let path = crate::files::parse(&text).unwrap().path;
    a.emit("send-message", json!({"code":code, "content":text}));
    for app in [&mut a, &mut b] {
        until(app, "shared speech fixture in call chat", |app| {
            app.messages.iter().any(|m| s(m, "content").contains(&path))
        });
        queue(app).open = true;
    }
    let mut author = Dialog::new(a, eg::vec2(520., 480.), App::listening_dialog);
    author.click("Add from chat…");
    author.click(name);
    assert!(
        queue(&mut author.item).uploads.selected.is_some(),
        "chat file selection"
    );
    assert!(queue(&mut author.item).uploads.picking);
    assert!(queue(&mut author.item).open);
    author.click("Add to room queue");
    until(&mut author.item, "queue chat upload", |a| has(a, name));
    until(&mut b, "see chat upload", |b| has(b, name));
    b.poll_listening(&ctx);
    assert!(!queue(&mut b).following && queue(&mut b).pending.is_none());
    let offer = b.chat_file_offer();
    assert!(std::sync::Arc::ptr_eq(&offer, &b.chat_file_offer()));
    let mut listener = Dialog::new(b, eg::vec2(520., 480.), App::listening_dialog);
    listener.click("Play chat file");
    let b = &mut listener.item;
    until(b, "explicit play", |b| {
        b.poll_listening(&ctx);
        queue(b).following
    });
    let source = queue(b).source.as_ref().unwrap().clone();
    assert_eq!(source.path, path);
    // Relabelling the post while it plays revokes this binding immediately.
    b.packet(
        "message-nsfw",
        &json!({"channelCode":code,"messageId":source.message,"nsfw":true}),
    );
    b.poll_listening(&ctx);
    assert!(!queue(b).following && queue(b).source.is_none());
    assert!(b.chat_file_offer().listen.is_none());
}
