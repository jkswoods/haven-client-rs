mod live;
use super::*;
use crate::widgets::dialog::harness::Dialog;

fn fixture() -> (App, crate::protocol::CommandReceiver) {
    let (tx, rx) = crate::protocol::commands();
    let ch = json!({"id":4,"code":"aa111111"});
    let m = json!({"id":3,"user_id":8,"bot":true,"username":"Guide","components":[{"type":1,"components":[{"type":2,"custom_id":"pick","label":"Book a spot"}]}]});
    (
        App {
            tx: Some(tx),
            connected: true,
            channels: vec![ch.clone()],
            active: ch,
            messages: vec![m],
            identity: json!({"id":7}),
            ..Default::default()
        },
        rx,
    )
}
fn modal() -> Value {
    json!({"formId":"reservation","from":"Guide","title":"Book a spot","components":[{"components":[{"type":4,"custom_id":"answer","label":"Your choice","min_length":2,"max_length":30,"required":true,"value":"Late session"}]}]})
}
fn tap(id: &str, answer: Value) -> Interaction {
    Interaction {
        id: id.into(),
        answer,
    }
}
#[test]
fn forms_require_a_local_click_and_send_at_most_once_from_real_controls() {
    for size in [eg::vec2(520., 480.), eg::vec2(1100., 780.)] {
        let (mut app, mut rx) = fixture();
        app.packet("bot-modal", &modal());
        assert!(app.bots.form.is_none());
        let mut card = Dialog::new(app, size, |app, ctx, p| {
            eg::Window::new("Bot")
                .fixed_pos(eg::pos2(30., 30.))
                .show(ctx, |ui| {
                    let m = app.messages[0].clone();
                    if let Some(a) = app.bot_card(ui, p, &m) {
                        app.action(ctx, m, a);
                    }
                });
        });
        card.click("Book a spot");
        let (_, req) = rx.try_recv().unwrap();
        assert_eq!(req[1], "bot-interaction");
        assert_eq!(req[2], json!({"messageId":3,"customId":"pick"}));
        assert!(card
            .item
            .bot_reply(req[0].as_u64().unwrap(), &json!({"ok":true})));
        card.item.packet("bot-modal", &modal());
        let mut view = Dialog::new(card.item, size, App::bot_dialog);
        assert!(view.visible("Bot form · Guide"));
        view.click("Send to bot");
        let (_, req) = rx.try_recv().unwrap();
        assert_eq!(req[1], "submit-bot-modal");
        assert_eq!(
            req[2],
            json!({"formId":"reservation","fields":[{"custom_id":"answer","value":"Late session"}]})
        );
        view.item.submit_bot_form();
        assert!(rx.try_recv().is_err());
        assert!(view
            .item
            .bot_reply(req[0].as_u64().unwrap(), &json!({"ok":true})));
        assert!(view.item.bots.form.is_none());
    }
}
#[test]
fn disabled_duplicate_and_obsolete_buttons_cannot_send() {
    let (mut app, mut rx) = fixture();
    let copy = app.messages[0].clone();
    app.packet(
        "message-bot-parts",
        &json!({"messageId":3,"channelCode":"aa111111","components":[]}),
    );
    app.bot_click(&copy, tap("pick", Value::Null));
    assert!(rx.try_recv().is_err());
    let mut m = copy;
    m["components"][0]["components"][0]["disabled"] = json!(true);
    assert!(response(&m, &tap("pick", Value::Null)).is_none());
    m["components"][0]["components"][0]["disabled"] = json!(false);
    let duplicate = m["components"][0]["components"][0].clone();
    m["components"][0]["components"]
        .as_array_mut()
        .unwrap()
        .push(duplicate);
    assert!(response(&m, &tap("pick", Value::Null)).is_none());
}
#[test]
fn selection_limits_and_slider_steps_are_checked_at_send() {
    let m = json!({"components":[{"components":[{"type":3,"custom_id":"pick","min_values":1,"max_values":2,"options":[{"value":"a"},{"value":"b"}]}]}],"embeds":[{"widgets":[{"type":"slider","custom_id":"speed","min":10,"max":20,"step":5}]}]});
    assert!(response(&m, &tap("pick", json!(["a", "b"]))).is_some());
    for v in [json!([]), json!(["x"]), json!(["a", "a"])] {
        assert!(response(&m, &tap("pick", v)).is_none());
    }
    assert!(response(&m, &tap("speed", json!(15))).is_some());
    assert!(response(&m, &tap("speed", json!(11))).is_none());
}
#[test]
fn private_bot_traffic_never_falls_back_to_a_plain_button_or_form() {
    let (mut app, mut rx) = fixture();
    app.active["is_dm"] = json!(true);
    app.active["dm_target"] = json!({"id":8});
    app.channels[0] = app.active.clone();
    let mut m = app.messages[0].clone();
    m["_bot_parts"] = json!(true);
    m["_opened"] = json!(true);
    dm::incoming(&mut m, false);
    assert!(!usable(&m, true));
    let cipher = app.dm.install_test_pair(8);
    let content = json!({"haven":"bot-message","content":"Choose","components":m["components"]});
    m["content"] = json!(cipher.encrypt(&content.to_string()).unwrap());
    app.messages[0] = m;
    app.dm.dirty = true;
    app.unlock_messages();
    let actual = app.messages[0].clone();
    assert_eq!(actual["content"], "Choose");
    app.bot_click(&actual, tap("pick", Value::Null));
    let (_, req) = rx.try_recv().unwrap();
    assert!(req[2]["customId"].is_null());
    assert_eq!(
        cipher.bot_form(s(&req[2], "sealed")),
        Some(json!({"custom_id":"pick"}))
    );
    app.packet("bot-modal", &modal());
    assert!(app.bots.form.is_none());
    let mut inner = modal();
    inner["custom_id"] = json!("book");
    let outer = json!({"formId":"seat","from":"Guide","botId":8,"sealed":cipher.encrypt(&inner.to_string()).unwrap()});
    app.packet("bot-modal", &outer);
    app.submit_bot_form();
    let (_, req) = rx.try_recv().unwrap();
    assert!(req[2]["fields"].is_null());
    assert_eq!(
        cipher.bot_form(s(&req[2], "sealed")).unwrap()["fields"][0]["value"],
        "Late session"
    );
    app.bots = Default::default();
    app.bot_click(&actual, tap("pick", Value::Null));
    rx.try_recv().unwrap();
    app.packet("bot-modal", &outer);
    app.dm.install_test_pair(8);
    app.submit_bot_form();
    assert!(rx.try_recv().is_err());
}
#[test]
fn ephemeral_messages_are_scoped_to_the_recipient_and_skipped_by_inbox_and_plugins() {
    let (mut a, _) = fixture();
    for id in [4, 7] {
        a.packet("new-message",&json!({"channelCode":"aa111111","message":{"user_id":8,"bot":true,"recipient_id":id,"ephemeral":true,"content":"Private","id":-1}}));
        assert_eq!(a.messages.len(), if id == 7 { 2 } else { 1 });
    }
    assert!(messages::temporary(&a.messages[1]));
    assert_eq!(a.unread_total(), 0);
    assert_eq!(a.nav.waiting, 0);
}
