//! Haven sends avatarShape on profiles and avatar_shape on message snapshots.
//! The outline, initial and photograph all use the same mask.
use super::*;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Shape {
    #[default]
    Circle,
    Rounded,
    Squircle,
    Hex,
    Diamond,
    Square, // Sent by Haven for bots and system posts.
}

impl Shape {
    fn read(name: &str) -> Option<Self> {
        Some(match name {
            "circle" => Self::Circle,
            "rounded" => Self::Rounded,
            "squircle" => Self::Squircle,
            "hex" => Self::Hex,
            "diamond" => Self::Diamond,
            "square" => Self::Square,
            _ => return None,
        })
    }
    pub(super) fn record(user: &Value) -> Option<Self> {
        Self::read(s(user, "avatarShape")).or_else(|| Self::read(s(user, "avatar_shape")))
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Circle => "circle",
            Self::Rounded => "rounded",
            Self::Squircle => "squircle",
            Self::Hex => "hex",
            Self::Diamond => "diamond",
            Self::Square => "square",
        }
    }
    pub(super) fn set(self, user: &mut Value) {
        user["avatarShape"] = self.name().into();
        if user.get("avatar_shape").is_some() {
            user["avatar_shape"] = self.name().into();
        }
    }
    fn radius(self, size: f32) -> u8 {
        match self {
            Self::Circle => (size * 0.5).ceil() as u8,
            Self::Rounded => (size * 0.16).round().min(6.) as u8,
            Self::Squircle => (size * 0.28).round() as u8,
            _ => 0,
        }
    }
    fn polygon(self, rect: eg::Rect) -> Option<Vec<eg::Pos2>> {
        let dy = eg::vec2(0., rect.height() * 0.25);
        match self {
            Self::Hex => Some(vec![
                rect.center_top(),
                rect.right_top() + dy,
                rect.right_bottom() - dy,
                rect.center_bottom(),
                rect.left_bottom() - dy,
                rect.left_top() + dy,
            ]),
            Self::Diamond => Some(vec![
                rect.center_top(),
                rect.right_center(),
                rect.center_bottom(),
                rect.left_center(),
            ]),
            _ => None,
        }
    }
    pub(crate) fn fill(self, painter: &eg::Painter, rect: eg::Rect, color: C) {
        if let Some(points) = self.polygon(rect) {
            painter.add(eg::Shape::convex_polygon(points, color, eg::Stroke::NONE));
        } else {
            painter.rect_filled(rect, self.radius(rect.width()), color);
        }
    }
    pub(crate) fn outline(self, painter: &eg::Painter, rect: eg::Rect, stroke: eg::Stroke) {
        if let Some(points) = self.polygon(rect) {
            painter.add(eg::Shape::closed_line(points, stroke));
        } else {
            painter.rect_stroke(
                rect,
                self.radius(rect.width()),
                stroke,
                eg::StrokeKind::Middle,
            );
        }
    }
    pub(super) fn portrait(self, painter: &eg::Painter, rect: eg::Rect, tex: &eg::TextureHandle) {
        let Some(points) = self.polygon(rect) else {
            w::picture(painter, rect, tex, self.radius(rect.width()));
            return;
        };
        let uv = w::cover(tex.size_vec2(), rect.size());
        let mut path = eg::epaint::tessellator::Path::default();
        path.add_line_loop(&points);
        let mut mesh = eg::Mesh::default();
        path.fill_with_uv(
            1. / painter.ctx().pixels_per_point(),
            C::WHITE,
            tex.id(),
            |pos| uv.min + (pos - rect.min) / rect.size() * uv.size(),
            &mut mesh,
        );
        painter.add(mesh);
    }

    pub(super) fn picker(
        self,
        ui: &mut eg::Ui,
        p: Palette,
        image: Option<&eg::TextureHandle>,
    ) -> Shape {
        let mut choice = self;
        w::caption(ui, p, "Picture shape");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            let width = ((ui.available_width() - 20.) / 5.).floor();
            for (shape, name) in [
                (Self::Circle, "Circle"),
                (Self::Rounded, "Rounded"),
                (Self::Squircle, "Squircle"),
                (Self::Hex, "Hexagon"),
                (Self::Diamond, "Diamond"),
            ] {
                let selected = self == shape;
                let labels = width >= 54.;
                let (b, r) = ui.allocate_exact_size(
                    eg::vec2(width, if labels { 61. } else { 42. }),
                    eg::Sense::click(),
                );
                let r = w::hand(r).on_hover_text(name);
                r.widget_info(|| {
                    eg::WidgetInfo::selected(
                        eg::WidgetType::SelectableLabel,
                        r.enabled(),
                        selected,
                        name,
                    )
                });
                let hot = motion::toggle(
                    ui.ctx(),
                    r.id.with("hover"),
                    r.hovered() || r.has_focus(),
                    motion::HOVER,
                );
                let ink = if selected {
                    p.accent
                } else {
                    p.secondary.lerp_to_gamma(p.text, hot)
                };
                let draw = ui.painter();
                draw.rect_filled(
                    b,
                    8,
                    if selected {
                        p.active
                    } else {
                        p.card.lerp_to_gamma(p.hover, hot)
                    },
                );
                if selected || r.has_focus() {
                    draw.rect_stroke(
                        b,
                        8,
                        eg::Stroke::new(1.5_f32, p.accent),
                        eg::StrokeKind::Inside,
                    );
                }
                let face = eg::Rect::from_center_size(
                    b.center_top() + eg::vec2(0., 22.),
                    eg::Vec2::splat(30_f32.min(width - 6.)),
                );
                if let Some(tex) = image {
                    shape.portrait(draw, face, tex);
                } else {
                    shape.fill(draw, face, ink);
                }
                if labels {
                    draw.text(
                        b.center_bottom() - eg::vec2(0., 12.),
                        eg::Align2::CENTER_CENTER,
                        name,
                        eg::FontId::proportional(11.),
                        ink,
                    );
                }
                if r.clicked() {
                    choice = shape;
                }
            }
        });
        choice
    }
}

