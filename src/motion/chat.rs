//! Only animate the local user's acknowledged action. A history load,
//! an incoming reaction, or a recycled row must never trigger an effect.
use super::{ease, progress, reduced, REACTION, TRAVEL};
use crate::{eg, icons, theme::Palette, widgets as w, C};
use serde_json::Value;
use std::{f32::consts::PI, time::Instant};

const ACK_WINDOW: f32 = 4.;
const LIMIT: usize = 16;

enum Kind {
    Reaction(String),
    Pin(eg::Pos2),
}

struct Change {
    message: i64,
    kind: Kind,
    adding: bool,
    sent: Instant,
    confirmed: Option<Instant>,
}

#[derive(Default)]
pub struct Chat(Vec<Change>);

impl Chat {
    fn push(&mut self, message: i64, kind: Kind, adding: bool) {
        self.0.retain(|item| match (&item.kind, &kind) {
            (Kind::Pin(_), Kind::Pin(_)) => false,
            (Kind::Reaction(a), Kind::Reaction(b)) => item.message != message || a != b,
            _ => true,
        });
        if self.0.len() == LIMIT {
            self.0.remove(0);
        }
        self.0.push(Change {
            message,
            kind,
            adding,
            sent: Instant::now(),
            confirmed: None,
        });
    }

    pub fn pin(&mut self, message: i64, origin: eg::Pos2, adding: bool) {
        self.push(message, Kind::Pin(origin), adding);
    }

    pub fn react(&mut self, message: i64, code: &str, adding: bool) {
        self.push(message, Kind::Reaction(code.to_owned()), adding);
    }

    pub fn expire(&mut self, ctx: &eg::Context) {
        if self.0.is_empty() {
            return;
        }
        if reduced(ctx) {
            self.0.clear();
            return;
        }
        self.0.retain(|c| match c.confirmed {
            Some(at) => at.elapsed().as_secs_f32() < REACTION,
            None => c.sent.elapsed().as_secs_f32() < ACK_WINDOW,
        });
    }

    pub fn forget(&mut self, removed: &impl Fn(i64) -> bool) {
        self.0.retain(|c| !removed(c.message));
    }

    pub fn confirm(&mut self, event: &str, data: &Value, me: &Value) {
        for item in &mut self.0 {
            if item.confirmed.is_some()
                || data["messageId"] != item.message
                || item.sent.elapsed().as_secs_f32() >= ACK_WINDOW
            {
                continue;
            }
            let applied = match &item.kind {
                Kind::Pin(_) => {
                    event
                        == if item.adding {
                            "message-pinned"
                        } else {
                            "message-unpinned"
                        }
                }
                Kind::Reaction(code) if event == "reactions-updated" => {
                    me.is_number()
                        && data["reactions"].as_array().is_some_and(|list| {
                            item.adding
                                == list
                                    .iter()
                                    .any(|a| &a["user_id"] == me && a["emoji"] == *code)
                        })
                }
                _ => false,
            };
            if applied {
                item.confirmed = Some(Instant::now());
            }
        }
    }

    pub fn paint_pin(&self, ctx: &eg::Context, target: eg::Pos2, p: Palette) {
        for c in &self.0 {
            let (Kind::Pin(source), Some(start)) = (&c.kind, c.confirmed) else {
                continue;
            };
            let t = progress(ctx, start, REACTION);
            if t >= 1. || !ctx.content_rect().contains(*source) {
                continue;
            }
            let (from, to) = if c.adding {
                (*source, target)
            } else {
                (target, *source)
            };
            let flight = (t * REACTION / TRAVEL).min(1.);
            let draw = ctx.layer_painter(eg::LayerId::new(
                eg::Order::Foreground,
                eg::Id::new("pin-flight"),
            ));
            if flight < 1. {
                let f = 1. - (1. - flight).powi(2);
                let lift = (PI * f).sin();
                let at = from.lerp(to, f) + eg::vec2(-19., -35.) * lift;
                let at = ctx.content_rect().shrink(13.).clamp(at);
                draw.circle_filled(at, 12. + lift * 2., p.bg);
                let glyph =
                    draw.layout_no_wrap(icons::PIN.to_string(), w::icon_font(20.), p.accent);
                let angle = lift * if c.adding { -0.6 } else { 0.6 };
                draw.add(
                    eg::epaint::TextShape::new(at - glyph.size() * 0.5, glyph, p.accent)
                        .with_angle_and_anchor(angle, eg::Align2::CENTER_CENTER),
                );
            } else {
                let end = (t * REACTION - TRAVEL) / (REACTION - TRAVEL);
                draw.circle_stroke(to, 9. + end * 9., (2., p.accent.gamma_multiply(1. - end)));
            }
        }
    }

