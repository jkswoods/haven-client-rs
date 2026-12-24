use super::*;
use crate::widgets::dialog::harness::Dialog;

#[test]
fn wheel_controls_fit_during_playback_and_the_editor_returns_to_its_folder() {
    for size in [eg::vec2(520., 480.), eg::vec2(1024., 768.)] {
        let mut app = App {
            board: board(&["Reactions - Laugh", "Bell"]),
            ..Default::default()
        };
        let b = &mut app.board;
        let pcm = decode(
            include_bytes!("../../../tests/sound/note.ogg").to_vec(),
            "note.ogg",
        )
        .unwrap();
        b.cache
            .insert(b.list[0].path.clone(), Sample::Ready(Audio::decode(pcm)));
        b.open_list();
        b.tab = Tab::Wheel;
        b.wheel_navigate(&Item::Folder("Reactions".into()));
        b.select(0);
        b.playback = Some((0, Instant::now(), 8., true));
        let mut dialog = Dialog::new(app, size, App::show_board);
        let compact = size.x < 600.;
        assert!(dialog.visible(if compact {
            "Preview"
        } else {
            "Private preview"
        }));
        assert!(dialog.visible(if compact { "Play" } else { "Play to voice" }));
        dialog.click(&i::SQUARE_STOP.to_string());
        assert!(!dialog.item.board.playing());
        dialog.click(&i::PENCIL.to_string());
        assert_eq!(dialog.item.board.tab, Tab::Add);
        assert!(dialog.item.board.editor.personal());
        dialog.click("Cancel");
        let board = &dialog.item.board;
        assert_eq!(board.tab, Tab::Wheel);
        assert!(board.folders.page.nested());
        assert_eq!(board.selected, Some(0));
        assert!(!board.playing() && !board.busy() && board.prefs.edits.is_empty());
    }
}

#[test]
fn compact_library_keeps_play_available_and_management_follows_live_rights() {
    for size in [eg::vec2(520., 480.), eg::vec2(1024., 768.)] {
        let mut app = App {
            board: board(&[
                "Games - Ready",
                "Jingles - Fanfare",
                "Reactions - Crowd - Laugh",
                "Air horn",
                "Doorbell",
                "Crickets",
            ]),
            identity: serde_json::json!({"id":1, "isAdmin":true}),
            ..Default::default()
        };
        app.board.open_list();
        let mut dialog = Dialog::new(app, size, App::show_board);
        let folders =
            ["Games", "Jingles", "Reactions"].map(|label| dialog.matches(label)[0].center().y);
        assert!(folders.iter().all(|&y| y == folders[0]));
        assert_eq!(dialog.matches("Play").len(), 3);
        dialog.click("Reactions");
        dialog.click("Add sound");
        assert_eq!(dialog.item.board.tab, Tab::Add);
        assert!(dialog.visible("Choose audio"));
        dialog.click(&i::ARROW_LEFT.to_string());
        assert_eq!(dialog.item.board.folders.path, "Reactions");
        dialog.click("Add sound");
        dialog.item.identity["isAdmin"] = false.into();
        assert!(!dialog.visible("Add sound"));
        assert_eq!(dialog.item.board.tab, Tab::Library);
        assert!(!dialog.item.board.manual_pending());
        dialog.key(eg::Key::F, eg::Modifiers::COMMAND);
        dialog.type_text("doorbell");
        assert_eq!(dialog.matches("Play").len(), 1);
        dialog.click(&i::ELLIPSIS.to_string());
        assert!(dialog.visible("Move to folder…"));
        dialog.click("Move to folder…");
        assert!(dialog.item.board.folders.organizing());
        dialog.key(eg::Key::Escape, eg::Modifiers::NONE);
        assert!(!dialog.item.board.folders.organizing());
        assert_eq!(dialog.item.board.query, "doorbell");
        assert!(dialog.item.board.open);
        assert!(!dialog.item.board.manual_pending());
    }
}

fn board(names: &[&str]) -> Board {
    let mut b = Board::default();
    b.list = names
        .iter()
        .enumerate()
        .map(|(n, name)| Clip {
            path: format!("/sounds/c{n}.wav"),
            name: (*name).into(),
            level: 1.,
        })
        .collect();
    b.first_eight();
    b
}

#[test]
fn a_spaced_dash_defines_a_path_and_search_can_find_nested_sounds() {
    let b = board(&[
        "Games - Laugh",
        "Games - Voice - Ça va",
        "Air-horn",
        "Games - Voice - Wow",
        " - missing",
        "no -  - label",
        "a - - b",
        "A-B - OK",
    ]);
    let tree = &b.folders.tree;
    assert_eq!(
        tree.entries("Games"),
        &[Item::Folder("Games - Voice".into()), Item::Sound(0)]
    );
    assert_eq!(
        tree.entries("Games - Voice"),
        &[Item::Sound(1), Item::Sound(3)]
    );
    assert_eq!(b.sound_title(1), "Ça va");
    assert_eq!(tree.dirs["Games"].count, 3);
    for n in [2, 4, 5, 6] {
        assert!(tree.entries("").contains(&Item::Sound(n)));
    }
    assert_eq!(tree.rows("A-B", "ça VA"), [Item::Sound(1)]);
    assert_eq!(tree.rows("", "games - voice - w"), [Item::Sound(3)]);
    assert_eq!(tree.rows("", "a-b")[0], Item::Folder("A-B".into()));
}

