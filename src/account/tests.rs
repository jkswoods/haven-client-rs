use super::*;
use crate::widgets::dialog::harness::Dialog;

fn app() -> App {
    let mut app = App {
        host: "https://one.example".into(),
        connected: true,
        identity: json!({"id":22,"username":"River"}),
        user: "River".into(),
        token: "session".into(),
        ..Default::default()
    };
    app.access.remember = false;
    app.open_security();
    app
}
#[test]
fn security_choices_and_private_details_fit_both_widths() {
    for size in [eg::vec2(520., 480.), eg::vec2(1170., 820.)] {
        let (tx, mut rx) = crate::protocol::commands();
        let mut app = app();
        app.tx = Some(tx);
        let mut ui = Dialog::new(app, size, App::security_dialog);
        assert!(ui.visible("Login password"));
        ui.click("Signed-in devices");
        assert_eq!(rx.try_recv().unwrap().0, "get-sessions");
        ui.item.security_tick("sessions-list",&json!({"sessions":[{"device":"Example device","ip":"192.0.2.19","current":false,"since":1726336123000_i64}]}));
        assert!(ui.visible("Example device"));
        assert!(!ui.visible("192.0.2.19"));
        ui.click("Show network addresses");
        assert!(ui.item.security.reveal);
        assert!(ui.visible("192.0.2.19"));
        ui.click("Sign out other sessions…");
        assert!(!ui.item.security.can(&ui.item, Action::Revoke));
        ui.click("Done");
        assert!(!ui.item.security.open && rx.try_recv().is_err());
    }
}
#[test]
fn recovery_codes_are_hidden_and_do_not_survive_park_or_streamer() {
    let mut app = app();
    let page = || View::Codes {
        recovery: true,
        codes: vec![Secret::new("TEST-CODE".into())],
    };
    app.security.go(page());
    let mut ui = Dialog::new(app, eg::vec2(520., 480.), App::security_dialog);
    assert!(!ui.visible("TEST-CODE"));
    ui.click("Show codes");
    assert!(ui.visible("TEST-CODE"));
    ui.item.security.hide();
    assert!(!ui.visible("TEST-CODE"));
    ui.item.open_security();
    ui.item.security.go(page());
    ui.item.security.reveal = true;
    let mut prefs = ui.item.prefs;
    prefs.streamer = true;
    ui.item.set_preferences(prefs);
    assert!(!ui.visible("TEST-CODE") && matches!(ui.item.security.view, View::Menu));
}
#[test]
fn token_rotation_drops_the_old_socket_keeps_the_draft_and_checks_account_scope() {
    for switched in [false, true] {
        let mut a = app();
        a.draft = "local draft".into();
        let (tx, rx) = mpsc::sync_channel(1);
        a.security.request = Some((Action::Revoke, rx));
        tx.send(Ok(Reply {
            token: Some(Secret::new("updated".into())),
            view: View::Done("Updated"),
        }))
        .unwrap();
        a.tx = Some(crate::protocol::commands().0);
        if switched {
            a.identity["id"] = json!(23);
        }
        a.security_tick("", &Value::Null);
        assert_eq!(a.draft, "local draft");
        if switched {
            assert_eq!(a.token, "session");
            assert!(!a.security.open && a.retry.is_none());
        } else {
            assert_eq!(a.token, "updated");
            assert!(a.retry.is_some() && a.tx.is_none() && a.security.open);
        }
    }
}
#[test]
fn password_reset_needs_a_confirmed_backup_state_and_mutations_need_consent() {
    let mut a = app();
    a.security.go(View::Confirm(Action::Password));
    a.security.fields.password = Secret::new("previous".into());
    a.security.fields.new = Secret::new("new sample".into());
    a.security.fields.confirm = a.security.fields.new.clone();
    a.security.fields.checked = true;
    assert!(!a.security.can(&a, Action::Password));
    a.security.go(View::Confirm(Action::Revoke));
    a.security.fields.password = Secret::new("previous".into());
    assert!(!a.security.can(&a, Action::Revoke));
    a.security.fields.checked = true;
    assert!(a.security.can(&a, Action::Revoke));
    a.prefs.streamer = true;
    assert!(!a.security.can(&a, Action::Revoke));
}

