use super::super::tests::owner;
use super::*;
#[test]
fn lists_strip_secrets_filter_owners_and_recheck_visibility_before_retrieval() {
    let (mut app, _) = owner();
    app.access_rights =
        Access::from_session(&json!({"id":42,"globalPermissions":["manage_webhooks"]}));
    let a = &app.access_rights;
    let mut hooks = Integrations::default();
    let data = json!({"webhooks":[{"id":3,"channel_id":1,"name":"Workshop","created_by":42,"token":"a".repeat(64),"callback_secret":"never retain"},{"id":4,"channel_id":1,"name":"Other","created_by":6,"token":"b".repeat(64)}]});
    assert!(hooks
        .confirmed(a, "get-webhooks", "webhooks-list", &data)
        .is_some());
    assert!(hooks.secret.is_none());
    assert_eq!(hooks.items.len(), 1);
    assert!(hooks.find(4).is_none());
    hooks.draft = Some(Draft {
        id: 3,
        channel: 1,
        original: "Workshop".into(),
        name: "Workshop".into(),
        creator: 0,
    });
    hooks.review = hooks.review(&app, Section::Webhooks, Action::Show);
    let job = hooks.confirm(&app, Section::Webhooks).unwrap();
    assert_eq!(job.event, "get-webhooks");
    let mut wrong = data.clone();
    wrong["webhooks"][0]["created_by"] = json!(9);
    assert!(hooks
        .confirmed(a, job.event, "webhooks-list", &wrong)
        .is_none());
    assert!(hooks.secret.is_none());
    assert!(hooks
        .confirmed(a, job.event, "webhooks-list", &data)
        .is_some());
    assert_eq!(*hooks.secret.as_ref().unwrap().value, "a".repeat(64));
    hooks.invalidate();
    assert!(hooks.secret.is_none() && hooks.sent.is_none());
}
#[test]
fn callback_configuration_is_never_overwritten_by_a_rename() {
    let (app, _) = owner();
    let mut hooks = Integrations::default();
    let data = json!({"webhooks":[{"id":3,"channel_id":1,"name":"Internal","created_by":6,"callback_url":"https://example.invalid"}]});
    hooks
        .confirmed(&app.access_rights, "get-webhooks", "webhooks-list", &data)
        .unwrap();
    hooks.draft = Some(Draft {
        id: 3,
        channel: 2,
        original: "Internal".into(),
        name: "Team".into(),
        creator: 0,
    });
    assert!(hooks
        .review(&app, Section::Webhooks, Action::Save)
        .is_none());
    hooks.draft.as_mut().unwrap().channel = 1;
    let edit = hooks.review(&app, Section::Webhooks, Action::Save).unwrap();
    assert_eq!(edit.job.body, json!({"id":3,"name":"Team"}));
}
#[test]
fn account_token_is_only_retained_after_a_confirmed_request_and_cleared_on_reset() {
    let (mut app, mut rx) = owner();
    let mut ops = Operations::default();
    let list = &mut ops.integrations;
    list.response(
        &app.access_rights,
        "get-bots",
        &json!({"canCreate":true,"bots":[]}),
    )
    .unwrap();
    list.draft = Some(Draft {
        name: "Game_Bot".into(),
        ..Default::default()
    });
    list.review = list.review(&app, Section::Bots, Action::Save);
    let req = list.confirm(&app, Section::Bots).unwrap();
    ops.start(&app, Section::Bots, req);
    let id = rx.try_recv().unwrap().1[0].as_u64().unwrap();
    let reply = json!({"token":"opaque_example_for_test","bot":{"name":"Game_Bot","id":52}});
    assert!(!ops.response(&app.access_rights, id + 1, &reply));
    assert!(ops.integrations.secret.is_none());
    app.admin.ops = Some(Box::new(ops));
    app.admin.response(&app.access_rights, id, reply.clone());
    let secret = app
        .admin
        .ops
        .as_ref()
        .unwrap()
        .integrations
        .secret
        .as_ref()
        .unwrap();
    assert!(!secret.show && !secret.copied);
    app.admin.reset();
    app.admin.response(&app.access_rights, id, reply);
    assert!(app.admin.ops.is_none());
}
#[test]
fn delegated_bot_creator_cannot_hand_out_access_or_delete_a_posting_bot() {
    let (mut app, _) = owner();
    app.access_rights = Access::from_session(&json!({"id":42,"botCreator":true}));
    let mut list = Integrations::default();
    list.response(&app.access_rights,"get-bots",&json!({"canCreate":true,"bots":[{"id":23,"name":"Visible","editCreators":true,"canDelete":true,"hasMessages":true}]})).unwrap();
    list.draft = Some(Draft {
        id: 23,
        original: "Visible".into(),
        name: "Renamed".into(),
        ..Default::default()
    });
    assert!(list
        .review(&app, Section::Bots, Action::Access(50, true))
        .is_none());
    assert!(list.review(&app, Section::Bots, Action::Delete).is_none());
    assert!(!list.create_allowed(&app.access_rights, Section::Bots));
    assert_eq!(
        list.review(&app, Section::Bots, Action::Save)
            .unwrap()
            .job
            .event,
        "rename-bot"
    );
    list.review = list.review(&app, Section::Bots, Action::Regenerate);
    assert!(list.confirm(&app, Section::Bots).is_none());
}

