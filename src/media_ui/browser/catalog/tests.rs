use super::*;
use crate::widgets::dialog::harness::Dialog;
fn fixture() -> (App, crate::protocol::CommandReceiver) {
    let (tx, rx) = crate::protocol::commands();
    let room = json!({"id":3,"code":"aa111111","permissions":["manage_tags"]});
    (
        App {
            tx: Some(tx),
            connected: true,
            identity: json!({"id":1}),
            active: room.clone(),
            channels: vec![room],
            ..Default::default()
        },
        rx,
    )
}
fn data() -> Value {
    json!({"channelCode":"aa111111","photos":[{"url":"/uploads/old.png","message_id":4,"tags":["Sunset"],"username":"Maya"},{"url":"/uploads/old.png","message_id":4},{"url":"/uploads/../secret.png","message_id":3}],
        "videos":[{"url":"/uploads/video.mp4","message_id":7,"username":"Sam","name":"Playthrough"}],
        "links":[{"message_id":8,"url":"file:///etc/passwd"},{"message_id":9,"url":"https://example.org/look?hidden=yes","username":"Riley"}]})
}
#[test]
fn catalog_is_requested_only_on_demand_and_never_for_direct_or_private_rooms() {
    for size in [eg::vec2(520., 480.), eg::vec2(1200., 800.)] {
        let (mut app, mut rx) = fixture();
        assert!(app.browse_shared_media(None));
        let mut panel = Dialog::new(app, size, App::show_browser);
        assert!(panel.visible("Whole channel"));
        assert!(rx.try_recv().is_err());
        panel.click("Whole channel");
        assert_eq!(
            rx.try_recv().unwrap(),
            ("get-channel-media", json!({"code":"aa111111"}))
        );
        let mut other = data();
        other["channelCode"] = json!("bb222222");
        panel.item.channel_index(other);
        assert!(panel
            .item
            .media
            .browser
            .as_ref()
            .unwrap()
            .catalog
            .as_ref()
            .unwrap()
            .decoding
            .is_none());
        panel.item.channel_index(data());
        let deadline = Instant::now() + Duration::from_secs(3);
        while !panel.visible("Open a message")
            && Instant::now() < deadline
            && panel
                .item
                .media
                .browser
                .as_ref()
                .unwrap()
                .catalog
                .as_ref()
                .unwrap()
                .rows
                .is_empty()
        {
            std::thread::yield_now();
        }
        panel.click("Videos");
        let catalog = panel
            .item
            .media
            .browser
            .as_ref()
            .unwrap()
            .catalog
            .as_ref()
            .unwrap();
        assert_eq!(catalog.rows.len(), 3);
        assert_eq!(catalog.visible.len(), 1);
        assert_eq!(catalog.rows[catalog.visible[0]].id, 7);
        assert!(rx.try_recv().is_err());
        panel.item.jump_to_media(7);
        let (event, payload) = rx.try_recv().unwrap();
        assert_eq!(event, "get-messages");
        assert_eq!(payload["around"], 7);
        panel.item.active["is_dm"] = json!(1);
        assert!(!panel.visible("Whole channel"));
        assert!(panel.item.media.browser.as_ref().unwrap().catalog.is_none());
        panel.item.active["is_dm"] = json!(0);
        panel.item.channels[0]["is_private"] = json!(1);
        assert!(!panel.item.can_index("aa111111"));
        assert!(rx.try_recv().is_err());
    }
}
#[test]
fn per_file_tag_updates_require_live_permission_and_the_matching_reply() {
    let (mut app, mut rx) = fixture();
    let mut c = Catalog {
        rows: decode(data()),
        query: "#sun".into(),
        selecting: true,
        tags: "Sea".into(),
        ..Default::default()
    };
    c.filter();
    assert_eq!(c.visible.len(), 1);
    let index = c.visible[0];
    c.choices.insert(index);
    app.active["permissions"] = json!([]);
    c.apply(&app, "aa111111");
    assert!(rx.try_recv().is_err());
    app.active["permissions"] = json!(["manage_tags"]);
    c.apply(&app, "aa111111");
    let (_, payload) = rx.try_recv().unwrap();
    assert_eq!(payload[1], "bulk-tag-messages");
    assert_eq!(
        payload[2]["items"],
        json!([{"messageId":4,"url":"/uploads/old.png"}])
    );
    let id = c.saving.unwrap().0;
    app.browse_shared_media(None);
    app.media.browser.as_mut().unwrap().catalog = Some(c);
    let result = json!({"ok":true,"results":[{"messageId":4,"url":"/uploads/old.png","tags":["Sea","Sunset"]}]});
    assert!(!app.catalog_reply(id + 1, &result));
    assert!(app.catalog_reply(id, &result));
    let c = app
        .media
        .browser
        .as_ref()
        .unwrap()
        .catalog
        .as_ref()
        .unwrap();
    assert_eq!(c.rows[index].tags, ["Sea", "Sunset"]);
    assert!(c.choices.is_empty());
    app.packet(
        "message-deleted",
        &json!({"channelCode":"aa111111","messageId":4}),
    );
    assert!(app
        .media
        .browser
        .as_ref()
        .unwrap()
        .catalog
        .as_ref()
        .unwrap()
        .visible
        .is_empty());
}
#[test]
fn index_rejects_invalid_urls_and_hides_known_spoilers_and_disappearing_messages() {
    let (mut app, _) = fixture();
    app.messages = vec![
        json!({"id":4,"content":"spoiler-img:/uploads/old.png"}),
        json!({"id":7,"burn_seconds":7}),
    ];
    let (tx, rx) = mpsc::channel();
    tx.send(decode(data())).unwrap();
    let mut c = Catalog {
        decoding: Some(rx),
        ..Default::default()
    };
    c.poll(&eg::Context::default(), &app);
    assert_eq!(c.rows.len(), 1);
    assert_eq!(c.rows[0].label, "example.org");
    assert!(!c.rows[0].search.contains("hidden"));
}

