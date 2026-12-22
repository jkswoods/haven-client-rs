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
                phase: eg::TouchPhase::Move,
                unit: eg::MouseWheelUnit::Point,
                delta: eg::vec2(0., scroll),
                modifiers: eg::Modifiers::NONE,
            });
        }
        let output = self.ctx.run_ui(input, |root| {
            self.app.message_area(root, Palette::default(), self.layout)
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
fn changing_a_count_leaves_the_next_reaction_under_the_pointer() {
    let screen = Screen::new(1, 1);
    let buttons = |count: usize| {
        let mut reactions = vec![json!({"user_id":1, "emoji":"❤️"}); count];
        reactions.push(json!({"user_id":1, "emoji":"🔥"}));
        let message = json!({"id":1, "reactions":reactions});
        let frame = screen.ctx.run_ui(Default::default(), |ui| {
            screen.app.reactions(ui, Palette::default(), &message);
        });
        frame
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                eg::Shape::Rect(r) if r.rect.height() == 27. && r.rect.width() > 30. => {
                    Some(r.rect)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let before = buttons(1);
    assert_eq!(before.len(), 2);
    for n in [2, 8, 9, 10, 11, 99] {
        assert_eq!(buttons(n), before);
    }
}

#[test]
fn animated_reaction_keeps_the_visible_feed_anchored() {
    let mut screen = Screen::new(1, 70);
    let n = 65;
    screen.app.messages[n - 1]["reactions"] = json!([{"user_id":1,"emoji":"🔥"}]);
    screen.app.feed.changed();
    screen.frame(0.);
    let before = screen.frame(0.);
    assert!(before.contains_key(&(n as i64)));
    let row = screen.app.messages[n - 1].clone();
    screen
        .app
        .action(&screen.ctx, row, Action::React("🔥".into()));
    screen.app.packet(
        "reactions-updated",
        &json!({"channelCode":"test","messageId":n,"reactions":[
        {"user_id":1,"emoji":"🔥"},{"user_id":2,"emoji":"🔥"}]}),
    );
    assert_eq!(
        screen.app.messages[n - 1]["reactions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    for _ in 0..5 {
        let current = screen.frame(0.);
        for (id, y) in &before {
            assert!(
                current.get(id).is_some_and(|next| (next - y).abs() < 0.5),
                "row {id} moved"
            );
        }
    }
}

#[test]
fn live_votes_and_reactions_remeasure_only_the_working_set() {
    let mut screen = Screen::new(1, 1500);
    let before = screen.jump(703);
    let n = 703;
    assert!(before.contains_key(&n));
    let idx = n as usize - 1;
    let height = screen.app.feed.live.rows[idx].height;
    let message = screen.app.messages[idx].clone();
    screen.app.nav.pins = Some(vec![message.clone()]);
    screen.app.nav.lookup = Some(vec![message]);
    for reactions in [json!([{"user_id":2,"emoji":"🔥"}]), json!([])] {
        screen.app.packet(
            "reactions-updated",
            &json!({
                "channelCode":"test", "messageId":n, "reactions":reactions
            }),
        );
        assert!(!screen.app.feed.live.dirty);
        assert_eq!(screen.app.messages[idx]["reactions"], reactions);
        assert_eq!(
            screen.app.nav.pins.as_ref().unwrap()[0]["reactions"],
            reactions
        );
        assert_eq!(
            screen.app.nav.lookup.as_ref().unwrap()[0]["reactions"],
            reactions
        );
        anchored(&before, &screen.frame(0.));
        anchored(&before, &screen.frame(0.));
        assert_eq!(
            screen.app.feed.live.rows[idx].height > height,
            reactions[0].is_object()
        );
    }
    screen.app.messages[idx]["poll"] = json!({"votes":{}});
    screen.app.packet(
        "poll-updated",
        &json!({
            "channelCode":"test", "messageId":n, "votes":{"0":[2]}, "totalVotes":1
        }),
    );
    assert_eq!(screen.app.messages[idx]["poll"]["totalVotes"], 1);
    assert!(!screen.app.feed.live.dirty);
    screen.app.packet(
        "message-pinned",
        &json!({"channelCode":"test", "messageId":n}),
    );
    assert!(screen.app.feed.live.dirty);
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

#[test]
fn switching_channels_restores_older_reading_position_and_drafts() {
    let mut s = Screen::new(1, 320);
    let before = s.jump(90);
    let first = *before.first_key_value().unwrap().0;
    let channel = s.app.active.clone();
    s.app.draft = "finish this later".into();
    s.app.select(json!({"code":"other","name":"Other"}));
    s.app.packet(
        "message-history",
        &json!({"channelCode":"other","messages":[row(1)]}),
    );
    assert!(s.frame(0.).contains_key(&1));
    s.app.select(channel);
    assert_eq!(s.app.draft, "finish this later");
    s.app.packet(
        "message-history",
        &json!({"channelCode":"test","messages":(241..=320).map(row).collect::<Vec<_>>()}),
    );
    assert!(s.app.nav.current_slice && s.app.nav.loading);
    let center = s.app.nav.restore.unwrap().message;
    assert_eq!(center, first);
    s.app.packet("message-history",&json!({"channelCode":"test","around":center,"messages":(center-40..=center+40).map(row).collect::<Vec<_>>()}));
    assert!(!s.app.nav.loading && s.app.nav.restore.is_none());
    anchored(&before, &s.frame(0.));
    anchored(&before, &s.frame(0.));
}

#[test]
fn unread_boundary_uses_server_id_and_waits_for_the_bottom_before_marking_read() {
    let mut s = Screen::new(1, 2);
    let (tx, mut rx) = crate::protocol::commands();
    s.app.tx = Some(tx);
    s.app
        .select(json!({"code":"work","name":"Work","unreadCount":50}));
    s.app.channels = vec![
        s.app.active.clone(),
        json!({"code":"other","unreadCount":2}),
    ];
    assert_eq!(s.app.unread_total(), 52);
    s.app.packet("message-history",&json!({"channelCode":"work","lastReadMessageId":34,"messages":(1..=80).map(row).collect::<Vec<_>>()}));
    assert_eq!(s.app.nav.unread_start, Some(35));
    assert!(s.frame(0.).contains_key(&35));
    assert!(!crate::protocol::drain(&mut rx).any(|(event, _)| event == "mark-read"));
    s.app.packet(
        "new-message",
        &json!({"channelCode":"work","message":row(81)}),
    );
    assert_eq!(s.app.nav.waiting, 1);
    assert_eq!(s.app.unread_total(), 53);
    assert!(s.frame(0.).contains_key(&35));
    s.app.nav.scroll_latest = true;
    assert!(s.frame(0.).contains_key(&81));
    assert_eq!(s.app.nav.waiting, 0);
    assert_eq!(s.app.unread_total(), 2);
    s.app.packet(
        "new-message",
        &json!({"channelCode":"other","message":row(82)}),
    );
    assert_eq!(s.app.unread_total(), 3);
    assert_eq!(
        crate::protocol::drain(&mut rx)
            .filter(|(a, b)| *a == "mark-read" && b["messageId"] == 81)
            .count(),
        1
    );
}

#[test]
fn long_unread_runs_page_forward_and_merge_back_into_live_updates() {
    let mut s = Screen::new(1, 2);
    s.app
        .select(json!({"code":"work","name":"Work","unreadCount":164}));
    let page = |a, b| json!({"channelCode":"work","lastReadMessageId":120,"messages":(a..=b).map(row).collect::<Vec<_>>()});
    s.app.packet("message-history", &page(205, 284));
    assert_eq!(s.app.nav.anchor, Some(120));
    let mut around = page(80, 160);
    around["around"] = json!(120);
    s.app.packet("message-history", &around);
    assert_eq!(s.app.nav.unread_start, Some(121));
    assert!(s.frame(0.).contains_key(&121));
    let before = s.jump(144);
    s.app.newer();
    assert_eq!(s.app.nav.after, Some(160));
    s.app.packet("message-history", &page(161, 240));
    assert!(s.app.nav.current_slice);
    anchored(&before, &s.frame(0.));
    s.app.newer();
    assert_eq!(s.app.nav.after, Some(240));
    s.app.packet("message-history", &page(241, 284));
    assert!(!s.app.nav.current_slice);
    anchored(&before, &s.frame(0.));
    s.app.packet(
        "new-message",
        &json!({"channelCode":"work","message":row(285)}),
    );
    assert_eq!(s.app.messages.last().unwrap()["id"], 285);
    anchored(&before, &s.frame(0.));
}
