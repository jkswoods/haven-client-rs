use super::*;
fn fixture() -> (App, crate::protocol::CommandReceiver) {
    let (tx, rx) = crate::protocol::commands();
    let channels = vec![
        json!({"id":1,"code":"room-a","name":"Design","unreadCount":0}),
        json!({"id":2,"code":"room-b","name":"General","unreadCount":2,"unreadMentionIds":[31,32]}),
        json!({"id":3,"code":"room-c","name":"Private","is_dm":1,"dm_target":{"id":9,"username":"friend"}}),
    ];
    let mut app = App {
        active: channels[0].clone(),
        identity: json!({"id":5,"username":"viewer"}),
        channels,
        connected: true,
        tx: Some(tx),
        ..Default::default()
    };
    app.sync_inbox();
    (app, rx)
}
fn msg(id: i64) -> Value {
    json!({"id":id,"user_id":2,"username":"Example","content":"Hello @viewer, a test message","channel_code":"room-a"})
}
#[test]
fn inbox_shows_plain_excerpts_without_revealing_spoilers_or_altering_links() {
    let (app, _) = fixture();
    let excerpt = |body: &str| {
        let mut message = msg(32);
        message["content"] = json!(body);
        Snippet::new(&app.active, &message).unwrap().text
    };
    assert_eq!(
        excerpt("**Build** for _Friday_ · `file_name`"),
        "Build for Friday · file_name"
    );
    assert_eq!(excerpt("**Ready** ||private||"), "Spoiler");
    assert_eq!(
        excerpt("https://example.org/a_b_c"),
        "https://example.org/a_b_c"
    );
    assert_eq!(excerpt("spoiler-img:/uploads/private.png"), "Attachment");
}
#[test]
fn inbox_combines_offline_and_live_activity_without_crossing_search_or_read_cursors() {
    let (mut app, mut rx) = fixture();
    assert_eq!(app.inbox.unread.len(), 2);
    app.filter = "searching".into();
    app.nav.lookup_token = 8;
    app.open_inbox(false);
    let (name, search) = rx.try_recv().unwrap();
    assert_eq!(name, "search-messages");
    assert_eq!(search["query"], "mentions:me");
    app.packet(
        "search-results",
        &json!({"token":search["token"],"results":[
            {"channel_code":"room-b","id":31,"user_id":9,"content":"@viewer hi"},
            {"channel_code":"room-b","id":32,"user_id":1,"content":"looks good"},
            {"channel_code":"room-c","id":31,"content":"wrong room"},
            {"channel_code":"room-a","id":30,"content":"already read"}
        ]}),
    );
    assert!(app.nav.lookup.is_none());
    assert_eq!(app.inbox.search.len(), 2);
    assert!(app
        .inbox
        .search
        .values()
        .all(|s| s.text == "Open the original message"));
    assert!(app.inbox.unread[&31].kind == Kind::Mention);
    assert!(app.inbox.unread[&32].kind == Kind::Reply);
    let mut m = msg(33);
    m["replyContext"] = json!({"user_id":5});
    let data = json!({"channelCode":"room-a","message":m});
    for _ in 0..2 {
        app.packet("new-message", &data);
    }
    assert_eq!(app.inbox.unread.len(), 3);
    assert!(app.inbox.unread[&33].kind == Kind::Both);
    let old = app.inbox.unread[&31].item.clone();
    app.inbox.dismiss(&old);
    app.inbox.sync(&app.channels);
    assert!(!app.inbox.unread.contains_key(&31));
    app.inbox.read("room-b", 32);
    assert_eq!(app.inbox.unread.len(), 1);
    app.packet(
        "message-deleted",
        &json!({"channelCode":"room-a","messageId":33}),
    );
    assert!(app.inbox.unread.is_empty());
    app.inbox.close();
    assert!(app.inbox.search.is_empty());
}
#[test]
fn jump_crosses_rooms_with_one_anchored_history_request_and_preserves_a_draft() {
    let (mut app, mut rx) = fixture();
    app.draft = "still typing".into();
    let t = app.inbox.target("room-b", 32).unwrap();
    app.jump_to_item(&t);
    let history = crate::protocol::drain(&mut rx)
        .filter(|(k, _)| *k == "get-messages")
        .collect::<Vec<_>>();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].1["around"], 32);
    assert_eq!(app.active["code"], "room-b");
    assert_eq!(app.nav.drafts["room-a"], "still typing");
    assert!(app.inbox.unread.contains_key(&32));
    app.packet("message-history",&json!({"channelCode":"room-b","around":32,"messages":[{"id":32,"user_id":7,"content":"test"}]}));
    assert_eq!(app.nav.anchor, Some(32));
    assert!(!app.inbox.unread.contains_key(&32));
}
#[test]
fn local_file_is_scoped_opaque_and_survives_restart_including_overdue_reminders() {
    let (mut app, _) = fixture();
    app.host = "https://test.invalid".into();
    app.sync_inbox();
    let t = app.inbox.target("room-a", 22).unwrap();
    app.inbox.remember(&t, &app.active, &msg(22));
    app.inbox.save(t.clone(), "  Meeting   notes  ", "");
    app.inbox
        .save(t.clone(), "Read later", "  Review proposal  ");
    app.inbox.remind(t.clone(), now() - 30);
    let path = app.inbox.file.clone().unwrap();
    let json = fs::read_to_string(&path).unwrap();
    for unsafe_value in [
        "test.invalid",
        "Example",
        "Hello",
        "viewer",
        "room-a",
        "Design",
        "test message",
    ] {
        assert!(!json.contains(unsafe_value));
    }
    app.inbox = Inbox::default();
    app.sync_inbox();
    assert!(app.inbox.due() && app.inbox.snippets.is_empty());
    assert_eq!(app.inbox.store.saved.len(), 1);
    assert_eq!(app.inbox.store.saved[0].collection, "Read later");
    assert_eq!(app.inbox.store.saved[0].note, "Review proposal");
    assert!(app.inbox.store.saved[0].saved_at > 0);
    let ctx = eg::Context::default();
    app.prefs.streamer = true;
    app.check_reminders(&ctx);
    assert_eq!(app.feedback.drain().count(), 0);
    app.prefs.streamer = false;
    for _ in 0..3 {
        app.check_reminders(&ctx);
    }
    assert_eq!(app.feedback.drain().count(), 1);
    app.inbox.complete(true);
    assert!(!app.inbox.due());
    assert_eq!(app.inbox.store.reminders.len(), 1);
    app.identity["id"] = json!(8);
    app.sync_inbox();
    assert!(app.inbox.store.saved.is_empty() && app.inbox.store.reminders.is_empty());
    assert_ne!(app.inbox.file.unwrap(), path);
}
#[test]
fn temporary_unverified_and_private_content_cannot_enter_previews() {
    let (mut app, _) = fixture();
    for (k, v) in [
        ("burn_seconds", json!(30)),
        ("destruct_at", json!("2040-04-02T13:00:00Z")),
        ("_unverified", json!(true)),
        ("encrypted", json!(true)),
        ("nsfw", json!(true)),
    ] {
        let mut m = msg(52);
        m[k] = v;
        app.organize(&m, false);
        assert!(!app.inbox.open());
    }
    let t = app.inbox.target("room-c", 53).unwrap();
    app.inbox.remember(&t, &app.channels[2], &msg(53));
    assert!(app.inbox.snippets.is_empty());
    let t = app.inbox.target("room-a", 54).unwrap();
    app.inbox.save(t.clone(), "Project", "");
    app.inbox.remind(t.clone(), now() - 1);
    app.inbox.remember(&t, &app.channels[0], &msg(54));
    assert!(app.inbox.due() && app.inbox.snippets.contains_key(&t));
    app.channels.remove(0);
    app.sync_inbox();
    assert!(!app.inbox.due() && app.inbox.snippets.is_empty());
    assert!(app.inbox.channel(&t, &app.channels).is_none());
}
fn frame(app: &mut App, ctx: &eg::Context, events: Vec<eg::Event>) -> eg::FullOutput {
    ctx.run_ui(
        eg::RawInput {
            screen_rect: Some(eg::Rect::from_min_size(
                eg::Pos2::ZERO,
                eg::vec2(416., 500.),
            )),
            events,
            ..Default::default()
        },
        |root| app.inbox_dialog(root.ctx(), Palette::default()),
    )
}
fn click(app: &mut App, ctx: &eg::Context, label: &str) {
    for _ in 0..4 {
        frame(app, ctx, vec![]);
    }
    let labels = frame(app, ctx, vec![])
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            eg::Shape::Text(t) if s.clip_rect.contains(t.pos + t.galley.size() * 0.5) => {
                Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
            }
            _ => None,
        })
        .collect::<HashMap<_, _>>();
    let pos = *labels
        .get(label)
        .unwrap_or_else(|| panic!("Missing {label}. {labels:?}"));
    assert!(pos.x > 0. && pos.x < 416. && pos.y > 0. && pos.y < 500.);
    for pressed in [true, false] {
        frame(
            app,
            ctx,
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
#[test]
fn compact_dialog_saves_schedules_and_opens_an_original_by_click() {
    let (mut app, mut rx) = fixture();
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    Palette::default().apply(&ctx);
    app.action(&ctx, msg(14), messages::Action::Save);
    click(&mut app, &ctx, "Save");
    assert!(app.inbox.is_saved("room-a", &msg(14)) && !app.inbox.open());
    app.action(&ctx, msg(14), messages::Action::Remind);
    click(&mut app, &ctx, "1 hour");
    click(&mut app, &ctx, "Set reminder");
    assert!((3597..=3600).contains(&(app.inbox.first().unwrap().due - now())));
    app.open_inbox(false);
    click(&mut app, &ctx, "Saved");
    click(&mut app, &ctx, "Hello @viewer, a test message");
    assert!(!app.inbox.open());
    assert!(crate::protocol::drain(&mut rx).any(|(k, v)| k == "get-messages" && v["around"] == 14));
}

#[test]
fn inherited_privacy_clears_existing_snippets_without_losing_the_reference() {
    let (mut app, _) = fixture();
    let t = app.inbox.target("room-a", 22).unwrap();
    app.inbox.save(t.clone(), "Reference", "");
    app.inbox.remember(&t, &app.active, &msg(22));
    assert!(app.inbox.snippets.contains_key(&t));
    app.channels[0]["parent_channel_id"] = json!(2);
    app.channels[1]["is_private"] = json!(true);
    app.sync_inbox();
    app.inbox.remember(&t, &app.active, &msg(22));
    assert!(!app.inbox.snippets.contains_key(&t));
    assert!(app.inbox.is_saved("room-a", &msg(22)));
}

#[test]
#[ignore = "requires two disposable users in a shared public channel on a loopback Haven server"]
fn mentions_replies_and_delayed_delivery_on_loopback() {
    use crate::loopback::{desktop_fixture, reserve_sockets, until};
    reserve_sockets(2);
    let mut a = desktop_fixture("HAVEN_TEST_LOGIN");
    let mut b = desktop_fixture("HAVEN_TEST_SECOND");
    for client in [&mut a, &mut b] {
        until(client, "shared channel", |c| {
            c.connected && c.can_post() && c.public_chat() && !c.nav.loading
        });
        client.feedback.focused = false;
    }
    let ctx = eg::Context::default();
    let code = a.active["code"].clone();
    assert_eq!(code, b.active["code"]);
    let note = format!(
        "@{} Inbox check {}",
        s(&b.identity, "username"),
        std::process::id()
    );
    a.prefs.undo_seconds = 5;
    a.draft = note.clone();
    a.submit();
    assert!(a.outbox.waiting());
    a.send_due(&ctx, Instant::now() + Duration::from_secs(6));
    until(&mut a, "confirmed delayed message", |c| {
        !c.outbox.has_work()
    });
    until(&mut b, "incoming mention", |c| {
        c.messages.iter().any(|m| m["content"] == note)
    });
    let m = b
        .messages
        .iter()
        .find(|m| m["content"] == note)
        .unwrap()
        .clone();
    let id = m["id"].as_i64().unwrap();
    let item = b.inbox.target(s(&b.active, "code"), id).unwrap();
    assert!(matches!(
        b.inbox.unread.get(&id).map(|u| u.kind),
        Some(Kind::Mention)
    ));
    // Exercise the same search as freshly connected clients with only an
    // unread ID, without opening a second socket or advancing the read cursor.
    b.inbox.unread.get_mut(&id).unwrap().kind = Kind::Unknown;
    b.inbox.snippets.remove(&item);
    b.open_inbox(false);
    until(&mut b, "unread preview search", |c| c.inbox.query.is_none());
    assert!(b.inbox.search.contains_key(&item));
    assert!(b.inbox.unread[&id].kind == Kind::Mention && b.nav.lookup.is_none());
    b.inbox.close();
    b.inbox
        .save(item.clone(), "Check later", "Review the reply");
    b.inbox.remind(item.clone(), now() - 1);
    assert!(b.inbox.due());
    let reply = format!("Reply to check {}", std::process::id());
    b.nav.reply = Some(m);
    b.draft = reply.clone();
    b.submit();
    until(&mut a, "incoming reply", |c| {
        c.messages.iter().any(|m| m["content"] == reply)
    });
    let reply_id = a.messages.iter().find(|m| m["content"] == reply).unwrap()["id"]
        .as_i64()
        .unwrap();
    assert!(matches!(
        a.inbox.unread.get(&reply_id).map(|u| u.kind),
        Some(Kind::Reply)
    ));
    b.emit(
        "delete-message",
        json!({"channelCode":code,"messageId":reply_id}),
    );
    until(&mut a, "reply deletion", |c| {
        !c.inbox.unread.contains_key(&reply_id)
    });
    a.emit("delete-message", json!({"channelCode":code,"messageId":id}));
    until(&mut b, "mention deletion", |c| {
        !c.inbox.unread.contains_key(&id)
    });
    assert!(!b.inbox.due() && !b.inbox.store.saved.iter().any(|s| s.item == item));
}
