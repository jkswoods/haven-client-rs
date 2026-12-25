//! Compose the saved border operations in unit coordinates. Regardless of
//! the server payload, decorative artwork stays clipped to the portrait.
use super::*;
use eg::{pos2, vec2, Rect};
const CENTER: eg::Pos2 = pos2(0.5, 0.5);
const UNIT: Rect = Rect::from_min_max(eg::Pos2::ZERO, pos2(1., 1.));

#[derive(Clone, Copy)]
struct Point {
    at: eg::Pos2,
    uv: eg::Pos2,
}
fn clip(path: &mut Vec<Point>, dist: impl Fn(eg::Pos2) -> f32) {
    let Some(mut prev) = path.last().copied() else {
        return;
    };
    let mut out = Vec::with_capacity(path.len() + 1);
    for &v in path.iter() {
        let a = dist(prev.at);
        let b = dist(v.at);
        if (a >= 0.) != (b >= 0.) {
            let t = a / (a - b);
            out.push(Point {
                at: prev.at.lerp(v.at, t),
                uv: prev.uv.lerp(v.uv, t),
            });
        }
        if b >= 0. {
            out.push(v);
        }
        prev = v;
    }
    *path = out;
}
fn transform(ops: &[Value]) -> (Vec<Point>, f32) {
    let mut bounds = UNIT;
    let mut alpha = 1.;
    let mut points: Vec<_> = [
        UNIT.left_top(),
        UNIT.right_top(),
        UNIT.right_bottom(),
        UNIT.left_bottom(),
    ]
    .into_iter()
    .map(|at| Point { at, uv: at })
    .collect();
    for op in ops.iter().take(32) {
        let number = |key: &str, d: f32, min: f32, max: f32| {
            op[key].as_f64().map_or(d, |n| (n as f32).clamp(min, max))
        };
        match s(op, "type") {
            "move" => {
                let d = vec2(number("x", 0., -1., 1.), number("y", 0., -1., 1.));
                for p in &mut points {
                    p.at += d;
                }
                bounds = bounds.translate(d);
            }
            "resize" => {
                let c = bounds.center();
                let anchor = if op["anchor"] == "corner" {
                    pos2(
                        if c.x < 0.5 {
                            bounds.left()
                        } else {
                            bounds.right()
                        },
                        if c.y < 0.5 {
                            bounds.top()
                        } else {
                            bounds.bottom()
                        },
                    )
                } else {
                    CENTER
                };
                let scale = number("scale", 1., 0.1, 4.);
                if bounds.width().max(bounds.height()) * scale > 12. {
                    continue;
                }
                let stretch = |v| anchor + (v - anchor) * scale;
                bounds = Rect::from_min_max(stretch(bounds.min), stretch(bounds.max));
                for p in &mut points {
                    p.at = stretch(p.at);
                }
            }
            "rotate" => {
                let rotation =
                    eg::emath::Rot2::from_angle(number("deg", 0., -360., 360.).to_radians());
                for p in &mut points {
                    p.at = CENTER + rotation * (p.at - CENTER);
                }
            }
            "opacity" => alpha *= number("value", 1., 0.01, 1.),
            "crop" => {
                let fraction = |k| number(k, 0., 0., 0.49);
                bounds = Rect::from_min_max(
                    bounds.min + vec2(fraction("left"), fraction("top")) * bounds.size(),
                    bounds.max - vec2(fraction("right"), fraction("bottom")) * bounds.size(),
                );
                clip(&mut points, |v| v.x - bounds.left());
                clip(&mut points, |v| bounds.right() - v.x);
                clip(&mut points, |v| v.y - bounds.top());
                clip(&mut points, |v| bounds.bottom() - v.y);
            }
            _ => {}
        }
    }
    (points, alpha)
}
pub(super) fn paint(draw: &eg::Painter, rect: Rect, tex: &eg::TextureHandle, fit: &Value) {
    let Some(ops) = fit.as_array().filter(|ops| !ops.is_empty()) else {
        draw.image(tex.id(), rect, UNIT, C::WHITE);
        return;
    };
    let (points, alpha) = transform(ops);
    if points.len() < 3 || alpha < 0.002 {
        return;
    }
    let mut mesh = eg::Mesh::with_texture(tex.id());
    for point in points {
        mesh.vertices.push(eg::epaint::Vertex {
            pos: rect.min + point.at.to_vec2() * rect.size(),
            uv: point.uv,
            color: C::WHITE.gamma_multiply(alpha),
        });
    }
    for i in 2..mesh.vertices.len() as u32 {
        mesh.add_triangle(0, i - 1, i);
    }
    draw.with_clip_rect(rect).add(mesh);
}

pub(super) struct Fit {
    original: Vec<Value>,
    x: f32,
    y: f32,
    scale: f32,
    angle: f32,
    opacity: f32,
}
impl Fit {
    pub fn new(raw: &Value) -> Self {
        Self {
            original: raw
                .as_array()
                .into_iter()
                .flatten()
                .take(32)
                .cloned()
                .collect(),
            x: 0.,
            y: 0.,
            scale: 1.,
            angle: 0.,
            opacity: 1.,
        }
    }
    pub fn ops(&self) -> Value {
        let mut ops = self.original.clone();
        if self.scale != 1. {
            ops.push(json!({"type":"resize","anchor":"center","scale":self.scale}));
        }
        if self.angle != 0. {
            ops.push(json!({"type":"rotate","deg":self.angle}));
        }
        if self.x != 0. || self.y != 0. {
            ops.push(json!({"type":"move","x":self.x,"y":self.y}));
        }
        if self.opacity != 1. {
            ops.push(json!({"type":"opacity","value":self.opacity}));
        }
        Value::Array(ops)
    }
    pub fn ui(&mut self, ui: &mut eg::Ui) {
        if self.original.len() <= 28 {
            ui.add(eg::Slider::new(&mut self.scale, 0.4..=2.).text("Size"));
            ui.add(eg::Slider::new(&mut self.x, -0.5..=0.5).text("Horizontal"));
            ui.add(eg::Slider::new(&mut self.y, -0.5..=0.5).text("Vertical"));
            ui.add(
                eg::Slider::new(&mut self.angle, -180.0..=180.)
                    .text("Angle")
                    .suffix("°"),
            );
            ui.add(eg::Slider::new(&mut self.opacity, 0.05..=1.).text("Opacity"));
        } else {
            ui.weak("Reset this complex fit to adjust it here.");
        }
        if w::hand(ui.button("Reset fit")).clicked() {
            *self = Self::new(&Value::Null);
        }
    }
}
#[test]
fn crop_tracks_resized_and_moved_content_without_stretching_texture_edges() {
    let (v, a) = transform(&[
        json!({"type":"resize","scale":2}),
        json!({"type":"move","x":0.25}),
        json!({"type":"crop","left":0.25,"right":0.25}),
        json!({"type":"opacity","value":0.5}),
    ]);
    assert_eq!(v.len(), 4);
    for point in v {
        let (expected_x, expected_u) = if point.at.x < 0.75 {
            (0.25, 0.25)
        } else {
            (1.25, 0.75)
        };
        assert!((point.at.x - expected_x).abs() < 1e-5, "{:?}", point.at);
        assert!((point.uv.x - expected_u).abs() < 1e-5, "{:?}", point.uv);
    }
    assert_eq!(a, 0.5);
}
