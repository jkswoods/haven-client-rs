//! Guarded by the runner's fresh loopback database and throwaway app profile.
use super::*;
use crate::loopback::{reserve_sockets, until};
use ring::rand::{SecureRandom, SystemRandom};

fn temporary_entry(guest: bool) -> App {
    assert_eq!(
        std::env::var("HAVEN_TEST_EPHEMERAL_SERVER").as_deref(),
        Ok("1")
    );
    assert_eq!(
        std::env::var("HAVEN_TEST_EPHEMERAL_ACCOUNT").as_deref(),
        Ok("1")
    );
    reserve_sockets(1);
    let port = std::env::var("HAVEN_TEST_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let host = format!("http://127.0.0.1:{port}");
    let random = || {
        let mut b = [0; 8];
        SystemRandom::new().fill(&mut b).unwrap();
        format!("{:016x}", u64::from_be_bytes(b))
    };
    let mut app = App {
        host: host.clone(),
        host_fixed: true,
        user: format!("qa{}", random()),
        accepted: true,
        ..Default::default()
    };
    app.access.remember = guest; // Guests must never use the store, even when enabled.
    app.entry.open = true;
    app.entry.address = host.clone();
    app.entry.rules = Rules::load(&host);
    app.entry.guest = guest;
    if !guest {
        app.password = format!("{}!z9A", random());
        app.entry.confirm.clone_from(&app.password);
        app.entry.invite = format!("{host}/?invite=f0a10002");
    }
    let code = app.entry.validate(&app.user, &app.password, true).unwrap();
    let body = app.entry.fields(&app.user, &app.password, &code);
    app.submit_join(body);
    until(&mut app, "new session", |a| {
        a.connected && a.identity["id"].is_number()
    });
    assert!(app.password.is_empty() && app.entry.confirm.is_empty());
    assert_eq!(app.guest(), guest);
    app
}

#[test]
#[ignore = "requires dev.py fixture accounts with guest access enabled on a disposable Haven server"]
fn guest_access_round_trip() {
    let mut app = temporary_entry(true);
    until(&mut app, "guest voice settings", |a| a.entry.guest_voice);
    assert!(!app.access.saved);
    assert_eq!(app.channels.len(), 1);
    let room = app.channels[0].clone();
    assert_eq!(room["name"], "clubhouse");
    app.select(room);
    assert!(app.voice_enabled());
    app.prepare_invite(Some("f0a10002".into()));
    app.start_dm(1);
    assert!(app.nav.add.is_none() && app.nav.dm_request.is_none());
    assert!(!app.group_enabled());
    app.disconnect();
    assert!(app.token.is_empty() && !app.guest() && !app.access.saved);
}

#[test]
#[ignore = "creates a random member and joins a channel on dev.py fixture accounts only"]
fn signup_and_invitation_round_trip() {
    let mut app = temporary_entry(false);
    assert!(!app.channels.iter().any(|c| c["code"] == "f0a10002"));
    assert_eq!(app.nav.add, Some(false));
    assert_eq!(app.nav.extra, "f0a10002");
    app.confirm_channel();
    until(&mut app, "accepted channel invitation", |a| {
        a.channels.iter().any(|c| c["code"] == "f0a10002")
    });
    assert!(app.nav.extra.is_empty() && app.nav.add.is_none());
    app.offer_invite();
    assert!(app.nav.add.is_none());
    app.disconnect();
}
