use super::*;

impl Panel<'_> {
    /// Only handle arrow keys while the pager itself owns keyboard focus.
    /// A gallery next to the composer must never take over text navigation.
    pub(super) fn pager(
        &self,
        state: &mut State,
        pages: usize,
        buttons: [eg::Rect; 2],
        over_photo: bool,
    ) {
        let mut move_forward = None;
        for (next, b) in [false, true].into_iter().zip(buttons) {
            let label = match (over_photo, next) {
                (true, false) => "Previous screenshot",
                (true, true) => "Next screenshot",
                (false, false) => "Previous games",
                (false, true) => "Next games",
            };
            let response = self.hit(("page", next), b, label);
            let amount = self.hover(&response);
            let colour = if over_photo {
                self.draw.circle_filled(
                    b.center(),
                    b.width() * 0.5,
                    C::from_black_alpha((172. + amount * 58.) as u8),
                );
                if response.has_focus() {
                    self.draw.circle_stroke(
                        b.center(),
                        b.width() * 0.5,
                        eg::Stroke::new(1.5_f32, C::WHITE),
                    );
                }
                C::WHITE
            } else {
                self.draw
                    .rect_filled(b, 7, self.ink.gamma_multiply(0.14 * amount));
                self.p.secondary.lerp_to_gamma(self.ink, amount)
            };
            w::icon(
                &self.draw,
                b.center(),
                if next {
                    i::CHEVRON_RIGHT
                } else {
                    i::CHEVRON_LEFT
                },
                18.,
                colour,
            );
            if response.clicked() {
                response.request_focus();
                move_forward = Some(next);
            }
            if response.has_focus() {
                self.ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        response.id,
                        eg::EventFilter {
                            horizontal_arrows: true,
                            ..Default::default()
                        },
                    )
                });
                self.ui.input_mut(|keys| {
                    if keys.consume_key(eg::Modifiers::NONE, eg::Key::ArrowRight) {
                        move_forward = Some(true);
                    } else if keys.consume_key(eg::Modifiers::NONE, eg::Key::ArrowLeft) {
                        move_forward = Some(false);
                    }
                });
            }
        }
        if let Some(next) = move_forward {
            state.slide = (state.slide + if next { 1 } else { pages - 1 }) % pages;
            self.ui.ctx().request_repaint();
        }
    }
    pub(super) fn gallery(
        &self,
        state: &mut State,
        b: eg::Rect,
        images: &[String],
        game: Option<&Game>,
    ) -> Option<Action> {
        if images.is_empty() {
            self.draw.rect_filled(b, 9, self.p.input);
            w::icon(&self.draw, b.center(), i::GAMEPAD_2, 36., self.ink);
            return None;
        }
        let n = images.len();
        let side = if n > 1 && b.width() >= 420. {
            (b.height() - 15.) / 4. * 16. / 9.
        } else {
            0.
        };
        let width = if side > 0. {
            b.width() - side - 6.
        } else {
            b.width()
        };
        let main = rect(b.left(), b.top(), width, b.height());
        state.slide = state.slide.min(n - 1);
        let index = state.slide;
        let image = self.artwork(main, &images[index], media::GALLERY_PREVIEW, 8, true);
        if image.is_none() {
            self.draw
                .with_clip_rect(main.intersect(self.draw.clip_rect()))
                .text(
                    main.center() + eg::vec2(0., 25.),
                    eg::Align2::CENTER_CENTER,
                    format!("Screenshot {} / {n}", index + 1),
                    font(12., true),
                    self.p.muted,
                );
        }
        if side > 0. {
            // Only the selected image and the four visible thumbnails enter
            // the media queue, even for a store listing with dozens of shots.
            let start = (index / 4 * 4).min(n.saturating_sub(4));
            let h = (b.height() - 15.) / 4.;
            for (j, url) in images.iter().enumerate().skip(start).take(4) {
                let thumb = rect(
                    b.right() - side,
                    b.top() + (j - start) as f32 * (h + 5.),
                    side,
                    h,
                );
                let texture = if j == index {
                    image.clone()
                } else {
                    match self.app.media.artwork(
                        self.ui,
                        thumb,
                        url,
                        media::GALLERY_THUMB,
                        self.visible,
                    ) {
                        Load::Ready(texture) => Some(texture),
                        Load::Waiting | Load::Failed(_) => None,
                    }
                };
                if let Some(tex) = &texture {
                    w::picture(&self.draw, thumb, tex, 5);
                } else {
                    self.draw.rect_filled(thumb, 5, self.p.input);
                    w::icon(&self.draw, thumb.center(), i::IMAGE, 15., self.p.muted);
                }
                let r = self.hit(("thumb", j), thumb, &format!("Show screenshot {}", j + 1));
                if j == index || r.hovered() || r.has_focus() {
                    self.draw.rect_stroke(
                        thumb,
                        5,
                        eg::Stroke::new(2_f32, if j == index { self.ink } else { C::WHITE }),
                        eg::StrokeKind::Inside,
                    );
                } else if texture.is_some() {
                    self.draw.rect_filled(thumb, 5, C::from_black_alpha(51));
                }
                if r.clicked() {
                    state.slide = j;
                    self.ui.ctx().request_repaint();
                }
            }
        }
        if n > 1 {
            let y = main.center().y - 15.;
            self.pager(
                state,
                n,
                [
                    rect(main.left() + 8., y, 30., 30.),
                    rect(main.right() - 38., y, 30., 30.),
                ],
                true,
            );
            let pages = rect(main.right() - 69., main.bottom() - 30., 61., 22.);
            self.draw.rect_filled(pages, 6, C::from_black_alpha(180));
            self.centred(pages, &format!("{} / {n}", index + 1), 12., C::WHITE);
        }
        if image.is_some() {
            let area = if n > 1 {
                main.shrink2(eg::vec2(40., 0.))
            } else {
                main
            };
            let r = self
                .hit("zoom", area, "View larger")
                .on_hover_cursor(eg::CursorIcon::ZoomIn);
            if r.hovered() || r.has_focus() {
                let center = main.left_bottom() + eg::vec2(24., -20.);
                self.draw
                    .circle_filled(center, 14., C::from_black_alpha(190));
                w::icon(&self.draw, center, i::ZOOM_IN, 16., C::WHITE);
            }
            if r.clicked() {
                let slides = images
                    .iter()
                    .map(|url| media::Slide::Gallery {
                        preview: url.clone(),
                        original: game.and_then(|g| g.originals.get(url).cloned()),
                    })
                    .collect();
                return Some(Action::View(Viewer {
                    motion: crate::motion::Photo::from_tile(self.ui, main, Some(r.id)),
                    slides,
                    current: index,
                    pan: eg::Vec2::ZERO,
                    zoom: 1.,
                }));
            }
        }
        None
    }

    pub(super) fn steam(
        &self,
        state: &mut State,
        info: &media::Card,
        id: u32,
        data: Option<&Data>,
        access: &Access,
    ) -> Option<Action> {
        let game = match data {
            Some(Data::Game(game)) => Some(game),
            _ => None,
        };
        let b = self.area();
        let narrow = b.width() < 340.;
        let w = b.width();
        let left = b.left();
        let top = b.top();
        let p = self.p;
        let title = game.map_or(info.title.as_str(), |g| &g.title);
        let title = title.strip_suffix(" on Steam").unwrap_or(title);
        let title = if title.is_empty() {
            format!("Steam game {id}")
        } else {
            title.into()
        };
        let price = game.filter(|g| !g.price.is_empty());
        let mut title_width = w;
        if let Some(game) = price {
            let text = if game.currency.is_empty() || narrow {
                game.price.clone()
            } else {
                format!("{}  {}", game.price, game.currency)
            };
            let value = w::text_width(self.ui, &text, font(14., true)) + 20.;
            let amount = value.min(w * 0.48);
            let tag = rect(b.right() - amount, top + 2., amount, 29.);
            self.draw
                .rect_filled(tag, 6, p.success.gamma_multiply(0.13));
            self.centred(tag, &text, 14., p.success);
            let tip = if game.original.is_empty() {
                text
            } else {
                format!("Was {}   ·   {text}", game.original)
            };
            if self.hit("price", tag, &tip).clicked() {
                open(self.ui, self.url)
            }
            title_width -= amount + 9.;
            if game.discount > 0 && title_width > 185. {
                let sale = rect(tag.left() - 54., tag.top(), 50., tag.height());
                self.draw.rect_filled(sale, 6, p.success);
                self.centred(sale, &format!("−{}%", game.discount), 13., p.bg);
                title_width -= 54.;
            }
        }
        let headline = rect(left, top, title_width, 25.);
        self.text(
            headline,
            &title,
            if narrow { 17. } else { 20. },
            p.text,
            true,
            1,
        );
        if self.hit("title", headline, &title).clicked() {
            open(self.ui, self.url)
        }
        let subtitle = game.map_or(info.detail.as_str(), |g| {
            if g.developer.is_empty() {
                &g.blurb
            } else {
                &g.developer
            }
        });
        self.text(
            rect(left, top + 25., title_width, 18.),
            subtitle,
            12.5,
            p.secondary,
            false,
            1,
        );
        let media = rect(left, top + 51., w, b.height() - 95.);
        let images = game
            .filter(|g| !g.gallery.is_empty())
            .map_or(&info.images, |g| &g.gallery);
        let action = if game.is_none() && matches!(access, Access::Loading) {
            self.gallery(state, media, &[], None)
        } else {
            self.gallery(state, media, images, game)
        };
        let store_w = if narrow { 33. } else { 108. };
        let y = b.bottom() - 33.;
        let store = rect(b.right() - store_w, y, store_w, 33.);
        if self.button(
            "store",
            store,
            i::EXTERNAL_LINK,
            "View store",
            "View on Steam",
            game.is_some(),
        ) {
            open(self.ui, self.url)
        }
        let reviews = rect(left, y, w - store_w - 8., 33.);
        if let Some(game) = game {
            self.rating(game, reviews, id)
        } else {
            self.extra(
                rect(left, y, reviews.width().min(216.), 33.),
                state,
                access,
                "Load price, reviews & photos",
            );
        }
        action
    }

    fn rating(&self, g: &Game, b: eg::Rect, id: u32) {
        let reviews = if g.total == 0 {
            g.blurb.clone()
        } else {
            let score = g
                .positive
                .map(|p| format!("{p}% positive"))
                .unwrap_or_else(|| g.reviews.clone());
            if b.width() >= 320. && !g.reviews.is_empty() {
                format!("{}   ·   {} reviews", g.reviews, count(g.total))
            } else {
                format!("{score}   ·   {}", count(g.total))
            }
        };
        let mut x = b.left();
        if let Some(pct) = g.positive {
            if b.width() >= 320. {
                let tag = rect(x, b.top() + 4., 51., 25.);
                self.draw.rect_filled(tag, 6, self.ink.gamma_multiply(0.13));
                self.centred(tag, &format!("{pct}%"), 13., self.ink);
                x += 60.;
            }
        }
        let tip = if g.total > 0 {
            format!("{}   ·   {} user reviews", g.reviews, g.total)
        } else {
            g.blurb.clone()
        };
        let r = self.hit("reviews", b, &tip);
        self.text(
            rect(x, b.top(), b.right() - x, b.height()),
            if g.total == 0 && !g.reviews.is_empty() {
                &g.reviews
            } else {
                &reviews
            },
            13.,
            if r.hovered() {
                self.ink
            } else {
                self.p.secondary
            },
            true,
            1,
        );
        if r.clicked() {
            open(
                self.ui,
                &format!("https://store.steampowered.com/app/{id}/#app_reviews_hash"),
            )
        }
    }
}