#[test]
#[ignore = "needs disposable Haven 4.33 with uploads and HAVEN_TEST_FEATURES=1"]
fn batch_media_and_tags_round_trip() {
    use crate::{
        files::Pending,
        loopback::{feature_room, until},
    };
    let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let marker = format!("Photos from practice {}", std::process::id());
    app.draft = marker.clone();
    app.files
        .append(vec![
            Pending::Disk("assets/icon.png".into()),
            Pending::Disk("assets/harbor.webp".into()),
        ])
        .unwrap();
    app.submit();
    until(&mut app, "batch upload", |a| {
        a.messages.iter().any(|m| s(m, "content").contains(&marker))
    });
    let uploads: Vec<_> = app
        .messages
        .iter()
        .filter(|m| s(m, "content").contains(&marker))
        .collect();
    assert_eq!(uploads.len(), 1);
    let message = uploads[0]["id"].as_i64().unwrap();
    let body = crate::media_ui::split_body(uploads[0], &app.host);
    assert_eq!(body.files.len(), 2);
    assert!(body.files[0].2.path.ends_with(".png"));
    assert!(body.files[1].2.path.ends_with(".webp"));
    let code = s(&app.active, "code").to_string();
    assert!(app.browse_shared_media(None));
    let mut catalog = Catalog::default();
    catalog.start(&app, &code);
    app.media.browser.as_mut().unwrap().catalog = Some(catalog);
    let ctx = eg::Context::default();
    until(&mut app, "channel media", |a| {
        let mut c = a.media.browser.as_mut().unwrap().catalog.take().unwrap();
        c.poll(&ctx, a);
        let finished = c.waiting.is_none();
        a.media.browser.as_mut().unwrap().catalog = Some(c);
        finished
    });
    let mut c = app.media.browser.as_mut().unwrap().catalog.take().unwrap();
    c.choices = c
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| (r.id == message).then_some(i))
        .collect();
    assert_eq!(c.choices.len(), 2);
    c.tags = "practice".into();
    c.selecting = true;
    c.apply(&app, &code);
    assert!(c.saving.is_some());
    app.media.browser.as_mut().unwrap().catalog = Some(c);
    until(&mut app, "per-image tags", |a| {
        a.media
            .browser
            .as_ref()
            .unwrap()
            .catalog
            .as_ref()
            .unwrap()
            .saving
            .is_none()
    });
    let c = app
        .media
        .browser
        .as_ref()
        .unwrap()
        .catalog
        .as_ref()
        .unwrap();
    assert_eq!(
        c.rows
            .iter()
            .filter(|r| r.id == message && r.tags.iter().any(|t| t == "practice"))
            .count(),
        2,
        "{}",
        c.notice
    );
}
