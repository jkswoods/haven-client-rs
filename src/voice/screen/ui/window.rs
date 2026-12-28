//! One video grid in exactly one native surface. Changing the layout
//! or the window never opens another stream or another decoder.
use super::{eg, Feed, Palette, Screens, Stage};

pub(super) fn maximise(ctx: &eg::Context) {
    if ctx.viewport_id() != eg::ViewportId::ROOT {
        let maximised = ctx.input(|i| i.viewport().maximized == Some(true));
        ctx.send_viewport_cmd(eg::ViewportCommand::Maximized(!maximised));
    }
}

const GAP: f32 = 5.;
pub(super) const CAPTION: f32 = 23.;

pub(super) fn picture_rect(mut rect: eg::Rect, many: bool) -> eg::Rect {
    if many {
        rect.min.y += CAPTION.min((rect.height() - 6.).max(0.));
    }
    rect.shrink(2.)
}

fn grid(area: eg::Rect, feeds: &[Feed], columns: usize) -> Vec<(Feed, eg::Rect)> {
    let rows = feeds.len().div_ceil(columns).max(1);
    let step = (area.size() + eg::Vec2::splat(GAP)) / eg::vec2(columns as f32, rows as f32);
    feeds
        .iter()
        .enumerate()
        .map(|(idx, &feed)| {
            let offset = eg::vec2((idx % columns) as f32, (idx / columns) as f32) * step;
            (
                feed,
                eg::Rect::from_min_size(area.min + offset, step - eg::Vec2::splat(GAP)),
            )
        })
        .collect()
}
pub(super) fn tiles(
    area: eg::Rect,
    mut feeds: Vec<Feed>,
    focus: Option<Feed>,
    aspect: f32,
) -> Vec<(Feed, eg::Rect)> {
    if let Some(main) = focus.filter(|f| {
        feeds.len() > 1 && feeds.contains(f) && area.width() >= 224. && area.height() >= 128.
    }) {
        feeds.retain(|&f| f != main);
        let mut primary = area;
        let mut rail = area;
        let columns = if area.width() >= 244. && area.width() >= (area.height() - CAPTION) * aspect
        {
            rail.min.x = area.max.x - area.width() * 0.24;
            primary.max.x = rail.min.x - GAP;
            1
        } else {
            rail.min.y = area.max.y - (area.height() * 0.25).max(46.);
            primary.max.y = rail.min.y - GAP;
            feeds.len()
        };
        let mut out = vec![(main, primary)];
        out.extend(grid(rail, &feeds, columns));
        return out;
    }
    // Compare the part of each cell that can show the actual picture. A
    // stacked pair uses much more of a portrait window, and a short strip
    // above chat often has room to put every video in one row.
    let n = feeds.len();
    let fit = |cols: usize| {
        let rows = n.div_ceil(cols).max(1);
        let width = (area.width() + GAP) / cols as f32 - GAP;
        let height = (area.height() + GAP) / rows as f32 - GAP;
        if width < 56. || height < 40. {
            return 0.;
        }
        width.min((height - CAPTION) * aspect)
    };
    let columns = (1..=n)
        .rev()
        .filter(|&v| fit(v) > 0.)
        .max_by(|&a, &b| fit(a).total_cmp(&fit(b)))
        .unwrap_or(n.max(1));
    grid(area, &feeds, columns)
}
impl Screens {
    pub(super) fn detached(&mut self, ctx: &eg::Context, p: Palette) {
        let id = eg::ViewportId::from_hash_of("haven-video-viewer");
        let window = eg::ViewportBuilder::default()
            .with_title("Haven · Call video")
            .with_inner_size([840., 500.])
            .with_min_inner_size([348., 228.])
            .with_resizable(true)
            .with_decorations(false)
            .with_window_level(if self.pinned {
                eg::WindowLevel::AlwaysOnTop
            } else {
                eg::WindowLevel::Normal
            });
        let mut close = false;
        ctx.show_viewport_immediate(id, window, |root, class| {
            if class != eg::ViewportClass::Immediate {
                self.present(Stage::Expanded);
                return;
            }
            crate::desktop::resize(root.ctx());
            if root.input(|i| i.viewport().close_requested()) {
                close = true;
                return;
            }
            if root.input(|i| i.viewport().minimized == Some(true))
                || (!eg::Popup::is_any_open(root.ctx())
                    && root.input_mut(|i| i.consume_key(eg::Modifiers::NONE, eg::Key::Escape)))
            {
                self.present(Stage::Picture);
                return;
            }
            eg::CentralPanel::default()
                .frame(eg::Frame::new().fill(p.rail).inner_margin(8))
                .show_inside(root, |ui| {
                    self.viewport_contents(ui, p);
                });
        });
        if close {
            self.unwatch();
        }
        if self.stage != Stage::Window {
            ctx.request_repaint();
        }
    }
    pub(crate) fn viewport_contents(&mut self, ui: &mut eg::Ui, p: Palette) {
        let drag = eg::Rect::from_min_size(ui.cursor().min, eg::vec2(ui.available_width(), 34.));
        let region = ui.interact(
            drag,
            ui.id().with("move-viewer"),
            eg::Sense::click_and_drag(),
        );
        if region.double_clicked() {
            maximise(ui.ctx());
        }
        if region.drag_started() {
            ui.ctx().send_viewport_cmd(eg::ViewportCommand::StartDrag);
        }
        self.watch_header(ui, p, Stage::Window);
        if self.watching().is_some() && self.stage == Stage::Window {
            self.surface(ui, p, ui.available_height());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{icons as i, voice::Wire, widgets::dialog::harness::Dialog};
    use serde_json::json;

    #[test]
    fn grid_uses_the_available_shape_and_keeps_captions_off_the_picture() {
        let feeds = (1..=4).map(Feed::Screen).collect::<Vec<_>>();
        let area = |w, h| eg::Rect::from_min_size(eg::Pos2::ZERO, eg::vec2(w, h));
        let pair = tiles(area(480., 412.), feeds[..2].to_vec(), None, 16. / 9.);
        assert!(pair[0].1.bottom() < pair[1].1.top());
        let band = tiles(area(920., 122.), feeds.clone(), None, 16. / 9.);
        assert!(band.iter().all(|(_, tile)| tile.height() >= 120.));
        let wide = tiles(area(1000., 620.), feeds.clone(), Some(feeds[0]), 2.6);
        assert_eq!(wide[0].1.width(), 1000.);
        let camera = tiles(area(1000., 620.), feeds.clone(), Some(feeds[0]), 4. / 3.);
        assert_eq!(camera[0].1.height(), 620.);
        for (_, rect) in wide.into_iter().chain(camera) {
            let image = picture_rect(rect, true);
            assert!(image.top() >= rect.top() + CAPTION && rect.contains_rect(image));
        }
    }

    #[test]
    fn layouts_keep_the_game_legible_and_the_other_feeds_separate() {
        for (width, height) in [(211., 105.), (318., 200.), (480., 500.), (1360., 720.)] {
            let area = eg::Rect::from_min_size(eg::pos2(31., 55.), eg::vec2(width, height));
            for n in 1..=4 {
                let inputs: Vec<_> = (0..n).map(Feed::Screen).collect();
                for focus in [None, Some(inputs[0])] {
                    let grid = tiles(area, inputs.clone(), focus, 16. / 9.);
                    assert_eq!(grid.len(), n as usize);
                    for (idx, (feed, rect)) in grid.iter().enumerate() {
                        assert!(area.expand(0.01).contains_rect(*rect));
                        assert!(rect.width() > 55. && rect.height() > 36.);
                        for (other, tile) in grid.iter().skip(idx + 1) {
                            assert_ne!(feed, other);
                            assert!(!rect.intersects(*tile));
                            if focus == Some(*feed) && width >= 224. {
                                assert!(rect.area() > tile.area() * 2.)
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn maximise_and_restore_target_only_the_detached_player() {
        let ctx = eg::Context::default();
        ctx.set_embed_viewports(false);
        let player = eg::ViewportId::from_hash_of("haven-video-viewer");
        for maximised in [false, true] {
            eg::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
                let mut input = eg::RawInput {
                    viewport_id: viewport.ids.this,
                    ..Default::default()
                };
                input
                    .viewports
                    .entry(viewport.ids.this)
                    .or_default()
                    .maximized = Some(maximised);
                let _ = ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
            });
            let out = ctx.run_ui(eg::RawInput::default(), |ui| {
                maximise(ui.ctx());
                ui.ctx().show_viewport_immediate(
                    player,
                    eg::ViewportBuilder::default(),
                    |child, _| maximise(child.ctx()),
                );
            });
            assert!(out.viewport_output[&player].commands.iter().any(
                |cmd| matches!(cmd,eg::ViewportCommand::Maximized(value) if *value != maximised)
            ));
            assert!(!out.viewport_output[&eg::ViewportId::ROOT]
                .commands
                .iter()
                .any(|cmd| matches!(cmd, eg::ViewportCommand::Maximized(_))));
        }
    }

    #[test]
    fn pin_focus_dock_and_close_never_join_a_second_time() {
        for size in [
            eg::vec2(348., 228.),
            eg::vec2(520., 480.),
            eg::vec2(1110., 716.),
        ] {
            let (tx, mut rx) = crate::protocol::commands();
            let (mut screen, _) = Screens::new(
                Wire {
                    local_id: 1,
                    code: "deadcafe".into(),
                    tx,
                },
                true,
                Default::default(),
            );
            let ctx = eg::Context::default();
            for id in [2, 3] {
                screen.receive(
                    "screen-share-started",
                    &json!({"userId":id,"streamId":format!("screen-{id}"),"username":"Maya"}),
                );
                screen.toggle_screen(id, &ctx);
            }
            let count = crate::protocol::drain(&mut rx)
                .filter(|c| c.0 == "stream-watch")
                .count();
            assert_eq!(count, 2);
            let mut panel = Dialog::new(screen, size, |screen, ctx, p| {
                eg::Area::new("watch".into())
                    .fixed_pos(eg::Pos2::ZERO)
                    .show(ctx, |ui| {
                        ui.set_min_size(ctx.content_rect().size());
                        ui.set_max_width(ctx.content_rect().width());
                        if screen.stage == Stage::Window {
                            screen.viewport_contents(ui, p)
                        } else {
                            screen.watch_header(ui, p, Stage::Chat);
                            screen.surface(ui, p, 158.);
                        }
                    });
            });
            assert!(panel.item.audio.screen_audio(3, "screen-3", &[]));
            panel.click(&i::VOLUME_2.to_string());
            panel.click("Mute stream");
            assert!(!panel.item.audio.screen_audio(3, "screen-3", &[]));
            panel.key(eg::Key::Escape, eg::Modifiers::NONE);
            panel.item.focus(Feed::Screen(2));
            assert!(panel.item.audio.screen_audio(2, "screen-2", &[]));
            panel.item.focus(Feed::Screen(3));
            assert!(!panel.item.audio.screen_audio(3, "screen-3", &[]));
            panel.click(&i::VOLUME_X.to_string());
            panel.click("Unmute stream");
            assert!(panel.item.audio.screen_audio(3, "screen-3", &[]));
            panel.key(eg::Key::Escape, eg::Modifiers::NONE);
            panel.click(&i::EXTERNAL_LINK.to_string());
            assert_eq!(panel.item.stage, Stage::Window);
            panel.click(&i::PIN.to_string());
            assert!(panel.item.pinned);
            panel.click(&i::PANELS_TOP_LEFT.to_string());
            assert!(panel.item.spotlight);
            panel.click(&i::MINIMIZE_2.to_string());
            assert_eq!(panel.item.stage, Stage::Picture);
            assert!(!panel.item.pinned);
            assert!(rx.try_recv().is_err());
            panel.item.present(Stage::Window);
            assert_eq!(rx.try_recv().unwrap().0, "request-video-keyframe");
            panel.click(&i::PANEL_RIGHT.to_string());
            assert_eq!(panel.item.stage, Stage::Chat);
            assert!(rx.try_recv().is_err());
            assert_eq!(panel.item.tiles.len(), 2);
            panel.click(&i::X.to_string());
            assert!(panel.item.tiles.is_empty());
            assert_eq!(
                crate::protocol::drain(&mut rx)
                    .filter(|c| c.0 == "stream-unwatch")
                    .count(),
                2
            );
        }
    }
}
