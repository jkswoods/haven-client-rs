//! The credential store is in memory. The peer is a disposable local socket.
use super::*;
use crate::eg;
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
};
use tungstenite::{Message, WebSocket};

const TIMEOUT: Duration = Duration::from_secs(5);

fn connection(listener: &TcpListener) -> TcpStream {
    let deadline = Instant::now() + TIMEOUT;
    listener.set_nonblocking(true).unwrap();
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(TIMEOUT)).unwrap();
                stream.set_write_timeout(Some(TIMEOUT)).unwrap();
                return stream;
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "Expected a local connection");
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(err) => panic!("Local connection failed: {err}"),
        }
    }
}

fn next(app: &mut App) {
    let event = app.rx.as_ref().unwrap().recv_timeout(TIMEOUT).unwrap();
    app.receive(event);
}

fn start() -> (App, Slot, TcpListener, WebSocket<TcpStream>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let slot = Slot::create(&host).unwrap();
    let mut member = tests::fixture(&host);
    member.admin = true; // A previous login must not confer permissions.
    slot.store(&member).unwrap();
    let mut app = App {
        host,
        host_fixed: true,
        ..Default::default()
    };
    app.resume();
    app.resume();
    assert!(app.tx.is_none() && app.token.is_empty());
    assert_eq!(app.access.progress().unwrap().1, 1);
    next(&mut app);
    assert_eq!(app.access.progress().unwrap().1, 2);
    // This must be an upgrade request, with no preceding HTTP validation.
    let server = tungstenite::accept(connection(&listener)).unwrap();
    (app, slot, listener, server)
}

