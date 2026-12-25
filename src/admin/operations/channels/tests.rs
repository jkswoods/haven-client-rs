use super::super::tests::owner;
use super::*;
use crate::widgets::dialog::harness::Dialog;
#[test]
fn one_layout_batch_preserves_selection_and_refuses_hidden_or_outdated_parents() {
    let (mut app, _) = owner();
    let mut editor = Editor::default();
    editor.layout.selected.insert(1);
    editor.layout.parent = 2;
    editor.layout.moving = true;
    editor.layout.tagging = true;
    editor.layout.tag = "Games".into();
    let preview = editor.propose(&app).unwrap();
    assert_eq!(
        preview.request.body,
        json!({"changes":[{"code":"aa000001","parentCode":"aa000002","category":"Games"}]})
    );
    editor.review = Some(preview);
    app.channels[1]["is_private"] = json!(1);
    assert!(editor.confirm(&app).is_none());
    app.channels[1]["is_private"] = json!(0);
    app.channels[1]["code"] = json!("aa000007");
    assert!(editor.confirm(&app).is_none());
    editor.layout.moving = false;
    editor.layout.selected.insert(2);
    let apply = editor.propose(&app).unwrap();
    assert_eq!(apply.request.event, "apply-channel-layout");
    assert_eq!(field(&apply.request.body, "changes").len(), 2);
    editor.layout.selected.insert(4);
    assert!(editor.propose(&app).is_none());
    editor.layout.selected.remove(&4);
    app.access_rights =
        Access::from_session(&json!({"id":42,"globalPermissions":["manage_roles"]}));
    assert!(editor.propose(&app).is_none());
}
#[test]
fn merge_needs_an_exact_preview_two_public_channels_owner_and_typed_name() {
    let (mut app, _) = owner();
    let mut editor = Editor {
        page: Page::Merge,
        source: 1,
        target: 2,
        ..Default::default()
    };
    assert!(editor.propose(&app).is_none());
    editor.stats = Some((editor.merged(&app).unwrap().0, Value::Null));
    editor.response("merge-channels-preview",&json!({"counts":{"messages":11,"duplicates":1,"roleMenus":0,"webhooks":0,"ferryLinks":0,"scheduled":0},"reposts":[{"content":"removed from review"}]})).unwrap();
    editor.review = editor.propose(&app);
    assert!(editor.confirm(&app).is_none());
    editor.typed = "Workshop".into();
    editor.target = 3;
    assert!(editor.confirm(&app).is_none());
    editor.target = 2;
    app.channels[1]["role_gate"] = json!({"roles":[1]});
    assert!(editor.confirm(&app).is_none());
    app.channels[1]["role_gate"] = Value::Null;
    let request = editor.confirm(&app).unwrap();
    assert_eq!(request.event, "merge-channels");
    assert_eq!(
        request.body,
        json!({"fromCode":"aa000001","toCode":"aa000002"})
    );
}
#[test]
fn temporary_creation_only_completes_for_the_current_members_broadcast() {
    let (mut app, mut rx) = owner();
    let mut ops = Operations::default();
    ops.channels.page = Page::Temp;
    ops.channels.temp = "Game night".into();
    let plan = ops.channels.propose(&app).unwrap();
    ops.start(&app, Section::Layout, plan.request);
    assert_eq!(
        rx.try_recv().unwrap(),
        ("create-temp-channel", json!({"name":"Game night"}))
    );
    app.admin.ops = Some(Box::new(ops));
    for id in [5, 42] {
        app.packet(
            "temp-channel-created",
            &json!({"id":12,"name":"Game night","code":"abcddcba","created_by":id}),
        );
        assert_eq!(app.admin.waiting(), id != 42);
    }
    app.packet("temp-channel-join-voice", &json!({"code":"abcddcba"}));
    assert!(app.call.is_none());
    assert!(!crate::protocol::drain(&mut rx).any(|(event, _)| event == "voice-join"));
}
#[test]
fn native_channel_review_works_at_both_sizes() {
    for size in [eg::vec2(520., 480.), eg::vec2(1100., 800.)] {
        let (mut app, mut rx) = owner();
        let mut ops = Operations::default();
        ops.channels.page = Page::Temp;
        ops.channels.temp = "Tonight".into();
        app.admin.ops = Some(Box::new(ops));
        let mut dialog = Dialog::new(app, size, |app, ctx, p| {
            w::dialog::modal(ctx, "channels".into(), p).show(ctx, |ui| {
                ui.set_width(385.);
                app.admin_page(ui, p, Section::Layout, "");
            });
        });
        dialog.click("Review changes");
        assert!(rx.try_recv().is_err());
        dialog.click("Confirm");
        assert_eq!(
            rx.try_recv().unwrap(),
            ("create-temp-channel", json!({"name":"Tonight"}))
        );
        assert!(rx.try_recv().is_err());
    }
}

