use super::*;
use serde_json::json;

fn chat() -> App {
    App {
        active: json!({"code":"examples"}),
        messages: vec![
            json!({"id":1,"username":"Amber","content":"![Harbour.png](/uploads/one.png)\n/uploads/two.jpg"}),
            json!({"id":2,"username":"Jules","content":"Check this out\nhttps://example.org/dusk.jpg"}),
            json!({"id":3,"username":"Amber","content":"[file:Sunrise.gif](/uploads/dawn.gif)"}),
        ],
        ..Default::default()
    }
}
#[test]
fn browsing_includes_unloaded_photos_and_rechecks_changed_messages() {
    let mut app = chat();
    assert!(app.browse_shared_media(Some((1, "/uploads/two.jpg"))));
    let mut b = app.media.browser.take().unwrap();
    assert_eq!(b.selected, Some(1));
    assert_eq!(b.results.len(), 4);
    b.zoom = 3.;
    b.pan = eg::vec2(23., 0.);
    b.step(1);
    assert_eq!(b.current().unwrap().message, 2);
    assert_eq!(b.zoom, 1.);
    assert_eq!(b.pan, eg::Vec2::ZERO);
    app.messages
        .insert(0, json!({"id":8,"content":"/uploads/older.jpg"}));
    b.refresh(&app);
    assert_eq!(b.selected, Some(3));
    assert_eq!(b.current().unwrap().message, 2);
    app.messages[2]["content"] = json!("Photo removed");
    b.refresh(&app);
    assert!(b.current().is_none());
    b.query = "AMBER".into();
    b.filter();
    assert_eq!(b.results.len(), 3);
    b.open(1);
    b.step(1);
    assert_eq!(b.current().unwrap().message, 3);
    b.step(1);
    assert_eq!(b.current().unwrap().message, 3);
    b.query = "arbOUR".into();
    b.filter();
    assert_eq!(b.results.len(), 1);
    app.media.browser = Some(b);
    app.remove_message(&json!(1));
    assert!(app.media.browser.as_ref().unwrap().dirty);
    app.media.background(true);
    assert!(app.media.browser.is_none());
}

#[test]
fn private_temporary_locked_and_spoiler_media_cannot_leak_to_the_grid() {
    let mut app = chat();
    app.messages = vec![
        json!({"id":1,"content":"spoiler-img:/uploads/secret.png"}),
        json!({"id":2,"content":"||\n/uploads/spoiler.png\n||\n||https://example.org/secret.jpg||"}),
        json!({"id":3,"content":"\u{60}\u{60}\u{60}\n/uploads/code.png\n\u{60}\u{60}\u{60}\n<https://example.org/suppressed.jpg>"}),
        json!({"id":4,"content":"/uploads/a.png","burn_seconds":10}),
        json!({"id":5,"content":"/uploads/b.png","destruct_at":"2030-01-01 11:20:00"}),
        json!({"id":6,"content":"e2e-img:image/png:/uploads/locked"}),
        json!({"id":7,"content":"/uploads/d.png","encrypted":true}),
        json!({"id":8,"content":"/uploads/stickers/cat.png"}),
        json!({"id":9,"content":"/uploads/f.png","_unverified":true}),
        json!({"id":10,"content":"/uploads/g.png","channelCode":"other"}),
        json!({"id":11,"content":"/uploads/deleted.png","deleted":true}),
        json!({"id":12,"content":"https://example.org/private.png","_opened":true}),
    ];
    assert!(app.browse_shared_media(None));
    assert!(app.media.browser.as_ref().unwrap().index.photos.is_empty());
    assert!(!app.browse_shared_media(Some((1, "/uploads/secret.png"))));
    let mut app = chat();
    app.active["is_dm"] = json!(true);
    assert!(app.browse_shared_media(None));
    assert_eq!(app.media.browser.as_ref().unwrap().index.photos.len(), 3);
    app.active["is_dm"] = json!(false);
    app.active["parent_channel_id"] = json!(15);
    assert!(app.browse_shared_media(None));
    assert_eq!(app.media.browser.as_ref().unwrap().index.photos.len(), 3);
    app.active["is_nsfw"] = json!(1);
    assert!(!app.browse_shared_media(None));
    app.nav.nsfw = true;
    assert!(app.browse_shared_media(None));
    app.prefs.streamer = true;
    assert!(!app.browse_shared_media(None));
}

