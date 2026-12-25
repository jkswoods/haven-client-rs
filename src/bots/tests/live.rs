//! Two member clients and a disposable bot using Haven's stock socket API.
//! Only the selected member receives the private follow-up.
use super::*;
use crate::loopback::{feature_request, feature_room, reserve_sockets, until, wait};
use crate::protocol::{self, Event};
use std::sync::mpsc;
struct Bot {
    tx: protocol::CommandSender,
    rx: mpsc::Receiver<Event>,
}

impl Bot {
    fn new(owner: &mut App) -> Self {
        let auth = feature_request(owner, "create-bot", json!({"name":"Event_Guide"}));
        let token = auth["token"].as_str().unwrap().to_owned();
        let host = owner.host.clone();
        let (send, rx) = mpsc::channel();
        let (tx, commands) = protocol::commands();
        reserve_sockets(1);
        std::thread::spawn(move || protocol::session(&host, token, send, commands));
        let rooms = wait(&rx, "channels-list", |_| true);
        let code = &owner.active["code"];
        assert!(rooms.as_array().unwrap().iter().any(|r| r["code"] == *code));
        tx.send(("enter-channel", json!({"code":code}))).unwrap();
        Self { tx, rx }
    }
    fn request(&self, event: &'static str, data: Value) {
        let (key, cmd) = protocol::request(event, data);
        self.tx.send(cmd).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match self
                .rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|_| panic!("No confirmation for {event}"))
            {
                Event::Reply(id, result) if id == key => {
                    assert!(
                        result["success"] == true && result["error"].is_null(),
                        "Haven declined {event}"
                    );
                    break;
                }
                Event::Failure(_) | Event::Rejected => panic!("Lost local bot session"),
                _ => {}
            }
        }
    }
    fn response(&self, message: &Value, kind: &str) -> Value {
        let result = wait(&self.rx, "bot-interaction", |data| {
            data["interaction"]["message_id"] == message["id"]
                && data["interaction"]["type"] == kind
        });
        result["interaction"].clone()
    }
}

#[test]
#[ignore = "requires the temporary bot account and two member clients on dev.py fixture bots"]
fn interactive_bot_round_trip() {
    assert_eq!(
        std::env::var("HAVEN_TEST_EPHEMERAL_SERVER").as_deref(),
        Ok("1")
    );
    let mut owner = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let mut listener = feature_room("HAVEN_TEST_SECOND", "clubhouse");
    let bot = Bot::new(&mut owner);
    let code = owner.active["code"].clone();
    let recipient = listener.identity["id"].clone();
    let post = |text: &str, private: bool| {
        bot.tx
            .send((
                "send-message",
                json!({"code":code,"content":text,"ephemeral":private,
                "recipientId":recipient,"components":[{"type":1,"components":[
                    {"type":2,"label":"Book a spot","custom_id":"pick","style":1}
                ]}]}),
            ))
            .unwrap();
    };
    let message = |app: &mut App, text: &str| {
        until(app, "new interactive bot message", |a| {
            a.messages.iter().any(|m| m["content"] == text)
        });
        app.messages
            .iter()
            .find(|m| m["content"] == text)
            .unwrap()
            .clone()
    };
    post("Choose a session", false);
    let m = message(&mut listener, "Choose a session");
    assert!(usable(&m, false));
    listener.bot_click(&m, tap("pick", Value::Null));
    let click = bot.response(&m, "component");
    assert_eq!(click["custom_id"], "pick");
    bot.request("open-bot-modal",json!({"interactionId":click["id"],"custom_id":"session","title":"Book a spot",
        "components":[{"type":1,"components":[{"type":4,"style":1,"custom_id":"answer","label":"Your choice",
        "min_length":2,"max_length":30,"required":true,"value":"Late session"}]}]}));
    until(&mut listener, "local bot form", |a| a.bots.form.is_some());
    listener.submit_bot_form();
    let answer = bot.response(&m, "modal_submit");
    assert_eq!(answer["custom_id"], "session");
    assert_eq!(answer["fields"][0]["value"], "Late session");
    until(&mut listener, "submitted form closes", |a| {
        a.bots.form.is_none()
    });
    bot.request(
        "edit-bot-parts",
        json!({"messageId":m["id"],"components":[]}),
    );
    until(&mut listener, "button removed from open message", |a| {
        a.messages
            .iter()
            .any(|v| v["id"] == m["id"] && controls(v).next().is_none())
    });
    post("Your booking", true);
    let private = message(&mut listener, "Your booking");
    assert!(usable(&private, false) && private["id"].as_i64().unwrap() < 0);
    listener.bot_click(&private, tap("pick", Value::Null));
    assert_eq!(bot.response(&private, "component")["custom_id"], "pick");
    post("Closed", false);
    message(&mut owner, "Closed");
    assert!(!owner
        .messages
        .iter()
        .any(|m| m["content"] == "Your booking"));
}

