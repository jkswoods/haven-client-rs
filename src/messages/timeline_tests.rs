use super::*;
use crate::theme;
use serde_json::json;
use std::collections::BTreeMap;

type Visible = BTreeMap<i64, f32>;

struct Screen {
    ctx: eg::Context,
    app: App,
    layout: Layout,
    size: eg::Vec2,
    tick: usize,
}
fn row(n: i64) -> Value {
    let text = if n % 13 == 0 {
        " — A line that wraps on narrow screens with a **bold** section and one more line.\nSecond paragraph."
    } else if n % 11 == 0 {
        "\n/uploads/avatar.png"
    } else if n % 9 == 0 {
        "\nhttps://example.org/preview"
    } else {
        ""
    };
    json!({"id":n,"username":"river","user_id":1,"content":format!("Row-{n} {text}"),"created_at":format!("2026-01-03 {:02}:{:02}:{:02}",(n/3600)%24,(n/60)%60,n%60)})
}
impl Screen {
    fn new(first: i64, last: i64) -> Self {
        let ctx = eg::Context::default();
        theme::fonts(&ctx);
        Palette::default().apply(&ctx);
        let mut test = Self {
            ctx,
            app: App {
                connected: true,
                active: json!({"code":"test","name":"Test"}),
                identity: json!({"id":2}),
                messages: (first..=last).map(row).collect(),
                ..Default::default()
            },
            layout: Layout::Standard,
            size: eg::vec2(765., 720.),
            tick: 0,
        };
        test.app.nav.older = first > 1;
        for _ in 0..4 {
            test.frame(0.);
        }
        test
    }
    fn frame(&mut self, scroll: f32) -> Visible {
        self.tick += 1;
        let mut input = eg::RawInput {
            screen_rect: Some(eg::Rect::from_min_size(eg::Pos2::ZERO, self.size)),
            time: Some(self.tick as f64 / 30.),
            ..Default::default()
        };
        if scroll != 0. {
            input
                .events
                .push(eg::Event::PointerMoved(eg::pos2(313., 226.)));
            input.events.push(eg::Event::MouseWheel {
                unit: eg::MouseWheelUnit::Point,
                delta: eg::vec2(0., scroll),
                modifiers: eg::Modifiers::NONE,
            });
        }
        let output = self.ctx.run(input, |ctx| {
            self.app.message_area(ctx, Palette::default(), self.layout)
        });
        output
            .shapes
            .into_iter()
            .filter_map(|s| {
                if let eg::Shape::Text(text) = s.shape {
                    let y = text.pos.y;
                    if y >= s.clip_rect.top() - 0.1 && y + 10. < s.clip_rect.bottom() {
                        let id = text
                            .galley
                            .text()
                            .strip_prefix("Row-")?
                            .split_whitespace()
                            .next()?
                            .parse::<i64>()
                            .ok()?;
                        return Some((id, y));
                    }
                }
                None
            })
            .collect()
    }
    fn jump(&mut self, id: i64) -> Visible {
        self.app.nav.anchor = Some(id);
        self.frame(0.);
        self.frame(0.)
    }
}
#[track_caller]
fn anchored(old: &Visible, new: &Visible) {
    let (id, y) = old.first_key_value().expect("a visible line");
    assert!(
        new.get(id).is_some_and(|pos| (pos - y).abs() <= 1.1),
        "line {id} moved, before {old:?}, after {new:?}"
    );
}

#[test]
fn long_mixed_history_scrolls_with_bounded_layout_and_reaches_both_ends() {
    let mut s = Screen::new(1, 1500);
    let end = s.frame(0.);
    assert!(end.contains_key(&1500), "{end:?}");
    assert!(s.app.feed.live.rendered < 55);
    let mut prev = end;
    for _ in 0..30 {
        let next = s.frame(54.);
        assert!(!next.is_empty() && s.app.feed.live.rendered < 55);
        for (id, y) in &next {
            if let Some(before) = prev.get(id) {
                assert!(
                    *y >= *before - 1. && *y - *before <= 62.,
                    "backwards or skipped positions {before} -> {y}"
                );
            }
        }
        prev = next;
    }
    assert!(
        prev.last_key_value().unwrap().0 < &1485,
        "wheel never moved {prev:?}"
    );
    let mut s = Screen::new(1, 1500);
    for id in [75, 1429, 1, 751, 123, 1499] {
        let visible = s.jump(id);
        assert!(visible.contains_key(&id), "jump {id} missed {visible:?}");
    }
    s.app.nav.scroll_latest = true;
    s.frame(0.);
    assert!(s.frame(0.).contains_key(&1500));
}

#[test]
fn prepend_preserves_actual_text_positions_even_when_headers_change() {
    let mut s = Screen::new(81, 160);
    for layout in [Layout::Standard, Layout::Compact, Layout::Braid] {
        s.layout = layout;
        s.app.messages = (81..=160).map(row).collect();
        s.app.nav.older = true;
        s.app.feed.changed();
        s.jump(81);
        let before = s.frame(0.);
        assert!(before.contains_key(&81));
        s.app.history(Some(81), None);
        anchored(&before, &s.frame(0.));
        s.app.packet(
            "message-history",
            &json!({"channelCode":"test","messages":(1..=80).map(row).collect::<Vec<_>>()}),
        );
        assert_eq!(s.app.messages.len(), 160);
        anchored(&before, &s.frame(0.));
        anchored(&before, &s.frame(0.));
    }
}

#[test]
fn reading_position_survives_edits_above_the_viewport_new_posts_and_search() {
    let mut s = Screen::new(1, 550);
    let visible = s.jump(224);
    let id = *visible.first_key_value().unwrap().0;
    let edit =
        json!({"channelCode":"test","messageId":id-1,"content":"\nExpanded message".repeat(19)});
    s.app.packet("message-edited", &edit);
    anchored(&visible, &s.frame(0.));
    anchored(&visible, &s.frame(0.));
    s.app.packet(
        "new-message",
        &json!({"channelCode":"test","message":row(551)}),
    );
    anchored(&visible, &s.frame(0.));
    s.app.filter = "Row-42 ".into();
    let filter = s.frame(0.);
    assert!(filter.contains_key(&42), "{filter:?}");
    s.app.filter.clear();
    anchored(&visible, &s.frame(0.));
    s.app.packet(
        "message-deleted",
        &json!({"channelCode":"test","messageId":id-1}),
    );
    anchored(&visible, &s.frame(0.));
    s.size = eg::vec2(520., 480.);
    anchored(&visible, &s.frame(0.));
}
