//! An in-app mini player. Keep position relative to the free space, so
//! the same corner survives sidebar, composer and window size changes.
use super::*;
use crate::motion;

pub(in crate::voice::screen) struct Placement {
    pub(super) chat: Option<eg::Rect>,
    anchor: eg::Vec2,
    width: Option<f32>,
    travel: eg::Vec2,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            chat: None,
            anchor: eg::vec2(1., 0.),
            width: None,
            travel: eg::Vec2::ZERO,
        }
    }
}

const CONTROLS: f32 = 36.;
const PADDING: f32 = 10.;

impl Placement {
    fn layout(&mut self, screen: eg::Rect, folded: bool, aspect: f32) -> eg::Rect {
        let mut area = screen.shrink(12.);
        area.min.y += 38.;
        area.max.y -= 76.;
        if let Some(chat) = self.chat.filter(|r| r.is_positive()) {
            area.min.y = chat.top() + 10.;
            area.max.y = chat.bottom() - 10.;
        }
        // If the composer occupies most of a very short window, keep the
        // controls reachable at the top, without growing the window.
        area.min.y = area.min.y.min(screen.bottom() - CONTROLS - PADDING - 12.);
        area.max.y = area.max.y.max(area.min.y + CONTROLS + PADDING);
        let suggested = (area.width() * 0.34).clamp(262., 398.);
        let width = self
            .width
            .unwrap_or(suggested)
            .clamp(248., 540.)
            .min(area.width().max(1.));
        let video = if folded {
            0.
        } else {
            ((width - PADDING) / aspect.clamp(1., 3.))
                .min(area.height() - CONTROLS - PADDING)
                .max(0.)
        };
        let size = eg::vec2(width, video + CONTROLS + PADDING);
        self.travel = (area.size() - size).max(eg::Vec2::ZERO);
        eg::Rect::from_min_size(area.min + self.travel * self.anchor, size)
    }

    fn translate(&mut self, delta: eg::Vec2) {
        for i in 0..2 {
            if self.travel[i] > 0. {
                self.anchor[i] = (self.anchor[i] + delta[i] / self.travel[i]).clamp(0., 1.);
            }
        }
    }

    pub(super) fn move_from(&mut self, hit: &eg::Response) {
        if hit.dragged() {
            hit.ctx.set_cursor_icon(eg::CursorIcon::Grabbing);
            self.translate(hit.drag_delta());
            hit.ctx.request_repaint();
        } else if hit.has_focus() {
            let step = hit.ctx.input_mut(|i| {
                let mut axis = |a, b| {
                    f32::from(i.consume_key(eg::Modifiers::NONE, b) as u8)
                        - f32::from(i.consume_key(eg::Modifiers::NONE, a) as u8)
                };
                eg::vec2(
                    axis(eg::Key::ArrowLeft, eg::Key::ArrowRight),
                    axis(eg::Key::ArrowUp, eg::Key::ArrowDown),
                )
            });
            if step != eg::Vec2::ZERO {
                self.translate(step * 16.);
                hit.ctx.request_repaint();
            }
        }
    }

    fn resize(&mut self, ui: &mut eg::Ui, rect: eg::Rect, width: f32) {
        // Grow towards the roomier edge. The top-right corner is the usual
        // starting position so a leftward drag should make it larger.
        let right = self.anchor.x < 0.5;
        let corner = if right {
            rect.right_bottom()
        } else {
            rect.left_bottom()
        };
        let sign = if right { 1. } else { -1. };
        let grip =
            eg::Rect::from_center_size(corner - eg::vec2(11. * sign, 11.), eg::Vec2::splat(22.));
        let r = ui.interact(grip, ui.id().with("size"), eg::Sense::click_and_drag());
        if r.dragged() {
            self.width = Some((width + r.drag_delta().x * sign).clamp(248., 540.));
            ui.ctx().request_repaint();
        }
        if r.double_clicked() {
            self.width = None;
        }
        let active = r.dragged() || r.hovered() || r.has_focus();
        let alpha = motion::toggle(ui.ctx(), r.id.with("handle"), active, motion::HOVER);
        let color = eg::Color32::from_white_alpha((91. + 164. * alpha) as u8);
        for d in [8., 13.] {
            ui.painter().line_segment(
                [
                    corner - eg::vec2(d * sign, 3.),
                    corner - eg::vec2(3. * sign, d),
                ],
                eg::Stroke::new(1.6_f32, color),
            );
        }
        r.on_hover_cursor(if right {
            eg::CursorIcon::ResizeNwSe
        } else {
            eg::CursorIcon::ResizeNeSw
        })
        .on_hover_text("Drag to resize · Double-click to reset");
    }
}

