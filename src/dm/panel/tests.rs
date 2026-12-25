use super::*;
use crate::protocol::{commands, drain, CommandReceiver};
use crate::widgets::dialog::harness::Dialog;

fn fixture() -> (App, CommandReceiver, Cipher) {
    let (tx, rx) = commands();
    let user = json!({"id":42,"is_dm":1,"code":"tandem","dm_target":{"id":2,"username":"Sky"}});
    let public = json!({"id":23,"code":"raiders","name":"Raiders"});
    let mut app = App {
        identity: json!({"id":1}),
        connected: true,
        tx: Some(tx),
        active: user.clone(),
        channels: vec![user, public.clone()],
        messages: vec![
            json!({"id":30,"user_id":1,"_opened":true,"content":"See you soon"}),
            json!({"id":31,"user_id":2,"_opened":true,"content":"temporary","destruct_at":"soon"}),
            json!({"id":32,"user_id":2,"_opened":true,"content":"sensitive","nsfw":true}),
            json!({"id":33,"user_id":2,"content":"unencrypted"}),
        ],
        ..Default::default()
    };
    let key = app.dm.install_test_pair(2);
    app.float_dm();
    assert_eq!(app.floating_dm.as_ref().unwrap().lines.len(), 1);
    app.select(public);
    app.draft = "public draft".into();
    (app, rx, key)
}

#[test]
fn popout_sends_only_ciphertext_to_the_original_contact_and_never_marks_read() {
    for size in [eg::vec2(520., 480.), eg::vec2(1160., 770.)] {
        let (mut app, mut rx, key) = fixture();
        app.prefs.undo_seconds = 0;
        drain(&mut rx).for_each(drop);
        let mut ui = Dialog::new(app, size, App::show_floating_dm);
        assert!(ui.visible("See you soon"));
        ui.click("Encrypted reply");
        ui.type_text("private reply");
        ui.click("Send");
        assert_eq!(ui.item.draft, "public draft");
        let (event, payload) = rx.try_recv().unwrap();
        assert_eq!(event, "send-message");
        assert_eq!(payload["code"], "tandem");
        assert_eq!(payload["encrypted"], true);
        assert!(!payload.to_string().contains("private reply"));
        assert_eq!(
            key.decrypt(&super::super::envelope(s(&payload, "content")).unwrap())
                .unwrap(),
            "private reply"
        );
        let echo = json!({"channelCode":"tandem","message":{"id":34,"user_id":1,"content":payload["content"]}});
        ui.item.floating_event("new-message", &echo);
        ui.item.check_delivery("new-message", &echo);
        assert!(ui.visible("private reply"));
        assert!(!ui.item.outbox.has_work());
        assert!(rx.try_recv().is_err());
        ui.click("Open chat");
        assert_eq!(ui.item.active["id"], 42);
        assert_eq!(ui.item.nav.drafts["raiders"], "public draft");
    }
}
#[test]
fn undo_never_touches_the_other_draft_and_pending_text_stays_on_close() {
    let (mut app, mut rx, _) = fixture();
    app.prefs.undo_seconds = 5;
    drain(&mut rx).for_each(drop);
    app.nav.drafts.insert("tandem".into(), "wait".into());
    let mut ui = Dialog::new(app, eg::vec2(520., 480.), App::show_floating_dm);
    ui.click("Send");
    ui.click("Undo");
    assert!(ui.visible("wait"));
    ui.click("Send");
    ui.click("Open chat");
    assert_eq!(ui.item.draft, "wait");
    assert!(!drain(&mut rx).any(|(event, _)| event == "send-message"));
}
#[test]
fn edited_removed_and_forged_messages_are_checked_at_the_wire_boundary() {
    let (mut app, _rx, key) = fixture();
    let add = |app: &mut App, id: i64, from: i64, text: String| {
        app.floating_event(
            "new-message",
            &json!({"channelCode":"tandem","message":{
            "id":id,"user_id":from,"content":text,"_opened":true}}),
        );
    };
    add(&mut app, 34, 2, "forged".into());
    add(&mut app, 35, 3, key.encrypt("wrong sender").unwrap());
    add(&mut app, 36, 2, key.encrypt("||hidden||").unwrap());
    assert_eq!(app.floating_dm.as_ref().unwrap().lines.len(), 2);
    assert_eq!(
        app.floating_dm.as_ref().unwrap().lines[1].body.as_str(),
        "Spoiler"
    );
    app.floating_event(
        "message-edited",
        &json!({"channelCode":"tandem","messageId":36,"content":key.encrypt("edited").unwrap()}),
    );
    assert_eq!(
        app.floating_dm.as_ref().unwrap().lines[1].body.as_str(),
        "edited"
    );
    app.floating_event(
        "message-deleted",
        &json!({"channelCode":"tandem","messageId":36}),
    );
    assert_eq!(app.floating_dm.as_ref().unwrap().lines.len(), 1);
}
#[test]
fn a_stale_panel_cannot_send_across_changed_identity_key_room_or_permission() {
    for case in 0..8 {
        let (mut app, mut rx, _) = fixture();
        drain(&mut rx).for_each(drop);
        let panel = app.floating_dm.take().unwrap();
        app.nav.drafts.insert("tandem".into(), "stay here".into());
        match case {
            0 => app.identity["id"] = json!(3),
            1 => app.channels[0]["id"] = json!(8),
            2 => app.channels[0]["dm_target"]["id"] = json!(9),
            3 => app.channels[0]["is_dm"] = json!(false),
            4 => app.channels[0]["read_only"] = json!(true),
            5 => app.prefs.streamer = true,
            6 => {
                app.dm.install_test_pair(2);
            }
            _ => app.channels.clear(),
        }
        assert!(panel.send(&mut app).is_err());
        assert_eq!(app.nav.drafts["tandem"], "stay here");
        assert!(rx.try_recv().is_err());
        if case != 4 {
            app.floating_dm = Some(panel);
            let mut ui = Dialog::new(app, eg::vec2(520., 480.), App::show_floating_dm);
            assert!(!ui.visible("See you soon") && ui.item.floating_dm.is_none());
        }
    }
}