#[test]
#[ignore = "requires dev.py fixture bots and an ephemeral bot with newly created message keys"]
fn encrypted_bot_round_trip() {
    assert_eq!(
        std::env::var("HAVEN_TEST_EPHEMERAL_SERVER").as_deref(),
        Ok("1")
    );
    let mut owner = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let mut listener = feature_room("HAVEN_TEST_SECOND", "clubhouse");
    let auth = feature_request(&mut owner, "create-bot", json!({"name":"Session_Guide"}));
    let token = auth["token"].as_str().unwrap().to_owned();
    let host = owner.host.clone();
    let (send, rx) = mpsc::channel();
    let (tx, commands) = protocol::commands();
    let mut guide = App {
        host: host.clone(),
        token: token.clone(),
        identity: json!({"id": auth["bot"]["id"], "username":"Session_Guide"}),
        user: "Session_Guide".into(),
        tx: Some(tx),
        rx: Some(rx),
        ..Default::default()
    };
    // Only this synthetic bot uses the disposable passphrase, never a
    // profile from the host machine.
    guide
        .dm
        .derive(format!("local-fixture-{}", std::process::id()));
    reserve_sockets(1);
    std::thread::spawn(move || protocol::session(&host, token, send, commands));
    until(&mut guide, "guide identity", |a| {
        a.connected && a.dm.fixture_key()
    });
    until(&mut listener, "recipient identity", |a| {
        a.connected && a.dm.fixture_key()
    });
    let who = listener.identity["id"].as_i64().unwrap();
    let id = guide.identity["id"].as_i64().unwrap();
    listener.start_dm(id);
    until(&mut listener, "guide conversation", |a| {
        a.active["dm_target"]["id"] == id && a.can_post() && !a.nav.loading
    });
    guide.start_dm(who);
    until(&mut guide, "recipient conversation", |a| {
        a.active["dm_target"]["id"] == who && a.can_post() && !a.nav.loading
    });
    let pair = guide.dm.cipher(&guide.active).unwrap().clone();
    let private = json!({"haven":"bot-message","content":"Meet here","components":[{"type":1,
        "components":[{"type":2,"label":"Book a spot","custom_id":"pick","style":1}]}]});
    let mut post = json!({"code":guide.active["code"],"content":private.to_string()});
    guide.protect(&mut post).unwrap();
    assert!(!post.to_string().contains("Meet here"));
    guide.emit("send-message", post);
    until(&mut listener, "private button", |a| {
        a.messages.iter().any(|m| m["content"] == "Meet here")
    });
    let m = listener
        .messages
        .iter()
        .find(|m| m["content"] == "Meet here")
        .unwrap()
        .clone();
    assert!(usable(&m, true));
    let bot = Bot {
        tx: guide.tx.take().unwrap(),
        rx: guide.rx.take().unwrap(),
    };
    listener.bot_click(&m, tap("pick", Value::Null));
    let click = bot.response(&m, "component");
    assert!(click.get("custom_id").is_none() && click.get("fields").is_none());
    assert_eq!(
        pair.bot_form(s(&click, "sealed")).unwrap()["custom_id"],
        "pick"
    );
    let mut inner = modal();
    inner["custom_id"] = json!("session");
    let form = pair.encrypt(&inner.to_string()).unwrap();
    bot.request(
        "open-bot-modal",
        json!({"interactionId":click["id"],"sealed":form}),
    );
    until(&mut listener, "private form", |a| a.bots.form.is_some());
    listener.submit_bot_form();
    let answer = bot.response(&m, "modal_submit");
    assert!(answer.get("fields").is_none() && answer.get("custom_id").is_none());
    let clear = pair.bot_form(s(&answer, "sealed")).unwrap();
    assert_eq!(clear["custom_id"], "session");
    assert_eq!(clear["fields"][0]["value"], "Late session");
    until(&mut listener, "private confirmation", |a| {
        a.bots.form.is_none()
    });
}
