use super::*;
use serde_json::json;

const A: &str = "https://orchard.example";
const B: &str = "https://boathouse.example";

fn room(id: i64, name: &str, unread: u64) -> Value {
    json!({"id":id,"code":format!("dm{id:06}"),"is_dm":1,"name":"DM","latestMessageId":id*20,
        "dm_target":{"id":id+100,"username":name,"avatarShape":"circle"},"unreadCount":unread})
}
fn session(host: &str, label: &str, contacts: &[(&str, u64)]) -> App {
    let channel = json!({"id":1,"code":"public01","name":"general","unreadCount":13});
    let mut app = App {
        host: host.into(),
        host_fixed: true,
        connected: true,
        user: "Maple".into(),
        identity: json!({"id":10,"username":"Maple","status":"online"}),
        active: channel.clone(),
        channels: vec![channel],
        ..Default::default()
    };
    app.nav.server = label.into();
    app.channels.extend(
        contacts
            .iter()
            .enumerate()
            .map(|(i, (name, count))| room(i as i64 + 2, name, *count)),
    );
    app
}

// Build without a selected bookmark so setup cannot trigger an extra sign-in.
fn signed_in_desktop(badge: eg::TextureHandle, saved: Bookmarks, active: App) -> Desktop {
    let mut desktop = Desktop::with_bookmarks(badge, Bookmarks::default(), Default::default());
    desktop.prefs = Default::default();
    desktop.current.clone_from(&saved.current);
    desktop.saved = saved;
    desktop.active = active;
    desktop
}

fn sample(ctx: &eg::Context, p: Palette) -> Desktop {
    let mut a = session(
        A,
        "Orchard Club",
        &[("Robin", 2), ("Cleo", 0), ("Rafi", 0), ("Sera", 0)],
    );
    let mut b = session(
        B,
        "The Boathouse",
        &[("Robin", 0), ("Ellis", 4), ("Niko", 0), ("Luna", 0)],
    );
    a.personal_event("preferences", &json!({"pinned_dms":"[\"dm000003\"]"}));
    a.nav.drafts.insert("dm000004".into(), "Local draft".into());
    a.channels[1]["dm_target"]["online"] = json!(true);
    a.channels[2]["dm_target"]["online"] = json!(true);
    a.channels[3]["dm_target"]["online"] = json!(false);
    b.channels[2]["dm_target"]["online"] = json!(true);
    b.channels[2]["dm_target"]["status"] = json!("away");
    b.channels[3]["dm_target"]["online"] = json!(false);
    a.addons.palette = p;
    b.addons.palette = p;
    let mut saved = Bookmarks::default();
    saved.put(A, &a.nav.server);
    saved.put(B, &b.nav.server);
    saved.current = A.into();
    let badge = ctx.load_texture(
        "Haven",
        crate::media::decode(include_bytes!("../../../assets/icon.png"), 128)
            .unwrap()
            .remove(0)
            .0,
        Default::default(),
    );
    let mut desktop = signed_in_desktop(badge, saved, a);
    desktop.parked.insert(B.into(), b);
    desktop.direct = Some(Directory {
        browse: true,
        ..Default::default()
    });
    desktop
}

#[test]
fn only_current_individual_memberships_are_searchable() {
    let mut d = sample(&eg::Context::default(), Palette::default());
    let mut dir = Directory::default();
    d.active.channels.extend([
        json!({"code":"public02","id":9,"name":"Group chat","dm_target":{"id":15,"username":"Secret"}}),
        json!({"id":6,"code":"group","is_dm":true,"is_group":1,"dm_target":{"id":102,"username":"Secret"},"unreadCount":9}),
        json!({"id":7,"code":"self","is_dm":1,"is_self_dm":1,"dm_target":{"id":10,"username":"Maple"}}),
        json!({"id":8,"code":"missing","is_dm":true,"dm_target":null}),
    ]);
    d.active
        .messages
        .push(json!({"content":"Unrelated private message"}));
    let list = d.direct_rows(&dir);
    assert_eq!(list.len(), 8);
    assert!(list[0].pinned && list[0].name == "Cleo");
    assert_eq!(d.active.unread_total(), 24);
    assert_eq!(d.active.unread().direct, 2);
    assert_eq!(
        d.direct_sessions().map(|a| a.unread().direct).sum::<u64>(),
        6
    );
    for (q, n) in [
        ("roBIN", 2),
        ("orchard", 4),
        ("@Robin Boat", 1),
        ("Secret", 0),
        ("Maple", 0),
        ("Unrelated", 0),
    ] {
        dir.query = q.into();
        assert_eq!(d.direct_rows(&dir).len(), n, "{q}");
    }
    dir.query.clear();
    dir.unread = true;
    assert_eq!(d.direct_rows(&dir).len(), 2);
    d.active.personal_event(
        "channel-read",
        &json!({"channelCode":"dm000002","messageId":40}),
    );
    assert_eq!(d.active.unread().direct, 0);
    assert_eq!(d.direct_rows(&dir).len(), 1);
    d.parked.get_mut(B).unwrap().identity["isGuest"] = json!(true);
    assert!(d.direct_rows(&dir).is_empty());
    dir.unread = false;
    d.prefs.streamer = true;
    assert!(d.direct_rows(&dir).is_empty());
}

