//! Exercise the real modal and hit targets without a window, audio or a server.
use super::*;

pub(crate) struct Dialog<T> {
    pub(crate) item: T,
    ctx: eg::Context,
    size: eg::Vec2,
    draw: fn(&mut T, &eg::Context, Palette),
}

impl<T> Dialog<T> {
    pub(crate) fn new(item: T, size: eg::Vec2, draw: fn(&mut T, &eg::Context, Palette)) -> Self {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        Palette::default().apply(&ctx);
        crate::motion::set_reduced(&ctx);
        Self {
            item,
            ctx,
            size,
            draw,
        }
    }
    fn frame(&mut self, events: Vec<eg::Event>) -> eg::FullOutput {
        let modifiers = events
            .iter()
            .find_map(|event| match event {
                eg::Event::Key { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default();
        self.ctx.run_ui(
            eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, self.size)),
                focused: true,
                events,
                modifiers,
                ..Default::default()
            },
            |root| (self.draw)(&mut self.item, root.ctx(), Palette::default()),
        )
    }
    pub(crate) fn matches(&mut self, label: &str) -> Vec<eg::Rect> {
        for _ in 0..3 {
            self.frame(vec![]);
        }
        self.frame(vec![])
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                eg::Shape::Text(t) if t.galley.text() == label => {
                    let rect = eg::Rect::from_min_size(t.pos, t.galley.size());
                    (s.clip_rect.expand(1.).contains_rect(rect)
                        && self.ctx.content_rect().expand(1.).contains_rect(rect))
                    .then_some(rect)
                }
                _ => None,
            })
            .collect()
    }
    pub(crate) fn visible(&mut self, label: &str) -> bool {
        !self.matches(label).is_empty()
    }
    pub(crate) fn click(&mut self, label: &str) {
        let pos = self
            .matches(label)
            .first()
            .unwrap_or_else(|| panic!("Missing or clipped {label} at {:?}", self.size))
            .center();
        for pressed in [true, false] {
            self.frame(vec![
                eg::Event::PointerMoved(pos),
                eg::Event::PointerButton {
                    pos,
                    button: eg::PointerButton::Primary,
                    pressed,
                    modifiers: eg::Modifiers::NONE,
                },
            ]);
        }
    }
    pub(crate) fn drag(&mut self, from: eg::Pos2, to: eg::Pos2) {
        let pointer = |pos, pressed| eg::Event::PointerButton {
            pos,
            button: eg::PointerButton::Primary,
            pressed,
            modifiers: eg::Modifiers::NONE,
        };
        self.frame(vec![eg::Event::PointerMoved(from)]);
        self.frame(vec![pointer(from, true)]);
        self.frame(vec![eg::Event::PointerMoved(from + (to - from) * 0.5)]);
        self.frame(vec![eg::Event::PointerMoved(to)]);
        self.frame(vec![pointer(to, false)]);
        self.frame(vec![]);
    }
    pub(crate) fn key(&mut self, key: eg::Key, modifiers: eg::Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![eg::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
    }
    pub(crate) fn type_text(&mut self, text: &str) {
        self.frame(vec![eg::Event::Text(text.into())]);
    }
}
