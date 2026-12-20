use super::*;

impl Panel<'_> {
    pub(super) fn twitch(
        &self,
        state: &mut State,
        info: &media::Card,
        resource: &Twitch,
        data: Option<&Data>,
        access: &Access,
    ) {
        let b = self.area();
        let p = self.p;
        let wide = self.rect.width() >= 420.;
        let channel = resource.channel();
        let feed = match data {
            Some(Data::Twitch(stream)) => Some(stream),
            _ => None,
        };
        let videos = feed.map_or(&[][..], |f| f.videos.as_slice());
        let total = videos.len();
        state.slide = state.slide.min(total.saturating_sub(1));
        let selected = videos.get(state.slide);
        let live = selected.is_some_and(|v| v.live);
        let name = feed
            .map(|s| s.name.as_str())
            .filter(|s| !s.is_empty())
            .or(channel)
            .unwrap_or(if matches!(resource, Twitch::Video(..)) {
                "Twitch video"
            } else {
                "Twitch clip"
            });
        let avatar = rect(b.left(), b.top(), 36., 36.);
        if let Some(src) = feed.and_then(|f| f.avatar.as_deref()) {
            self.image(avatar, src, 96, 18);
        } else {
            self.draw
                .rect_filled(avatar, 18, self.ink.gamma_multiply(0.13));
            w::icon(&self.draw, avatar.center(), i::RADIO, 20., self.ink);
        }
        let mut right = b.right();
        if let Some(user) = channel {
            let w = if wide { 108. } else { 32. };
            right -= w;
            if self.button(
                "schedule",
                rect(right, b.top() + 2., w, 32.),
                i::CALENDAR_CLOCK,
                "Schedule",
                "View the channel schedule on Twitch",
                false,
            ) {
                open(self.ui, &format!("https://www.twitch.tv/{user}/schedule"))
            }
            right -= 6.;
        }
        let mast = rect(
            avatar.right() + 10.,
            b.top(),
            right - avatar.right() - 10.,
            37.,
        );
        self.text(
            rect(mast.left(), mast.top(), mast.width(), 20.),
            name,
            16.,
            p.text,
            true,
            1,
        );
        let fans = feed.map_or(0, |f| f.fans);
        let context = if fans > 0 {
            format!("{} followers", count(fans))
        } else {
            match resource {
                Twitch::Video(..) => "Recorded stream",
                Twitch::Clip(..) => "Shared clip",
                _ => "Channel",
            }
            .into()
        };
        self.text(
            rect(mast.left(), mast.top() + 21., mast.width(), 17.),
            &context,
            12.,
            p.muted,
            false,
            1,
        );
        if let Some(user) = channel {
            if self
                .hit("channel", mast, "Open channel on Twitch")
                .clicked()
            {
                open(self.ui, &format!("https://www.twitch.tv/{user}"))
            }
        }

        let y = b.top() + 47.;
        let bottom = b.bottom() - 32.;
        let height = bottom - y - 11.;
        let poster = if wide {
            rect(
                b.left(),
                y,
                (height * 16. / 9.).min(b.width() * 0.52),
                height,
            )
        } else {
            rect(
                b.left(),
                y,
                b.width(),
                (b.width() * 9. / 16.).min(height - 75.),
            )
        };
        let mut destination = selected.map_or_else(|| self.url.to_owned(), |v| v.link.clone());
        let at = if let Twitch::Video(_, start) = resource {
            let time = state.seconds.unwrap_or(*start);
            destination = resource.at(time);
            Some(time)
        } else {
            None
        };
        let source = selected
            .and_then(|v| v.picture.as_ref())
            .or_else(|| info.images.first());
        if let Some(url) = source {
            if self.image(poster, url, 768, 8).is_some()
                && self
                    .hit("watch-poster", poster, "Watch on Twitch")
                    .clicked()
            {
                open(self.ui, &destination)
            }
        } else {
            self.draw
                .rect_filled(poster, 8, self.ink.gamma_multiply(0.11));
            w::icon(&self.draw, poster.center(), i::CLAPPERBOARD, 31., self.ink)
        }
        let duration = selected.map_or(0, |v| v.seconds);
        if live || duration > 0 {
            let text = if live {
                "LIVE".to_owned()
            } else {
                video::timecode(duration)
            };
            let badge = rect(
                poster.left() + 8.,
                poster.top() + 8.,
                w::text_width(self.ui, &text, font(11.5, true)) + 16.,
                22.,
            );
            self.draw.rect_filled(
                badge,
                5,
                if live {
                    C::from_rgb(201, 24, 60)
                } else {
                    C::from_black_alpha(202)
                },
            );
            self.centred(badge, &text, 11.5, C::WHITE);
        }
        let copy = if wide {
            rect(
                poster.right() + 14.,
                y,
                b.right() - poster.right() - 14.,
                height,
            )
        } else {
            rect(
                b.left(),
                poster.bottom() + 7.,
                b.width(),
                bottom - poster.bottom() - 15.,
            )
        };
        let title = selected.map_or_else(
            || {
                if info.detail.is_empty() || !matches!(resource, Twitch::Channel(_)) {
                    info.title.trim_end_matches(" - Twitch")
                } else {
                    &info.detail
                }
            },
            |s| s.title.as_str(),
        );
        let title = if title.is_empty() {
            "Watch on Twitch"
        } else {
            title
        };
        let title_box = rect(copy.left(), copy.top(), copy.width(), copy.height() - 22.);
        let lines = ((title_box.height() / 19.).floor() as usize).clamp(1, 5);
        self.text(
            title_box,
            title,
            if wide { 15.5 } else { 14. },
            p.text,
            true,
            lines,
        );
        if self.hit("stream-title", title_box, title).clicked() {
            open(self.ui, &destination)
        }
        let caption = if live {
            "Live broadcast".to_owned()
        } else if let Some(s) = selected.filter(|v| v.views > 0) {
            format!("Video   ·   {} views", count(s.views))
        } else if selected.is_some() {
            "Video on Twitch".into()
        } else {
            String::new()
        };
        self.text(
            rect(copy.left(), copy.bottom() - 19., copy.width(), 19.),
            &caption,
            12.5,
            p.muted,
            false,
            1,
        );

        let watch_w = if b.width() < 248. { 32. } else { 120. };
        let watch = rect(b.right() - watch_w, bottom, watch_w, 32.);
        let label = if live { "Watch live" } else { "Watch" };
        if self.button("watch", watch, i::PLAY, label, "Open on Twitch", true) {
            open(self.ui, &destination)
        }
        let width = watch.left() - b.left() - 7.;
        if let Some(at) = at {
            let clock = rect(b.left(), bottom, width.min(154.), 32.);
            self.draw.rect_filled(clock, 7, p.input);
            self.centred(clock, &video::timecode(at), 12.5, p.text);
            if self.icon(
                "earlier",
                rect(clock.left(), bottom, 27., 32.),
                i::MINUS,
                "10 seconds earlier",
            ) {
                state.seconds = Some(at.saturating_sub(10))
            }
            if self.icon(
                "later",
                rect(clock.right() - 27., bottom, 27., 32.),
                i::PLUS,
                "10 seconds later",
            ) {
                state.seconds = Some((at + 10).min(links::MAX_SECONDS))
            }
            if watch.left() - clock.right() > 46.
                && self.icon(
                    "copy-time",
                    rect(clock.right() + 6., bottom, 32., 32.),
                    i::LINK,
                    "Copy timed link",
                )
            {
                self.copy(state, &destination)
            }
        } else if feed.is_none() {
            self.extra(
                rect(b.left(), bottom, width.min(188.), 32.),
                state,
                access,
                if wide {
                    "Load Twitch details"
                } else {
                    "Details"
                },
            );
        } else {
            let mut left = b.left();
            if total > 1 {
                let nav = rect(left, bottom, width.min(120.), 32.);
                self.draw.rect_filled(nav, 7, p.input);
                if self.icon(
                    "previous",
                    rect(left, bottom, 29., 32.),
                    i::CHEVRON_LEFT,
                    "Previous video",
                ) {
                    state.slide = (state.slide + total - 1) % total
                }
                if self.icon(
                    "next",
                    rect(nav.right() - 29., bottom, 29., 32.),
                    i::CHEVRON_RIGHT,
                    "Next video",
                ) {
                    state.slide = (state.slide + 1) % total
                }
                self.centred(nav, &format!("{} / {total}", state.slide + 1), 12.5, p.text);
                left = nav.right() + 7.;
            }
            let gap = watch.left() - left - 7.;
            if let Some(user) = channel.filter(|_| gap >= 32.) {
                if self.button(
                    "chat",
                    rect(left, bottom, gap.min(120.), 32.),
                    i::MESSAGES_SQUARE,
                    "Open chat",
                    "Open the channel chat on Twitch",
                    false,
                ) {
                    open(
                        self.ui,
                        &format!("https://www.twitch.tv/popout/{user}/chat"),
                    )
                }
            }
        }
    }
}
