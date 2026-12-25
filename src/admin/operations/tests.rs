use super::*;
pub(super) fn owner() -> (App, crate::protocol::CommandReceiver) {
    let (tx, mut rx) = crate::protocol::commands();
    let mut app = App {
        tx: Some(tx),
        connected: true,
        channels: vec![
            json!({"id":1,"code":"aa000001","name":"Workshop"}),
            json!({"id":2,"code":"aa000002","name":"Garden"}),
            json!({"id":3,"code":"aa000003","name":"Lobby","is_private":1}),
            json!({"id":4,"code":"aa000004","name":"DM","is_dm":1}),
        ],
        ..Default::default()
    };
    app.packet("session-info", &json!({"id":42,"isAdmin":true}));
    while rx.try_recv().is_ok() {}
    (app, rx)
}
#[test]
fn late_results_cannot_revive_a_closed_or_revoked_page() {
    let (mut app, mut rx) = owner();
    let mut ops = Operations::default();
    ops.start(&app, Section::Layout, Request::new("get-roles", json!({})));
    let id = rx.try_recv().unwrap().1[0].as_u64().unwrap();
    assert!(ops.waiting());
    assert!(!ops.response(&app.access_rights, id + 1, &json!({})));
    assert!(ops.response(&Access::default(), id, &json!({"roles":[{"id":10}]})));
    assert!(!ops.waiting() && !ops.dirty());
    app.prefs.streamer = true;
    ops.start(&app, Section::Layout, Request::new("get-roles", json!({})));
    assert!(rx.try_recv().is_err());
}

/// Exercise the real app reply and event dispatch, including invalidation
/// between proposing a change, making it and requesting fresh server state.
pub(super) fn run(app: &mut App, page: Section, request: Request) {
    let event = request.event;
    let mut ops = app.admin.ops.take().unwrap_or_default();
    assert!(!ops.waiting());
    ops.start(app, page, request);
    assert!(ops.waiting(), "Not allowed to send {event}");
    app.admin.ops = Some(ops);
    crate::loopback::until(app, event, |app| !app.admin.waiting());
    let state = app.admin.ops.as_ref().expect("Admin access changed");
    assert!(!state.failed, "Haven did not accept {event}");
}