fn reviewed(a: &App) -> Security {
    Security {
        account: a.identity["id"].as_i64().unwrap(),
        open: true,
        view: View::Delete(true),
        fields: Fields {
            confirm: Secret::new(a.user.clone()),
            password: Secret::new("example".into()),
            checked: true,
            ..Default::default()
        },
        ..Default::default()
    }
}
#[test]
fn deletion_needs_an_explicit_review_and_current_non_owner_account() {
    for case in 0..9 {
        let (tx, mut rx) = crate::protocol::commands();
        let mut app = app();
        app.tx = Some(tx);
        app.access_rights = crate::admin::Access::from_session(&app.identity);
        let mut page = reviewed(&app);
        match case {
            0 => page.view = View::Delete(false),
            1 => page.fields.confirm.clear(),
            2 => page.fields.checked = false,
            3 => app.identity["id"] = json!(4),
            4 => app.access_rights.apply(&json!({"isAdmin":true})),
            5 => app.prefs.streamer = true,
            6 => page.fields.password.clear(),
            7 => app.identity["isSso"] = json!(true),
            _ => app.identity["isGuest"] = json!(true),
        }
        page.send_removal(&app);
        assert!(rx.try_recv().is_err() && page.deletion.is_none());
    }
}
#[test]
fn deletion_is_never_resent_or_assumed_successful_after_disconnect() {
    let (tx, mut rx) = crate::protocol::commands();
    let mut app = app();
    app.tx = Some(tx);
    app.access_rights = crate::admin::Access::from_session(&app.identity);
    let mut page = reviewed(&app);
    page.send_removal(&app);
    page.send_removal(&app);
    let (event, body) = rx.try_recv().unwrap();
    assert_eq!(event, "__request");
    assert_eq!(body[1], "self-delete-account");
    assert_eq!(body[2]["scrubMessages"], false);
    assert!(rx.try_recv().is_err() && page.fields.password.is_empty());
    app.security = page;
    assert!(!app.deletion_reply(body[0].as_u64().unwrap() + 1, &json!({"success":true})));
    app.failed("offline".into());
    assert!(app.status.contains("wasn’t confirmed"));
    assert!(app.token.is_empty() && app.retry.is_none() && app.security.deletion.is_none());
}
#[test]
#[ignore = "requires open registrations on a disposable loopback server. Creates, recovers and deletes only its own random fixture account"]
fn account_lifecycle_round_trip() {
    use crate::{
        loopback::{reserve_sockets, until},
        protocol,
    };
    use ring::rand::{SecureRandom, SystemRandom};
    assert_eq!(
        std::env::var("HAVEN_TEST_EPHEMERAL_ACCOUNT").as_deref(),
        Ok("1")
    );
    reserve_sockets(1);
    let host = format!(
        "http://127.0.0.1:{}",
        std::env::var("HAVEN_TEST_PORT")
            .unwrap()
            .parse::<u16>()
            .unwrap()
    );
    let random = || {
        let mut b = [0; 8];
        SystemRandom::new().fill(&mut b).unwrap();
        format!("{:016x}", u64::from_be_bytes(b))
    };
    let username = format!("qa{}", random());
    let password = Secret::new(random());
    let signup = protocol::authenticate(
        &host,
        "register",
        json!({"username":username,"password":*password,"ageVerified":true,"eulaVersion":"2.0"}),
    )
    .expect("fixture signup");
    assert_ne!(signup["user"]["isAdmin"], true);
    let id = signup["user"]["id"].as_i64().unwrap();
    let issued = Action::ReplaceRecovery
        .run(
            &host,
            s(&signup, "token"),
            Fields {
                password,
                checked: true,
                ..Default::default()
            },
        )
        .expect("fixture recovery codes");
    let View::Codes {
        recovery: true,
        codes,
    } = issued.view
    else {
        panic!("no recovery codes")
    };
    let new = Secret::new(random());
    crate::joining::recover_fixture(&host, &username, &codes[0], &new);
    let login = protocol::authenticate(
        &host,
        "login",
        json!({"username":username,"password":*new,"ageVerified":true,"eulaVersion":"2.0"}),
    )
    .expect("fixture login");
    assert_eq!(login["user"]["id"], id);
    let token = s(&login, "token").to_owned();
    let (tx, rx) = mpsc::channel();
    let (cmd, commands) = protocol::commands();
    let mut app = App {
        host: host.clone(),
        user: username.clone(),
        token: token.clone(),
        identity: login["user"].clone(),
        tx: Some(cmd),
        rx: Some(rx),
        ..Default::default()
    };
    app.access.remember = false;
    std::thread::spawn(move || protocol::session(&host, token, tx, commands));
    until(&mut app, "fresh account", |a| {
        a.connected && a.access_rights.id == id
    });
    assert_eq!(app.identity["username"], username);
    let mut deletion = reviewed(&app);
    deletion.fields.password = new;
    deletion.send_removal(&app);
    assert!(deletion.deletion.is_some());
    app.security = deletion;
    until(&mut app, "fixture deletion", |a| !a.connected);
    assert_eq!(app.status, "Account deleted on this server.");
    assert!(app.token.is_empty() && app.retry.is_none());
}
