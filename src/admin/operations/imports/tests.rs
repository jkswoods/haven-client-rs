use super::super::tests::owner;
use super::*;
const A: &str = "123456789123456789";
const B: &str = "222222222222222222";
const JOB: &str = "0123456789abcdef0123456789abcdef";
#[test]
fn duplicate_names_never_override_selected_ids_and_no_implicit_writes() {
    let (mut app, mut rx) = owner();
    app.token = "fixture".into();
    let mut draft = Import::default();
    draft.accept(Step::Upload,&json!({"importId":JOB,"channels":[{"name":"news","messageCount":2},{"discordId":A,"name":"news","messageCount":1},{"discordId":B,"name":"news","messageCount":40}]})).unwrap();
    assert!(!draft.channels[0].allowed);
    assert!(draft.plan(&app).is_none());
    draft.channels[2].selected = true;
    draft.review = draft.plan(&app);
    assert!(draft.take_review(&app).is_none());
    draft.review = draft.plan(&app);
    draft.approved = true;
    let Task::Start(Stage::Execute, job) = draft.take_review(&app).unwrap() else {
        panic!()
    };
    assert_eq!(
        job,
        json!({"importId":JOB,"selectedChannels":[{"discordId":B,"name":"news"}],"copyFiles":false})
    );
    assert!(rx.try_recv().is_err());
    draft.review = draft.plan(&app);
    draft.approved = true;
    app.access_rights = Access::default();
    assert!(draft.take_review(&app).is_none());
}
#[test]
fn ferry_selection_checks_readable_parents_and_polls_only_its_own_job() {
    let (mut app, _) = owner();
    app.token = "fixture".into();
    let mut draft = Import::default();
    draft
        .accept(
            Step::Servers,
            &json!({"ferry":true,"guilds":[{"name":"Fixture","id":A}]}),
        )
        .unwrap();
    draft.guild = 1;
    draft.accept(Step::Channels,&json!({"channels":[{"id":A,"type":"forum","name":"Play"},{"id":"987654321987654321","type":"text","name":"Closed","readable":false}],"threads":[{"id":B,"name":"Games","parentId":A,"type":"thread"}]})).unwrap();
    assert!(!draft.channels[1].allowed);
    draft.channels[2].selected = true;
    assert!(draft.plan(&app).is_none());
    draft.channels[0].selected = true;
    let body = draft.plan(&app).unwrap();
    assert_eq!(body["useFerry"], true);
    assert!(body["discordToken"].is_null());
    assert_eq!(body["channels"][1]["parentId"], A);
    assert!(draft
        .accept(Step::Starting(Stage::Fetch), &json!({"jobId":"../wrong"}))
        .is_err());
    draft
        .accept(Step::Starting(Stage::Fetch), &json!({"jobId":JOB}))
        .unwrap();
    assert!(draft
        .accept(
            Step::Progress(Stage::Execute),
            &json!({"state":"done","success":true})
        )
        .is_err());
    draft
        .accept(Step::Progress(Stage::Fetch), &json!({"state":"running"}))
        .unwrap();
    draft
        .accept(
            Step::Progress(Stage::Fetch),
            &json!({"state":"done","importId":JOB,"channels":[{"discordId":A,"name":"Play"}]}),
        )
        .unwrap();
    assert!(draft.plan(&app).is_none());
    assert_eq!(draft.stage, Some(Stage::Execute));
    assert!(draft.progress.is_none());
}

#[test]
#[ignore = "uploads a fictional two-channel JSON export and imports one channel into a disposable server"]
fn staged_import_round_trip() {
    use crate::loopback::{feature_room, scratch_room, until};
    let _ = scratch_room("import");
    let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let imported = |a: &App| {
        a.channels
            .iter()
            .find(|ch| ch["name"] == "qa-archive")
            .cloned()
    };
    let other = |a: &App| a.channels.iter().any(|ch| ch["name"] == "qa-not-selected");
    assert!(imported(&app).is_none() && !other(&app));
    let ctx = eg::Context::default();
    let mut flow = Import::default();
    let data = Export::open("tests/fixtures/history.json".into()).unwrap();
    flow.run(&app, &ctx, Task::Upload(data));
    until(&mut app, "staged file", |a| {
        flow.poll(a, &ctx);
        assert!(!flow.failed, "Upload failed");
        flow.task.is_none()
    });
    assert_eq!(flow.stage, Some(Stage::Execute));
    assert!(imported(&app).is_none() && !other(&app) && flow.plan(&app).is_none());
    assert_eq!(flow.channels.len(), 2);
    let chosen = flow
        .channels
        .iter_mut()
        .find(|ch| ch.name == "qa-archive")
        .unwrap();
    assert_eq!(chosen.count, Some(2));
    chosen.selected = true;
    flow.review = flow.plan(&app);
    flow.approved = true;
    let job = flow.take_review(&app).unwrap();
    flow.run(&app, &ctx, job);
    until(&mut app, "reviewed history saved", |a| {
        flow.poll(a, &ctx);
        assert!(!flow.failed, "Import or progress failed");
        flow.task.is_none() && flow.progress.is_none() && imported(a).is_some()
    });
    assert!(!other(&app));
    assert!(flow.import.is_none() && flow.review.is_none());
    app.select(imported(&app).unwrap());
    until(&mut app, "read both imported posts", |a| {
        [
            "Our group meets on Friday.",
            "On the east side of the lake.",
        ]
        .iter()
        .all(|text| a.messages.iter().any(|m| s(m, "content").contains(text)))
    });
}
