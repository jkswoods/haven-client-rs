use super::*;

fn example() -> App {
    let identity = json!({"id": 7, "username": "River", "avatar_shape":"rounded"});
    let mut app = App {
        connected: true,
        active: json!({"code":"chat"}),
        identity: identity.clone(),
        ..Default::default()
    };
    app.profiles.card = Some(identity);
    app
}

#[test]
#[ignore = "needs two disposable accounts in a loopback Haven channel with full member visibility"]
fn avatar_shape_round_trip() {
    use crate::{
        loopback::{desktop_fixture, reserve_sockets, until},
        widgets::dialog::harness::Dialog,
    };
    reserve_sockets(2);
    let mut observer = desktop_fixture("HAVEN_TEST_LOGIN");
    let mut owner = desktop_fixture("HAVEN_TEST_SECOND");
    let id = owner.identity["id"].as_i64().unwrap();
    let uid = json!(id);
    until(&mut owner, "own profile", |app| {
        app.connected && app.person(&uid).is_some()
    });
    until(&mut observer, "other member", |app| {
        app.connected && app.person(&uid).is_some()
    });
    owner.open_profile(id);
    until(&mut owner, "profile response", |app| {
        app.profiles.requested.is_none()
    });
    let saved = owner.avatar_shape(&owner.identity);
    let next = if saved == Shape::Hex {
        Shape::Diamond
    } else {
        Shape::Hex
    };
    let mut ui = Dialog::new(owner, eg::vec2(990., 800.), App::profile_dialog);
    ui.click("Edit profile and status");
    ui.click(if next == Shape::Hex {
        "Hexagon"
    } else {
        "Diamond"
    });
    ui.click("Save changes");
    until(&mut ui.item, "shape confirmation", |app| {
        app.profiles.pending_shape.is_none() && Shape::record(&app.identity) == Some(next)
    });
    until(&mut observer, "other client's member list", |app| {
        app.person(&uid).and_then(Shape::record) == Some(next)
    });
    let old_message = json!({"id":100,"user_id":id, "avatar_shape":saved.name()});
    assert_eq!(observer.avatar_shape(&old_message), next);
    observer.open_profile(id);
    until(&mut observer, "fresh profile from Haven", |app| {
        app.profiles.requested.is_none()
    });
    assert_eq!(
        observer.profiles.card.as_ref().and_then(Shape::record),
        Some(next)
    );
    ui.item.save_shape(&eg::Context::default(), saved);
    until(&mut ui.item, "restore disposable profile", |app| {
        app.profiles.pending_shape.is_none() && Shape::record(&app.identity) == Some(saved)
    });
    until(&mut observer, "restored shape", |app| {
        app.avatar_shape(&old_message) == saved
    });
}

#[test]
fn live_shape_wins_over_snapshots_including_initials_and_stale_receipts() {
    let ctx = eg::Context::default();
    let mut app = example();
    let (tx, mut rx) = crate::protocol::commands();
    app.tx = Some(tx);
    app.presence(
        "online-users",
        &json!({"channelCode":"chat","users":[
            {"id":7,"avatarShape":"squircle"}, {"id":4,"avatar_shape":"hex"}
        ]}),
    );
    let history = json!({"id": 51, "user_id":7, "avatar_shape":"circle"});
    assert_eq!(app.avatar_shape(&history), Shape::Squircle);
    app.save_shape(&ctx, Shape::Diamond);
    assert_eq!(
        rx.try_recv().unwrap(),
        ("set-avatar-shape", json!({"shape":"diamond"}))
    );
    assert_eq!(app.avatar_shape(&history), Shape::Diamond);
    app.presence("avatar-shape-updated", &json!({"shape":"rounded"}));
    assert_eq!(app.avatar_shape(&app.identity), Shape::Diamond);
    app.presence("avatar-shape-updated", &json!({"shape":"diamond"}));
    assert!(app.profiles.pending_shape.is_none());
    for record in [
        &app.identity,
        app.profiles.card.as_ref().unwrap(),
        app.person(&json!(7)).unwrap(),
    ] {
        assert_eq!(Shape::record(record), Some(Shape::Diamond));
    }
    app.presence(
        "online-users-delta",
        &json!({"channelCode":"chat","upsert":[{"id":7,"status":"online"}]}),
    );
    app.presence("user-profile", &json!({"id":7,"username":"River"}));
    assert_eq!(app.avatar_shape(&app.identity), Shape::Diamond);
    assert_eq!(
        app.avatar_shape(app.person(&json!(7)).unwrap()),
        Shape::Diamond
    );
    assert_eq!(
        app.avatar_shape(&json!({"user_id":7,"webhook_username":"bot","avatar_shape":"square"})),
        Shape::Square
    );
    assert_eq!(
        app.avatar_shape(&json!({"user_id":4,"avatar_shape":"circle"})),
        Shape::Hex
    );
    app.presence(
        "avatar-shape-updated",
        &json!({"userId":4,"shape":"circle"}),
    );
    assert_eq!(app.avatar_shape(&json!({"user_id":4})), Shape::Circle);
    assert_eq!(app.avatar_shape(&app.identity), Shape::Diamond);
    app.save_shape(&ctx, Shape::Diamond);
    assert!(
        rx.try_recv().is_err(),
        "unchanged selection must stay local"
    );
}

