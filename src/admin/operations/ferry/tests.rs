use super::super::tests::owner;
use super::*;
fn state() -> Value {
    json!({"state":{"hasToken":true,"enabled":true,"connected":true,"bot":{"username":"Bridge"}},"guilds":[{"id":"12345678901234567","name":"Workshop","channels":[{"id":"98765432109876543","name":"General"},{"id":"98765432109876544","name":"Private","hidden":true},{"id":"98765432109876545","name":"Questions","forum":true}]}],"links":[]})
}
#[test]
fn public_and_visible_pairings_require_live_access_matching_kinds_and_explicit_direction() {
    let (mut app, _) = owner();
    let mut view = Ferry::default();
    view.confirmed("ferry:config", &state()).unwrap();
    assert_eq!(view.config.as_ref().unwrap().guilds[0].targets.len(), 2);
    view.guild = 1;
    view.channel = 1;
    view.discord = 1;
    let plan = view.plan(&app, Action::Pair).unwrap();
    assert_eq!(plan.body["direction"], "to_haven");
    assert_eq!(plan.body["outMode"], "command");
    view.review = Some(plan);
    view.consent = true;
    app.channels[0]["role_gate"] = json!({"roles":[9]});
    assert!(view.confirm(&app).is_none());
    for id in [3, 4] {
        view.channel = id;
        assert!(view.plan(&app, Action::Pair).is_none());
    }
    view.channel = 2;
    view.discord = 2;
    assert!(view.plan(&app, Action::Pair).is_none());
    app.channels[1]["is_forum"] = json!(1);
    assert_eq!(
        view.plan(&app, Action::Pair).unwrap().body["outMode"],
        "all"
    );
    assert!(view.plan(&app, Action::Option(4, true)).is_none());
    app.access_rights =
        Access::from_session(&json!({"id":42,"globalPermissions":["use_ferry","manage_server"]}));
    assert!(view.plan(&app, Action::Pair).is_none());
}
#[test]
fn secrets_are_not_part_of_the_review_or_reused_without_a_matching_acknowledgement() {
    let (app, _) = owner();
    let mut draft = Ferry::default();
    let mut cfg = state();
    cfg["state"]["enabled"] = json!(false);
    draft.confirmed("ferry:config", &cfg).unwrap();
    *draft.token = "x".repeat(72);
    draft.review = draft.plan(&app, Action::Token);
    assert!(draft.review.as_ref().unwrap().body.is_null());
    draft.consent = true;
    assert_eq!(draft.confirm(&app).unwrap().event, "ferry:set-token");
    assert!(draft.token.is_empty());
    assert!(draft.confirmed("ferry:config", &cfg).is_none());
    draft.confirmed("ferry:token-ok", &json!({}));
    assert!(draft.confirmed("ferry:config", &cfg).is_some());
}

#[test]
#[ignore = "requires the disconnected Discord bridge on a fresh disposable loopback server"]
fn disconnected_bridge_round_trip() {
    use super::super::tests::run;
    use crate::loopback::feature_room;
    assert_eq!(
        std::env::var("HAVEN_TEST_EPHEMERAL_SERVER").as_deref(),
        Ok("1")
    );
    let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let member = feature_room("HAVEN_TEST_SECOND", "clubhouse");
    let get = |app: &mut App| {
        run(
            app,
            Section::Bridge,
            Request::broadcast("ferry:get-config", json!({})),
        )
    };
    get(&mut app);
    let cfg = app
        .admin
        .ops
        .as_ref()
        .unwrap()
        .ferry
        .config
        .as_ref()
        .unwrap();
    assert!(
        !cfg.ready
            && !cfg.enabled
            && !cfg.connected
            && cfg.links.is_empty()
            && cfg.guilds.is_empty()
    );
    assert!(!cfg.roles.is_empty());
    let initial = cfg.options[0];
    for value in [!initial, initial] {
        let mut ops = app.admin.ops.take().unwrap();
        let bridge = &mut ops.ferry;
        assert!(bridge.plan(&app, Action::Enabled(true)).is_none());
        assert!(bridge.plan(&app, Action::Pair).is_none());
        assert!(bridge.plan(&member, Action::Option(0, value)).is_none());
        bridge.review = Some(bridge.plan(&app, Action::Option(0, value)).unwrap());
        bridge.consent = true;
        let request = bridge.confirm(&app).unwrap();
        assert_eq!(request.event, "ferry:set-option");
        app.admin.ops = Some(ops);
        run(&mut app, Section::Bridge, request);
        get(&mut app);
        let cfg = app
            .admin
            .ops
            .as_ref()
            .unwrap()
            .ferry
            .config
            .as_ref()
            .unwrap();
        assert_eq!(cfg.options[0], value);
        assert!(!cfg.enabled && !cfg.connected && !cfg.ready);
    }
}
