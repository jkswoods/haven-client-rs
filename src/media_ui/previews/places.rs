use super::*;

fn world((lat, lon): (f64, f64), zoom: u8) -> (f64, f64) {
    let n = f64::from(1u32 << zoom);
    let lat = lat.clamp(-85.05112878, 85.05112878).to_radians();
    (
        (lon + 180.) / 360. * n,
        (1. - lat.tan().asinh() / std::f64::consts::PI) * n * 0.5,
    )
}

impl Panel<'_> {
    pub(super) fn maps(
        &self,
        state: &mut State,
        info: &media::Card,
        place: &Place,
        access: &Access,
    ) {
        let b = self.area();
        let p = self.p;
        let point = place.coordinates();
        let title = if place.name.is_empty() {
            if info.title.is_empty() || info.title == "Google Maps" {
                "Shared coordinates"
            } else {
                &info.title
            }
        } else {
            &place.name
        };
        let copy_value = point.as_deref().unwrap_or(title);
        let box_width = b.width() - 36.;
        let title_box = rect(b.left(), b.top(), box_width, 23.);
        self.text(title_box, title, 17.5, p.text, true, 1);
        if self.hit("map-title", title_box, title).clicked() {
            open(self.ui, self.url)
        }
        let subtitle = if let Some(origin) = &place.origin {
            format!("From {origin}")
        } else if let Some(pt) = point.as_ref() {
            if place.is_centre && !place.name.is_empty() {
                format!("Map centre  ·  {pt}")
            } else {
                pt.clone()
            }
        } else if !info.detail.is_empty() {
            info.detail.clone()
        } else {
            "Choose a travel mode below".into()
        };
        self.text(
            rect(b.left(), b.top() + 22., box_width, 19.),
            &subtitle,
            12.5,
            p.secondary,
            false,
            1,
        );
        if self.icon(
            "coordinates",
            rect(b.right() - 30., b.top() + 4., 30., 30.),
            i::COPY,
            if point.is_some() {
                "Copy coordinates"
            } else {
                "Copy address"
            },
        ) {
            self.copy(state, copy_value)
        }
        let map = rect(b.left(), b.top() + 49., b.width(), b.height() - 92.);
        if let Some(coords) = place.point.filter(|_| matches!(access, Access::Allowed)) {
            self.map_view(state, map, place, coords);
        } else {
            let has_image = if let Some(src) = info.images.first() {
                self.image(map, src, 640, 8).is_some()
            } else {
                false
            };
            if !has_image {
                self.draw.rect_filled(map, 8, p.input);
                w::icon(
                    &self.draw,
                    map.center() - eg::vec2(0., 23.),
                    i::MAP_PIN,
                    30.,
                    self.ink,
                );
            }
            let cta = eg::Rect::from_center_size(
                map.center() + eg::vec2(0., 17.),
                eg::vec2(map.width().min(182.), 33.),
            );
            if has_image {
                self.draw.rect_filled(cta, 7, p.card);
            }
            if point.is_some() {
                self.extra(cta, state, access, "Explore map")
            } else if self.button(
                "locate",
                cta,
                i::EXTERNAL_LINK,
                "Find on Maps",
                "Open this place in Google Maps",
                true,
            ) {
                open(self.ui, self.url)
            }
        }
        let mode = *state.mode.get_or_insert(place.mode);
        let y = b.bottom() - 33.;
        let width = if b.width() < 335. { 34. } else { 122. };
        let modes_width = (b.width() - width - 6.).min(321.);
        let step = modes_width / 4.;
        self.draw
            .rect_filled(rect(b.left(), y, modes_width, 33.), 7, p.input);
        for (n, label) in ["Drive", "Walk", "Transit", "Bike"].iter().enumerate() {
            let control = rect(b.left() + n as f32 * step + 1., y + 1., step - 2., 31.);
            let r = self.hit(
                ("mode", n),
                control,
                &format!("Get {} directions", MODES[n]),
            );
            if r.hovered() || mode == n {
                self.draw.rect_filled(
                    control,
                    6,
                    if mode == n {
                        self.ink.gamma_multiply(0.18)
                    } else {
                        p.hover
                    },
                );
            }
            let color = if mode == n { self.ink } else { p.secondary };
            if step < 55. {
                w::icon(
                    &self.draw,
                    control.center(),
                    [i::CAR, i::FOOTPRINTS, i::TRAIN_FRONT, i::BIKE][n],
                    16.,
                    color,
                );
            } else {
                self.centred(control, label, 12., color);
            }
            if r.clicked() {
                state.mode = Some(n)
            }
        }
        if self.button(
            "directions",
            rect(b.right() - width, y, width, 33.),
            i::MOVE_UP_RIGHT,
            "Directions",
            "Open directions in Google Maps",
            true,
        ) {
            open(self.ui, &place.directions(mode))
        }
    }

    fn map_view(&self, state: &mut State, area: eg::Rect, place: &Place, coords: (f64, f64)) {
        let zoom = state.zoom.unwrap_or(place.zoom);
        let centre = world(coords, zoom);
        let draw = self
            .draw
            .with_clip_rect(area.intersect(self.draw.clip_rect()));
        draw.rect_filled(area, 7, self.p.input);
        let response = self
            .ui
            .interact(area, self.id.with("pan"), eg::Sense::drag());
        if response.dragged() {
            state.pan = (state.pan + response.drag_delta())
                .clamp(eg::Vec2::splat(-2048.), eg::Vec2::splat(2048.));
            state.dragged = Some(Instant::now());
        }
        let dragging = response.dragged();
        response.on_hover_cursor(if dragging {
            eg::CursorIcon::Grabbing
        } else {
            eg::CursorIcon::Grab
        });
        let moving = state
            .dragged
            .is_some_and(|t| t.elapsed() < Duration::from_millis(145));
        if moving {
            self.ui
                .ctx()
                .request_repaint_after(Duration::from_millis(155))
        }
        let point = area.center() + state.pan;
        let mut failed = false;
        let mut loading = false;
        let tile_x = centre.0.floor() as i32;
        let tile_y = centre.1.floor() as i32;
        let origin = point - eg::vec2(centre.0.fract() as f32, centre.1.fract() as f32) * 256.;
        let min = (area.min - origin) / 256.;
        let max = (area.max - origin) / 256.;
        // Fetch only tiles currently visible and only once a pan has settled.
        for x in min.x.floor() as i32..max.x.ceil() as i32 {
            for y in min.y.floor() as i32..max.y.ceil() as i32 {
                let tile_area = eg::Rect::from_min_size(
                    origin + eg::vec2(x as f32, y as f32) * 256.,
                    eg::Vec2::splat(256.),
                );
                let Some(tile) = Tile::new(zoom, tile_x + x, tile_y + y) else {
                    continue;
                };
                if !tile_area.intersects(draw.clip_rect()) {
                    continue;
                }
                match self
                    .app
                    .media
                    .tile(self.ui.ctx(), tile, self.visible && !moving)
                {
                    Load::Ready(tex) => {
                        draw.image(tex.id(), tile_area, rect(0., 0., 1., 1.), C::WHITE)
                    }
                    Load::Waiting => {
                        loading = true;
                        continue;
                    }
                    Load::Failed(_) => {
                        failed = true;
                        continue;
                    }
                };
            }
        }
        if !place.is_centre || place.name.is_empty() {
            draw.circle_filled(point, 5., C::from_black_alpha(70));
            let pin = point - eg::vec2(0., 14.);
            draw.circle_filled(pin, 12., C::WHITE);
            draw.circle_filled(pin, 10., C::from_rgb(218, 49, 66));
            draw.add(eg::Shape::convex_polygon(
                vec![point, point - eg::vec2(9., 12.), point + eg::vec2(9., -12.)],
                C::from_rgb(218, 49, 66),
                eg::Stroke::NONE,
            ));
            draw.circle_filled(pin, 4., C::WHITE);
        }
        for (n, (glyph, tip)) in [
            (i::PLUS, "Zoom in"),
            (i::MINUS, "Zoom out"),
            (i::COMPASS, "Centre here"),
        ]
        .into_iter()
        .enumerate()
        {
            let control = rect(
                area.right() - 37.,
                area.top() + 8. + n as f32 * 33.,
                29.,
                29.,
            );
            self.draw.rect_filled(control, 6, self.p.card);
            if self.icon(("map-control", n), control, glyph, tip) {
                match n {
                    0 if zoom < 18 => {
                        state.zoom = Some(zoom + 1);
                        state.pan *= 2.;
                    }
                    1 if zoom > 3 => {
                        state.zoom = Some(zoom - 1);
                        state.pan *= 0.5;
                    }
                    2 => {
                        state.zoom = None;
                        state.pan = eg::Vec2::ZERO;
                    }
                    _ => {}
                }
            }
        }
        let credit = rect(area.right() - 169., area.bottom() - 19., 169., 19.);
        draw.rect_filled(credit, 0, C::from_black_alpha(193));
        self.centred(credit, "© OpenStreetMap contributors", 10.5, C::WHITE);
        if self
            .hit(
                "attribution",
                credit,
                "OpenStreetMap attribution and licence",
            )
            .clicked()
        {
            open(self.ui, "https://www.openstreetmap.org/copyright")
        }
        if failed || loading {
            let status = rect(
                area.left() + 7.,
                area.top() + 7.,
                if failed { 99. } else { 88. },
                25.,
            );
            draw.rect_filled(status, 5, self.p.card);
            if failed {
                if self.button(
                    "retry-map",
                    status,
                    i::REFRESH_CW,
                    "Retry map",
                    "Retry missing tiles",
                    false,
                ) {
                    self.app.media.retry_tiles()
                }
            } else {
                self.centred(status, "Loading…", 11., self.p.secondary)
            }
        }
    }
}
