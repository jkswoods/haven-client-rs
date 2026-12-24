use super::*;

pub(super) fn timecode(seconds: u32) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds % 3600 / 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}
impl Panel<'_> {
    fn poster(
        &self,
        b: eg::Rect,
        source: Option<&str>,
        link: &str,
        youtube: bool,
        duration: Option<&str>,
    ) {
        let mut loaded = false;
        if let Some(src) = source {
            loaded = self.image(b, src, 768, 9).is_some();
        } else {
            self.draw.rect_filled(b, 9, self.p.rail);
            for n in 0..15 {
                let x = b.center().x + (n as f32 - 7.) * (b.width() / 18.);
                let amp = 0.16 + 0.15 * ((n as f32 * 1.8).cos() + 1.);
                self.draw.rect_filled(
                    rect(
                        x - 1.5,
                        b.center().y - amp * b.height() / 2.,
                        3.,
                        amp * b.height(),
                    ),
                    2,
                    self.ink.gamma_multiply(0.27),
                );
            }
        }
        let area = if !loaded && source.is_some() {
            rect(b.left(), b.bottom() - 38., b.width(), 38.)
        } else {
            b
        };
        let r = self.hit(
            "play-on-site",
            area,
            if youtube {
                "Play on YouTube"
            } else {
                "Play on TikTok"
            },
        );
        if r.clicked() {
            open(self.ui, link)
        }
        if loaded || source.is_none() {
            let c = b.center();
            let radius = 22. + self.hover(&r) * 2.;
            if youtube {
                self.draw.rect_filled(
                    eg::Rect::from_center_size(c, eg::vec2(radius * 2.7, radius * 1.89)),
                    10,
                    C::from_rgb(226, 24, 45),
                );
            } else {
                self.draw.circle_filled(c, radius, C::from_black_alpha(162));
                self.draw.circle_stroke(
                    c,
                    radius,
                    eg::Stroke::new(1_f32, C::from_white_alpha(142)),
                );
            }
            self.draw.add(eg::Shape::convex_polygon(
                vec![
                    c + eg::vec2(-5., -9.),
                    c + eg::vec2(10., 0.),
                    c + eg::vec2(-5., 9.),
                ],
                C::WHITE,
                eg::Stroke::NONE,
            ));
        } else {
            // The centre remains available to retry the poster. Keep the
            // separate action along the bottom visible, even without artwork.
            let centre = if duration.is_some() {
                area.left_center() + eg::vec2(16., 0.)
            } else {
                area.center()
            };
            self.draw
                .circle_filled(centre, 13., C::from_black_alpha(155));
            w::icon(&self.draw, centre, i::PLAY, 15., C::WHITE);
        }
        if let Some(time) = duration {
            let width = (w::text_width(self.ui, time, font(11.5, true)) + 14.).min(b.width() - 8.);
            let badge = rect(b.right() - 7. - width, b.bottom() - 27., width, 20.);
            self.draw.rect_filled(badge, 5, C::from_black_alpha(193));
            self.centred(badge, time, 11.5, C::WHITE);
        }
    }
    pub(super) fn youtube(&self, state: &mut State, info: &media::Card, id: &str, start: u32) {
        let b = self.area();
        let p = self.p;
        let secs = state.seconds.unwrap_or(start);
        let time = timecode(secs);
        let link = links::youtube_link(id, secs);
        let narrow = self.rect.width() < 432.;
        let height = if narrow {
            (b.width() * 9. / 16.).min(157.)
        } else {
            b.height() - 42.
        };
        let w = if narrow {
            b.width()
        } else {
            (height * 16. / 9.).min(b.width() * 0.52)
        };
        let poster = rect(b.left(), b.top(), w, height);
        let fallback = format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg");
        let src = info.images.first().unwrap_or(&fallback);
        self.poster(poster, Some(src), &link, true, None);
        let (x, y, width, rows) = if narrow {
            (b.left(), poster.bottom() + 9., b.width(), 2)
        } else {
            (
                poster.right() + 16.,
                poster.top() + 4.,
                b.right() - poster.right() - 16.,
                4,
            )
        };
        let title = if info.title.is_empty() {
            "Watch on YouTube"
        } else {
            info.title.trim_end_matches(" - YouTube")
        };
        let title_box = rect(x, y, width, if narrow { 44. } else { 86. });
        let h = self.text(
            title_box,
            title,
            if narrow { 15.5 } else { 17. },
            p.text,
            true,
            rows,
        );
        if self
            .hit("video-title", rect(x, y, width, h), title)
            .clicked()
        {
            open(self.ui, &link)
        }
        let by = y + h + 7.;
        self.text(
            rect(x, by, width, 20.),
            &info.detail,
            13.,
            p.secondary,
            false,
            1,
        );
        let bottom = b.bottom() - 32.;
        let controls = rect(
            b.left(),
            bottom,
            if b.width() < 300. { 122. } else { 143. },
            32.,
        );
        self.draw.rect_filled(controls, 7, p.input);
        let minus = rect(controls.left() + 2., bottom + 2., 28., 28.);
        let plus = rect(controls.right() - 30., bottom + 2., 28., 28.);
        if self.icon("earlier", minus, i::MINUS, "Start 10 seconds earlier") {
            state.seconds = Some(secs.saturating_sub(10))
        }
        if self.icon("later", plus, i::PLUS, "Start 10 seconds later") {
            state.seconds = Some((secs + 10).min(links::MAX_SECONDS))
        }
        let stamp = rect(minus.right(), bottom, plus.left() - minus.right(), 32.);
        self.centred(stamp, &time, 13., p.text);
        if self
            .hit(
                "reset-time",
                stamp,
                if secs == 0 {
                    "Restore shared time"
                } else {
                    "Start from the beginning"
                },
            )
            .clicked()
        {
            state.seconds = Some(if secs == 0 { start } else { 0 })
        }
        let share = rect(
            controls.right() + 7.,
            bottom,
            if b.width() >= 410. { 132. } else { 32. },
            32.,
        );
        if self.button(
            "timed-copy",
            share,
            i::LINK,
            "Copy timed link",
            "Copy link at this start time",
            false,
        ) {
            self.copy(state, &link)
        }
        let width = (b.right() - share.right() - 6.).min(137.);
        let action = rect(b.right() - width, bottom, width, 32.);
        let play = if width < 111. {
            "Play".into()
        } else if secs > 0 {
            format!("Play at {time}")
        } else {
            "Watch video".into()
        };
        if self.button(
            "watch",
            action,
            i::PLAY,
            &play,
            "Watch on YouTube from this time",
            true,
        ) {
            open(self.ui, &link)
        }
    }

    pub(super) fn tiktok(
        &mut self,
        state: &mut State,
        info: &media::Card,
        author: &str,
        id: &str,
        data: Option<&Data>,
        access: &Access,
    ) {
        let clip = match data {
            Some(Data::TikTok(clip)) => Some(clip),
            _ => None,
        };
        let p = self.p;
        let b = self.area();
        let w = (b.height() * 9. / 16.).min(b.width() * 0.39);
        let poster = rect(b.left(), b.top(), w, b.height());
        let link = links::tiktok_link(author, id);
        let image = clip
            .and_then(|v| v.poster.as_deref())
            .or_else(|| info.images.first().map(String::as_str));
        let duration = clip
            .filter(|v| v.seconds > 0 && v.seconds <= u64::from(links::MAX_SECONDS))
            .map(|v| timecode(v.seconds as u32));
        self.poster(poster, image, &link, false, duration.as_deref());
        let x = poster.right() + 14.;
        let y = b.top() + 2.;
        let width = b.right() - x;
        let user = format!("@{author}");
        let creator = rect(x, y, width, 24.);
        let r = self.hit("creator", creator, &format!("View {user} on TikTok"));
        self.text(
            creator,
            &user,
            17.,
            if r.hovered() { self.ink } else { p.text },
            true,
            1,
        );
        if r.clicked() {
            open(self.ui, &format!("https://www.tiktok.com/@{author}"))
        }
        let by = clip
            .map(|v| v.creator.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&info.title);
        self.text(rect(x, y + 24., width, 18.), by, 12.5, p.muted, false, 1);
        let caption = clip
            .map(|v| v.title.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&info.detail);
        let footer = b.bottom() - 32.;
        let details = clip.is_some();
        let text_end = if details { footer - 61. } else { footer - 8. };
        let full = state.article;
        let area = rect(
            x,
            y + 50.,
            width,
            if full {
                footer - y - 56.
            } else {
                text_end - y - 50.
            },
        );
        if full {
            self.scroll_text(area, caption, "caption-text")
        } else {
            let limit = (area.height() / 17.5).floor().max(1.) as usize;
            self.text(area, caption, 14., p.secondary, false, limit);
            if !caption.is_empty() && self.hit("caption", area, "Read full caption").clicked() {
                state.article = true
            }
            if let Some(video) = clip {
                self.video_stats(rect(x, footer - 57., width, 53.), video);
            }
        }
        let watch_width = if width >= 245. { 110. } else { 32. };
        if self.button(
            "open-video",
            rect(b.right() - watch_width, footer, watch_width, 32.),
            i::PLAY,
            "Watch",
            "Open on TikTok",
            true,
        ) {
            open(self.ui, &link)
        }
        let more = rect(x, footer, (width - watch_width - 7.).min(150.), 32.);
        if full || details {
            let label = if full { "Back" } else { "Caption" };
            if !caption.is_empty()
                && self.button(
                    "read-caption",
                    more,
                    if full {
                        i::ARROW_LEFT
                    } else {
                        i::MESSAGE_CIRCLE
                    },
                    label,
                    label,
                    false,
                )
            {
                state.article = !state.article;
            }
        } else {
            self.extra(more, state, access, "Load clip details")
        }
    }
    fn video_stats(&self, b: eg::Rect, clip: &Video) {
        if !clip.sound.is_empty() {
            w::icon(
                &self.draw,
                b.min + eg::vec2(7., 10.),
                i::MUSIC_2,
                14.,
                self.ink,
            );
            self.text(
                rect(b.left() + 20., b.top(), b.width() - 20., 20.),
                &clip.sound,
                12.5,
                self.p.secondary,
                false,
                1,
            );
        }
        let mut x = b.left();
        for (icon, n, name) in [
            (i::PLAY, clip.views, "plays"),
            (i::HEART, clip.likes, "likes"),
            (i::MESSAGE_CIRCLE, clip.comments, "comments"),
        ] {
            if n == 0 {
                continue;
            }
            let text = count(n);
            let width = w::text_width(self.ui, &text, font(12.5, true)) + 24.;
            if x + width > b.right() {
                break;
            }
            let area = rect(x, b.bottom() - 28., width, 24.);
            w::icon(
                &self.draw,
                area.left_center() + eg::vec2(7., 0.),
                icon,
                14.,
                self.p.muted,
            );
            self.text(
                rect(x + 20., area.top(), width - 20., 24.),
                &text,
                12.5,
                self.p.secondary,
                true,
                1,
            );
            self.ui
                .interact(area, self.id.with(name), eg::Sense::hover())
                .on_hover_text(format!("{n} {name}"));
            x += width + 11.;
        }
    }
}
