use super::*;

impl Panel<'_> {
    pub(super) fn spotify(
        &mut self,
        state: &mut State,
        info: &media::Card,
        item: &Music,
        data: Option<&Data>,
        access: &Access,
    ) {
        let song = match data {
            Some(Data::Spotify(track)) => Some(track),
            _ => None,
        };
        let p = self.p;
        let b = self.area();
        let small = b.width() < 343.;
        let bottom = b.bottom() - 32.;
        let url = item.url();
        let side = if small {
            (b.width() * 0.40).min(118.)
        } else {
            (b.width() * 0.39).min(152.)
        };
        let cover = rect(b.left(), b.top(), side, side);
        let art = song
            .and_then(|s| s.art.as_ref())
            .or_else(|| info.images.first());
        if let Some(source) = art {
            // Spotify artwork is displayed intact, without cropping or badges.
            match self
                .app
                .media
                .image(self.ui.ctx(), source, None, 640, self.visible)
            {
                Load::Ready(tex) => {
                    let ratio = side / tex.size_vec2().max_elem().max(1.);
                    let fitted =
                        eg::Rect::from_center_size(cover.center(), tex.size_vec2() * ratio);
                    self.draw.image(
                        tex.id(),
                        fitted,
                        eg::Rect::from_min_max(eg::Pos2::ZERO, eg::pos2(1., 1.)),
                        C::WHITE,
                    );
                    if self.hit("art", cover, "Open on Spotify").clicked() {
                        open(self.ui, &url)
                    }
                }
                Load::Failed(reason) => {
                    if self.button("retry-art", cover, i::REFRESH_CW, "Retry", &reason, false) {
                        self.app.media.retry(source)
                    }
                }
                Load::Waiting => {
                    self.draw.rect_filled(cover, 6, p.input);
                }
            }
        } else {
            self.draw
                .rect_filled(cover, 7, self.ink.gamma_multiply(0.12));
            w::icon(&self.draw, cover.center(), i::HEADPHONES, 33., self.ink);
        }

        let x = cover.right() + if small { 11. } else { 18. };
        let y = b.top();
        let width = b.right() - x;
        let title = song.map_or_else(
            || info.title.trim_end_matches(" | Spotify"),
            |music| music.title.as_str(),
        );
        let title = if title.is_empty() {
            "Open on Spotify"
        } else {
            title
        };
        let byline = info.detail.trim_start_matches("Listen to ");
        let tracks = state.article && item.kind == "album" && !matches!(access, Access::Paused);
        if tracks {
            let body = rect(x, y, width, bottom - y - 9.);
            let query = Query::Tracks(item.id.clone());
            match self.app.media.lookup(&query, self.visible) {
                Load::Ready(data) => {
                    if let Data::Tracks(album) = data.as_ref() {
                        self.tracks(state, body, album)
                    }
                }
                Load::Waiting => {
                    self.text(
                        body,
                        "Finding tracks on MusicBrainz…",
                        13.,
                        p.secondary,
                        false,
                        3,
                    );
                }
                Load::Failed(_) => {
                    self.text(
                        rect(x, y, width, 78.),
                        "No track list available from MusicBrainz.",
                        13.,
                        p.secondary,
                        false,
                        4,
                    );
                    if self.button(
                        "track-retry",
                        rect(x, y + 82., width.min(105.), 31.),
                        i::REFRESH_CW,
                        "Retry",
                        "Retry MusicBrainz",
                        false,
                    ) {
                        self.app.media.retry_lookup(&query)
                    }
                }
            }
        } else {
            let kind = item.kind.to_ascii_uppercase();
            self.text(rect(x, y + 2., width, 18.), &kind, 11.5, self.ink, true, 1);
            let headline = rect(x, y + 25., width, if small { 58. } else { 60. });
            let height = self.text(
                headline,
                title,
                if small { 15.5 } else { 21. },
                p.text,
                true,
                if small { 3 } else { 2 },
            );
            if self
                .hit("album-title", rect(x, headline.top(), width, height), title)
                .clicked()
            {
                open(self.ui, &url)
            }
            let start = headline.top() + height + 5.;
            let room = (bottom - 49. - start).max(1.);
            if room > 17. && !byline.is_empty() && byline != title {
                self.text(
                    rect(x, start, width, room),
                    byline,
                    13.,
                    p.secondary,
                    false,
                    (room / 17.).floor().clamp(1., 3.) as usize,
                );
            }
            let extra = rect(
                if small { b.left() } else { x },
                bottom - 42.,
                if small { b.width() } else { width }.min(196.),
                32.,
            );
            if song.is_none() {
                self.extra(extra, state, access, "Load Spotify details")
            } else if item.kind == "album" {
                if self.button(
                    "show-tracks",
                    extra,
                    i::MUSIC_2,
                    "Browse tracks",
                    "Find this album on MusicBrainz. Only the public album link is sent.",
                    false,
                ) {
                    state.article = true;
                }
            } else if self.button(
                "copy-title",
                extra,
                i::COPY,
                "Copy title",
                "Copy the title as plain text",
                false,
            ) {
                self.copy(state, title)
            }
        }
        let open_width = if b.width() < 230. { 33. } else { 144. };
        if self.button(
            "listen",
            rect(b.right() - open_width, bottom, open_width, 32.),
            i::PLAY,
            "Open Spotify",
            "Listen on Spotify",
            true,
        ) {
            open(self.ui, &url)
        }
        let width = (b.width() - open_width - 8.).min(174.);
        let toggle = rect(b.left(), bottom, width, 32.);
        if tracks {
            if self.button(
                "back",
                toggle,
                i::ARROW_LEFT,
                "Album",
                "Return to album overview",
                false,
            ) {
                state.article = false
            }
        } else if self.button(
            "uri",
            toggle,
            i::LINK,
            "Copy Spotify URI",
            "Copy the Spotify URI",
            false,
        ) {
            self.copy(state, &item.uri())
        }
    }

    fn tracks(&self, state: &mut State, b: eg::Rect, album: &Album) {
        let p = self.p;
        let n = album.tracks.len();
        state.slide = state.slide.min(n - 1);
        let track = &album.tracks[state.slide];
        let head = rect(b.left(), b.top(), b.width(), 19.);
        let source = format!("{}   ·   MusicBrainz", album.title);
        self.text(head, &source, 12., self.ink, true, 1);
        if self
            .hit("track-source", head, "View album on MusicBrainz")
            .clicked()
        {
            open(
                self.ui,
                &format!("https://musicbrainz.org/release/{}", album.id),
            )
        }
        let nav = rect(b.left(), b.bottom() - 32., b.width().min(170.), 32.);
        let name = rect(b.left(), head.bottom() + 6., b.width(), 45.);
        let h = self.text(name, &track.title, 16., p.text, true, 2);
        let artist = if track.artist.is_empty() {
            &album.artist
        } else {
            &track.artist
        };
        let more = if track.seconds == 0 {
            artist.clone()
        } else {
            format!("{}   ·   {}", artist, video::timecode(track.seconds))
        };
        self.text(
            rect(b.left(), name.top() + h + 4., b.width(), 20.),
            &more,
            12.5,
            p.secondary,
            false,
            1,
        );
        let search = format!("{artist} {}", track.title);
        if self
            .hit(
                "track",
                rect(b.left(), name.top(), b.width(), h + 23.),
                "Find this song on Spotify",
            )
            .clicked()
        {
            open(self.ui, &Music::search(&search))
        }
        self.draw.rect_filled(nav, 7, p.input);
        let narrow = nav.width() < 116.;
        let label = if narrow {
            format!("{}/{n}", state.slide + 1)
        } else {
            format!("{} of {n}", state.slide + 1)
        };
        self.centred(nav, &label, 12., p.text);
        if self.icon(
            "previous-track",
            rect(nav.left(), nav.top(), 27., 32.),
            i::CHEVRON_LEFT,
            "Previous track",
        ) {
            state.slide = (state.slide + n - 1) % n
        }
        if self.icon(
            "next-track",
            rect(nav.right() - 27., nav.top(), 27., 32.),
            i::CHEVRON_RIGHT,
            "Next track",
        ) {
            state.slide = (state.slide + 1) % n
        }
        if b.width() > nav.width() + 40.
            && self.icon(
                "copy-track",
                rect(nav.right() + 6., nav.top(), 32., 32.),
                i::COPY,
                "Copy artist and song",
            )
        {
            self.copy(state, &format!("{artist} — {}", track.title))
        }
    }
}