#[test]
fn new_messages_only_extend_matching_photos_and_never_shift_the_selection() {
    let mut app = chat();
    let mut browser = Browser::default();
    browser.refresh(&app);
    browser.query = "amber".into();
    browser.filter();
    browser.open(1);
    browser.zoom = 2.;
    for n in 4..104 {
        app.messages.push(json!({"id":n,"content":"Ordinary chat"}));
        browser.sync(&app);
    }
    assert_eq!(browser.scanned, 103);
    assert_eq!(browser.index.photos.len(), 4);
    assert_eq!(browser.results.len(), 3);
    for (id, who) in [(104, "River"), (105, "Amber")] {
        app.messages
            .push(json!({"id":id,"username":who,"content":"/uploads/river.png"}));
    }
    browser.sync(&app);
    assert_eq!(browser.results.len(), 4);
    assert_eq!(browser.index.photos.len(), 6);
    assert_eq!(browser.current().unwrap().url(), "/uploads/two.jpg");
    assert_eq!(browser.zoom, 2.);
    browser.dirty = true;
    app.messages[0]["content"] = json!("Edited");
    browser.sync(&app);
    assert!(browser.current().is_none());
    assert_eq!(browser.results.len(), 2);
}

#[test]
fn jump_clears_search_without_clearing_the_draft() {
    let mut app = chat();
    app.draft = "My unfinished message".into();
    app.nav.lookup = Some(vec![]);
    app.nav.find = true;
    app.filter = "Something else".into();
    app.nav.scroll_latest = true;
    app.jump_to_media(3);
    assert_eq!(app.nav.anchor, Some(3));
    assert!(!app.nav.scroll_latest && !app.nav.find);
    assert!(app.nav.lookup.is_none() && app.filter.is_empty());
    assert_eq!(app.draft, "My unfinished message");
}

#[test]
fn arrow_keys_select_a_photo_across_rows_and_escape_closes() {
    let mut app = chat();
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    let p = Palette::default();
    let paint = |app: &mut App, button: Option<eg::Key>| {
        let events = button
            .into_iter()
            .flat_map(|key| {
                [true, false].map(|pressed| eg::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Default::default(),
                })
            })
            .collect();
        let _ = ctx.run_ui(
            eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(520., 480.),
                )),
                events,
                ..Default::default()
            },
            |_| app.lightbox(&ctx, p),
        );
    };
    app.browse_shared_media(Some((1, "/uploads/two.jpg")));
    paint(&mut app, None);
    paint(&mut app, None);
    paint(&mut app, Some(eg::Key::ArrowRight));
    assert_eq!(
        app.media
            .browser
            .as_ref()
            .unwrap()
            .current()
            .unwrap()
            .message,
        2
    );
    paint(&mut app, Some(eg::Key::ArrowLeft));
    assert_eq!(app.media.browser.as_ref().unwrap().selected, Some(1));
    paint(&mut app, Some(eg::Key::Escape));
    assert!(app.media.browser.is_none());
    app.browse_shared_media(None);
    paint(&mut app, None);
    app.active["code"] = json!("changed");
    paint(&mut app, None);
    assert!(app.media.browser.is_none());
}