#[test]
fn matching_server_names_are_distinct_before_selection_and_searchable_by_both_names() {
    let mut d = sample(&eg::Context::default(), Palette::default());
    d.parked.get_mut(B).unwrap().nav.server = "Orchard Club".into();
    d.saved.put(B, "Orchard Club");
    let mut dir = Directory {
        query: "Robin Orchard Club".into(),
        ..Default::default()
    };
    let rows = d.direct_rows(&dir);
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].server, rows[1].server);
    dir.query = "Robin boat".into();
    let rows = d.direct_rows(&dir);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].server, "boathouse.example");
}

#[test]
fn identical_names_room_codes_and_ids_open_on_the_right_server_and_keep_drafts() {
    let mut d = sample(&eg::Context::default(), Palette::default());
    let mut keys = d
        .direct_rows(&Directory::default())
        .into_iter()
        .filter(|r| r.name == "Robin")
        .map(|r| (r.app.host.clone(), r.key))
        .collect::<HashMap<_, _>>();
    let a = keys.remove(A).unwrap();
    let b = keys.remove(B).unwrap();
    assert!(a != b && a.account == b.account && a.room == b.room && a.peer == b.peer);
    d.active.draft = "Public draft".into();
    assert!(d.open_direct(a));
    assert_eq!(d.active.nav.drafts["public01"], "Public draft");
    d.active.draft = "A only".into();
    d.saved.current = B.into();
    assert!(d.open_direct(b));
    assert_eq!(d.active.host, B);
    assert_eq!(d.active.active["dm_target"]["username"], "Robin");
    assert!(d.active.draft.is_empty());
    d.active.draft = "B only".into();
    d.saved.current = A.into();
    assert!(d.open_direct(a));
    assert_eq!(d.active.host, A);
    assert_eq!(d.active.draft, "A only");
    assert_eq!(d.parked[B].draft, "B only");
    d.active.messages.push(json!({"id":77}));
    assert!(d.open_direct(a));
    assert_eq!(d.active.messages.len(), 1);
    assert!(d.active.nav.composer_focus);
    d.switch(A.into());
    assert!(d.direct.is_none());
}

#[test]
fn stale_clicks_cannot_select_after_a_change_of_account_membership_or_privacy() {
    for change in 0..9 {
        let mut d = sample(&eg::Context::default(), Palette::default());
        let app = d.parked.get_mut(B).unwrap();
        let key = Key::of(app, &app.channels[1]).unwrap();
        match change {
            0 => app.session_id = Default::default(),
            1 => app.identity["id"] = json!(999),
            2 => app.channels[1]["dm_target"]["id"] = json!(999),
            3 => app.channels[1]["is_group"] = json!(true),
            4 => app.channels.clear(),
            5 => app.connected = false,
            6 => d.prefs.streamer = true,
            7 => app.host = A.into(),
            _ => {
                d.parked.remove(B);
            }
        }
        assert!(!d.open_direct(key), "change {change}");
        assert_eq!(d.current, A);
        assert_eq!(d.active.active["code"], "public01");
    }
}

#[test]
fn choosing_a_deferred_server_normally_still_opens_its_first_public_room() {
    let mut d = sample(&eg::Context::default(), Palette::default());
    let app = d.parked.get_mut(B).unwrap();
    app.active = Value::Null;
    app.nav.defer_room = true;
    d.saved.current = B.into();
    d.switch(B.into());
    assert!(!d.active.nav.defer_room);
    assert_eq!(d.active.active["code"], "public01");
}