#[test]
fn compact_edit_keeps_actions_visible_and_an_untouched_shape_follows_haven() {
    use crate::widgets::dialog::harness::Dialog;
    let mut app = example();
    let (tx, mut rx) = crate::protocol::commands();
    app.tx = Some(tx);
    app.start_profile_edit();
    let mut ui = Dialog::new(app, eg::vec2(520., 480.), App::profile_dialog);
    assert!(ui.visible("Diamond") && ui.visible("ABOUT") && ui.visible("Save changes"));
    ui.item.presence(
        "user-profile",
        &json!({"id":7,"avatarShape":"hex", "bio":"line\n".repeat(30)}),
    );
    assert_eq!(ui.item.edit_shape(), Shape::Hex);
    assert!(ui.visible("Cancel"));
    ui.click("Save changes");
    assert!(!ui.item.profiles.editing);
    assert!(
        rx.try_recv().is_err(),
        "opening the form must not overwrite server changes"
    );
    ui.item.start_profile_edit();
    ui.click("Diamond");
    ui.click("Save changes");
    assert_eq!(
        rx.try_recv().unwrap(),
        ("set-avatar-shape", json!({"shape":"diamond"}))
    );
}

#[test]
fn the_picker_stages_cancels_and_saves_without_replacing_a_late_bio() {
    use crate::widgets::dialog::harness::Dialog;
    let mut app = example();
    let (tx, mut rx) = crate::protocol::commands();
    app.tx = Some(tx);
    let mut ui = Dialog::new(app, eg::vec2(990., 800.), App::profile_dialog);
    ui.click("Edit profile and status");
    ui.click("Diamond");
    ui.item.presence(
        "user-profile",
        &json!({"id":7,"avatarShape":"rounded","bio":"A bio"}),
    );
    assert_eq!(ui.item.edit_shape(), Shape::Diamond);
    assert_eq!(ui.item.profiles.bio, "A bio");
    assert_eq!(ui.item.avatar_shape(&ui.item.identity), Shape::Rounded);
    ui.click("Cancel");
    assert!(rx.try_recv().is_err());
    ui.click("Edit profile and status");
    assert_eq!(ui.item.edit_shape(), Shape::Rounded);
    ui.click("Squircle");
    ui.click("Save changes");
    assert_eq!(
        rx.try_recv().unwrap(),
        ("set-avatar-shape", json!({"shape":"squircle"}))
    );
    assert!(rx.try_recv().is_err());
    ui.item
        .presence("avatar-shape-updated", &json!({"shape":"squircle"}));
    assert_eq!(
        ui.item.avatar_shape(&json!({"id":70,"user_id":7})),
        Shape::Squircle
    );
    ui.click("Edit profile and status");
    assert_eq!(ui.item.edit_shape(), Shape::Squircle);
}

#[test]
fn a_live_profile_updates_other_members_and_sparse_deltas_preserve_their_portrait() {
    let mut app = example();
    app.presence(
        "online-users",
        &json!({"channelCode":"chat","users":[
            {"id":4, "avatar":"/uploads/river.png","avatarShape":"rounded"}
        ]}),
    );
    app.open_profile(4);
    app.presence("user-profile", &json!({"id":4, "avatarShape":"hex"}));
    assert_eq!(
        app.profiles.card.as_ref().unwrap()["avatar"],
        "/uploads/river.png"
    );
    let delta = |app: &mut App, record: Value| {
        app.presence(
            "online-users-delta",
            &json!({"channelCode":"chat","upsert":[record]}),
        );
    };
    delta(&mut app, json!({"id":4,"status":"online"}));
    assert_eq!(
        app.person(&json!(4)).unwrap()["avatar"],
        "/uploads/river.png"
    );
    assert_eq!(
        app.avatar_shape(&json!({"user_id":4,"avatarShape":"circle"})),
        Shape::Hex
    );
    delta(&mut app, json!({"id":4, "avatar":null}));
    assert!(app.person(&json!(4)).unwrap()["avatar"].is_null());
}

#[test]
fn an_unconfirmed_change_returns_to_the_saved_shape() {
    let mut app = example();
    app.profiles.pending_shape = Some((Shape::Hex, Instant::now() - TIMEOUT));
    app.poll_avatar(&eg::Context::default());
    assert_eq!(app.avatar_shape(&app.identity), Shape::Rounded);
    assert!(!app.profiles.note.is_empty());
    assert_eq!(
        Shape::record(&json!({"avatarShape":"","avatar_shape":"hex"})),
        Some(Shape::Hex)
    );
    assert_eq!(Shape::record(&json!({"avatarShape":"unknown"})), None);
}

#[test]
fn photos_and_initials_share_the_same_five_distinct_silhouettes() {
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    let tex = ctx.load_texture(
        "photo",
        eg::ColorImage::filled([90, 60], C::WHITE),
        Default::default(),
    );
    let rect = eg::Rect::from_min_size(eg::pos2(4., 4.), eg::Vec2::splat(50.));
    let mut radii = vec![];
    for shape in [
        Shape::Circle,
        Shape::Rounded,
        Shape::Squircle,
        Shape::Hex,
        Shape::Diamond,
    ] {
        let mut app = example();
        shape.set(&mut app.identity);
        let out = ctx.run_ui(Default::default(), |ui| {
            app.avatar_at(ui, Palette::default(), &app.identity, rect, C::BLACK, false);
            shape.portrait(ui.painter(), rect, &tex);
        });
        if let Some(points) = shape.polygon(rect) {
            assert!(out
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, eg::Shape::Path(path) if path.points == points)));
            assert!(out
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, eg::Shape::Mesh(mesh)
                if mesh.texture_id == tex.id() && points.iter().all(|p|
                    mesh.vertices.iter().any(|vertex| vertex.pos.distance(*p) < 1.5)))));
        } else {
            let corners: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    eg::Shape::Rect(v) if v.rect == rect => Some(v.corner_radius.nw),
                    _ => None,
                })
                .collect();
            assert_eq!(corners, vec![shape.radius(50.); 2]);
            radii.push(corners[0]);
        }
    }
    assert_eq!(radii, [25, 6, 14]);
}
