use super::*;
use crate::{
    loopback::{feature_room, until},
    protocol,
    widgets::dialog::harness::Dialog,
};

fn owner() -> (App, protocol::CommandReceiver) {
    let (tx, rx) = protocol::commands();
    let mut app = App {
        connected: true,
        tx: Some(tx),
        access_rights: Access::from_session(&json!({"id":1,"isAdmin":true})),
        ..Default::default()
    };
    app.admin_packet("server-settings", &json!({"voice_relay_port":"40000"}));
    (app, rx)
}

fn save(app: &mut App) {
    let mut form = std::mem::take(&mut app.admin.form);
    form.save(app);
    app.admin.form = form;
}

#[test]
fn relay_saves_once_and_waits_for_service_even_after_settings_arrive() {
    let (mut app, mut rx) = owner();
    for (key, value) in [
        ("voice_relay_mode", "builtin"),
        ("voice_relay_port", "40100"),
        ("voice_relay_workers", "2"),
    ] {
        app.admin.form.set(fields::get(key).unwrap(), value.into());
    }
    save(&mut app);
    let (event, data) = rx.try_recv().unwrap();
    assert_eq!(event, "__request");
    assert_eq!(data[1], "voice-relay-save");
    assert_eq!(
        data[2],
        json!({"port":"40100","workers":"2","address":"","mode":"builtin"})
    );
    let id = data[0].as_u64().unwrap();
    assert_eq!(rx.try_recv().unwrap().0, "get-server-settings");
    assert!(rx.try_recv().is_err());
    app.admin_packet(
        "server-settings",
        &json!({"voice_relay_mode":"builtin","voice_relay_port":"40100","voice_relay_workers":"2"}),
    );
    assert!(app.admin.form.waiting());
    assert!(!app
        .admin
        .form
        .relay_response(&app.access_rights, id + 1, &json!({"ok":true})));
    app.receive(protocol::Event::Reply(
        id,
        json!({"ok":true,"status":{"state":"error","error":"private detail"}}),
    ));
    let form = &app.admin.form;
    assert!(!form.waiting() && form.problem && form.notice.contains("did not start"));
    assert!(!form.relay.status.as_ref().unwrap().0.contains("private"));
}

#[test]
fn relay_decline_preserves_draft_and_demotion_prevents_resubmission() {
    let (mut app, mut rx) = owner();
    app.admin
        .form
        .set(fields::get("voice_relay_mode").unwrap(), "builtin".into());
    save(&mut app);
    let id = rx.try_recv().unwrap().1[0].as_u64().unwrap();
    let _ = rx.try_recv();
    app.receive(protocol::Event::Reply(id, json!({"error":"unavailable"})));
    assert!(app.admin.dirty() && !app.admin.waiting() && app.admin.form.problem);
    app.access_rights =
        Access::from_session(&json!({"id":1,"globalPermissions":["manage_server"]}));
    save(&mut app);
    assert!(rx.try_recv().is_err());
}

#[test]
fn relay_status_refreshes_on_request_and_keeps_server_details_private() {
    fn draw(app: &mut App, ctx: &eg::Context, p: Palette) {
        eg::Modal::new("test-admin-relay".into()).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 65.).min(560.));
            app.admin_page(ui, p, Section::Network, "large server relay");
        });
    }
    for size in [eg::vec2(520., 480.), eg::vec2(1152., 750.)] {
        let (app, mut rx) = owner();
        let mut gui = Dialog::new(app, size, draw);
        assert!(gui.visible("Checking relay…"));
        assert_eq!(rx.try_recv().unwrap().0, "voice-relay-status");
        assert!(rx.try_recv().is_err());
        gui.item.admin_packet(
            "voice-relay-status",
            &json!({"state":"running","calls":2,"people":10,"address":"private"}),
        );
        assert!(gui.visible("Running · 2 calls · 10 people"));
        gui.click("Refresh status");
        assert_eq!(rx.try_recv().unwrap().0, "voice-relay-status");
        assert!(rx.try_recv().is_err());
        gui.item.admin_packet(
            "roles-updated",
            &json!({"userId":1,"isAdmin":false,"globalPermissions":["manage_server"]}),
        );
        assert!(!gui.visible("Refresh status") && !gui.visible("Checking relay…"));
    }
}

#[test]
#[ignore = "requires dev.py fixture relay with a disposable owner and a loopback-only media engine"]
fn voice_relay_settings_round_trip() {
    assert_eq!(std::env::var("HAVEN_TEST_RELAY").as_deref(), Ok("1"));
    assert_eq!(
        std::env::var("HAVEN_TEST_EPHEMERAL_SERVER").as_deref(),
        Ok("1")
    );
    let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    until(&mut app, "owner settings", |a| {
        a.admin.form.ready && a.access_rights.owner
    });
    assert_eq!(app.admin.form.values["voice_relay_address"], "127.0.0.1");
    for (key, value, expected) in [
        ("voice_relay_port", "40100", "Running"),
        ("voice_relay_mode", "off", "Relay is off"),
    ] {
        app.admin.form.set(fields::get(key).unwrap(), value.into());
        save(&mut app);
        assert!(app.admin.form.waiting());
        until(&mut app, "configured relay", |a| !a.admin.form.waiting());
        let form = &app.admin.form;
        assert!(!form.problem && !form.dirty());
        assert_eq!(form.values[key], value);
        let (service, failed) = form.relay.status.as_ref().unwrap();
        assert!(!failed && service.starts_with(expected));
    }
}