#[test]
fn directory_only_signin_does_not_enter_an_unselected_room() {
    let mut d = sample(&eg::Context::default(), Palette::default());
    let app = d.parked.get_mut(B).unwrap();
    let (tx, mut rx) = protocol::commands();
    app.tx = Some(tx);
    app.nav.defer_room = true;
    app.active = Value::Null;
    let rooms = json!(app.channels);
    app.packet("channels-list", &rooms);
    assert!(app.active.is_null());
    assert!(!protocol::drain(&mut rx)
        .any(|(name, _)| matches!(name, "enter-channel" | "get-messages" | "mark-read")));
    let key = Key::of(app, &app.channels[1]).unwrap();
    d.saved.current = B.into();
    assert!(d.open_direct(key));
    let entered: Vec<_> = protocol::drain(&mut rx)
        .filter(|(name, _)| *name == "enter-channel")
        .collect();
    assert_eq!(entered.len(), 1);
    assert_eq!(entered[0].1["code"], "dm000002");
    assert!(!d.active.nav.defer_room);
}

// Draw through desktop routing. The title bar and server rail reserve real
// space before the directory is measured, including at the minimum size.
struct Window {
    ctx: eg::Context,
    desktop: Desktop,
    size: eg::Vec2,
}
impl Window {
    fn new(compact: bool, light: bool) -> Self {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let p = if light {
            Palette::from_css(crate::theme::BUILTINS[1].1).unwrap()
        } else {
            Palette::default()
        };
        p.apply(&ctx);
        crate::motion::set_reduced(&ctx);
        let mut desktop = sample(&ctx, p);
        desktop.direct = None;
        let size = if compact {
            eg::vec2(520., 480.)
        } else {
            eg::vec2(1260., 810.)
        };
        Self { ctx, desktop, size }
    }
    fn frame(&mut self, events: Vec<eg::Event>) -> eg::FullOutput {
        let app = &mut self.desktop;
        let p = app.active.colors();
        self.ctx.run_ui(
            eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, self.size)),
                focused: true,
                events,
                ..Default::default()
            },
            |root| {
                app.apply_preferences(root.ctx());
                app.bar(root, p);
                if !app.prefs.streamer {
                    app.rail(root, p);
                }
                app.workspace(root, p);
            },
        )
    }
    fn settle(&mut self) -> eg::FullOutput {
        for _ in 0..3 {
            let _ = self.frame(vec![]);
        }
        self.frame(vec![])
    }
    fn labels(&mut self) -> Vec<(String, eg::Rect)> {
        self.settle()
            .shapes
            .into_iter()
            .filter_map(|shape| {
                let eg::Shape::Text(t) = shape.shape else {
                    return None;
                };
                let rect = t.visual_bounding_rect();
                shape
                    .clip_rect
                    .expand(1.)
                    .contains_rect(rect)
                    .then(|| (t.galley.text().to_owned(), rect))
            })
            .collect()
    }
    fn point(&mut self, name: &str) -> eg::Pos2 {
        let labels = self.labels();
        labels
            .iter()
            .find(|(text, _)| text == name)
            .unwrap_or_else(|| panic!("{name:?} missing from {labels:?}"))
            .1
            .center()
    }
    fn pointer(&mut self, pos: eg::Pos2, pressed: bool) {
        self.frame(vec![
            eg::Event::PointerMoved(pos),
            eg::Event::PointerButton {
                pos,
                button: eg::PointerButton::Primary,
                pressed,
                modifiers: eg::Modifiers::NONE,
            },
        ]);
    }
    fn click(&mut self, name: &str) {
        let pos = self.point(name);
        self.pointer(pos, true);
        self.pointer(pos, false);
    }
    fn rail(&mut self) {
        let pos = self
            .labels()
            .into_iter()
            .find(|(t, rect)| *t == i::MESSAGES_SQUARE.to_string() && rect.center().x < 68.)
            .unwrap()
            .1
            .center();
        self.pointer(pos, true);
        self.pointer(pos, false);
    }
    fn key(&mut self, key: eg::Key) {
        for pressed in [true, false] {
            self.frame(vec![eg::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: eg::Modifiers::NONE,
            }]);
        }
    }
}

