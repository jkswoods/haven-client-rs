use super::*;

const PER_PAGE: usize = 3;

impl Panel<'_> {
    pub(super) fn steam_tag(
        &self,
        state: &mut State,
        info: &media::Card,
        tag: &links::SteamTag,
        data: Option<&Data>,
        access: &Access,
    ) {
        let b = self.area();
        let p = self.p;
        let Some(Data::SteamTag(list)) = data else {
            let name = match tag {
                links::SteamTag::Name(_, label) => label,
                links::SteamTag::Id(_) if !info.title.is_empty() => &info.title,
                links::SteamTag::Id(_) => "Steam games",
            };
            self.text(
                rect(b.left(), b.top(), b.width(), 32.),
                name,
                20.,
                p.text,
                true,
                1,
            );
            let art = rect(b.left(), b.top() + 42., b.width(), b.height() - 88.);
            self.draw.rect_filled(art, 9, self.ink.gamma_multiply(0.07));
            if let Some(url) = info
                .images
                .first()
                .filter(|_| !matches!(access, Access::Loading))
            {
                self.artwork(art, url, 640, 9, true);
            } else {
                w::icon(
                    &self.draw,
                    art.center() - eg::vec2(0., 26.),
                    i::GAMEPAD_2,
                    38.,
                    self.ink,
                );
                let text = match access {
                    Access::Unavailable(..) => "Steam couldn’t load these games.",
                    Access::Loading => "Finding games on Steam…",
                    Access::Paused => "Game details are paused.",
                    _ => "Browse games, prices and player reviews.",
                };
                self.text_centre_wrapped(art, text);
            }
            let buttons = rect(b.left(), b.bottom() - 34., b.width(), 34.);
            let width = ((b.width() - 8.) * 0.5).min(148.);
            self.extra(
                buttons.with_max_x(b.left() + width),
                state,
                access,
                "Load games",
            );
            if self.button(
                "tag",
                buttons.with_min_x(b.right() - width),
                i::EXTERNAL_LINK,
                "Browse tag",
                "Browse this tag on Steam",
                false,
            ) {
                open(self.ui, self.url);
            }
            return;
        };
        let pages = list.games.len().div_ceil(PER_PAGE);
        state.slide = state.slide.min(pages.saturating_sub(1));
        let compact = b.width() < 295.;
        let mut end = b.right();
        if pages > 1 {
            let y = b.top() + 1.;
            let left = b.right() - if compact { 68. } else { 119. };
            end = left - 6.;
            self.pager(
                state,
                pages,
                [rect(left, y, 32., 32.), rect(b.right() - 32., y, 32., 32.)],
                false,
            );
            if !compact {
                self.centred(
                    rect(left + 32., y, 55., 32.),
                    &format!("{} / {pages}", state.slide + 1),
                    12.5,
                    p.secondary,
                );
            }
        }
        self.text(
            rect(b.left(), b.top(), end - b.left(), 34.),
            &list.name,
            if compact { 17. } else { 20. },
            p.text,
            true,
            1,
        );
        let h = (b.height() - 54.) / PER_PAGE as f32;
        for (index, game) in list
            .games
            .iter()
            .skip(state.slide * PER_PAGE)
            .take(PER_PAGE)
            .enumerate()
        {
            let row = rect(
                b.left(),
                b.top() + 42. + (h + 6.) * index as f32,
                b.width(),
                h,
            );
            let url = format!("https://store.steampowered.com/app/{}/", game.id);
            let wide = row.width() >= 400.;
            let cover_width = if compact {
                0.
            } else {
                (row.width() * 0.29).min((h - 10.) * 2.65)
            };
            let x = row.left() + if compact { 10. } else { cover_width + 16. };
            let right = row.right() - if wide { 39. } else { 10. };
            let target = row.with_min_x(x - 6.).with_max_x(right + 5.);
            let link = self.hit(
                ("open-game", game.id),
                target,
                &format!("Open {} on Steam", game.title),
            );
            let hot = self.hover(&link);
            self.draw
                .rect_filled(row, 9, p.input.lerp_to_gamma(p.hover, hot));
            if link.clicked() {
                open(self.ui, &url);
            }
            if wide
                && self.icon(
                    ("copy-game", game.id),
                    rect(row.right() - 36., row.center().y - 15., 30., 30.),
                    i::COPY,
                    "Copy game link",
                )
            {
                self.copy(state, &url);
            }
            if !compact {
                let cover = rect(row.left() + 5., row.top() + 5., cover_width, h - 10.);
                let ready = if let Some(src) = &game.cover {
                    self.artwork(cover, src, 320, 6, true).is_some()
                } else {
                    self.draw
                        .rect_filled(cover, 6, self.ink.gamma_multiply(0.08));
                    w::icon(&self.draw, cover.center(), i::GAMEPAD_2, 22., self.ink);
                    true
                };
                if ready
                    && self
                        .hit(("game-cover", game.id), cover, &game.title)
                        .clicked()
                {
                    open(self.ui, &url);
                }
            }
            self.text(
                rect(x, row.top() + 7., right - x, 23.),
                &game.title,
                14.5,
                p.text.lerp_to_gamma(self.ink, hot),
                true,
                1,
            );
            let bottom = row.bottom() - 30.;
            let mut edge = right;
            if !game.price.is_empty() {
                let price = &game.price;
                let width =
                    (w::text_width(self.ui, price, font(13., true)) + 2.).min((right - x) * 0.55);
                edge -= width;
                self.text(rect(edge, bottom, width, 22.), price, 13., p.text, true, 1);
                edge -= 8.;
            }
            if game.discount > 0 && edge - x >= 98. {
                edge -= 49.;
                let pill = rect(edge, bottom + 1., 49., 20.);
                self.draw
                    .rect_filled(pill, 5, p.success.gamma_multiply(0.15));
                self.centred(pill, &format!("−{}%", game.discount), 12., p.success);
                edge -= 8.;
            }
            let mut start = x;
            if let Some(score) = game.positive {
                let label = format!("{score}%");
                let width = w::text_width(self.ui, &label, font(12., true)) + 1.;
                self.text(
                    rect(start, bottom, width, 22.),
                    &label,
                    12.,
                    self.ink,
                    true,
                    1,
                );
                start += width + 6.;
            }
            if edge - start >= w::text_width(self.ui, &game.reviews, font(12., false)) + 1. {
                self.text(
                    rect(start, bottom, edge - start, 22.),
                    &game.reviews,
                    12.,
                    p.secondary,
                    false,
                    1,
                );
            }
        }
    }

    fn text_centre_wrapped(&self, art: eg::Rect, text: &str) {
        let mut job = eg::text::LayoutJob::simple(
            text.to_owned(),
            font(13., false),
            self.p.secondary,
            art.width() - 18.,
        );
        job.halign = eg::Align::Center;
        let galley = self.draw.layout_job(job);
        self.draw
            .galley(art.center() + eg::vec2(0., 7.), galley, self.p.secondary);
    }
}