#[test]
fn moves_are_local_and_restorable_and_settings_can_still_read_old_slots() {
    let mut b = board(&["Greetings - Wave", "Wow", "Ding"]);
    let first = b.list[0].path.clone();
    let second = b.list[1].path.clone();
    let path = b.create_folder("  Music -   Chorus ").unwrap();
    assert_eq!(path, "Music - Chorus");
    assert!(b.create_folder(&path).is_err());
    assert!(b.create_folder(" - ").is_err());
    assert!(b.create_folder(&"g".repeat(161)).is_err());
    let paths = BTreeSet::from([first.clone(), second.clone()]);
    b.move_clips(&paths, &path);
    assert_eq!(
        b.folders.tree.entries(&path),
        [Item::Sound(0), Item::Sound(1)]
    );
    b.remove_empty(&path);
    assert!(b.folders.tree.dirs.contains_key(&path));
    assert_eq!(b.list[0].name, "Greetings - Wave");
    assert_eq!(b.slot(1), Some(1));
    assert_eq!(b.folders.path, path);
    b.pin_folder(path.clone());
    b.choose_slot(3, None);
    assert_eq!(b.folder_position(&path), Some(3));
    assert_eq!(b.slot(3), None);
    let data = serde_json::to_string(&b.prefs).unwrap();
    b.prefs = serde_json::from_str(&data).unwrap();
    b.prefs.folders.validate();
    b.list.reverse();
    b.index_folders();
    assert_eq!(
        b.folders.tree.entries(&path),
        [Item::Sound(1), Item::Sound(2)]
    );
    assert_eq!(
        b.folders.page.items(&b)[3],
        Some(Item::Folder(path.clone()))
    );
    b.move_clips(&paths, "");
    assert_eq!(b.prefs.folders.moves.get(&first).unwrap(), "");
    assert!(!b.prefs.folders.moves.contains_key(&second));
    b.remove_empty(&path);
    assert!(b.folders.tree.dirs.contains_key("Music"));
    assert!(!b.folders.tree.dirs.contains_key(&path));
    assert!(b.folder_position(&path).is_none());
    b.prefs.folders.replace(&first, "/uploads/new.wav");
    assert_eq!(b.prefs.folders.moves.get("/uploads/new.wav").unwrap(), "");
    let mut old = serde_json::to_value(&b.prefs).unwrap();
    old.as_object_mut().unwrap().remove("folders");
    let old: Settings = serde_json::from_value(old).unwrap();
    assert!(old.folders.moves.is_empty());
}

#[test]
fn the_wheel_paginates_and_returns_to_the_same_parent_page() {
    let mut b = board(&[
        "A - 1",
        "A - 2",
        "A - 3",
        "A - 4",
        "A - 5",
        "A - 6",
        "A - 7",
        "A - 8",
        "A - X - 9",
        "Loose",
    ]);
    assert!(b.folders.page.sounds(&b).iter().all(Option::is_none));
    assert_eq!(b.slot(1), Some(9));
    let root = b.folders.page.items(&b);
    b.choose_slot(0, root[0].as_ref());
    let first = b.folders.page.items(&b);
    assert_eq!(first[6], Some(Item::More));
    assert_eq!(first[7], Some(Item::Back));
    assert_eq!(first[0], Some(Item::Folder("A - X".into())));
    b.choose_slot(0, first[0].as_ref());
    assert_eq!(b.folders.page.items(&b)[0], Some(Item::Sound(8)));
    b.wheel_navigate(&Item::Back);
    assert_eq!(b.folders.page.items(&b), first);
    b.wheel_navigate(&Item::More);
    let second = b.folders.page.items(&b);
    assert_eq!(second[2], Some(Item::Sound(7)));
    assert_eq!(second[3], None);
    assert_eq!(second[7], Some(Item::Back));
    b.choose_slot(2, second[2].as_ref());
    assert_eq!(b.selected, Some(7));
    b.wheel_navigate(&Item::More);
    assert_eq!(b.selected, None);
    assert_eq!(b.folders.page.items(&b), first);
    b.wheel_navigate(&Item::Back);
    assert_eq!(b.folders.page.items(&b), root);
    b.list.drain(0..9);
    b.index_folders();
    assert_eq!(b.folders.page.items(&b)[0], None);
}

#[test]
fn uploads_inside_a_folder_follow_explicit_names_and_cancel_old_selection() {
    let mut b = board(&["One", "Two", "Shared - Three"]);
    let path = b.create_folder("Test").unwrap();
    b.browse(path.clone());
    b.show_receipt_folder(0, true);
    assert_eq!(b.folders.path, path);
    b.show_receipt_folder(1, false);
    assert!(b.folders.path.is_empty());
    b.browse(path);
    b.show_receipt_folder(2, true);
    assert_eq!(b.folders.path, "Shared");
    b.select(2);
    assert!(b.library_back());
    assert_eq!(b.selected, None);
    assert!(!b.library_back());
}

