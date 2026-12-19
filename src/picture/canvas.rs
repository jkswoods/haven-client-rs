use super::{
    render::{Area, Arrow, Edits, Point, Size, INK, MASK},
    Editor, Tool,
};
use crate::{eg, theme::Palette, C};
use eg::{pos2, vec2, CursorIcon, Pos2, Rect};

#[derive(Clone, Copy)]
struct Projection {
    frame: Rect,
    bounds: Area,
    turns: u8,
    scale: f32,
}
impl Projection {
    fn new(canvas: Rect, bounds: Area, turns: u8) -> Self {
        let (w, h) = bounds.size();
        let size = if turns.is_multiple_of(2) {
            vec2(w as f32, h as f32)
        } else {
            vec2(h as f32, w as f32)
        };
        let scale = (canvas.width() / size.x).min(canvas.height() / size.y);
        let frame = Rect::from_center_size(canvas.center(), size * scale);
        Self {
            frame,
            bounds,
            turns,
            scale,
        }
    }
    fn project(self, (x, y): Point) -> Pos2 {
        let (w, h) = self.bounds.size();
        let a = (x - self.bounds.left as f32) / w as f32;
        let b = (y - self.bounds.top as f32) / h as f32;
        let uv = match self.turns % 4 {
            1 => vec2(1. - b, a),
            2 => vec2(1. - a, 1. - b),
            3 => vec2(b, 1. - a),
            _ => vec2(a, b),
        };
        self.frame.min + self.frame.size() * uv
    }
    fn source(self, at: Pos2) -> Point {
        let uv = (self.frame.clamp(at) - self.frame.min) / self.frame.size();
        let (x, y) = match self.turns % 4 {
            1 => (uv.y, 1. - uv.x),
            2 => (1. - uv.x, 1. - uv.y),
            3 => (1. - uv.y, uv.x),
            _ => (uv.x, uv.y),
        };
        let (w, h) = self.bounds.size();
        (
            self.bounds.left as f32 + x * w as f32,
            self.bounds.top as f32 + y * h as f32,
        )
    }
    fn rect(self, a: Area) -> Rect {
        Rect::from_two_pos(
            self.project((a.left as f32, a.top as f32)),
            self.project((a.right as f32, a.bottom as f32)),
        )
    }
    fn paint(self, painter: &eg::Painter, image: &eg::TextureHandle, (w, h): Size) {
        // Map the vertices once. Rotation and crop never rewrite the texture.
        let mut mesh = eg::Mesh::with_texture(image.id());
        for pos in [
            self.frame.left_top(),
            self.frame.right_top(),
            self.frame.right_bottom(),
            self.frame.left_bottom(),
        ] {
            let (x, y) = self.source(pos);
            mesh.vertices.push(eg::epaint::Vertex {
                pos,
                uv: pos2(x / w as f32, y / h as f32),
                color: C::WHITE,
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(mesh);
    }
}

#[derive(Debug, Clone, Copy)]
enum Action {
    Draw,
    Move,
    Resize(i8, i8),
}
impl Action {
    fn at(tool: Tool, view: Projection, area: Area, pos: Pos2) -> Self {
        if tool != Tool::Crop {
            return Self::Draw;
        }
        let rect = view.rect(area);
        if !rect.expand(9.).contains(pos) {
            return Self::Draw;
        }
        let edge = |value: f32, min: f32, max: f32| {
            let (a, b) = ((value - min).abs(), (value - max).abs());
            if a.min(b) > 9. {
                0
            } else if a < b {
                -1
            } else {
                1
            }
        };
        let x = edge(pos.x, rect.left(), rect.right());
        let y = edge(pos.y, rect.top(), rect.bottom());
        if x != 0 || y != 0 {
            Self::Resize(x, y)
        } else if view.bounds != area && rect.contains(pos) {
            Self::Move
        } else {
            Self::Draw
        }
    }
    fn cursor(self) -> CursorIcon {
        match self {
            Self::Draw => CursorIcon::Crosshair,
            Self::Move => CursorIcon::Grab,
            Self::Resize(_, 0) => CursorIcon::ResizeHorizontal,
            Self::Resize(0, _) => CursorIcon::ResizeVertical,
            Self::Resize(x, y) if x == y => CursorIcon::ResizeNwSe,
            Self::Resize(_, _) => CursorIcon::ResizeNeSw,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Gesture {
    origin: Pos2,
    action: Action,
    view: Projection,
}
impl Gesture {
    fn apply(&self, edits: &mut Edits, tool: Tool, pos: Pos2) {
        let view = self.view;
        let start = view.source(self.origin);
        let end = view.source(pos);
        let selection = |a, b| Area::drag(a, b).clamp(view.bounds);
        if self.origin.distance(pos) < 3. {
            return;
        }
        match tool {
            Tool::Cover => {
                if let Some(mask) = selection(start, end) {
                    edits.covers.push(mask);
                }
            }
            Tool::Arrow => {
                if view.project(start).distance(view.project(end)) > 8. {
                    edits.arrows.push(Arrow {
                        tail: start,
                        tip: end,
                        width: (4.5 / view.scale).clamp(1., 110.),
                    });
                }
            }
            Tool::Crop => {
                let area = edits.crop;
                let next = match self.action {
                    Action::Draw => selection(start, end),
                    Action::Move => {
                        let (w, h) = area.size();
                        let left = (area.left as f32 + end.0 - start.0)
                            .round()
                            .clamp(0., (view.bounds.right - w) as f32)
                            as u32;
                        let top = (area.top as f32 + end.1 - start.1)
                            .round()
                            .clamp(0., (view.bounds.bottom - h) as f32)
                            as u32;
                        Some(Area {
                            left,
                            top,
                            right: left + w,
                            bottom: top + h,
                        })
                    }
                    Action::Resize(x, y) => {
                        let mut rect = view.rect(area);
                        let point = view.frame.clamp(pos);
                        match x {
                            -1 => rect.min.x = point.x,
                            1 => rect.max.x = point.x,
                            _ => {}
                        }
                        match y {
                            -1 => rect.min.y = point.y,
                            1 => rect.max.y = point.y,
                            _ => {}
                        }
                        // Round untouched edges back to exact pixel boundaries.
                        let snap = |(x, y): (f32, f32)| (x.round(), y.round());
                        selection(snap(view.source(rect.min)), snap(view.source(rect.max)))
                    }
                };
                if let Some(next) = next.filter(|n| n.size().0 > 0 && n.size().1 > 0) {
                    edits.crop = next;
                }
            }
        }
    }
}

fn crop_frame(painter: &eg::Painter, canvas: Rect, crop: Rect, active: bool) {
    let shade = C::from_black_alpha(157);
    for (a, b) in [
        (canvas.min, pos2(canvas.right(), crop.top())),
        (pos2(canvas.left(), crop.bottom()), canvas.max),
        (pos2(canvas.left(), crop.top()), crop.left_bottom()),
        (crop.right_top(), pos2(canvas.right(), crop.bottom())),
    ] {
        painter.rect_filled(Rect::from_min_max(a, b), 0, shade);
    }
    if active {
        for f in [1. / 3., 2. / 3.] {
            let line = eg::Stroke::new(1_f32, C::from_white_alpha(140));
            let x = crop.left() + crop.width() * f;
            let y = crop.top() + crop.height() * f;
            painter.vline(x, crop.y_range(), line);
            painter.hline(crop.x_range(), y, line);
        }
    }
    painter.rect_stroke(crop, 0, (1.5, C::WHITE), eg::StrokeKind::Inside);
    for corner in [
        crop.left_top(),
        crop.right_top(),
        crop.left_bottom(),
        crop.right_bottom(),
        crop.center_top(),
        crop.center_bottom(),
        crop.left_center(),
        crop.right_center(),
    ] {
        painter.circle_filled(corner, 4.8, C::WHITE);
        painter.circle_stroke(corner, 4.8, (1., C::from_black_alpha(155)));
    }
}

impl Editor {
    pub(super) fn canvas(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        size: Size,
        texture: &eg::TextureHandle,
        height: f32,
    ) {
        let (canvas, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), height),
            eg::Sense::click_and_drag(),
        );
        let bounds = if self.tool == Tool::Crop {
            Area::full(size)
        } else {
            self.edits.crop
        };
        let view = Projection::new(canvas.shrink(11.), bounds, self.edits.turns);
        let pos = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.latest_pos()));
        let can_start =
            self.tool == Tool::Crop || self.edits.covers.len() + self.edits.arrows.len() < 48;
        if response.hovered() {
            if let Some(at) = pos.filter(|at| view.frame.expand(8.).contains(*at)) {
                ui.ctx().set_cursor_icon(if can_start {
                    Action::at(self.tool, view, self.edits.crop, at).cursor()
                } else {
                    CursorIcon::NotAllowed
                });
            }
        }
        if can_start && response.drag_started_by(eg::PointerButton::Primary) {
            if let Some(origin) = ui
                .input(|i| i.pointer.press_origin())
                .filter(|at| view.frame.expand(8.).contains(*at))
            {
                self.drag = Some(Gesture {
                    origin,
                    action: Action::at(self.tool, view, self.edits.crop, origin),
                    view,
                });
            }
        }
        let mut shown = self.edits.clone();
        if let Some(gesture) = self.drag {
            if let Some(at) = pos {
                gesture.apply(&mut shown, self.tool, at);
                ui.ctx()
                    .set_cursor_icon(if matches!(gesture.action, Action::Move) {
                        CursorIcon::Grabbing
                    } else {
                        gesture.action.cursor()
                    });
            }
            if response.drag_stopped() {
                self.drag = None;
                self.commit(shown.clone());
            } else if !response.dragged() {
                self.drag = None;
                shown = self.edits.clone();
            }
        }
        if response.double_clicked() && self.tool == Tool::Crop {
            shown.crop = Area::full(size);
            self.commit(shown.clone());
        }
        let painter = ui.painter_at(canvas);
        painter.rect_filled(canvas, p.radius, p.nav);
        view.paint(&painter, texture, size);
        let clip = painter.with_clip_rect(view.frame);
        let color = |a: [u8; 4]| C::from_rgb(a[0], a[1], a[2]);
        for mask in &shown.covers {
            clip.rect_filled(view.rect(*mask), 0, color(MASK));
        }
        for arrow in &shown.arrows {
            for (thickness, ink) in [(1.56, MASK), (1., INK)] {
                let stroke = eg::Stroke::new(thickness * arrow.width * view.scale, color(ink));
                for (a, b) in arrow.lines() {
                    clip.line_segment([view.project(a), view.project(b)], stroke);
                }
            }
        }
        if self.tool == Tool::Crop {
            crop_frame(
                &painter,
                view.frame,
                view.rect(shown.crop),
                self.drag.is_some(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projected_crops_redactions_and_arrows_roundtrip_after_every_rotation() {
        let canvas = Rect::from_min_size(pos2(27., 111.), vec2(483., 302.));
        let size = (1741, 937);
        let cropped = Area::drag((143., 41.), (1330., 646.));
        for turns in 0..4 {
            let proj = Projection::new(canvas, cropped, turns);
            for point in [(143., 41.), (329., 582.), (1330., 646.), (751., 213.)] {
                let actual = proj.source(proj.project(point));
                assert!((point.0 - actual.0).abs() < 0.001 && (point.1 - actual.1).abs() < 0.001);
            }
            let mut edits = Edits::new(size);
            edits.crop = cropped;
            let a = (353.3, 561.8);
            let b = (810.6, 148.1);
            let gesture = Gesture {
                origin: proj.project(a),
                view: proj,
                action: Action::Draw,
            };
            gesture.apply(&mut edits, Tool::Cover, proj.project(b));
            assert_eq!(
                edits.covers[0],
                Area {
                    left: 353,
                    right: 811,
                    top: 148,
                    bottom: 562
                }
            );
            gesture.apply(&mut edits, Tool::Arrow, proj.project(b));
            assert!((edits.arrows[0].tip.0 - b.0).abs() < 0.001);
            let view = Projection::new(canvas, Area::full(size), turns);
            let edge = view.rect(edits.crop).right_bottom();
            let action = Action::at(Tool::Crop, view, cropped, edge);
            assert!(matches!(action, Action::Resize(1, 1)));
            let resize = Gesture {
                origin: edge,
                view,
                action,
            };
            resize.apply(&mut edits, Tool::Crop, edge - vec2(40., 40.));
            let (w, h) = edits.crop.size();
            assert!(w < cropped.size().0 && h < cropped.size().1);
            let start = view.rect(edits.crop).center();
            let gesture = Gesture {
                origin: start,
                view,
                action: Action::Move,
            };
            gesture.apply(&mut edits, Tool::Crop, pos2(-100., -100.));
            assert_eq!(edits.crop.size(), (w, h));
            assert_eq!(edits.crop.clamp(view.bounds), Some(edits.crop));
        }
    }
}
