//! Animate just the selected picture between in-app layouts. All pointer
//! targets use the destination geometry. This stores no textures or frames.
use super::*;
use crate::motion;
use std::time::Instant;

#[derive(Default)]
pub(in crate::voice::screen) struct Travel {
    last: Option<Position>,
    moving: Option<(eg::Rect, Instant)>,
}

struct Position {
    stage: Stage,
    picture: eg::Rect,
    screen: eg::Rect,
    frame: u64,
}

impl Travel {
    fn locate(&mut self, ctx: &eg::Context, stage: Stage, target: eg::Rect) -> eg::Rect {
        let screen = ctx.content_rect();
        let frame = ctx.cumulative_frame_nr();
        let mut current = target;
        if stage == Stage::Window
            || ctx.viewport_id() != eg::ViewportId::ROOT
            || motion::reduced(ctx)
            || !target.is_positive()
            || !screen.intersects(target)
        {
            *self = Self::default();
            return target;
        }
        match &self.last {
            Some(old) if old.screen == screen && frame.saturating_sub(old.frame) <= 2 => {
                if old.stage != stage {
                    self.moving = Some((old.picture, Instant::now()));
                }
            }
            _ => self.moving = None,
        }
        if let Some((from, since)) = self.moving {
            let t = motion::progress(ctx, since, motion::TRAVEL);
            if t >= 1. || ctx.dragged_id().is_some() {
                self.moving = None;
            } else {
                let t = motion::ease(t);
                current = eg::Rect::from_min_max(
                    from.min.lerp(target.min, t),
                    from.max.lerp(target.max, t),
                );
            }
        }
        self.last = Some(Position {
            stage,
            picture: current,
            screen,
            frame,
        });
        current
    }

    pub(super) fn paint(
        &mut self,
        ui: &eg::Ui,
        stage: Stage,
        area: eg::Rect,
        tex: &eg::TextureHandle,
    ) {
        if ui.is_sizing_pass() {
            return;
        }
        let target = fitted_rect(area, tex.size_vec2());
        let position = self.locate(ui.ctx(), stage, target);
        if self.moving.is_some() {
            // Stay on the destination UI's layer, behind any menus or other
            // dialogs. An aspect change mid-move must never crop the stream.
            let draw = ui.ctx().layer_painter(ui.layer_id());
            w::picture(&draw, fitted_rect(position, tex.size_vec2()), tex, 6);
        } else {
            w::picture(ui.painter(), target, tex, 6);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn reverse_starts_where_the_picture_is_and_stale_positions_are_discarded() {
        let ctx = eg::Context::default();
        let _ = ctx.run_ui(Default::default(), |_| {
            let mut movement = Travel::default();
            let small = eg::Rect::from_min_size(eg::pos2(280., 86.), eg::vec2(220., 124.));
            let big = eg::Rect::from_min_size(eg::pos2(8., 60.), eg::vec2(500., 281.));
            assert_eq!(movement.locate(&ctx, Stage::Picture, small), small);
            movement.locate(&ctx, Stage::Expanded, big);
            movement.moving.as_mut().unwrap().1 -= Duration::from_millis(70);
            let visible = movement.locate(&ctx, Stage::Expanded, big);
            assert!(visible.width() > small.width() && visible.width() < big.width());
            movement.locate(&ctx, Stage::Picture, small);
            assert_eq!(movement.moving.unwrap().0, visible);
            movement.moving.as_mut().unwrap().1 -= Duration::from_secs(1);
            assert_eq!(movement.locate(&ctx, Stage::Picture, small), small);
            assert!(movement.moving.is_none());
            movement.last.as_mut().unwrap().screen = eg::Rect::NOTHING;
            assert_eq!(movement.locate(&ctx, Stage::Chat, big), big);
            assert_eq!(movement.locate(&ctx, Stage::Window, small), small);
            assert!(movement.last.is_none());
            crate::motion::set_reduced(&ctx);
            assert_eq!(movement.locate(&ctx, Stage::Chat, big), big);
            assert_eq!(movement.locate(&ctx, Stage::Picture, small), small);
            assert!(movement.moving.is_none() && movement.last.is_none());
        });
    }
}
