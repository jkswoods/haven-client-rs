use super::super::tests::owner;
use super::*;
#[test]
fn private_notes_and_visible_warnings_send_different_payloads_and_check_rank() {
    let (mut app, _) = owner();
    let a = &app.access_rights;
    let mut cases = Cases {
        selected: 7,
        note: "Check the rules".into(),
        points: 2,
        ..Default::default()
    };
    cases.response(a,"get-all-members",&json!({"members":[{"id":7,"username":"Birch","roles":[{"level":6}],"storage":{"dm":999}}]})).unwrap();
    cases
        .response(
            a,
            "get-mod-history",
            &json!({"ok":true,"cases":[],"canAdd":true}),
        )
        .unwrap();
    assert_eq!(
        cases.review(&app, Action::Add).unwrap().request.body,
        json!({"userId":7,"text":"Check the rules"})
    );
    cases.review = cases.review(&app, Action::Add);
    cases.public = true;
    assert!(cases.confirm(&app).is_none());
    cases.review = cases.review(&app, Action::Add);
    assert_eq!(
        cases.review.as_ref().unwrap().request.body,
        json!({"userId":7,"severity":2,"reason":"Check the rules"})
    );
    app.access_rights = Access::from_session(
        &json!({"id":42,"effectiveLevel":6,"globalPermissions":["mute_user"]}),
    );
    assert!(cases.confirm(&app).is_none());
    app.access_rights = Access::from_session(
        &json!({"id":42,"effectiveLevel":10,"globalPermissions":["view_audit_log"]}),
    );
    assert!(cases.review(&app, Action::Add).is_none());
}
#[test]
fn only_a_matching_list_confirms_a_ban_decision() {
    let (app, _) = owner();
    let a = &app.access_rights;
    let mut cases = Cases {
        page: Page::Appeals,
        ..Default::default()
    };
    let rows = json!([{"user_id":8,"appeal":"Please review","username":"Rowan"},{"user_id":9}]);
    assert!(cases.confirmed(a, "get-bans", "ban-list", &rows).is_some());
    cases.review = cases.review(&app, Action::Resolve(8, false));
    let job = cases.confirm(&app).unwrap();
    assert_eq!(job.event, "dismiss-ban-appeal");
    assert!(!job.acknowledged);
    assert!(cases.confirmed(a, job.event, "ban-list", &rows).is_none());
    assert!(cases
        .confirmed(a, job.event, "ban-list", &json!([{"user_id":8}]))
        .is_some());
}
#[test]
fn log_review_is_bound_to_live_member_channel_and_owner_rights() {
    let (mut app, _) = owner();
    let mut cases = Cases {
        page: Page::Retained,
        ..Default::default()
    };
    cases.response(&app.access_rights,"get-message-logs",&json!({"entries":[{"id":46,"channel":{"id":1},"preserved":{"at":"2026-01-01"},"current":"example","files":[{"path":"absent.bin"}]}]})).unwrap();
    cases.review = cases.review(&app, Action::Keep(46, false));
    assert!(cases.review.is_some());
    app.access_rights = Access::from_session(
        &json!({"id":42,"effectiveLevel":12,"globalPermissions":["view_audit_log"]}),
    );
    assert!(cases.confirm(&app).is_none());
    cases.changes.as_mut().unwrap()[0].kept = false;
    cases.review = cases.review(&app, Action::Keep(46, true));
    assert!(cases.review.is_some());
    app.channels.clear();
    assert!(cases.confirm(&app).is_none());
}

#[test]
#[ignore = "adds and revokes notes and warnings for the second disposable member on an isolated fixture"]
fn moderation_case_round_trip() {
    use super::super::tests::run;
    use crate::loopback::{feature_request, feature_room};
    assert_eq!(std::env::var("HAVEN_TEST_ADMIN").as_deref(), Ok("1"));
    let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let mut member = feature_room("HAVEN_TEST_SECOND", "clubhouse");
    assert!(app.access_rights.owner && !member.access_rights.owner);
    let id = member.access_rights.id;
    let send = |app: &mut App, request| run(app, Section::Cases, request);
    let history = |app: &mut App| {
        app.admin.ops.as_mut().unwrap().cases.selected = id;
        send(app, Request::new("get-mod-history", json!({"userId":id})));
    };
    let submit = |app: &mut App, action| {
        let mut ops = app.admin.ops.take().unwrap();
        let cases = &mut ops.cases;
        cases.review = Some(cases.review(app, action).expect("Case review"));
        let job = cases.confirm(app).expect("Unchanged case");
        app.admin.ops = Some(ops);
        send(app, job);
    };
    send(&mut app, Request::new("get-all-members", json!({})));
    for public in [false, true] {
        let reason = format!(
            "{} {}",
            if public {
                "Visible fixture"
            } else {
                "Private fixture"
            },
            std::process::id()
        );
        history(&mut app);
        let cases = &mut app.admin.ops.as_mut().unwrap().cases;
        cases.public = public;
        cases.note = reason.clone();
        cases.points = 1;
        submit(&mut app, Action::Add);
        history(&mut app);
        let saved = app
            .admin
            .ops
            .as_ref()
            .unwrap()
            .cases
            .history
            .as_ref()
            .unwrap();
        let record = saved
            .records
            .iter()
            .find(|r| r["reason"] == reason)
            .expect("Saved record");
        let case_id = record["id"].as_i64().unwrap();
        assert!(!flag(record, "revoked"));
        let received = feature_request(&mut member, "get-pending-warnings", json!({}));
        assert_eq!(
            field(&received, "warnings")
                .iter()
                .any(|w| w["id"] == case_id && w["reason"] == reason),
            public
        );
        submit(&mut app, Action::Revoke(case_id));
        history(&mut app);
        let saved = app
            .admin
            .ops
            .as_ref()
            .unwrap()
            .cases
            .history
            .as_ref()
            .unwrap();
        assert!(saved
            .records
            .iter()
            .any(|r| r["id"] == case_id && flag(r, "revoked")));
    }
}
