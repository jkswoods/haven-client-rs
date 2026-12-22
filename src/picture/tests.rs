use super::*;
use serde_json::json;
use std::{collections::HashMap, time::Instant};

fn frame(app: &mut App, ctx: &eg::Context, events: Vec<eg::Event>) -> eg::FullOutput {
    let p = Palette::default();
    ctx.run_ui(
        eg::RawInput {
            screen_rect: Some(eg::Rect::from_min_size(
                eg::Pos2::ZERO,
                eg::vec2(520., 480.),
            )),
            events,
            ..Default::default()
        },
        |root| {
            let ctx = &root.ctx().clone();
            eg::CentralPanel::default().show_inside(root, |ui| {
                app.attachment_bar(ui, p);
            });
            app.picture_dialog(ctx, p)
        },
    )
}
fn text(app: &mut App, ctx: &eg::Context) -> HashMap<String, eg::Pos2> {
    for _ in 0..4 {
        frame(app, ctx, vec![]);
    }
    frame(app, ctx, vec![])
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            eg::Shape::Text(t) if s.clip_rect.contains(t.pos + t.galley.size() * 0.5) => {
                Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
            }
            _ => None,
        })
        .collect()
}
fn pointer(app: &mut App, ctx: &eg::Context, from: eg::Pos2, to: eg::Pos2) {
    for (pressed, pos) in [(true, from), (false, to)] {
        if !pressed && from != to {
            frame(app, ctx, vec![eg::Event::PointerMoved(to)]);
        }
        frame(
            app,
            ctx,
            vec![
                eg::Event::PointerMoved(pos),
                eg::Event::PointerButton {
                    pos,
                    button: eg::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
        );
    }
}
fn test_app() -> (App, eg::Context) {
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    Palette::default().apply(&ctx);
    let mut app = App {
        active: json!({"code":"a"}),
        ..Default::default()
    };
    app.files.pending = Some(Pending::Pasted(fixture().bytes().unwrap().into()));
    let start = Instant::now();
    while app.files.picture.ready.is_none() {
        frame(&mut app, &ctx, vec![]);
        assert!(start.elapsed() < Duration::from_secs(3));
    }
    (app, ctx)
}
#[test]
fn narrow_window_edits_by_pointer_without_sending() {
    let (mut app, ctx) = test_app();
    app.draft = "Caption".into();
    let (tx, mut rx) = crate::protocol::commands();
    app.tx = Some(tx);
    let edit = text(&mut app, &ctx)["Edit"];
    pointer(&mut app, &ctx, edit, edit);
    let toolbar = text(&mut app, &ctx);
    for required in ["Crop", "Cover", "Arrow", "Reset", "Cancel", "Apply"] {
        assert!(toolbar.contains_key(required), "{required}");
    }
    let cover = toolbar["Cover"];
    pointer(&mut app, &ctx, cover, cover);
    pointer(&mut app, &ctx, eg::pos2(233., 185.), eg::pos2(290., 287.));
    let editor = app.files.picture.editor.as_mut().unwrap();
    assert_eq!(editor.edits.covers.len(), 1);
    editor.undo(false);
    assert!(editor.edits.covers.is_empty());
    editor.undo(true);
    assert_eq!(editor.edits.covers.len(), 1);
    app.submit();
    assert!(app.files.picture.open() && !app.files.busy());
    let apply = toolbar["Apply"];
    pointer(&mut app, &ctx, apply, apply);
    let start = Instant::now();
    while app.files.picture.open() {
        frame(&mut app, &ctx, vec![]);
        assert!(start.elapsed() < Duration::from_secs(3));
    }
    assert!(matches!(app.files.pending, Some(Pending::Edited { .. })));
    assert!(rx.try_recv().is_err());
    assert_eq!(app.draft, "Caption");
    assert!(!app.files.busy());
}

#[test]
fn switching_rooms_drops_late_exports_but_preserves_the_original_draft() {
    let (mut app, ctx) = test_app();
    let state = &mut app.files.picture;
    let mut editor = Editor::new(state.ready.as_ref().unwrap().pixels.dimensions());
    let (tx, rx) = mpsc::channel();
    editor.saving = Some(rx);
    state.editor = Some(editor);
    app.select(json!({"code":"b"}));
    assert!(tx.send(Ok(fixture())).is_err());
    frame(&mut app, &ctx, vec![]);
    assert!(app.files.pending.is_none() && !app.files.picture.open());
    app.select(json!({"code":"a"}));
    assert!(matches!(app.files.pending, Some(Pending::Pasted(_))));
}

#[test]
fn screenshot_is_never_attached_on_cancel_or_navigation_and_apply_only_changes_the_draft() {
    use std::sync::atomic::Ordering::Acquire;
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    Palette::default().apply(&ctx);
    let (tx, mut rx) = crate::protocol::commands();
    let mut app = App {
        connected: true,
        active: json!({"code":"a"}),
        draft: "hello".into(),
        tx: Some(tx),
        ..App::default()
    };
    screenshot::fixture(&mut app);
    assert!(app.files.picture.open());
    app.submit();
    let labels = text(&mut app, &ctx);
    assert!(labels.contains_key("Edit screenshot") && app.files.pending.is_none());
    let cancel = labels["Cancel"];
    pointer(&mut app, &ctx, cancel, cancel);
    assert!(!app.files.picture.open() && app.files.pending.is_none());
    screenshot::fixture(&mut app);
    let apply = text(&mut app, &ctx)["Apply"];
    pointer(&mut app, &ctx, apply, apply);
    let start = Instant::now();
    while app.files.pending.is_none() && start.elapsed().as_secs() < 5 {
        frame(&mut app, &ctx, vec![]);
        std::thread::yield_now();
    }
    assert!(matches!(
        app.files.pending.take(),
        Some(Pending::Edited { .. })
    ));
    assert_eq!(app.draft, "hello");
    assert!(rx.try_recv().is_err());
    let cancel = screenshot::fixture(&mut app);
    app.select(json!({"code":"b"}));
    assert!(cancel.load(Acquire));
    frame(&mut app, &ctx, vec![]);
    assert!(app.files.pending.is_none() && !app.files.picture.open());
    screenshot::fixture(&mut app);
    app.active["media_enabled"] = json!(false);
    frame(&mut app, &ctx, vec![]);
    assert!(app.files.pending.is_none() && !app.files.picture.open());
}