#[test]
fn files_and_recordings_are_scoped_searchable_and_never_treated_as_photos() {
    let mut app = chat();
    app.messages.clear();
    let mut browser = Browser::default();
    browser.refresh(&app);
    for (id, body) in [
        (20, "[file:Video.mp4](/uploads/movie.mp4)"),
        (21, "[file:Intro.WAV](/uploads/one.wav)"),
        (22, "[file:Voice note.wav](/uploads/two.wav)"),
        (23, "[file:Agenda.pdf](/uploads/plan.pdf)"),
        (24, "spoiler-img:/uploads/hidden.mp3"),
        (25, "||\n/uploads/no.pdf\n||"),
        (
            26,
            "e2e-file:{\"name\":\"locked.ogg\",\"url\":\"/uploads/locked.bin\"}",
        ),
        (27, "https://example.org/private.mp3"),
    ] {
        app.messages
            .push(json!({"id":id,"username":"Riley","content":body}));
        browser.sync(&app);
    }
    app.messages
        .push(json!({"id":28,"content":"/uploads/private.ogg","burn_seconds":9}));
    app.messages
        .push(json!({"id":29,"content":"/uploads/private.pdf","_unverified":true}));
    browser.sync(&app);
    assert_eq!(
        browser.index.available().collect::<Vec<_>>(),
        [Section::Videos, Section::Audio, Section::Files]
    );
    assert_eq!(browser.section, Section::Videos);
    assert_eq!(browser.results.len(), 1);
    assert!(browser.find(20, "/uploads/movie.mp4").is_none());
    browser.open(0);
    assert!(browser.current().is_none());
    browser.section = Section::Files;
    browser.query = "AGENDA".to_owned();
    browser.filter();
    assert_eq!(browser.results, [0]);
    browser.section = Section::Audio;
    browser.query = "INTRO".to_owned();
    browser.filter();
    assert_eq!(browser.results, [0]);
    app.messages.retain(|m| m["id"] != 21 && m["id"] != 22);
    browser.sync(&app);
    assert_eq!(browser.section, Section::Videos);
    assert!(browser.results.is_empty());
    assert!(app.player.active.is_none() && !app.files.busy());
}

struct Screen {
    ctx: eg::Context,
    size: eg::Vec2,
}
impl Screen {
    fn new(width: f32) -> Self {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        Palette::default().apply(&ctx);
        Self {
            ctx,
            size: eg::vec2(width, 480.),
        }
    }
    fn paint(&self, app: &mut App, events: Vec<eg::Event>) -> eg::FullOutput {
        self.ctx.run_ui(
            eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, self.size)),
                events,
                ..Default::default()
            },
            |_| app.lightbox(&self.ctx, Palette::default()),
        )
    }
    fn positions(&self, app: &mut App, label: &str) -> Vec<eg::Pos2> {
        for _ in 0..3 {
            self.paint(app, vec![]);
        }
        self.paint(app, vec![])
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                eg::Shape::Text(t)
                    if t.galley.text() == label
                        && s.clip_rect.contains(t.pos + t.galley.size() * 0.5) =>
                {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .collect()
    }
    fn click(&self, app: &mut App, label: &str) -> eg::FullOutput {
        let pos = *self
            .positions(app, label)
            .first()
            .unwrap_or_else(|| panic!("Missing {label}"));
        let pointer = |pressed| {
            vec![
                eg::Event::PointerMoved(pos),
                eg::Event::PointerButton {
                    pos,
                    button: eg::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]
        };
        self.paint(app, pointer(true));
        self.paint(app, pointer(false))
    }
}
#[test]
fn returning_to_the_media_grid_completes_even_when_motion_is_reduced_midway() {
    let mut app = chat();
    let screen = Screen::new(520.);
    assert!(app.browse_shared_media(Some((1, "/uploads/two.jpg"))));
    let _ = screen.ctx.run_ui(
        eg::RawInput {
            screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, screen.size)),
            ..Default::default()
        },
        |ui| {
            let tile = eg::Rect::from_min_size(eg::pos2(25., 172.), eg::vec2(144., 90.));
            app.media.browser.as_mut().unwrap().motion =
                crate::motion::Photo::from_tile(ui, tile, None);
        },
    );
    screen.click(&mut app, &i::IMAGES.to_string());
    let returning = app.media.browser.as_mut().unwrap();
    assert!(returning.motion.frame(&screen.ctx).closing);
    crate::motion::set_reduced(&screen.ctx);
    screen.paint(&mut app, vec![]);
    let grid = app.media.browser.as_ref().unwrap();
    assert!(grid.current().is_none() && !grid.motion.in_grid());
    assert_eq!(grid.results.len(), 4);
}

