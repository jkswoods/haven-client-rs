use super::*;
use serde_json::json;
use std::{
    collections::HashMap,
    sync::mpsc,
    time::{Duration, Instant},
};

fn render(app: &mut App, ctx: &eg::Context, events: Vec<eg::Event>) -> eg::FullOutput {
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
            app.poll_audio(ctx);
            eg::Panel::bottom("input").show_inside(root, |ui| {
                app.attachment_bar(ui, p);
                app.input_bar(ui, p);
            });
            app.note_dialog(ctx, p);
        },
    )
}
fn labels(app: &mut App, ctx: &eg::Context) -> HashMap<String, eg::Pos2> {
    for _ in 0..4 {
        render(app, ctx, vec![]);
    }
    render(app, ctx, vec![])
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            eg::Shape::Text(t) if s.clip_rect.contains(t.pos + t.galley.size() * 0.5) => {
                Some((t.galley.text().into(), t.pos + t.galley.size() * 0.5))
            }
            _ => None,
        })
        .collect()
}
fn click(app: &mut App, ctx: &eg::Context, label: &str) {
    let all = labels(app, ctx);
    let pos = *all
        .get(label)
        .unwrap_or_else(|| panic!("Missing {label} in {:?}", all.keys()));
    for pressed in [true, false] {
        render(
            app,
            ctx,
            vec![
                eg::Event::PointerMoved(pos),
                eg::Event::PointerButton {
                    pos,
                    pressed,
                    button: eg::PointerButton::Primary,
                    modifiers: Default::default(),
                },
            ],
        );
    }
}

#[test]
fn record_trim_preview_attach_and_remove_in_a_small_window_without_sending() {
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    Palette::default().apply(&ctx);
    let (tx, rx) = mpsc::channel();
    let mut app = App {
        active: json!({"code":"one","name":"general"}),
        tx: Some(tx),
        ..Default::default()
    };
    app.devices.devices.test_tone = true;
    app.devices.devices.input.suppression = crate::voice::process::Suppression::Off;
    click(&mut app, &ctx, &i::MIC.to_string());
    assert!(app.note.is_some() && app.files.pending.is_none());
    click(&mut app, &ctx, "Start recording");
    // The test microphone starts with 250 ms of silence. Wait for samples
    // delivered by the recorder thread, including on a busy CI runner.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        render(&mut app, &ctx, vec![]);
        let recorded = app
            .note
            .as_ref()
            .and_then(|note| note.recording_seconds())
            .expect("recorder closed before stop");
        if recorded >= 0.64 {
            break;
        }
        assert!(Instant::now() < deadline, "recorded only {recorded} s");
        std::thread::sleep(Duration::from_millis(20));
    }
    click(&mut app, &ctx, "Stop & trim");
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let visible = labels(&mut app, &ctx);
        if visible.contains_key("Attach") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "missing Attach after stop, visible labels {:?}",
            visible.keys()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    click(&mut app, &ctx, "Reset");
    click(&mut app, &ctx, "Trim silence");
    click(&mut app, &ctx, "Preview");
    assert!(app.player.track(&Key::Preview).is_some());
    click(&mut app, &ctx, "Attach");
    assert!(app.note.is_none() && app.player.active.is_none());
    let note = app.files.pending.as_ref().unwrap();
    assert_eq!(note.name(), "Voice note.wav");
    let pcm = sounds::decode_attachment(note.bytes().unwrap(), &note.name()).unwrap();
    assert!(pcm.iter().any(|v| v.abs() > 0.05));
    click(&mut app, &ctx, &i::PLAY.to_string());
    assert!(app.player.track(&Key::Draft).is_some());
    click(&mut app, &ctx, &i::X.to_string());
    assert!(app.files.pending.is_none() && app.player.active.is_none());
    assert!(rx.try_recv().is_err());
}
#[test]
fn attachment_never_fetches_on_render_and_doesnt_change_height_when_ready() {
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    let mut app = App::default();
    let file = files::parse("[file:Voice note.wav](/uploads/sample.wav|12 KB)").unwrap();
    let draw = |app: &App| {
        let mut height = 0.;
        let _ = ctx.run_ui(Default::default(), |root| {
            eg::CentralPanel::default().show_inside(root, |ui| {
                height = ui
                    .scope(|ui| {
                        assert!(app
                            .audio_row(ui, Palette::default(), &json!({"id":9}), file.clone())
                            .is_none());
                    })
                    .response
                    .rect
                    .height();
            });
        });
        height
    };
    let idle = draw(&app);
    assert!(app.player.active.is_none());
    app.player.play(
        &ctx,
        Key::Message(9, file.path.clone()),
        file.name.clone(),
        String::new(),
        || Ok(vec![0.4; 96000]),
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while app.player.active.as_ref().unwrap().overview.is_none() {
        assert!(Instant::now() < deadline);
        app.player.tick(&ctx);
        std::thread::yield_now();
    }
    assert_eq!(idle, draw(&app));
    app.select(json!({"code":"different"}));
    assert!(app.player.active.is_none());
}