const TIMEOUT: Duration = Duration::from_secs(10);

impl App {
    #[cfg(feature = "preview-examples")]
    pub(crate) fn example_profile(&mut self, editing: bool, image: &str) {
        self.identity = json!({"id":1,"username":"avery","displayName":"Avery","status":"online",
            "avatarShape":"hex","avatar":image,"bio":"Building a little city by the sea."});
        self.profiles = Profiles {
            card: Some(self.identity.clone()),
            editing,
            status: "online".into(),
            bio: s(&self.identity, "bio").into(),
            ..Default::default()
        };
    }

    pub(crate) fn avatar_shape(&self, user: &Value) -> Shape {
        if user["webhook_username"].is_string() || user["persona_avatar"].is_string() {
            return Shape::record(user).unwrap_or_default();
        }
        let id = user.get("user_id").unwrap_or(&user["id"]);
        if id.is_i64() && id == &self.identity["id"] {
            return self
                .profiles
                .pending_shape
                .map(|v| v.0)
                .or_else(|| Shape::record(&self.identity))
                .or_else(|| Shape::record(user))
                .unwrap_or_default();
        }
        // Prefer a live member over the snapshot in a message, call or DM.
        self.person(id)
            .and_then(Shape::record)
            .or_else(|| Shape::record(user))
            .unwrap_or_default()
    }

    pub(super) fn save_shape(&mut self, ctx: &eg::Context, shape: Shape) {
        if shape == self.avatar_shape(&self.identity) || shape == Shape::Square {
            return;
        }
        let command = ("set-avatar-shape", json!({"shape":shape.name()}));
        if self.tx.as_ref().is_some_and(|tx| tx.send(command).is_ok()) {
            self.profiles.pending_shape = Some((shape, Instant::now()));
            ctx.request_repaint_after(TIMEOUT);
        } else {
            self.profiles.note = "Reconnect to save the picture shape.".into();
        }
    }

    pub(super) fn check_shape(&mut self) {
        if self
            .profiles
            .pending_shape
            .is_some_and(|(_, start)| start.elapsed() >= TIMEOUT)
        {
            self.profiles.pending_shape = None;
            self.profiles.note = "Haven didn’t confirm the picture shape. Try again.".into();
        }
    }

    pub(super) fn confirm_shape(&mut self, data: &Value) {
        let Some(shape) = Shape::read(s(data, "shape")).or_else(|| Shape::record(data)) else {
            return;
        };
        let Some(id) = data
            .get("userId")
            .or_else(|| data.get("user_id"))
            .or_else(|| data.get("id"))
            .unwrap_or(&self.identity["id"])
            .as_i64()
        else {
            return;
        };
        if self.identity["id"] == id {
            if self
                .profiles
                .pending_shape
                .is_some_and(|(pending, _)| pending != shape)
            {
                return; // Still waiting for the most recent choice.
            }
            self.profiles.pending_shape = None;
        }
        for user in std::iter::once(&mut self.identity)
            .chain(self.people.iter_mut())
            .chain(self.profiles.dm.values_mut())
            .chain(self.profiles.card.iter_mut())
            .filter(|v| v["id"] == id)
        {
            shape.set(user);
        }
    }
}

#[cfg(test)]
mod tests;
