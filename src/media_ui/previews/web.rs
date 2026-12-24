//! Ordinary links use the same permission gate, controls and lightbox as
//! provider cards. A single image gets the whole slot, not a cropped mosaic.
use super::*;

impl Panel<'_> {
    pub(super) fn web(&self, info: &media::Card) -> Option<Action> {
        let b = self.area();
        let mut copy = b;
        let mut action = None;
        if !info.images.is_empty() {
            let width = (b.width() * 0.36).min(177.);
            let art = b.with_min_x(b.right() - width);
            copy.max.x = art.left() - 12.;
            let total = info.images.len();
            for (index, src) in info.images.iter().enumerate() {
                let tile = match total {
                    1 => art,
                    2 => rect(
                        art.left(),
                        art.top() + index as f32 * (art.height() + 4.) / 2.,
                        width,
                        (art.height() - 4.) / 2.,
                    ),
                    _ => {
                        let x = art.left() + (index % 2) as f32 * (width + 4.) / 2.;
                        let y = art.top() + (index / 2) as f32 * (art.height() + 4.) / 2.;
                        rect(
                            x,
                            y,
                            if index == 2 && total == 3 {
                                width
                            } else {
                                (width - 4.) / 2.
                            },
                            (art.height() - 4.) / 2.,
                        )
                    }
                };
                if self.artwork(tile, src, 768, 7, total == 1).is_none() {
                    continue;
                }
                let r = self
                    .hit(("web-photo", index), tile, "View image")
                    .on_hover_cursor(eg::CursorIcon::ZoomIn);
                if r.hovered() || r.has_focus() {
                    self.draw
                        .circle_filled(tile.center(), 14., C::from_black_alpha(178));
                    w::icon(&self.draw, tile.center(), i::MAXIMIZE_2, 15., C::WHITE);
                }
                if r.clicked() {
                    action = Some(Action::View(Viewer {
                        motion: crate::motion::Photo::from_tile(self.ui, tile, Some(r.id)),
                        slides: info
                            .images
                            .iter()
                            .map(|src| media::Slide::Gallery {
                                preview: src.clone(),
                                original: Some(src.clone()),
                            })
                            .collect(),
                        current: index,
                        zoom: 1.,
                        pan: eg::Vec2::ZERO,
                    }));
                }
            }
        }

        let link = self.hit("web", copy, self.url);
        let title = if info.title.is_empty() {
            &info.host
        } else {
            &info.title
        };
        let h = self.text(
            copy,
            title,
            16.,
            if link.hovered() || link.has_focus() {
                self.ink
            } else {
                self.p.text
            },
            true,
            if copy.width() < 195. { 3 } else { 2 },
        );
        let rest = copy.with_min_y(copy.top() + h + 6.);
        if rest.height() >= 16. && !info.detail.eq_ignore_ascii_case(title) {
            self.text(
                rest,
                &info.detail,
                13.5,
                self.p.secondary,
                false,
                (rest.height() / 16.).floor() as usize,
            );
        }
        if link.clicked() {
            open(self.ui, self.url)
        }
        action
    }
}