impl Screens {
    pub(crate) fn position_player(&mut self, chat: eg::Rect) {
        self.picture.chat = Some(chat);
    }

    pub(super) fn picture_in_picture(&mut self, ctx: &eg::Context, p: Palette) {
        let Some(feed) = self.selected else { return };
        let aspect = self
            .sink
            .rendered(feed)
            .and_then(|v| v.frame)
            .map(|image| image.width() as f32 / image.height().max(1) as f32)
            .unwrap_or(16. / 9.);
        let rect = self.picture.layout(ctx.content_rect(), self.folded, aspect);
        let area = eg::Area::new(eg::Id::new("stream-picture-in-picture"))
            .order(eg::Order::Middle)
            .fixed_pos(rect.min)
            .default_size(rect.size())
            .constrain(false)
            .movable(false)
            .fade_in(false);
        area.show(ctx, |ui| {
            let frame = eg::Frame::new()
                .fill(p.nav)
                .inner_margin(4)
                .corner_radius(12)
                .stroke(eg::Stroke::new(1_f32, p.line))
                .shadow(eg::epaint::Shadow {
                    offset: [0, 5],
                    blur: 19,
                    spread: 1,
                    color: eg::Color32::from_black_alpha(90),
                });
            frame.show(ui, |ui| {
                let size = rect.size() - eg::Vec2::splat(PADDING);
                ui.set_width(size.x);
                ui.spacing_mut().item_spacing = eg::vec2(1., 0.);
                if !self.folded && size.y > CONTROLS + 1. {
                    let (video, _) = ui.allocate_exact_size(
                        eg::vec2(size.x, size.y - CONTROLS),
                        eg::Sense::hover(),
                    );
                    ui.push_id(feed, |ui| self.tile(ui, p, feed, video, false));
                    if video.height() > 60. {
                        self.picture.resize(ui, video, rect.width());
                    }
                }
                let (bar, _) =
                    ui.allocate_exact_size(eg::vec2(size.x, CONTROLS), eg::Sense::hover());
                let mut controls = dialog_region(ui, bar);
                self.picture_controls(&mut controls, p, feed);
            });
        });
    }

