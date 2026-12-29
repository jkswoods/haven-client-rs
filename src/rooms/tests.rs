use super::*;

fn context() -> eg::Context {
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    Palette::default().apply(&ctx);
    ctx
}

fn frame(
    app: &mut App,
    ctx: &eg::Context,
    layout: Layout,
    events: Vec<eg::Event>,
) -> eg::FullOutput {
    let input = eg::RawInput {
        screen_rect: Some(eg::Rect::from_min_size(
            eg::Pos2::ZERO,
            eg::vec2(248., 360.),
        )),
        predicted_dt: 1. / 30.,
        events,
        ..Default::default()
    };
    ctx.run_ui(input, |ui| app.room_list(ui, Palette::default(), layout))
}

fn draw(app: &mut App, ctx: &eg::Context, layout: Layout) -> Vec<String> {
    frame(app, ctx, layout, vec![])
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            eg::Shape::Text(t) if s.clip_rect.contains(t.pos + eg::vec2(2., 6.)) => {
                Some(t.galley.text().to_owned())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_speaking_mark_stays_in_its_own_call_and_never_moves_the_live_button() {
    let ctx = context();
    let user = json!({"id":7,"username":"Robin"});
    let mut call = crate::voice::Voice::test_call();
    call.roster.push(user.clone());
    call.receive(
        "stream-info",
        &json!({"channelCode":call.code, "streams":[
            {"userId":7,"type":"screen","username":"Robin","streamId":"example"}
        ]}),
    );
    let mut app = App {
        identity: json!({"id":1,"username":"Local"}),
        channels: vec![
            json!({"id":1, "code":call.code, "name":"Voice", "voiceUsers":[user]}),
            json!({"id":2, "code":"00000002", "name":"Other", "voiceUsers":[user]}),
        ],
        call: Some(call),
        ..Default::default()
    };
    let inspect = |app: &mut App, count| {
        let output = frame(app, &ctx, Layout::Standard, vec![]);
        let mut labels = vec![];
        let mut marks = vec![];
        for item in &output.shapes {
            match &item.shape {
                eg::Shape::Text(t) if matches!(t.galley.text(), "Robin" | "LIVE") => {
                    labels.push((t.galley.text().to_owned(), t.pos));
                }
                eg::Shape::Rect(r)
                    if r.fill == Palette::default().success && r.rect.width() < 3. =>
                {
                    marks.push(r.rect)
                }
                _ => {}
            }
        }
        let live = labels.iter().find(|(name, _)| name == "LIVE").unwrap().1;
        assert_eq!(labels.iter().filter(|(s, _)| s == "Robin").count(), 2);
        assert_eq!(marks.len(), count);
        assert!(marks
            .iter()
            .all(|r| r.left() > live.x + 25. && (r.center().y - live.y).abs() < 13.));
        labels
    };
    inspect(&mut app, 0);
    let quiet = inspect(&mut app, 0);
    let hint = json!({"userId":7, "speaking":true});
    app.call.as_mut().unwrap().receive("voice-speaking", &hint);
    assert_eq!(inspect(&mut app, 5), quiet);
    for key in ["isMuted", "isDeafened"] {
        app.channels[0]["voiceUsers"][0][key] = json!(true);
        assert_eq!(inspect(&mut app, 0), quiet);
        app.channels[0]["voiceUsers"][0][key] = json!(false);
    }
    let set = |app: &mut App, volume| {
        app.call.as_ref().unwrap().set_level(
            7,
            crate::voice::Level {
                volume,
                muted: false,
            },
        )
    };
    set(&mut app, 0);
    assert_eq!(inspect(&mut app, 0), quiet);
    set(&mut app, 100);
    app.call.as_mut().unwrap().receive("voice-speaking", &hint);
    assert_eq!(inspect(&mut app, 5), quiet);
    app.call
        .as_mut()
        .unwrap()
        .receive("voice-speaking", &json!({"userId":7, "speaking":false}));
    assert_eq!(inspect(&mut app, 0), quiet);
}

#[test]
fn the_fallback_headcount_is_distinct_from_a_named_roster() {
    let ctx = context();
    let mut app = App {
        channels: vec![json!({"id":1,"code":"00000001","name":"Voice"})],
        ..Default::default()
    };
    app.packet(
        "voice-count-update",
        &json!({"code":"00000001","count":123}),
    );
    assert!(draw(&mut app, &ctx, Layout::Standard)
        .iter()
        .any(|v| v == "99+"));
    app.packet(
        "voice-users",
        &json!({"code":"00000001","users":[{"id":7,"username":"Robin"}]}),
    );
    let names = draw(&mut app, &ctx, Layout::Standard);
    assert!(names.iter().any(|v| v == "Robin"));
    assert!(!names.iter().any(|v| v == "99+"));
}

#[test]
fn clipped_voice_roster_and_following_room_keep_their_click_targets() {
    let ctx = context();
    let users: Vec<_> = (1..=60)
        .map(|id| json!({"id":id,"username":format!("Guest {id}")}))
        .collect();
    let mut app = App {
        channels: vec![
            json!({"id":1,"code":"voice","name":"Voice","voiceUsers":users}),
            json!({"id":2,"code":"general","name":"General"}),
            json!({"id":3,"code":"games","name":"Games"}),
        ],
        ..Default::default()
    };
    app.active = app.channels[0].clone();
    draw(&mut app, &ctx, Layout::Standard);
    app.cycle_room(false, false);
    for _ in 0..16 {
        draw(&mut app, &ctx, Layout::Standard);
    }
    let click = |app: &mut App, label: &str| {
        let output = frame(app, &ctx, Layout::Standard, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                eg::Shape::Text(t) if t.galley.text() == label => Some(t.pos + eg::vec2(5., 7.)),
                _ => None,
            })
            .expect("visible row");
        for pressed in [true, false] {
            frame(
                app,
                &ctx,
                Layout::Standard,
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
    };
    click(&mut app, "Guest 60");
    assert_eq!(app.profiles.card.as_ref().unwrap()["id"], 60);
    click(&mut app, "General");
    assert_eq!(app.active["code"], "general");
}

#[test]
fn keyboard_jump_reveals_a_room_after_a_large_roster() {
    let ctx = context();
    let mut app = App {
        channels: (0..1000)
            .map(|n| {
                json!({
                    "id":n+1, "code": format!("{n:08}"), "name": format!("Room {n}"),
                    "category":format!("Section {}", n / 10), "voice_enabled":1
                })
            })
            .collect(),
        ..Default::default()
    };
    app.active = app.channels[0].clone();
    app.channels[999]["unreadCount"] = json!(2);
    assert!(draw(&mut app, &ctx, Layout::Compact).contains(&"Room 1".to_owned()));
    let users: Vec<_> = (1..=300)
        .map(|id| json!({"id":id, "username":format!("Guest {id}")}))
        .collect();
    app.packet(
        "voice-count-update",
        &json!({"code":"00000000","count":300,"users":users}),
    );
    let visible = draw(&mut app, &ctx, Layout::Compact);
    assert!(visible.contains(&"Guest 1".to_owned()), "{visible:?}");
    assert!(!visible.contains(&"Room 1".to_owned()));
    app.cycle_room(true, true);
    assert_eq!(app.active["code"], "00000999");
    for _ in 0..16 {
        draw(&mut app, &ctx, Layout::Compact);
    }
    let visible = draw(&mut app, &ctx, Layout::Compact);
    assert!(visible.contains(&"Room 999".to_owned()), "{visible:?}");
    assert!(!visible.contains(&"Guest 1".to_owned()));
}

#[test]
fn categories_follow_server_order_and_update_on_replacement() {
    let ctx = context();
    let mut app = App::default();
    app.packet(
        "channels-list",
        &json!([
            {"id":1, "code":"00000001","name":"One","category":"West"},
            {"id":2, "code":"00000002","name":"Two","category":"East"},
            {"id":3, "code":"00000003","name":"Three","category":"West"},
            {"id":4, "code":"00000004","name":"Four","category":"West","unreadCount":1},
            {"id":5, "code":"00000005","is_dm":true,"dm_target":{"username":"Robin"}}
        ]),
    );
    assert_eq!(app.unread_total(), 1);
    let visible = draw(&mut app, &ctx, Layout::Standard);
    let rooms = visible
        .iter()
        .filter(|s| ["One", "Two", "Three", "Four", "Robin"].contains(&s.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(rooms, ["One", "Three", "Four", "Two", "Robin"]);
    app.nav.collapsed.insert("false:West".into());
    let folded = draw(&mut app, &ctx, Layout::Tabs);
    assert!(folded.contains(&"One".into()) && folded.contains(&"Four".into()));
    assert!(!folded.contains(&"Three".into()) && !folded.contains(&"Robin".into()));
    app.search = "THREE".into();
    assert!(draw(&mut app, &ctx, Layout::Tabs).contains(&"Three".into()));
    app.search = "two".into();
    let filtered = draw(&mut app, &ctx, Layout::Tabs);
    assert!(filtered.contains(&"Two".into()) && !filtered.contains(&"Three".into()));
    app.cycle_room(true, false);
    assert!(app.search.is_empty());
    assert_eq!(app.active["name"], "Three");
    app.nav.selected = 1;
    assert!(draw(&mut app, &ctx, Layout::Tabs).contains(&"Robin".into()));
    app.packet(
        "channels-list",
        &json!([
            {"id":6, "code":"00000006","name":"Six","category":"South"}
        ]),
    );
    let refreshed = draw(&mut app, &ctx, Layout::Standard);
    assert_eq!(app.unread_total(), 0);
    assert!(refreshed.contains(&"SOUTH".into()) && refreshed.contains(&"Six".into()));
    assert!(!refreshed.contains(&"WEST".into()));
}
