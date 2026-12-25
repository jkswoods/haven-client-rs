use super::*;
use serde_json::json;

fn session() -> App {
    App {
        identity: json!({"id":1,"username":"avery"}),
        connected: true,
        active: json!({"code":"public"}),
        channels: vec![
            json!({"code":"public","name":"Club"}),
            json!({"code":"private","is_dm":true}),
        ],
        ..Default::default()
    }
}
fn message(app: &mut App, code: &str, id: i64, text: &str) {
    app.packet("new-message",&json!({"channelCode":code,"message":{"id":id,"user_id":3,"username":"Sky","content":text}}));
}
fn tick(b: &mut Banners, app: &mut App, all: bool) -> Option<Banner> {
    b.decide(std::iter::once(app), true, all, Instant::now());
    b.current.as_ref().map(|c| c.banner)
}
#[test]
fn silent_fixed_text_follows_mutes_and_clears_on_read() {
    let mut b = Banners::default();
    let mut app = session();
    message(&mut app, "public", 1, "regular");
    assert_eq!(tick(&mut b, &mut app, false), None);
    message(&mut app, "public", 2, "hello @avery");
    let first = tick(&mut b, &mut app, false).unwrap();
    assert_eq!(first.text, "Someone mentioned you");
    message(&mut app, "public", 3, "hello @avery");
    assert_eq!(tick(&mut b, &mut app, false), Some(first));
    app.packet("preferences", &json!({"muted_users":"[3]"}));
    assert_eq!(tick(&mut b, &mut app, false), None);
    app.packet("preferences", &json!({"muted_users":"[]"}));
    message(&mut app, "private", 4, "e2e:secret");
    let direct = tick(&mut b, &mut app, false).unwrap();
    assert_eq!(direct.text, "New direct message");
    assert_ne!(first.token, direct.token);
    app.channels[1]["unreadCount"] = json!(0);
    assert_eq!(tick(&mut b, &mut app, false), None);
    message(&mut app, "public", 5, "private text");
    assert_eq!(
        tick(&mut b, &mut app, true).unwrap().text,
        "New channel activity"
    );
    app.prefs.streamer = true;
    assert_eq!(tick(&mut b, &mut app, true), None);
}
#[test]
fn no_delayed_private_content_after_focus_dnd_server_switch_or_signout() {
    let mut b = Banners::default();
    let mut a = session();
    message(&mut a, "private", 1, "hello");
    b.decide(std::iter::once(&mut a), false, false, Instant::now());
    assert!(tick(&mut b, &mut a, false).is_none());
    a.identity["status"] = json!("dnd");
    message(&mut a, "private", 2, "shh");
    assert!(tick(&mut b, &mut a, true).is_none());
    a.identity["status"] = json!("online");
    for extra in ["nsfw", "ephemeral"] {
        a.packet("new-message",&json!({"channelCode":"private","message":{"id":if extra=="nsfw"{3}else{4},"user_id":2,(extra):true}}));
        assert!(tick(&mut b, &mut a, true).is_none());
    }
    message(&mut a, "private", 5, "private");
    assert!(tick(&mut b, &mut a, true).is_some());
    let mut other = session();
    other.channels[1]["unreadCount"] = json!(2);
    assert!(tick(&mut b, &mut other, true).is_none());
    message(&mut other, "private", 6, "other");
    assert!(tick(&mut b, &mut other, true).is_some());
    other.connected = false;
    assert!(tick(&mut b, &mut other, true).is_none());
}
#[test]
fn ring_has_priority_and_is_cleared_when_the_caller_hangs_up() {
    let mut b = Banners::default();
    let mut app = session();
    message(&mut app, "private", 1, "hello");
    let ring = json!({"code":"private","callerId":4,"callerName":"Sky"});
    app.packet("dm-call-ring", &ring);
    app.notice_changes();
    assert_eq!(tick(&mut b, &mut app, false).unwrap().text, "Incoming call");
    app.packet("dm-call-ring-stop", &ring);
    assert!(tick(&mut b, &mut app, false).is_none());
    assert!(app.call.is_none());
}