    fn picture_controls(&mut self, ui: &mut eg::Ui, p: Palette, feed: Feed) {
        let width = ui.available_width();
        let sound = self.offers_sound(feed);
        let mut close = false;
        let mut destination = None;
        let mut toggle = None;
        let choose = self.remote.len()
            + self
                .cameras
                .values()
                .filter(|r| !r.stream.is_empty())
                .count()
            > 1;
        ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
            let tool = |ui: &mut eg::Ui, icon, label| {
                w::tool_at(ui, p, icon, label, false, 29., 16., p.secondary).clicked()
            };
            close = tool(
                ui,
                i::X,
                if self.tiles.len() > 1 {
                    "Stop watching all videos"
                } else {
                    "Stop watching"
                },
            );
            if tool(ui, i::MAXIMIZE_2, "Expand video") {
                destination = Some(Stage::Expanded);
            }
            if tool(ui, i::PANEL_RIGHT, "Dock above chat") {
                destination = Some(Stage::Chat);
            }
            if sound {
                self.sound_control(ui, p, feed);
            }
            if tool(
                ui,
                if self.folded {
                    i::CHEVRON_DOWN
                } else {
                    i::CHEVRON_UP
                },
                if self.folded {
                    "Show video"
                } else if sound {
                    "Hide video and keep listening"
                } else {
                    "Hide video"
                },
            ) {
                self.fold(!self.folded);
            }
            let title = if width >= 288. {
                self.title(feed)
            } else {
                self.info(feed).map_or("Video".into(), |v| v.name.clone())
            };
            let grip = ui.available_rect_before_wrap();
            let r = ui.interact(grip, ui.id().with("move"), eg::Sense::click_and_drag());
            self.picture.move_from(&r);
            if r.has_focus() {
                ui.painter().rect_stroke(
                    grip,
                    7,
                    eg::Stroke::new(1_f32, p.accent),
                    eg::StrokeKind::Inside,
                );
            }
            let label_end = if choose {
                r.widget_info(|| {
                    eg::WidgetInfo::labeled(
                        eg::WidgetType::ComboBox,
                        true,
                        "Choose screens and cameras",
                    )
                });
                eg::Popup::menu(&r)
                    .id(r.id.with(feed))
                    .frame(w::panel(p).inner_margin(10))
                    .show(|ui| toggle = self.video_list(ui, p, &self.feeds()));
                let measure = ui.painter().layout_no_wrap(
                    title.clone(),
                    eg::FontId::proportional(13.),
                    p.text,
                );
                let left = (measure.size().x + 34.).min(grip.width() - 10.);
                w::icon(
                    ui.painter(),
                    grip.left_center() + eg::vec2(left, 0.),
                    i::CHEVRON_DOWN,
                    13.,
                    p.secondary,
                );
                grip.max - eg::vec2(18., 0.)
            } else {
                r.widget_info(|| {
                    eg::WidgetInfo::labeled(eg::WidgetType::Button, true, "Move picture-in-picture")
                });
                if r.double_clicked() {
                    destination = Some(Stage::Expanded);
                }
                grip.max
            };
            let center = grip.left_center() + eg::vec2(12., 0.);
            let hover = motion::toggle(
                ui.ctx(),
                r.id.with("grip"),
                r.hovered() || r.dragged() || r.has_focus(),
                motion::HOVER,
            );
            if hover > 0.5 {
                w::icon(ui.painter(), center, i::GRIP_VERTICAL, 15., p.accent);
            } else {
                ui.painter()
                    .circle_filled(center, 7., p.danger.gamma_multiply(0.16));
                ui.painter().circle_filled(center, 3.5, p.danger);
            }
            let mut label = dialog_region(
                ui,
                eg::Rect::from_min_max(grip.min + eg::vec2(21., 0.), label_end),
            );
            label.with_layout(eg::Layout::left_to_right(eg::Align::Center), |ui| {
                ui.add(
                    eg::Label::new(bold(&title, 13.))
                        .truncate()
                        .sense(eg::Sense::hover()),
                );
            });
            let (cursor, hint) = if choose {
                (
                    eg::CursorIcon::PointingHand,
                    "Choose videos · Drag or use arrow keys to move",
                )
            } else {
                (eg::CursorIcon::Grab, "Drag or use arrow keys to move")
            };
            r.on_hover_cursor(cursor)
                .on_hover_text(format!("{title} · {hint}"));
        });
        if close {
            self.unwatch();
        } else if let Some(feed) = toggle {
            self.toggle(feed, ui.ctx());
        } else if let Some(stage) = destination {
            self.spotlight = stage == Stage::Expanded && self.tiles.len() > 1;
            self.present(stage);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{protocol::drain, voice::screen::tests::viewer, widgets::dialog::harness::Dialog};
    use serde_json::json;

    fn draw(s: &mut Screens, ctx: &eg::Context, p: Palette) {
        if s.stage == Stage::Picture {
            s.picture_in_picture(ctx, p);
        } else {
            eg::Area::new("video-header".into())
                .fixed_pos(eg::Pos2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(ctx.content_rect().width() - 10.);
                    s.watch_header(ui, p, s.stage);
                });
        }
    }
    #[test]
    fn corner_and_user_size_stay_visible_above_a_growing_message_box() {
        for size in [eg::vec2(520., 480.), eg::vec2(1220., 760.)] {
            let mut pos = Placement::default();
            let screen = eg::Rect::from_min_size(eg::Pos2::ZERO, size);
            for aspect in [0.5, 16. / 9., 2.6] {
                pos.width = Some(526.);
                for height in [84., 185., 278.] {
                    let mut chat = screen;
                    chat.min.y += 79.;
                    chat.max.y -= height;
                    pos.chat = Some(chat);
                    for folded in [false, true] {
                        for movement in [-1., 1.] {
                            pos.translate(eg::Vec2::splat(4000. * movement));
                            let r = pos.layout(screen, folded, aspect);
                            assert!(chat.contains_rect(r));
                            assert!(r.height() >= CONTROLS && r.width() >= 240.);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn watch_moves_to_a_draggable_player_then_docks_and_minimises_without_rejoining() {
        for size in [eg::vec2(520., 480.), eg::vec2(1250., 790.)] {
            let (mut s, mut rx) = viewer();
            s.receive(
                "screen-share-started",
                &json!({"userId":2,"username":"Maya","streamId":"game","hasAudio":true}),
            );
            let mut d = Dialog::new(s, size, draw);
            d.click("Watch");
            assert_eq!(d.item.stage, Stage::Picture);
            assert_eq!(drain(&mut rx).filter(|c| c.0 == "stream-watch").count(), 1);
            assert!(d.visible(&i::PANEL_RIGHT.to_string()));
            let screen = eg::Rect::from_min_size(eg::Pos2::ZERO, size);
            let rect = d.item.picture.layout(screen, false, 16. / 9.);
            let from = rect.center();
            d.drag(from, from + eg::vec2(-100., 69.));
            let after = d.item.picture.layout(screen, false, 16. / 9.);
            assert!(after.left() < rect.left() - 40. && after.top() > rect.top() + 20.);
            d.click(&i::VOLUME_2.to_string());
            d.click("Mute stream");
            d.key(eg::Key::Escape, eg::Modifiers::NONE);
            assert!(!d.item.audio.screen_audio(2, "game", &[]));
            d.click(&i::MAXIMIZE_2.to_string());
            assert_eq!(d.item.stage, Stage::Expanded);
            d.click(&i::MINIMIZE_2.to_string());
            assert_eq!(d.item.stage, Stage::Picture);
            assert_eq!(d.item.picture.layout(screen, false, 16. / 9.), after);
            d.click(&i::PANEL_RIGHT.to_string());
            assert_eq!(d.item.stage, Stage::Chat);
            d.click(&i::MINIMIZE_2.to_string());
            assert_eq!(d.item.stage, Stage::Picture);
            assert!(d.visible(&i::VOLUME_X.to_string()));
            assert!(rx.try_recv().is_err());
            d.click(&i::CHEVRON_UP.to_string());
            assert!(d.item.folded && d.item.tiles[&Feed::Screen(2)].hidden);
            d.click(&i::CHEVRON_DOWN.to_string());
            assert!(!d.item.folded && !d.item.tiles[&Feed::Screen(2)].hidden);
            assert_eq!(rx.try_recv().unwrap().0, "request-video-keyframe");
            d.click(&i::X.to_string());
            assert_eq!(d.item.stage, Stage::Chat);
            assert!(d.item.watching().is_none());
            assert_eq!(rx.try_recv().unwrap().0, "stream-unwatch");
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn retry_inside_a_small_player_never_joins_a_second_time() {
        let (mut s, mut rx) = viewer();
        s.receive(
            "screen-share-started",
            &json!({"userId":2,"username":"Maya","streamId":"game"}),
        );
        let mut d = Dialog::new(s, eg::vec2(520., 480.), draw);
        d.click("Watch");
        assert!(d.visible("Connecting…"));
        assert_eq!(drain(&mut rx).filter(|c| c.0 == "stream-watch").count(), 1);
        d.item.tiles.get_mut(&Feed::Screen(2)).unwrap().step = 1;
        d.click("Retry video");
        assert!(d.visible("Connecting…"));
        assert_eq!(d.item.stage, Stage::Picture);
        let actions: Vec<_> = drain(&mut rx).map(|c| c.0).collect();
        assert!(actions.contains(&"request-screen-renegotiate"));
        assert!(!actions.contains(&"stream-watch"));
    }
    #[test]
    fn resize_and_choose_another_video_from_the_player_without_losing_the_first() {
        for size in [eg::vec2(520., 480.), eg::vec2(1250., 790.)] {
            let (mut s, mut rx) = viewer();
            s.receive(
                "screen-share-started",
                &json!({"userId":2,"username":"Maya","streamId":"first","hasAudio":true}),
            );
            let mut d = Dialog::new(s, size, draw);
            d.click("Watch");
            let screen = eg::Rect::from_min_size(eg::Pos2::ZERO, size);
            let before = d.item.picture.layout(screen, false, 16. / 9.);
            assert!(d.visible(&i::PANEL_RIGHT.to_string()));
            let corner = before.left_bottom() + eg::vec2(16., -52.);
            d.drag(corner, corner - eg::vec2(56., 0.));
            let after = d.item.picture.layout(screen, false, 16. / 9.);
            assert!(after.width() > before.width() + 30.);
            assert_eq!(after.right(), before.right());
            d.item.receive(
                "screen-share-started",
                &json!({"userId":3,"username":"Kai","streamId":"second","hasAudio":true}),
            );
            let _ = drain(&mut rx).count();
            d.click("Maya’s screen");
            assert!(rx.try_recv().is_err());
            d.click("Kai’s screen");
            assert_eq!(d.item.stage, Stage::Chat);
            assert_eq!(d.item.tiles.len(), 2);
            assert!(d.item.audio.screen_audio(3, "second", &[]));
            let watches: Vec<_> = drain(&mut rx)
                .filter(|e| e.0 == "stream-watch")
                .map(|e| e.1["sharerId"].clone())
                .collect();
            assert_eq!(watches, vec![json!(3)]);
            d.click(&i::MINIMIZE_2.to_string());
            assert!(d.item.tiles[&Feed::Screen(2)].hidden);
            assert!(!d.item.tiles[&Feed::Screen(3)].hidden);
            d.click(&i::PANEL_RIGHT.to_string());
            assert!(!d.item.tiles[&Feed::Screen(2)].hidden);
            assert_eq!(rx.try_recv().unwrap().0, "request-video-keyframe");
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn choosing_between_shares_never_subscribes_to_the_first_caller_implicitly() {
        let (mut s, mut rx) = viewer();
        for (id, who) in [(2, "Maya"), (3, "Kai")] {
            s.receive("screen-share-started",&json!({"userId":id,"streamId":format!("feed-{id}"),"username":who,"hasAudio":id==3}));
        }
        let mut d = Dialog::new(s, eg::vec2(520., 480.), draw);
        d.click("Watch…");
        assert!(rx.try_recv().is_err() && d.item.tiles.is_empty());
        d.click("Kai’s screen");
        assert_eq!(d.item.watching(), Some(3));
        assert!(d.item.audio.screen_audio(3, "feed-3", &[]));
        let watched: Vec<_> = drain(&mut rx)
            .filter(|c| c.0 == "stream-watch")
            .map(|c| c.1["sharerId"].clone())
            .collect();
        assert_eq!(watched, vec![json!(3)]);
        d.item.poll(&eg::Context::default(), false);
        assert_eq!(d.item.stage, Stage::Chat);
        assert!(d.item.selected.is_none());
        assert_eq!(rx.try_recv().unwrap().0, "stream-unwatch");
    }
}