fn authenticate(server: &mut WebSocket<TcpStream>) {
    server.send(Message::text("0{}")).unwrap();
    assert_eq!(
        server.read().unwrap(),
        Message::text(r#"40{"token":"temporary-session"}"#)
    );
}

fn accept(server: &mut WebSocket<TcpStream>) {
    authenticate(server);
    server.send(Message::text("40{}")).unwrap();
    assert_eq!(
        server.read().unwrap(),
        Message::text(r#"42["get-channels"]"#)
    );
}

fn identity(server: &mut WebSocket<TcpStream>) {
    server.send(Message::text(r#"42["session-info",{"id":101,"username":"guest","displayName":"Maple","isAdmin":false}]"#)).unwrap();
}

#[test]
fn socket_identity_restores_once_and_membership_opens_chat() {
    let (mut app, slot, listener, mut server) = start();
    accept(&mut server);
    assert!(!app.connected && app.tx.is_none());
    identity(&mut server);
    next(&mut app);
    assert!(app.tx.is_some() && !app.connected);
    assert_eq!(app.access.progress().unwrap().1, 3);
    assert_eq!(app.identity["displayName"], "Maple");
    assert!(!flag(&app.identity, "isAdmin"));
    next(&mut app);
    assert!(!app.connected && app.channels.is_empty());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(listener);
    server
        .send(Message::text(
            r#"42["channels-list",[{"id":1,"code":"one","name":"Chat"}]]"#,
        ))
        .unwrap();
    next(&mut app);
    assert!(app.connected && app.access.progress().is_none());
    assert!(app.access.saved && slot.current() && app.access.writing.is_none());
    assert_eq!(app.active["code"], "one");
    assert!(app.call.is_none() && app.password.is_empty());
    slot.remove().unwrap();
}

#[test]
fn a_legacy_server_must_verify_the_same_user_before_exposing_channels() {
    let (mut app, slot, listener, mut server) = start();
    accept(&mut server);
    server
        .send(Message::text(r#"42["channels-list",[]]"#))
        .unwrap();
    let mut fallback = connection(&listener);
    let mut head = BufReader::new(&fallback).lines().map(Result::unwrap);
    assert!(head.next().unwrap().starts_with("GET /api/auth/validate "));
    assert!(head
        .take_while(|s| !s.is_empty())
        .any(|s| s.eq_ignore_ascii_case("Authorization: Bearer temporary-session")));
    assert!(app.rx.as_ref().unwrap().try_recv().is_err());
    assert!(app.token.is_empty() && app.tx.is_none());
    let body = r#"{"username":"guest","displayName":"Maple"}"#;
    write!(
        fallback,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    drop(listener);
    next(&mut app);
    next(&mut app);
    assert!(app.connected && !flag(&app.identity, "isAdmin"));
    server
        .send(Message::text(
            r#"42["session-info",{"id":202,"username":"guest","isAdmin":true}]"#,
        ))
        .unwrap();
    next(&mut app);
    assert!(!app.connected && app.token.is_empty() && !slot.current());
}

#[test]
fn another_account_or_a_guest_never_enters_the_saved_session() {
    for member in [
        json!({"username":"guest","id":102}),
        json!({"username":"another","id":101}),
        json!({"username":"guest","id":101,"isGuest":true}),
    ] {
        let (mut app, slot, _listener, mut server) = start();
        accept(&mut server);
        server
            .send(Message::text(format!(
                "42{}",
                json!(["session-info", member])
            )))
            .unwrap();
        next(&mut app);
        assert!(!app.connected && app.rx.is_none() && app.identity.is_null());
        assert!(!slot.current());
    }
}

#[test]
fn busy_server_retains_sign_in_but_revoked_token_is_forgotten() {
    for (message, keep) in [
        ("Rate limited", true),
        ("Server error", true),
        ("Invalid token", false),
    ] {
        let (mut app, slot, _listener, mut server) = start();
        authenticate(&mut server);
        server
            .send(Message::text(format!("44{}", json!({"message":message}))))
            .unwrap();
        next(&mut app);
        assert!(!app.connected && app.rx.is_none() && app.token.is_empty());
        assert_eq!(slot.current(), keep);
        if keep {
            slot.remove().unwrap();
        }
    }
}

#[test]
fn replacing_the_slot_while_the_first_frame_is_pending_wins() {
    let (mut app, old, _listener, mut server) = start();
    accept(&mut server);
    identity(&mut server);
    let queued = app.rx.as_ref().unwrap().recv_timeout(TIMEOUT).unwrap();
    let replacement = Slot::create(&app.host).unwrap();
    replacement.store(&tests::fixture(&app.host)).unwrap();
    app.receive(queued);
    assert!(!app.connected && app.tx.is_none() && app.token.is_empty());
    assert!(!old.current() && replacement.load(&app.host).is_ok());
    replacement.remove().unwrap();
}

#[test]
fn a_packet_before_acceptance_cannot_log_in_and_explicit_revocation_skips_http() {
    for early in [true, false] {
        let (mut app, slot, listener, mut server) = start();
        if early {
            authenticate(&mut server);
            identity(&mut server);
        } else {
            accept(&mut server);
            server
                .send(Message::text(r#"42["force-logout",{}]"#))
                .unwrap();
        }
        next(&mut app);
        assert!(!app.connected && app.token.is_empty() && app.tx.is_none());
        assert_eq!(slot.current(), early);
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        if early {
            slot.remove().unwrap();
        }
    }
}

#[test]
fn loading_channels_requires_a_current_sign_in_and_a_valid_list() {
    for forget in [true, false] {
        let (mut app, slot, _listener, mut server) = start();
        accept(&mut server);
        identity(&mut server);
        next(&mut app);
        next(&mut app);
        let channels = if forget {
            json!([])
        } else {
            json!({"error":"busy"})
        };
        server
            .send(Message::text(format!(
                "42{}",
                json!(["channels-list", channels])
            )))
            .unwrap();
        let queued = app.rx.as_ref().unwrap().recv_timeout(TIMEOUT).unwrap();
        if forget {
            super::forget(&app.host).unwrap();
        }
        app.receive(queued);
        assert!(!app.connected && app.token.is_empty() && app.rx.is_none());
        assert_eq!(slot.current(), !forget);
        if !forget {
            slot.remove().unwrap();
        }
    }
}

#[test]
fn a_cancelled_or_stalled_connection_cannot_sign_in_later() {
    for cancel in [true, false] {
        let (mut app, slot, _listener, mut server) = start();
        if cancel {
            app.disconnect();
        } else {
            let Some(Phase::Connecting(start, _)) = &mut app.access.resuming else {
                panic!()
            };
            *start -= Duration::from_secs(31);
            app.poll_session(&eg::Context::default());
        }
        assert!(app.rx.is_none() && app.token.is_empty() && slot.current());
        let _ = server.send(Message::text("0{}"));
        assert!(!matches!(server.read(), Ok(Message::Text(_))));
        slot.remove().unwrap();
    }
}

#[test]
fn restoring_is_private_and_idle_and_cancel_stays_in_place() {
    use crate::language::Language;
    for (size, language) in [
        (eg::vec2(520., 480.), Language::German),
        (eg::vec2(1260., 810.), Language::English),
    ] {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        crate::motion::set_reduced(&ctx);
        let mut app = App {
            host: "https://private.example".into(),
            ..Default::default()
        };
        app.prefs.language = language;
        let (tx, rx) = protocol::commands();
        app.access.resuming = Some(Phase::Unlocking(tx));
        let frame = |app: &mut App, events| {
            ctx.run_ui(
                eg::RawInput {
                    focused: true,
                    screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |root| {
                    eg::Panel::left("servers")
                        .exact_size(68.)
                        .show_inside(root, |_| {});
                    app.signin(root);
                },
            )
        };
        let mut cancel = None;
        for step in 1..=3 {
            if step == 2 {
                app.receive(Event::Connecting);
            } else if step == 3 {
                app.tx = app.access.resume_commands();
            }
            for _ in 0..3 {
                frame(&mut app, vec![]);
            }
            let output = frame(&mut app, vec![]);
            let mut labels = Vec::new();
            for shape in output.shapes {
                if let eg::Shape::Text(t) = shape.shape {
                    let rect = t.visual_bounding_rect();
                    let text = t.galley.text();
                    assert!(
                        shape.clip_rect.expand(1.).contains_rect(rect),
                        "{text:?} at {rect:?} extends outside {:?}",
                        shape.clip_rect
                    );
                    if text == language.tr("Cancel") {
                        assert_eq!(*cancel.get_or_insert(rect.center()), rect.center());
                    }
                    labels.push(text.to_owned());
                }
            }
            let (label, actual) = app.access.progress().unwrap();
            assert_eq!(step, actual);
            assert_eq!(
                labels,
                ["H A V E N", language.tr(label), language.tr("Cancel")]
            );
            assert_eq!(
                output.viewport_output[&eg::ViewportId::ROOT].repaint_delay,
                Duration::MAX
            );
        }
        if language == Language::German {
            frame(
                &mut app,
                vec![eg::Event::Key {
                    key: eg::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: eg::Modifiers::NONE,
                }],
            );
        } else {
            let pos = cancel.unwrap();
            for pressed in [true, false] {
                frame(
                    &mut app,
                    vec![
                        eg::Event::PointerMoved(pos),
                        eg::Event::PointerButton {
                            pos,
                            button: eg::PointerButton::Primary,
                            pressed,
                            modifiers: eg::Modifiers::NONE,
                        },
                    ],
                );
            }
        }
        assert!(app.access.progress().is_none() && rx.is_closed());
    }
}