#[test]
fn compact_browser_switches_tabs_and_jumps_without_loading_a_recording() {
    let screen = Screen::new(520.);
    let mut app = chat();
    app.messages
        .push(json!({"id":30,"username":"Dana","content":"[file:Memo.wav](/uploads/sample.wav)"}));
    app.messages
        .push(json!({"id":31,"username":"Ash","content":"[file:Route.pdf](/uploads/route.pdf)"}));
    app.draft = "unfinished".into();
    assert!(app.browse_shared_media(None));
    screen.click(&mut app, "Audio");
    assert_eq!(app.media.browser.as_ref().unwrap().section, Section::Audio);
    screen.click(&mut app, "Files");
    assert_eq!(app.media.browser.as_ref().unwrap().section, Section::Files);
    screen.click(&mut app, &i::MESSAGE_SQUARE.to_string());
    assert_eq!(app.nav.anchor, Some(31));
    assert_eq!(app.draft, "unfinished");
    assert!(app.media.browser.is_none() && app.player.active.is_none() && !app.files.busy());
}

#[test]
fn upload_actions_align_and_keep_their_targets_when_chat_continues() {
    for width in [520., 1080.] {
        let screen = Screen::new(width);
        for ext in ["wav", "pdf"] {
            let mut app = chat();
            let file = |id: i64, name: &str| json!({"id":id,"username":name,"content":format!("/uploads/share{id}.{ext}")});
            app.messages = vec![
                file(1, "Jo"),
                file(2, "A very long name to fit into one sender column"),
            ];
            assert!(app.browse_shared_media(None));
            let jump = i::MESSAGE_SQUARE.to_string();
            let first = screen.positions(&mut app, &jump);
            assert_eq!(first.len(), 2);
            assert!((first[0].x - first[1].x).abs() <= 1.);
            app.messages.push(file(3, "Dana"));
            let second = screen.positions(&mut app, &jump);
            assert_eq!(second.len(), 3);
            assert_eq!(&second[..2], first.as_slice());
            screen.click(&mut app, &jump);
            assert_eq!(app.nav.anchor, Some(1));
        }
    }
}

#[test]
fn only_explicitly_clicked_public_images_offer_an_external_destination() {
    let mut app = chat();
    let screen = Screen::new(520.);
    let icon = i::EXTERNAL_LINK.to_string();
    let link = "https://example.org/dusk.jpg";
    assert!(app.browse_shared_media(Some((1, "/uploads/one.png"))));
    assert!(screen.positions(&mut app, &icon).is_empty());
    assert!(app.browse_shared_media(Some((2, link))));
    assert!(!screen
        .paint(&mut app, vec![])
        .platform_output
        .commands
        .iter()
        .any(|c| matches!(c, eg::OutputCommand::OpenUrl(_))));
    let clicked = screen.click(&mut app, &icon);
    assert!(clicked
        .platform_output
        .commands
        .iter()
        .any(|c| matches!(c,eg::OutputCommand::OpenUrl(u) if u.url==link)));
}

#[test]
fn webm_recordings_are_one_click_audio_and_movies_get_a_video_tab() {
    let mut app = chat();
    app.messages.push(json!({"id":33,"username":"Lake","content":"[file:voice-message-1m04s.webm](/uploads/recorded.webm)\n[file:match.webm](/uploads/match.webm)"}));
    let mut browser = Browser::default();
    browser.refresh(&app);
    let index = &browser.index;
    assert_eq!(index.items(Section::Audio).len(), 1);
    assert_eq!(
        index.items(Section::Audio)[0].url(),
        "/uploads/recorded.webm"
    );
    assert!(!index.items(Section::Audio)[0].file().unwrap().video());
    assert_eq!(index.items(Section::Videos)[0].url(), "/uploads/match.webm");
    assert!(app.media.video.is_none() && app.player.active.is_none() && !app.files.busy());
}