#[test]
fn rail_search_pick_and_return_work_on_both_layouts_and_palettes() {
    for compact in [true, false] {
        for light in [false, true] {
            let mut w = Window::new(compact, light);
            w.desktop.active.draft = "Not a directory label".into();
            w.rail();
            let dm = w.point("Direct Messages");
            assert!(dm.x > 68.);
            let pos = w.point("Ellis");
            let hovered = w.frame(vec![eg::Event::PointerMoved(pos)]);
            assert_eq!(
                hovered.platform_output.cursor_icon,
                eg::CursorIcon::PointingHand
            );
            assert!(w.labels().iter().any(
                |(text, rect)| text == "The Boathouse" && (rect.center().y - pos.y).abs() < 26.
            ));
            assert!(!w
                .labels()
                .iter()
                .any(|(text, _)| text.contains("Not a directory")));
            w.click("Unread");
            assert!(!w.labels().iter().any(|(text, _)| text == "Cleo"));
            w.click("All");
            w.desktop.saved.current = B.into();
            w.click("Ellis");
            assert_eq!(w.desktop.current, B);
            assert_eq!(w.desktop.active.active["dm_target"]["username"], "Ellis");
            assert_eq!(w.desktop.parked[A].draft, "Not a directory label");
            let labels = w.labels();
            assert_eq!(
                !compact,
                labels.iter().any(|(text, _)| text == "Direct Messages")
            );
            assert!(!labels.iter().any(|(text, _)| text == "DIRECT MESSAGES"));
            assert!(labels.iter().any(|(text, rect)| text == "The Boathouse"
                && rect.center().x > 68.
                && rect.center().y < 95.));
            if compact {
                let back = labels
                    .into_iter()
                    .find(|(t, rect)| {
                        *t == i::ARROW_LEFT.to_string()
                            && rect.center().x > 68.
                            && (38.0..95.0).contains(&rect.center().y)
                    })
                    .unwrap()
                    .1
                    .center();
                w.pointer(back, true);
                w.pointer(back, false);
                assert!(!w.desktop.active.nav.narrow);
            } else {
                w.rail();
            }
            assert!(w.desktop.browsing_directs());
            w.rail();
            assert!(w.desktop.direct.is_none());
        }
    }
}

#[test]
fn typing_never_opens_a_conversation_and_escape_clears_before_closing() {
    let mut w = Window::new(true, false);
    w.rail();
    w.settle();
    w.frame(vec![eg::Event::Text("nobody here".into())]);
    w.point("No matching conversations");
    w.key(eg::Key::Enter);
    assert!(w.desktop.browsing_directs());
    let pos = w.point("nobody here");
    w.pointer(pos, true);
    w.pointer(pos, false);
    w.key(eg::Key::Escape);
    assert_eq!(w.desktop.direct.as_ref().unwrap().query, "");
    w.key(eg::Key::Escape);
    assert!(w.desktop.direct.is_none());
}

#[test]
fn keyboard_can_pick_the_right_identically_named_person() {
    let mut w = Window::new(false, true);
    w.rail();
    w.settle();
    w.frame(vec![eg::Event::Text("rob".into())]);
    let labels = w.labels();
    assert_eq!(labels.iter().filter(|(text, _)| text == "Robin").count(), 2);
    assert_eq!(w.desktop.active.active["code"], "public01");
    w.key(eg::Key::ArrowDown);
    assert_eq!(
        w.desktop.direct.as_ref().unwrap().cursor.unwrap().session,
        w.desktop.parked[B].session_id.0
    );
    w.desktop.saved.current = B.into();
    w.key(eg::Key::Enter);
    assert_eq!(w.desktop.current, B);
    assert_eq!(w.desktop.active.active["dm_target"]["username"], "Robin");
}

#[test]
fn the_new_message_picker_preserves_results_on_cancel_then_opens_in_the_directory() {
    let mut w = Window::new(false, false);
    w.rail();
    w.settle();
    w.frame(vec![eg::Event::Text("Cleo".into())]);
    w.click(&i::PENCIL.to_string());
    w.point("New message");
    w.key(eg::Key::Escape);
    w.settle();
    assert!(!w.desktop.active.profiles.new_dm);
    assert_eq!(w.desktop.direct.as_ref().unwrap().query, "Cleo");
    w.click(&i::PENCIL.to_string());
    w.point("New message");
    w.frame(vec![eg::Event::Text("Sera".into())]);
    w.settle();
    w.key(eg::Key::Enter);
    w.settle();
    assert_eq!(w.desktop.active.active["dm_target"]["username"], "Sera");
    let dir = w.desktop.direct.as_ref().unwrap();
    assert!(!dir.browse && dir.query.is_empty());
    assert!(w.desktop.active.draft.is_empty());
}