#[test]
#[ignore = "creates, changes and removes a bot and an incoming webhook on an isolated owner fixture"]
fn managed_integrations_round_trip() {
    use super::super::tests::run;
    use crate::loopback::feature_room;
    assert_eq!(std::env::var("HAVEN_TEST_ADMIN").as_deref(), Ok("1"));
    let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    assert!(app.access_rights.owner);
    let room_id = |name: &str| {
        app.channels.iter().find(|c| c["name"] == name).unwrap()["id"]
            .as_i64()
            .unwrap()
    };
    let (one, two) = (room_id("clubhouse"), room_id("tactics"));
    for page in [Section::Bots, Section::Webhooks] {
        let hook = page == Section::Webhooks;
        let reload = |app: &mut App| {
            let list = &mut app
                .admin
                .ops
                .get_or_insert_with(Default::default)
                .integrations;
            list.invalidate();
            let request = list.load(page);
            run(app, page, request);
        };
        let submit = |app: &mut App, draft: Draft, action: Action| {
            let mut ops = app.admin.ops.take().unwrap();
            let list = &mut ops.integrations;
            list.draft = Some(draft);
            let review = list
                .review(app, page, action)
                .expect("A review is available");
            list.typed = review.required.clone();
            list.review = Some(review);
            let job = list.confirm(app, page).expect("Review matches");
            app.admin.ops = Some(ops);
            run(app, page, job);
        };
        let title = format!("Qa_{}", std::process::id());
        let updated = format!("{title}_2");
        let exists = |app: &App, name: &str| {
            app.admin
                .ops
                .as_ref()
                .unwrap()
                .integrations
                .items
                .iter()
                .find(|i| i.name == name)
                .map(|i| (i.id, i.channel(), i.enabled))
        };
        reload(&mut app);
        assert!(exists(&app, &title).is_none() && exists(&app, &updated).is_none());
        submit(
            &mut app,
            Draft {
                name: title.clone(),
                channel: if hook { one } else { 0 },
                ..Default::default()
            },
            Action::Save,
        );
        let issued = app
            .admin
            .ops
            .as_mut()
            .unwrap()
            .integrations
            .secret
            .take()
            .expect("New credential");
        assert!(!issued.show && !issued.copied);
        reload(&mut app);
        let (id, channel, on) = exists(&app, &title).expect("New integration");
        assert_eq!(channel, if hook { one } else { 0 });
        let draft = |name: &str| Draft {
            id,
            original: name.into(),
            name: name.into(),
            channel: if hook { two } else { 0 },
            creator: 0,
        };
        let mut edit = draft(&title);
        edit.name = updated.clone();
        submit(&mut app, edit, Action::Save);
        reload(&mut app);
        assert_eq!(
            exists(&app, &updated),
            Some((id, if hook { two } else { 0 }, on))
        );
        submit(
            &mut app,
            draft(&updated),
            if hook {
                Action::Show
            } else {
                Action::Regenerate
            },
        );
        let secret = app
            .admin
            .ops
            .as_mut()
            .unwrap()
            .integrations
            .secret
            .take()
            .expect("Credential response");
        assert!(!secret.show && !secret.copied);
        // Never print service credentials, including in assertion failures.
        assert!((issued.value.as_str() == secret.value.as_str()) == hook);
        drop((issued, secret));
        reload(&mut app);
        submit(&mut app, draft(&updated), Action::Toggle);
        reload(&mut app);
        assert_eq!(exists(&app, &updated).unwrap().2, !on);
        submit(&mut app, draft(&updated), Action::Delete);
        reload(&mut app);
        assert!(exists(&app, &updated).is_none());
    }
}