    pub fn reaction(&self, ctx: &eg::Context, message: &Value, code: &str, mine: bool) -> Reaction {
        let active = self.0.iter().find(|c| {
            c.adding == mine
                && *message == c.message
                && matches!(&c.kind,Kind::Reaction(s) if s==code)
        });
        let duration = if mine { REACTION } else { super::TAP };
        let t = active
            .and_then(|c| c.confirmed)
            .map_or(1., |at| progress(ctx, at, duration));
        Reaction { t, adding: mine }
    }
}

pub struct Reaction {
    t: f32,
    adding: bool,
}
impl Reaction {
    pub fn pose(
        &self,
        draw: &eg::Painter,
        code: &str,
        at: eg::Pos2,
        p: Palette,
    ) -> (eg::Rect, f32) {
        let base = eg::Rect::from_center_size(at, eg::Vec2::splat(18.));
        if self.t >= 1. {
            return (base, 0.);
        }
        let t = self.t;
        let arc = (PI * t).sin();
        if !self.adding {
            return (base.shrink(1.7 * arc), 0.);
        }
        let cycle = (2. * PI * t).sin();
        let mut size = eg::Vec2::splat(18. + 3.5 * arc);
        let mut angle = 0.;
        let mut offset = eg::Vec2::ZERO;
        match code.trim_end_matches('\u{fe0f}') {
            "😂" | "🤣" => {
                angle = (5. * PI * t).sin() * (1. - t) * 0.37;
                offset.y = -2. * cycle.abs();
                for (i, (x, y)) in [(-15., -3.), (14., -10.), (-13., -13.), (13., 2.)]
                    .into_iter()
                    .enumerate()
                {
                    let (pos, alpha) = particle(at, t, i, x, y);
                    if alpha > 0. {
                        let tip = pos + eg::vec2(x * 0.16, y * 0.13);
                        draw.line_segment(
                            [pos, tip],
                            (2.3, C::from_rgb(73, 178, 255).gamma_multiply(alpha)),
                        );
                    }
                }
            }
            "❤" | "♥" => {
                size = eg::Vec2::splat(18. + 5.6 * cycle * cycle * (1. - 0.45 * t));
                for (i, (x, y)) in [(-12., -17.), (1., -23.), (11., -15.)]
                    .into_iter()
                    .enumerate()
                {
                    let (pos, alpha) = particle(at, t, i, x, y);
                    if alpha > 0. {
                        w::icon(
                            draw,
                            pos,
                            icons::HEART,
                            8.,
                            C::from_rgb(255, 83, 125).gamma_multiply(alpha),
                        );
                    }
                }
            }
            "🔥" => {
                size += eg::vec2(-2., 4.) * cycle;
                offset.y = -2. * arc;
                for (i, (x, y)) in [(-10., -17.), (3., -24.), (10., -18.), (-4., -21.)]
                    .into_iter()
                    .enumerate()
                {
                    let (pos, alpha) = particle(at, t, i, x, y);
                    if alpha > 0. {
                        let tint = if i % 2 == 0 {
                            C::from_rgb(255, 180, 54)
                        } else {
                            p.danger
                        };
                        draw.circle_filled(pos, 1.65 * alpha, tint.gamma_multiply(alpha));
                    }
                }
            }
            _ => {}
        }
        (eg::Rect::from_center_size(at + offset, size), angle)
    }

    pub fn count(&self, draw: &eg::Painter, area: eg::Rect, n: usize, font: eg::FontId, ink: C) {
        let t = ease(self.t * 1.65);
        let at = area.center() + eg::vec2(11., 0.);
        let step = eg::vec2(0., if self.adding { 18. } else { -18. });
        let paint = |p: &eg::Painter, pos, num: usize, alpha| {
            p.text(
                pos,
                eg::Align2::CENTER_CENTER,
                num.to_string(),
                font.clone(),
                ink.gamma_multiply(alpha),
            );
        };
        if t >= 1. {
            paint(draw, at, n, 1.);
        } else {
            let clipped = draw.with_clip_rect(area.shrink2(eg::vec2(0., 4.)));
            let old = if self.adding {
                n.saturating_sub(1)
            } else {
                n + 1
            };
            if old > 0 {
                paint(&clipped, at - step * t, old, 1. - t);
            }
            paint(&clipped, at + step * (1. - t), n, t);
        }
    }
}