#[test]
fn clearing_the_selected_badge_keeps_the_conversation_in_place_in_all() {
    let mut w = Window::new(false, false);
    w.rail();
    w.desktop.saved.current = B.into();
    w.click("Ellis");
    let position = |w: &mut Window| {
        w.labels()
            .into_iter()
            .find(|(t, r)| t == "Ellis" && r.center().x < 337.)
            .unwrap()
            .1
            .center()
    };
    let before = position(&mut w);
    assert_eq!(w.desktop.active.unread().direct, 4);
    w.desktop.active.personal_event(
        "channel-read",
        &json!({"channelCode":"dm000003","messageId":60}),
    );
    assert_eq!(w.desktop.active.unread().direct, 0);
    assert_eq!(position(&mut w), before);
    w.click("Unread");
    assert!(!w
        .labels()
        .iter()
        .any(|(t, r)| t == "Ellis" && r.center().x < 337.));
}

#[test]
fn saved_servers_wait_for_a_click_and_the_directory_can_sleep_at_rest() {
    let mut w = Window::new(false, false);
    let other = "https://studio.example";
    w.desktop.saved.put(other, "Pixel Studio");
    w.desktop.saved.current = A.into();
    w.rail();
    w.point("Pixel Studio");
    assert!(w.desktop.direct.as_ref().unwrap().pending.is_none());
    assert!(w.desktop.session(other).is_none());
    w.frame(vec![eg::Event::PointerGone]);
    if let Some(id) = w.ctx.memory(|m| m.focused()) {
        w.ctx.memory_mut(|m| m.surrender_focus(id));
    }
    let output = w.settle();
    assert_eq!(
        output.viewport_output[&eg::ViewportId::ROOT].repaint_delay,
        std::time::Duration::MAX
    );
    w.click("Connect saved servers");
    assert!(w.desktop.direct.as_ref().unwrap().pending.is_some());
    assert_eq!(w.desktop.current, A);
    w.desktop.prefs.streamer = true;
    w.settle();
    assert!(w.desktop.direct.is_none());
    assert!(w.desktop.session(other).is_none());
}

#[test]
fn keyboard_reveals_a_distant_result_in_the_list_and_beside_the_chat() {
    let mut w = Window::new(false, false);
    w.desktop
        .active
        .channels
        .extend((10..510).map(|id| room(id, &format!("Zed {id:03}"), 0)));
    w.rail();
    let labels = w.labels();
    assert!(
        labels
            .iter()
            .filter(|(text, _)| text.starts_with("Zed"))
            .count()
            < 20
    );
    assert!(!labels.iter().any(|(text, _)| text == "Zed 509"));
    w.key(eg::Key::ArrowUp);
    w.point("Zed 509");
    w.key(eg::Key::Enter);
    assert_eq!(w.desktop.active.active["dm_target"]["username"], "Zed 509");
    assert!(w
        .labels()
        .iter()
        .any(|(text, rect)| text == "Zed 509" && rect.center().x < 337.));
}

#[test]
fn ending_the_active_session_clears_the_directory_and_search() {
    let mut w = Window::new(true, false);
    w.rail();
    w.settle();
    w.frame(vec![eg::Event::Text("Rob".into())]);
    assert_eq!(w.desktop.direct.as_ref().unwrap().query, "Rob");
    w.desktop.active.disconnect();
    w.settle();
    assert!(w.desktop.direct.is_none());
    assert!(!w.labels().iter().any(|(t, _)| t == "Robin" || t == "Rob"));
}

#[test]
fn streamer_mode_erases_the_query_and_all_private_rows_immediately() {
    let mut w = Window::new(false, false);
    w.rail();
    w.settle();
    w.frame(vec![eg::Event::Text("Cleo".into())]);
    w.point("Cleo");
    w.desktop.prefs.streamer = true;
    let output = w.frame(vec![]);
    assert!(w.desktop.direct.is_none());
    assert!(!output.shapes.into_iter().any(|s|matches!(s.shape,eg::Shape::Text(t) if t.galley.text().contains("Cleo")||t.galley.text().contains("Orchard Club"))));
    w.desktop.prefs.streamer = false;
    w.rail();
    assert!(w.desktop.direct.as_ref().unwrap().query.is_empty());
}

