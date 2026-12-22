//! One playback control across the call strip, narrow header and floating panel.
//! Drawing it never queues a sound or changes the audio path.
use super::*;
use crate::motion;
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Copy)]
pub(crate) enum Surface {
    Header,
    Strip(f32),
    Floating(f32),
}

pub(super) struct Fold {
    origin: eg::Pos2,
    radius: f32,
    page: Page,
    start: Instant,
    screen: eg::Rect,
}

impl Fold {
    pub(super) fn finished(&self, ctx: &eg::Context) -> bool {
        self.start.elapsed().as_secs_f32() >= motion::TRAVEL
            || self.screen != ctx.content_rect()
            || motion::reduced(ctx)
    }
}

impl Board {
    /// Called only after an explicit, successful Play to voice on My wheel.
    /// Selecting a slot, editing, private previews and list playback stay put.
    pub(super) fn fold_wheel(&mut self, ctx: &eg::Context) {
        self.open = false;
        if let Some((origin, radius)) = self.wheel_bounds.take().filter(|_| !motion::reduced(ctx)) {
            self.folding = Some(Fold {
                origin,
                radius,
                page: std::mem::take(&mut self.folders.page),
                start: Instant::now(),
                screen: ctx.content_rect(),
            });
        }
        ctx.request_repaint();
    }

    fn paint_fold(&self, ctx: &eg::Context, p: Palette, destination: eg::Pos2) {
        let Some(fold) = &self.folding else {
            return;
        };
        let Some((id, _, _, false)) = self.playback else {
            return;
        };
        if fold.finished(ctx) {
            return;
        }
        let items = fold.page.items(self);
        let selected = items
            .iter()
            .position(|item| item.as_ref().and_then(Item::sound) == Some(id));
        radial::Wheel {
            deck: self,
            items: &items,
            caption: fold.page.caption(self),
            live: false,
            hover: None,
            selected,
            pointer: None,
            theme: p,
        }
        .fold(ctx, fold.origin, fold.radius, destination, fold.start);
    }