#[test]
fn compact_folder_buttons_navigate_and_play_only_after_the_user_asks() {
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    let p = Palette::default();
    p.apply(&ctx);
    let mut app = App {
        board: board(&["Memes - Games - Wave", "Loose"]),
        ..Default::default()
    };
    app.board.open_list();
    let mut frame = |events| {
        ctx.run_ui(
            eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(520., 480.),
                )),
                events,
                ..Default::default()
            },
            |root| app.show_board(root.ctx(), p),
        )
    };
    let mut click = |name: &str| {
        for _ in 0..5 {
            frame(vec![]);
        }
        let pos = frame(vec![])
            .shapes
            .into_iter()
            .find_map(|s| match s.shape {
                eg::Shape::Text(t) if t.galley.text() == name => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{name} not shown"));
        assert!(pos.x < 510. && pos.y < 460.);
        for pressed in [true, false] {
            frame(vec![
                eg::Event::PointerMoved(pos),
                eg::Event::PointerButton {
                    pos,
                    button: eg::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]);
        }
    };
    click("Memes");
    click("Games");
    click("Play");
    assert!(app.board.queued(0));
    assert!(app.board.library_back());
    assert!(!app.board.manual_pending());
}

#[test]
fn create_collect_pin_and_enter_a_personal_folder_without_upload_permission() {
    for size in [eg::vec2(520., 480.), eg::vec2(960., 740.)] {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let p = Palette::default();
        p.apply(&ctx);
        let mut app = App {
            board: board(&["Applause", "Whistle", "Laugh"]),
            ..Default::default()
        };
        app.board.open_list();
        let frame = |app: &mut App, events| {
            ctx.run_ui(
                eg::RawInput {
                    screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |root| app.show_board(root.ctx(), p),
            )
        };
        let click = |app: &mut App, name: &str| {
            for _ in 0..6 {
                frame(app, vec![]);
            }
            let pos = frame(app, vec![])
                .shapes
                .into_iter()
                .find_map(|s| match s.shape {
                    eg::Shape::Text(t) if t.galley.text() == name => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {name} in {size:?}"));
            assert!(pos.x < size.x && pos.y < size.y);
            for pressed in [true, false] {
                frame(
                    app,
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
        };
        let number = |app: &mut App, key| {
            for _ in 0..5 {
                frame(app, vec![]);
            }
            for pressed in [true, false] {
                frame(
                    app,
                    vec![eg::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed,
                        repeat: false,
                        modifiers: Default::default(),
                    }],
                );
            }
        };
        click(&mut app, "New folder");
        for _ in 0..5 {
            frame(&mut app, vec![]);
        }
        frame(&mut app, vec![eg::Event::Text("Cheers".into())]);
        click(&mut app, "Create folder");
        assert_eq!(app.board.folders.path, "Cheers");
        click(&mut app, "Move sounds here");
        click(&mut app, "Applause");
        click(&mut app, "Whistle");
        click(&mut app, "Move here (2)");
        assert_eq!(
            app.board.folders.tree.entries("Cheers"),
            [Item::Sound(0), Item::Sound(1)]
        );
        click(&mut app, &i::ARROW_LEFT.to_string());
        assert_eq!(app.board.folders.path, "");
        click(&mut app, &i::PIN.to_string());
        assert!(app.board.assigning && app.board.tab == Tab::Wheel);
        number(&mut app, eg::Key::Num4);
        assert_eq!(app.board.folder_position("Cheers"), Some(3));
        number(&mut app, eg::Key::Num4);
        assert!(app.board.folders.page.nested());
        number(&mut app, eg::Key::Num2);
        assert_eq!(app.board.selected, Some(1));
        number(&mut app, eg::Key::Num8);
        assert!(!app.board.folders.page.nested());
        assert_eq!(app.board.selected, None);
        assert!(!app.board.manual_pending());
        assert!(app.board.open);
    }
}
#[test]
fn a_full_server_library_shares_unchanged_rows_until_a_move_or_search() {
    let names = (0..2000)
        .map(|i| format!("Folder {i} - Clip {i}"))
        .collect::<Vec<_>>();
    let mut b = board(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let first = b.folders.rows("");
    assert_eq!(first.len(), 2000);
    assert!(Arc::ptr_eq(&first, &b.folders.rows("")));
    assert_eq!(b.folders.rows("Clip 1999").as_ref(), [Item::Sound(1999)]);
    b.move_clips(&BTreeSet::from(["/sounds/c1999.wav".into()]), "Folder 1");
    assert_eq!(
        b.folders.rows("").as_ref(),
        [Item::Sound(1), Item::Sound(1999)]
    );
    assert_eq!(b.folders.tree.dirs[""].count, 2000);
}