#[test]
#[ignore = "requires two disposable accounts with DM key storage and a clubhouse feature room"]
fn floating_dm_round_trip() {
    use crate::loopback::{desktop_fixture, reserve_sockets, until};
    reserve_sockets(2);
    assert_eq!(std::env::var("HAVEN_TEST_FEATURES").as_deref(), Ok("1"));
    let mut a = desktop_fixture("HAVEN_TEST_LOGIN");
    let mut b = desktop_fixture("HAVEN_TEST_SECOND");
    until(&mut a, "keys", |c| c.connected && c.dm.fixture_key());
    until(&mut b, "keys", |c| c.connected && c.dm.fixture_key());
    let aid = a.identity["id"].as_i64().unwrap();
    let bid = b.identity["id"].as_i64().unwrap();
    a.start_dm(bid);
    until(&mut a, "first contact", |c| {
        c.active["dm_target"]["id"] == bid && c.can_post() && !c.nav.loading
    });
    b.start_dm(aid);
    until(&mut b, "second contact", |c| {
        c.active["dm_target"]["id"] == aid && c.can_post() && !c.nav.loading
    });
    let code = s(&a.active, "code").to_string();
    a.float_dm();
    assert!(a.floating_dm.is_some());
    let ch = a
        .channels
        .iter()
        .find(|c| c["name"] == "clubhouse")
        .unwrap()
        .clone();
    a.select(ch);
    until(&mut a, "switch", |c| {
        c.active["name"] == "clubhouse" && !c.nav.loading
    });
    a.draft = "public".into();
    let question = format!("Ready {}?", std::process::id());
    b.draft = question.clone();
    b.submit();
    until(&mut a, "floating arrival", |c| {
        c.floating_dm
            .as_ref()
            .is_some_and(|p| p.lines.iter().any(|l| l.body.as_str() == question))
    });
    let reply = format!("Yes {}", std::process::id());
    a.nav.drafts.insert(code, reply.clone());
    let panel = a.floating_dm.take().unwrap();
    panel.send(&mut a).unwrap();
    a.floating_dm = Some(panel);
    until(&mut a, "self echo", |c| !c.outbox.has_work());
    until(&mut b, "private reply", |c| {
        c.messages
            .iter()
            .any(|m| flag(m, "_opened") && m["content"] == reply)
    });
    assert_eq!(a.draft, "public");
    assert!(!a.messages.iter().any(|m| m["content"] == reply));
}