// Uses the explicitly selected local fixture only. Both servers create Maple
// and Birch in the same order. Even the account and conversation IDs overlap.
#[test]
#[ignore = "requires two disposable loopback servers from the interop fixture"]
fn native_cross_server_directs() {
    use crate::loopback::until;
    assert_eq!(
        std::env::var("HAVEN_TEST_EPHEMERAL_SERVER").as_deref(),
        Ok("1")
    );
    let ctx = eg::Context::default();
    let login = |prefix: &str, account: &str| {
        let port = std::env::var(format!("HAVEN_TEST_{prefix}PORT"))
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let host = format!("http://127.0.0.1:{port}");
        let path = std::env::var_os(format!("HAVEN_TEST_{prefix}{account}")).unwrap();
        let creds: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let auth = protocol::login(&host, false, creds.clone()).unwrap();
        let mut app = App {
            host,
            host_fixed: true,
            token: s(&auth, "token").into(),
            identity: auth["user"].clone(),
            ..Default::default()
        };
        app.signed_in();
        until(&mut app, "fictional saved sign-in", |a| {
            a.poll_session(&ctx);
            a.access.saved
        });
        app.disconnect();
        app.dm.derive(s(&creds, "password").into());
        app.resume();
        until(&mut app, "encryption setup", |a| {
            a.connected && a.dm.fixture_key()
        });
        app
    };
    let seed = |prefix: &str, message: &str| {
        let recipient = login(prefix, "SECOND");
        let mut owner = login(prefix, "LOGIN");
        let peer = recipient.identity["id"].as_i64().unwrap();
        owner.start_dm(peer);
        until(&mut owner, "open DM", |a| {
            a.active["dm_target"]["id"] == peer && a.can_post() && !a.nav.loading
        });
        owner.draft = message.into();
        owner.submit();
        until(&mut owner, "encrypted DM", |a| {
            !a.outbox.has_work() && a.messages.iter().any(|m| crate::dm::readable(m) == message)
        });
        owner
    };
    let mut first = seed("", "First server only");
    let second = seed("OTHER_", "Other server only");
    let other = second.host.clone();
    let other_code = second.active["code"].clone();
    assert_ne!(first.host, other);
    assert_eq!(
        first.active["dm_target"]["id"],
        second.active["dm_target"]["id"]
    );
    assert_eq!(
        first.active["dm_target"]["username"],
        second.active["dm_target"]["username"]
    );
    drop(second);
    first.draft = "Leave this on the first server".into();
    let mut bookmarks = Bookmarks::default();
    bookmarks.put(&other, "Harbour");
    bookmarks.put(&first.host, "Orchard");
    let badge = ctx.load_texture(
        "test",
        eg::ColorImage::filled([2, 2], C::WHITE),
        Default::default(),
    );
    let mut desktop = signed_in_desktop(badge, bookmarks, first);
    let mut dir = Directory {
        pending: Some(VecDeque::from([other.clone()])),
        ..Default::default()
    };
    desktop.load_saved(&mut dir, &ctx);
    let parked = desktop.parked.get_mut(&other).unwrap();
    // A saved session alone need not unlock a password-protected backup.
    let path = std::env::var_os("HAVEN_TEST_OTHER_LOGIN").unwrap();
    let creds: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    parked.dm.derive(s(&creds, "password").into());
    until(parked, "background membership", |a| a.connected);
    assert!(parked.active.is_null() && parked.messages.is_empty());
    assert!(parked.nav.defer_room);
    assert_eq!(desktop.active.draft, "Leave this on the first server");
    let rows = desktop.direct_rows(&dir);
    assert_eq!(rows.len(), 2);
    let to = rows.iter().find(|r| r.app.host == other).unwrap().key;
    let back = rows.iter().find(|r| r.app.host != other).unwrap().key;
    assert!(desktop.open_direct(to));
    assert_eq!(desktop.active.active["code"], other_code);
    assert!(desktop.active.nav.loading);
    until(&mut desktop.active, "history from the selected DM", |a| {
        !a.nav.loading
            && a.messages
                .iter()
                .any(|m| crate::dm::readable(m) == "Other server only")
    });
    assert!(!desktop
        .active
        .messages
        .iter()
        .any(|m| crate::dm::readable(m) == "First server only"));
    assert!(desktop.active.draft.is_empty());
    assert_eq!(desktop.active.host, other);
    assert!(desktop.open_direct(back));
    assert_eq!(desktop.active.draft, "Leave this on the first server");
    assert!(desktop
        .active
        .messages
        .iter()
        .any(|m| crate::dm::readable(m) == "First server only"));
}
