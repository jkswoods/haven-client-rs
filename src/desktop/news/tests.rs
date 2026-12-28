use super::*;

#[test]
fn fresh_installs_skip_the_guide_and_upgrades_show_it_once() {
    let root = configuration().join("new-install");
    let launch = |v: &str| upgraded(&root, &Version::parse(v).unwrap()).unwrap();
    assert!(!launch("0.0.2-alpha.9"));
    fs::write(root.join("voice.json"), "{}").unwrap();
    assert!(!launch("0.0.2-alpha.9"));
    assert!(launch("0.0.2-alpha.10"));
    assert!(!launch("0.0.2-alpha.10+rebuild"));
    assert!(!launch("0.0.2-alpha.8"));
    assert!(!launch("0.0.2-alpha.10"));
    assert!(launch("0.0.2-alpha.11"));
    assert!(!launch("0.0.2-alpha.10"));
    assert!(!launch("0.0.2-alpha.11"));
    assert!(launch("0.0.2-alpha.12"));
    assert!(!launch("0.0.2-alpha.12"));
    assert!(launch("0.0.2-alpha.13"));
    assert!(!launch("0.0.2-alpha.13"));
    assert!(launch("0.0.2-alpha.14"));
    assert!(!launch("0.0.2-alpha.14"));
    assert!(launch("0.0.2-alpha.15"));
    assert!(!launch("0.0.2-alpha.15"));
    assert!(launch("0.0.2-alpha.16"));
    assert!(!launch("0.0.2-alpha.16"));
    assert!(launch("0.0.2-alpha.18"));
    assert!(!launch("0.0.2-alpha.18"));
    assert!(launch("0.0.2-alpha.19"));
    assert!(!launch("0.0.2-alpha.19"));
    assert!(launch("0.0.2"));
    assert!(!launch("0.0.2"));
}

#[test]
fn upgrades_from_before_the_marker_do_not_read_server_data() {
    for (n, file) in ["servers.json", "server", "voice.json", "updates.json"]
        .iter()
        .enumerate()
    {
        let root = configuration().join(format!("upgrade-install-{n}"));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(file), [0xff]).unwrap();
        if n == 1 {
            fs::write(root.join(MARKER), "bad marker").unwrap();
        }
        assert!(Guide::on_launch(&root).visible);
        assert_eq!(fs::read_to_string(root.join(MARKER)).unwrap(), VERSION);
        assert!(!Guide::on_launch(&root).visible);
    }
}

#[test]
fn every_highlight_has_a_valid_local_image_and_instructions() {
    assert_eq!(
        VERSION, "0.0.2-alpha.19",
        "review the What's new stories for this release"
    );
    for story in STORIES {
        assert!(!story.summary.is_empty() && !story.how.is_empty());
        let [x, y, right, bottom] = story.focus;
        assert!(0. <= x && x < right && right <= 1.);
        assert!(0. <= y && y < bottom && bottom <= 1.);
        let [left, top, edge, end] = story.compact_focus;
        assert!(x <= left && left < edge && edge <= right);
        assert!(y <= top && top < end && end <= bottom);
        let image = crate::media::decode(story.screenshot, 1400).unwrap();
        assert_eq!(image.len(), 1);
        assert!(image[0].0.width() > 320);
    }
}

#[test]
fn bundled_fonts_cover_the_release_guide() {
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    let _ = ctx.run_ui(eg::RawInput::default(), |ui| {
        ui.fonts_mut(|fonts| {
            let regular = eg::FontId::proportional(14.);
            let bold = eg::FontId::new(14., eg::FontFamily::Name("Semibold".into()));
            for story in STORIES {
                for text in [story.hint, story.tab, story.summary, story.how] {
                    assert!(fonts.has_glyphs(&regular, text), "missing glyph in {text}");
                }
                for text in [story.name, story.heading]
                    .into_iter()
                    .chain(story.action.map(|(_, label)| label))
                {
                    assert!(fonts.has_glyphs(&bold, text), "missing glyph in {text}");
                }
            }
        });
    });
}