fn particle(at: eg::Pos2, t: f32, index: usize, x: f32, y: f32) -> (eg::Pos2, f32) {
    let u = ((t - 0.06 - index as f32 * 0.045) / 0.79).clamp(0., 1.);
    let travel = 0.40 + 0.60 * ease(u);
    (at + eg::vec2(x, y) * travel, (PI * u).sin().max(0.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn only_replay_our_matching_confirmation_once() {
        let mut fx = Chat::default();
        let me = json!(5);
        fx.react(21, "🔥", true);
        fx.pin(22, eg::pos2(110., 210.), true);
        let other = json!({"messageId":21,"reactions":[{"user_id":9,"emoji":"🔥"},{"user_id":5,"emoji":"😂"}]});
        fx.confirm("reactions-updated", &other, &me);
        fx.confirm("message-pinned", &other, &me);
        assert!(fx.0.iter().all(|c| c.confirmed.is_none()));
        let ours = json!({"messageId":21,"reactions":[{"user_id":5,"emoji":"🔥"}]});
        fx.confirm("reactions-updated", &ours, &me);
        let began = fx.0[0].confirmed.unwrap();
        fx.confirm("reactions-updated", &ours, &me);
        assert_eq!(fx.0[0].confirmed, Some(began));
        fx.confirm("message-pinned", &json!({"messageId":22}), &me);
        assert!(fx.0[1].confirmed.is_some());
        fx.react(21, "🔥", false);
        fx.confirm("reactions-updated", &ours, &me);
        assert!(fx.0[1].confirmed.is_none());
        fx.confirm("reactions-updated", &other, &me);
        assert!(fx.0[1].confirmed.is_some());
        fx.forget(&|n| n == 21);
        assert_eq!(fx.0.len(), 1);
    }

    #[test]
    fn pin_flies_only_in_the_matching_room_and_clears_on_disconnect() {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let mut app = crate::App {
            connected: true,
            token: "fixture".into(),
            identity: json!({"id":2}),
            active: json!({"code":"chat"}),
            messages: vec![json!({"id":6})],
            ..Default::default()
        };
        let has_flight = |app: &crate::App| {
            let out = ctx.run_ui(Default::default(), |_| {
                app.nav
                    .motion
                    .paint_pin(&ctx, eg::pos2(550., 28.), Palette::default());
            });
            out.shapes
                .iter()
                .any(|s| matches!(s.shape, eg::Shape::Circle(_)))
        };
        let at = eg::pos2(320., 610.);
        app.action(
            &ctx,
            app.messages[0].clone(),
            crate::messages::Action::Pin(at),
        );
        assert!(!has_flight(&app));
        app.packet(
            "message-pinned",
            &json!({"channelCode":"other","messageId":6}),
        );
        assert!(!has_flight(&app));
        app.packet(
            "message-pinned",
            &json!({"channelCode":"chat","messageId":6}),
        );
        assert!(has_flight(&app));
        app.failed("Connection lost".into());
        assert!(!has_flight(&app));
    }

    #[test]
    fn rejected_late_and_expired_interactions_stay_quiet() {
        let mut app = crate::App::default();
        let ctx = eg::Context::default();
        app.nav.motion.pin(1, eg::pos2(100., 100.), true);
        app.packet("error-msg", &json!("Not permitted"));
        assert!(app.nav.motion.0.is_empty());
        let mut fx = Chat::default();
        for n in 0..64 {
            fx.react(n, "🔥", true);
        }
        assert_eq!(fx.0.len(), LIMIT);
        for c in &mut fx.0 {
            c.sent -= Duration::from_secs(10);
        }
        fx.confirm(
            "reactions-updated",
            &json!({"messageId":63,"reactions":[{"user_id":5,"emoji":"🔥"}]}),
            &json!(5),
        );
        fx.expire(&ctx);
        assert!(fx.0.is_empty());
    }

    #[test]
    fn different_emoji_have_distinct_poses_and_the_same_settled_bounds() {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let _ = ctx.run_ui(Default::default(), |ui| {
            let at = eg::pos2(200., 140.);
            let p = Palette::default();
            let pose = |code, t| Reaction { t, adding: true }.pose(ui.painter(), code, at, p);
            let width = |t| pose("❤️", t).0.width();
            assert!(width(0.25) > width(0.5) && width(0.75) > width(0.5));
            assert!(pose("😂", 0.1).1 * pose("😂", 0.3).1 < 0.);
            let flame = pose("🔥", 0.25).0;
            assert!(flame.height() > flame.width());
            for code in ["❤️", "🔥", "😂", ":custom:"] {
                assert_eq!(
                    pose(code, 1.),
                    (eg::Rect::from_center_size(at, eg::Vec2::splat(18.)), 0.)
                );
            }
        });
    }
}
