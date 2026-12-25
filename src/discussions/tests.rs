use super::*;
use crate::protocol::{commands, drain, CommandReceiver};
use crate::widgets::dialog::harness::Dialog;

fn fixture(forum: bool) -> (App, CommandReceiver) {
    let (tx, rx) = commands();
    let active = json!({"id":2,"code":"stage","name":"Games","is_forum":forum,"forum_votes":2,"forum_tags":[{"name":"Co-op"}]});
    (
        App {
            host: "https://chat.example".into(),
            connected: true,
            tx: Some(tx),
            identity: json!({"id":1}),
            channels: vec![active.clone()],
            active,
            messages: vec![
                json!({"id":12,"user_id":2,"username":"Maya","content":"Shall we play?","title":"Game night","thread":{"count":1,"newCount":1}}),
            ],
            ..Default::default()
        },
        rx,
    )
}
fn open(app: &mut App) {
    let m = app.messages[0].clone();
    app.open_thread(&m, None);
    app.packet("thread-messages",&json!({"parentId":12,"messages":[{"id":30,"thread_id":12,"username":"Ellis","user_id":4,"content":"Good plan"}]}));
}
#[test]
fn thread_history_must_match_a_live_request_and_read_markers_follow_the_correct_parent() {
    let (mut app, mut rx) = fixture(false);
    open(&mut app);
    assert_eq!(
        drain(&mut rx).next().unwrap(),
        ("get-thread-messages", json!({"parentId":12}))
    );
    assert_eq!(app.messages[0]["thread"]["newCount"], 0);
    for m in [
        json!({"channelCode":"other","parentId":12}),
        json!({"channelCode":"stage","parentId":999}),
    ] {
        let mut event = m;
        event["message"] = json!({"id":99,"content":"Wrong"});
        app.packet("new-thread-message", &event);
    }
    let event = json!({"channelCode":"stage","parentId":12,"message":{"id":31,"content":"Right"}});
    for _ in 0..2 {
        app.packet("new-thread-message", &event);
        app.packet("thread-updated",&json!({"channelCode":"stage","parentId":12,"thread":{"count":2,"lastReplyId":31,"senderId":7}}));
    }
    assert_eq!(app.discussions.current.as_ref().unwrap().replies.len(), 2);
    assert_eq!(app.messages[0]["thread"]["newCount"], 1);
    app.packet(
        "message-deleted",
        &json!({"channelCode":"stage","messageId":31}),
    );
    assert_eq!(app.discussions.current.as_ref().unwrap().replies.len(), 1);
    app.packet(
        "message-deleted",
        &json!({"channelCode":"stage","messageId":12}),
    );
    assert!(app.discussions.current.is_none());
}
#[test]
fn no_implicit_retry_or_clearing_a_new_draft_after_a_disconnect() {
    let (mut app, mut rx) = fixture(false);
    open(&mut app);
    let reader = app.discussions.current.take().unwrap();
    let key = reader.key.clone();
    app.draft = "Keep this main draft".into();
    app.discussions.drafts.insert(
        key.clone(),
        Draft {
            text: "Another time".into(),
            reply: Some((30, "Ellis".into())),
            ..Default::default()
        },
    );
    app.active["read_only"] = json!(1);
    app.send_reply(&reader);
    assert_eq!(drain(&mut rx).count(), 1);
    app.active["read_only"] = json!(0);
    app.send_reply(&reader);
    app.send_reply(&reader);
    let requests: Vec<_> = drain(&mut rx).collect();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].1[1], "send-thread-message");
    assert_eq!(requests[0].1[2]["replyTo"], 30);
    let req = requests[0].1[0].as_u64().unwrap();
    app.discussions.offline();
    app.send_reply(&reader);
    assert_eq!(drain(&mut rx).count(), 0);
    assert!(!app.discussion_ack(req, &json!({"success":true})));
    assert_eq!(app.discussions.drafts[&key].text, "Another time");
    assert_eq!(app.draft, "Keep this main draft");
    app.discussions.prune(&[]);
    assert!(app.discussions.drafts.is_empty());
}
#[test]
fn reply_link_resolves_to_the_parent_and_closed_or_private_modes_do_not_allow_posting() {
    let (mut app, _) = fixture(true);
    app.history_link(&json!({"threadReply":{"parentId":12,"messageId":22}}));
    assert_eq!(app.discussions.current.as_ref().unwrap().jump, Some(22));
    app.packet(
        "thread-messages",
        &json!({"parentId":12,"blog":true,"closed":true,"messages":[]}),
    );
    let r = app.discussions.current.as_ref().unwrap();
    assert!(r.blog && !app.reply_allowed(r));
    app.packet(
        "topic-updated",
        &json!({"channelCode":"stage","messageId":12,"closed":false,"nsfw":true}),
    );
    assert!(!app.can_discuss(&app.messages[0]));
    app.active["is_dm"] = json!(true);
    assert!(!app.discussion_access());
}
#[test]
fn native_reader_shows_the_parent_and_can_send_at_both_sizes() {
    for size in [eg::vec2(520., 480.), eg::vec2(1200., 800.)] {
        let (mut app, mut rx) = fixture(false);
        open(&mut app);
        let key = app.discussions.current.as_ref().unwrap().key.clone();
        app.discussions.drafts.entry(key.clone()).or_default().text = "Count me in".into();
        let mut screen = Dialog::new(app, size, |app, ctx, p| {
            eg::Area::new("screen".into())
                .fixed_pos(eg::Pos2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_size(ctx.content_rect().size());
                    app.thread_panel(ui, p);
                });
        });
        assert!(screen.visible("Shall we play?"));
        assert!(screen.visible("Good plan"));
        screen.click("Ellis");
        assert!(drain(&mut rx).any(|(cmd, body)| cmd == "get-user-profile" && body["userId"] == 4));
        screen.click(&i::ELLIPSIS.to_string());
        assert!(screen.visible("Copy link"));
        screen.click("Copy text");
        screen.click(&i::REPLY.to_string());
        assert_eq!(
            screen.item.discussions.drafts[&key]
                .reply
                .as_ref()
                .unwrap()
                .0,
            30
        );
        screen.click("Send reply");
        assert!(drain(&mut rx)
            .any(|(_, cmd)| cmd[1] == "send-thread-message" && cmd[2]["parentId"] == 12));
    }
}

#[test]
fn separate_window_can_redock_and_preserves_drafts_on_embedded_desktops() {
    let (mut app, mut rx) = fixture(false);
    open(&mut app);
    let key = app.discussions.current.as_ref().unwrap().key.clone();
    app.discussions.drafts.entry(key.clone()).or_default().text = "Keep me".into();
    let mut panel = Dialog::new(app, eg::vec2(520., 480.), |app, ctx, p| {
        eg::Area::new("screen".into())
            .fixed_pos(eg::Pos2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_size(ctx.content_rect().size());
                app.thread_panel(ui, p);
            });
    });
    panel.click(&i::EXTERNAL_LINK.to_string());
    // The headless egui backend reports Embedded instead of opening OS windows.
    assert!(panel.visible("Good plan"));
    assert_eq!(
        panel.item.discussions.current.as_ref().unwrap().view,
        View::Floating
    );
    panel.click(&i::PANEL_RIGHT.to_string());
    assert_eq!(
        panel.item.discussions.current.as_ref().unwrap().view,
        View::Dock
    );
    assert_eq!(panel.item.discussions.drafts[&key].text, "Keep me");
    assert!(!drain(&mut rx).any(|(_, cmd)| cmd[1] == "send-thread-message"));
}