struct Window {
    ctx: eg::Context,
    guide: Guide,
    size: eg::Vec2,
    action: Option<Action>,
    shortcuts: bool,
}
impl Window {
    fn new(size: eg::Vec2) -> Self {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        Palette::default().apply(&ctx);
        let mut guide = Guide::default();
        guide.open();
        Self {
            ctx,
            guide,
            size,
            action: None,
            shortcuts: true,
        }
    }
    fn frame(&mut self, events: Vec<eg::Event>) -> eg::FullOutput {
        self.ctx.run_ui(
            eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, self.size)),
                focused: true,
                events,
                ..Default::default()
            },
            |root| {
                if let Some(action) = self
                    .guide
                    .show(root.ctx(), Palette::default(), |_| self.shortcuts)
                {
                    self.action = Some(action);
                }
            },
        )
    }
    fn key(&mut self, key: eg::Key) {
        for pressed in [true, false] {
            self.frame(vec![eg::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            }]);
        }
    }
    fn label(&mut self, name: &str) -> Option<eg::Pos2> {
        self.frame(vec![]);
        self.frame(vec![]).shapes.iter().find_map(|s| {
            if let eg::Shape::Text(t) = &s.shape {
                if t.galley.text() == name {
                    let text = eg::Rect::from_min_size(t.pos, t.galley.size());
                    assert!(
                        s.clip_rect.expand(1.).contains_rect(text),
                        "{name} was clipped"
                    );
                    return Some(text.center());
                }
            }
            None
        })
    }
    fn click(&mut self, name: &str) {
        let pos = self.label(name).unwrap_or_else(|| panic!("missing {name}"));
        self.click_pos(pos);
    }
    fn click_pos(&mut self, pos: eg::Pos2) {
        for pressed in [true, false] {
            self.frame(vec![
                eg::Event::PointerMoved(pos),
                eg::Event::PointerButton {
                    pos,
                    button: eg::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]);
        }
    }
}

#[test]
fn navigate_zoom_and_dismiss_in_both_window_sizes() {
    for (size, tab) in [
        (eg::vec2(850., 626.), STORIES[1].name),
        (eg::vec2(520., 480.), STORIES[1].tab),
    ] {
        let mut f = Window::new(size);
        assert!(f.label("What’s new").is_some());
        let texture = f.guide.texture.as_ref().unwrap().id();
        f.click_pos(eg::pos2(size.x * 0.61, size.y * 0.50));
        assert!(f.guide.enlarged);
        assert_eq!(f.guide.texture.as_ref().unwrap().id(), texture);
        f.key(eg::Key::Escape);
        assert!(f.guide.visible && !f.guide.enlarged);
        f.click(tab);
        assert_eq!(f.guide.index, 1, "could not select {tab} at {size:?}");
        f.key(eg::Key::ArrowLeft);
        assert_eq!(f.guide.index, 0);
        f.key(eg::Key::ArrowRight);
        assert_eq!(f.guide.index, 1);
        f.key(eg::Key::ArrowLeft);
        for (index, story) in STORIES.iter().enumerate() {
            if index != 0 {
                f.click("Next");
            }
            assert!(
                f.label(story.how).is_some(),
                "missing steps for {}",
                story.name
            );
        }
        f.click("Done");
        assert!(!f.guide.visible && f.guide.texture.is_none());
        assert_eq!(f.action, None);
        f.guide.open();
        f.click("Open overlays");
        assert_eq!(f.action, Some(Action::Overlays));
        assert!(!f.guide.visible);
        f.guide.open();
        f.click("Next");
        f.click("Open devices");
        assert_eq!(f.action, Some(Action::Devices));
        assert!(!f.guide.visible);
        f.guide.open();
        f.click("Next");
        f.click("Next");
        f.click("Call health");
        assert_eq!(f.action, Some(Action::Health));
        assert!(!f.guide.visible);
    }
}

#[test]
fn guide_respects_unavailable_settings_and_escape() {
    let mut f = Window::new(eg::vec2(520., 480.));
    f.shortcuts = false;
    assert!(f.label("Open overlays").is_none());
    assert!(f.label(STORIES[0].heading).is_some());
    f.click(STORIES[1].tab);
    assert!(f.label(STORIES[1].heading).is_some());
    assert!(f.label("Open devices").is_none());
    f.click(STORIES[2].tab);
    assert!(f.label("Call health").is_none());
    f.key(eg::Key::Escape);
    assert!(!f.guide.visible);
}
