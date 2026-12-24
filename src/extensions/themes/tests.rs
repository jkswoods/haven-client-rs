use super::*;

fn show(
    manager: &mut Manager,
    ctx: &eg::Context,
    size: eg::Vec2,
    events: Vec<eg::Event>,
) -> eg::FullOutput {
    manager.palette.apply(ctx);
    ctx.run_ui(
        eg::RawInput {
            screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        |_| manager.show(ctx),
    )
}
fn find(output: &eg::FullOutput, text: &str) -> Option<eg::Pos2> {
    output.shapes.iter().find_map(|entry| match &entry.shape {
        eg::Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.size() * 0.5),
        _ => None,
    })
}
fn click(manager: &mut Manager, ctx: &eg::Context, size: eg::Vec2, label: &str) {
    let output = show(manager, ctx, size, vec![]);
    let pos = find(&output, label).unwrap_or_else(|| panic!("Missing {label}"));
    for pressed in [true, false] {
        show(
            manager,
            ctx,
            size,
            vec![
                eg::Event::PointerMoved(pos),
                eg::Event::PointerButton {
                    pos,
                    button: eg::PointerButton::Primary,
                    pressed,
                    modifiers: eg::Modifiers::NONE,
                },
            ],
        );
    }
}

#[test]
fn gallery_selects_only_the_clicked_palette_and_respects_safe_mode() {
    for size in [eg::vec2(520., 480.), eg::vec2(1100., 820.)] {
        let ctx = eg::Context::default();
        theme::fonts(&ctx);
        motion::set_reduced(&ctx);
        let mut manager = Manager::default();
        manager.example_themes(Palette::default());
        manager.path = crate::configuration().join("theme-picker-test.json");
        for _ in 0..4 {
            show(&mut manager, &ctx, size, vec![]);
        }
        let frame = ctx.memory(|m| m.area_rect("appearance")).unwrap();
        assert!(
            eg::Rect::from_min_size(eg::Pos2::ZERO, size).contains_rect(frame),
            "{size:?} {frame:?}"
        );
        let output = show(&mut manager, &ctx, size, vec![]);
        let pos = find(&output, "Midnight").unwrap();
        assert_eq!(
            show(&mut manager, &ctx, size, vec![eg::Event::PointerMoved(pos)])
                .platform_output
                .cursor_icon,
            eg::CursorIcon::PointingHand
        );
        assert_eq!(manager.palette, Palette::default());
        click(&mut manager, &ctx, size, "Editor");
        assert!(manager.filter == Filter::Editor);
        let output = show(&mut manager, &ctx, size, vec![]);
        assert!(find(&output, "Harbour").is_none());
        assert!(find(&output, "Dracula").is_some());
        click(&mut manager, &ctx, size, "Darcula");
        let key = "builtin:Darcula.theme.css";
        assert_eq!(manager.prefs.theme, key);
        let prefs: Preferences = serde_json::from_slice(&fs::read(&manager.path).unwrap()).unwrap();
        assert_eq!(prefs.theme, key);
        let selected = manager.items.iter().find(|i| i.key == key).unwrap().preview;
        assert_eq!(manager.palette, selected);
        click(&mut manager, &ctx, size, "Light");
        click(&mut manager, &ctx, size, "Linen");
        assert!(theme::light(manager.palette.bg));
        assert_eq!(manager.prefs.theme, "builtin:Linen.theme.css");
        manager.prefs.safe = true;
        manager.palette = Palette::default();
        for _ in 0..3 {
            show(&mut manager, &ctx, size, vec![]);
        }
        click(&mut manager, &ctx, size, "Daylight");
        assert_eq!(manager.palette, Palette::default());
        assert_eq!(manager.prefs.theme, "builtin:Linen.theme.css");
        let _ = fs::remove_file(&manager.path);
    }
}

#[test]
fn a_late_server_theme_cannot_replace_a_newer_preview_choice() {
    let mut manager = Manager::default();
    manager.example_themes(Palette::default());
    manager.path = crate::configuration().join("pending-theme-test.json");
    let (tx, rx) = mpsc::channel();
    manager.rx = Some(rx);
    let mut delayed = manager.items[1].clone();
    delayed.key = "server:Late.theme.css".into();
    delayed.origin = Origin::Server;
    let source = delayed.source.take().unwrap();
    let key = delayed.key.clone();
    manager.items.push(delayed);
    manager.loading_theme = Some(key.clone());
    manager.loading.insert(key.clone());
    let selected = manager
        .items
        .iter()
        .find(|it| it.name == "Darcula")
        .unwrap()
        .clone();
    manager.choose(&selected.key, false);
    tx.send(Loaded::Source(key, Ok(source), false)).unwrap();
    manager.update();
    assert_eq!(manager.palette, selected.preview);
    assert_eq!(manager.prefs.theme, selected.key);
    assert!(manager.loading_theme.is_none() && manager.loading.is_empty());
}

#[test]
fn filters_keep_imported_palettes_and_stable_names_separate() {
    let items = catalog::builtins();
    for item in &items {
        assert!(catalog::valid(&item.file) && !item.blocked);
        assert_ne!(Filter::Light.accepts(item), Filter::Dark.accepts(item));
        assert_eq!(item.key, format!("builtin:{}.theme.css", item.name));
    }
    assert_eq!(
        items.iter().filter(|i| Filter::Editor.accepts(i)).count(),
        6
    );
    let local = Item::local(
        "Darcula.theme.css",
        ":root {--bg-primary:#fff}".into(),
        Origin::Local,
    );
    assert!(Filter::Light.accepts(&local));
    assert!(!Filter::Editor.accepts(&local));
    let mut manager = Manager {
        items,
        path: crate::configuration().join("theme-restore-test.json"),
        ..Default::default()
    };
    for theme in [
        "Harbour",
        "Midnight",
        "Daylight",
        "Ember",
        "Dracula",
        "Solarized Light",
    ] {
        let key = format!("builtin:{theme}.theme.css");
        manager.prefs.theme = key.clone();
        manager.restore(&key);
        assert_eq!(
            manager.palette,
            manager.items.iter().find(|i| i.key == key).unwrap().preview
        );
    }
    let _ = fs::remove_file(&manager.path);
}