/// Perform both stages of a real review and verify that typed confirmations
/// cannot be skipped, even if the button is invoked directly.
pub(super) fn apply(app: &mut App, page: Page, setup: impl FnOnce(&mut Editor)) {
    let mut ops = app.admin.ops.take().unwrap_or_default();
    let e = &mut ops.channels;
    e.page = page;
    setup(e);
    e.review = Some(
        e.propose(app)
            .unwrap_or_else(|| panic!("No proposal for {page:?}")),
    );
    let required = e.review.as_ref().unwrap().required.clone();
    if !required.is_empty() {
        assert!(e.confirm(app).is_none());
        e.typed = required;
    }
    let req = e.confirm(app).expect("unchanged proposal");
    app.admin.ops = Some(ops);
    super::super::tests::run(app, Section::Layout, req);
}

#[test]
#[ignore = "creates disposable channels, changes their layout and code, merges two of them and creates a temporary room"]
fn channel_operations_round_trip() {
    use crate::loopback::{create_scratch_room, feature_room, scratch_room, until};
    let temp = scratch_room("short");
    let mut app = feature_room("HAVEN_TEST_LOGIN", "clubhouse");
    let parent = create_scratch_room(&mut app, "parent", false);
    let first = create_scratch_room(&mut app, "one", false);
    let second = create_scratch_room(&mut app, "two", false);
    let layout = |dest, tag: &'static str| {
        move |e: &mut Editor| {
            e.layout.selected = BTreeSet::from([first, second]);
            e.layout.moving = true;
            e.layout.parent = dest;
            e.layout.tagging = true;
            e.layout.tag = tag.into();
        }
    };
    for (dest, tag) in [(parent, "Clubs"), (0, "Hobbies")] {
        apply(&mut app, Page::Layout, layout(dest, tag));
        until(&mut app, "both layout changes", |a| {
            [first, second].into_iter().all(|id| {
                room(a, id).is_some_and(|c| {
                    c["parent_channel_id"].as_i64().unwrap_or_default() == dest
                        && c["category"] == tag
                })
            })
        });
    }
    let old = room(&app, second).unwrap()["code"].clone();
    assert_eq!(app.active["id"], second);
    app.draft = "Keep this draft".into();
    apply(&mut app, Page::Rotate, |e| e.source = second);
    until(&mut app, "updated join code", |a| {
        room(a, second).is_some_and(|c| c["code"] != old)
    });
    assert_eq!(app.active["id"], second);
    assert_eq!(app.draft, "Keep this draft");
    let mut ops = app.admin.ops.take().unwrap();
    let e = &mut ops.channels;
    e.page = Page::Merge;
    e.source = first;
    e.target = second;
    let (body, _, _) = e.merged(&app).unwrap();
    assert!(e.propose(&app).is_none());
    e.stats = Some((body.clone(), Value::Null));
    app.admin.ops = Some(ops);
    super::super::tests::run(
        &mut app,
        Section::Layout,
        Request::new("merge-channels-preview", body),
    );
    apply(&mut app, Page::Merge, |_| {});
    until(&mut app, "source removed", |a| {
        room(a, first).is_none() && room(a, second).is_some() && room(a, parent).is_some()
    });
    apply(&mut app, Page::Temp, |e| e.temp.clone_from(&temp));
    until(&mut app, "temporary room", |a| {
        a.channels
            .iter()
            .any(|c| c["name"] == temp && c["expires_at"].is_string())
    });
    assert!(app.call.is_none());
}