    /// Return true for a request to open the library. Stopping from a floating
    /// panel must leave that panel open and the foreground game focused.
    pub(crate) fn control(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        surface: Surface,
        call: Option<&Voice>,
    ) -> bool {
        let (size, radius) = match surface {
            Surface::Header => (eg::Vec2::splat(30.), 8),
            Surface::Strip(w) => (eg::vec2(w, 34.), 8),
            Surface::Floating(w) => (eg::vec2(w, 41.), 11),
        };
        let (rect, r) = ui.allocate_exact_size(size, eg::Sense::click());
        let over = r.hovered() || r.has_focus();
        let playing = self
            .playback
            .filter(|(_, at, len, _)| at.elapsed().as_secs_f32() < *len);
        let active = playing.is_some() || self.open;
        let label = match playing {
            Some((_, _, _, true)) => "Stop preview",
            Some(_) => "Stop sound",
            None => "Soundboard",
        };
        r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, r.enabled(), label));
        if !matches!(surface, Surface::Header) || active || over {
            ui.painter().rect_filled(
                rect,
                radius,
                if over {
                    p.hover
                } else if active {
                    p.active
                } else {
                    p.input
                },
            );
        }
        let centre = rect.center();
        let response = w::hand(r);
        if let Some((id, start, duration, private)) = playing {
            let remaining = (duration - start.elapsed().as_secs_f32()).max(0.);
            let tint = if private { p.link } else { p.accent };
            let draw = ui.painter();
            draw.circle_stroke(centre, 10., (2., tint.gamma_multiply(0.25)));
            draw.rect_filled(
                eg::Rect::from_center_size(centre, eg::Vec2::splat(8.)),
                2,
                tint,
            );
            if motion::reduced(ui.ctx()) {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f32(remaining));
            } else if ui.is_rect_visible(rect) {
                let portion = (remaining / duration).clamp(0., 1.);
                let path = (0..=32)
                    .map(|i| {
                        centre + 10. * eg::Vec2::angled(TAU * portion * i as f32 / 32. - FRAC_PI_2)
                    })
                    .collect();
                draw.add(eg::Shape::line(path, (2., tint)));
                ui.ctx().request_repaint_after(Duration::from_secs_f32(
                    (duration / 72.).clamp(0.032, 0.1).min(remaining),
                ));
                if !matches!(surface, Surface::Floating(_)) {
                    self.paint_fold(ui.ctx(), p, centre);
                }
            }
            let response = response.on_hover_ui(|ui| {
                ui.label(format!(
                    "{label}  ·  {}  ·  {remaining:.1} s",
                    crate::chat::preview(self.sound_title(id), 40)
                ));
                ui.label("Right-click to open the soundboard");
            });
            if response.clicked() {
                self.stop(call);
                ui.ctx().request_repaint_of(eg::ViewportId::ROOT);
                return false;
            }
            response.secondary_clicked()
        } else {
            let fg = if active {
                p.accent
            } else if over {
                p.text
            } else {
                p.secondary
            };
            w::icon(ui.painter(), centre, i::AUDIO_LINES, 19., fg);
            let tip = if matches!(surface, Surface::Header) {
                "Soundboard   Alt + Shift + S"
            } else {
                "Soundboard"
            };
            response.on_hover_text(tip).clicked()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eg::PointerButton::{Primary, Secondary};

    fn draw(
        ctx: &eg::Context,
        board: &mut Board,
        surface: Surface,
        events: Vec<eg::Event>,
    ) -> (eg::FullOutput, bool, eg::Pos2) {
        let mut open = false;
        let mut centre = eg::Pos2::ZERO;
        let output = ctx.run_ui(
            eg::RawInput {
                events,
                ..Default::default()
            },
            |root| {
                let row = root.scope(|ui| board.control(ui, Palette::default(), surface, None));
                open = row.inner;
                centre = row.response.rect.center();
            },
        );
        (output, open, centre)
    }

    fn click(
        ctx: &eg::Context,
        board: &mut Board,
        surface: Surface,
        button: eg::PointerButton,
    ) -> bool {
        let pos = draw(ctx, board, surface, vec![]).2;
        let mut open = false;
        for pressed in [true, false] {
            let events = vec![
                eg::Event::PointerMoved(pos),
                eg::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Default::default(),
                },
            ];
            open |= draw(ctx, board, surface, events).1;
        }
        open
    }

    #[test]
    fn playback_reuses_the_button_and_stops_on_all_three_surfaces() {
        for surface in [
            Surface::Strip(105.),
            Surface::Header,
            Surface::Floating(53.),
        ] {
            let ctx = eg::Context::default();
            crate::theme::fonts(&ctx);
            let mut board = Board::default();
            let before = draw(&ctx, &mut board, surface, vec![]).2;
            board.playback = Some((0, Instant::now(), 10., false));
            let (frame, _, during) = draw(&ctx, &mut board, surface, vec![]);
            assert_eq!(before, during);
            assert!(frame
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,eg::Shape::Path(p) if p.points.len()==33)));
            assert!(click(&ctx, &mut board, surface, Secondary));
            assert!(board.playing());
            assert!(!click(&ctx, &mut board, surface, Primary));
            assert!(!board.playing());
            assert!(click(&ctx, &mut board, surface, Primary));
        }
    }

    #[test]
    fn folding_is_paint_only_and_reduced_motion_keeps_the_stop_button() {
        for reduced in [false, true] {
            let ctx = eg::Context::default();
            crate::theme::fonts(&ctx);
            if reduced {
                motion::set_reduced(&ctx);
            }
            let mut board = Board::default();
            let surface = Surface::Strip(90.);
            draw(&ctx, &mut board, surface, vec![]);
            board.open = true;
            board.wheel_bounds = Some((eg::pos2(325., 270.), 150.));
            board.playback = Some((0, Instant::now(), 12., false));
            board.fold_wheel(&ctx);
            assert!(!board.open && board.playing());
            assert_eq!(board.folding.is_some(), !reduced);
            let frame = draw(&ctx, &mut board, surface, vec![]).0;
            assert_eq!(
                frame
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape, eg::Shape::Circle(c) if c.radius>30.)),
                !reduced
            );
            assert!(!click(&ctx, &mut board, surface, Primary));
            assert!(!board.playing() && board.folding.is_none());
        }
    }
}
