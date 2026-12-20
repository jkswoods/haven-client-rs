use super::*;

impl Panel<'_> {
    pub(super) fn post(
        &mut self,
        state: &mut State,
        info: &media::Card,
        post: &Post,
    ) -> Option<Action> {
        let p = self.p;
        let b = self.area();
        let author = info.social.as_deref();
        let handle = author
            .map(|s| s.handle.as_str())
            .filter(|h| !h.is_empty())
            .unwrap_or(&post.author);
        let name = author
            .map(|s| s.name.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| info.title.trim_end_matches(" on X"));
        let text = author
            .map(|s| s.text.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&info.detail);
        let avatar = rect(b.left(), b.top(), 38., 38.);
        if let Some(photo) = author.and_then(|a| a.photo.as_deref()) {
            self.image(avatar, photo, 96, 19);
        } else {
            self.draw
                .circle_filled(avatar.center(), 19., self.ink.gamma_multiply(0.14));
            w::icon(&self.draw, avatar.center(), i::AT_SIGN, 19., self.ink);
        }
        let mixed = !text.is_empty() && !info.images.is_empty();
        let button = if b.width() < 315. { 32. } else { 105. };
        let head = rect(
            avatar.right() + 11.,
            b.top(),
            b.width() - 49. - if mixed { button + 6. } else { 0. },
            39.,
        );
        let name = if name.is_empty() { handle } else { name };
        self.text(
            rect(head.left(), head.top(), head.width(), 21.),
            name,
            15.,
            p.text,
            true,
            1,
        );
        if handle != "i" {
            self.text(
                rect(head.left(), head.top() + 21., head.width(), 18.),
                &format!("@{handle}"),
                12.5,
                p.muted,
                false,
                1,
            );
            if self
                .hit("profile", head, &format!("View @{handle} on X"))
                .clicked()
            {
                open(self.ui, &format!("https://x.com/{handle}"))
            }
        }
        if mixed
            && self.button(
                "post-body",
                rect(b.right() - button, b.top() + 3., button, 32.),
                if state.article {
                    i::IMAGES
                } else {
                    i::FILE_TEXT
                },
                if state.article { "Media" } else { "Read post" },
                if state.article {
                    "Show attached media"
                } else {
                    "Read and select post text"
                },
                false,
            )
        {
            state.article = !state.article;
        }
        let y = b.bottom() - 32.;
        let width = if b.width() < 324. { 32. } else { 114. };
        let visit = rect(b.right() - width, y, width, 32.);
        if self.button(
            "visit",
            visit,
            i::EXTERNAL_LINK,
            "View on X",
            "Open post on X",
            true,
        ) {
            open(self.ui, &post.url())
        }
        let mut end = visit.left() - 7.;
        if !text.is_empty() {
            end -= 32.;
            if self.icon(
                "copy-text",
                rect(end, y, 32., 32.),
                i::COPY,
                "Copy post text",
            ) {
                self.copy(state, text)
            }
        }
        let mut left = b.left();
        if let Some(user) = author {
            for (value, (glyph, label)) in user.counts.iter().zip([
                (i::MESSAGE_CIRCLE, "replies"),
                (i::ROTATE_CW, "reposts"),
                (i::HEART, "likes"),
                (i::CHART_NO_AXES_COLUMN, "views"),
            ]) {
                let Some(n) = value else { continue };
                let label_text = count(*n);
                let w = w::text_width(self.ui, &label_text, font(12., true)) + 23.;
                if left + w > end {
                    break;
                }
                let box_ = rect(left, y, w, 32.);
                w::icon(
                    &self.draw,
                    box_.left_center() + eg::vec2(7., 0.),
                    glyph,
                    14.,
                    p.muted,
                );
                self.text(
                    rect(left + 19., y, w - 19., 32.),
                    &label_text,
                    12.,
                    p.secondary,
                    true,
                    1,
                );
                self.ui
                    .interact(box_, self.id.with(label), eg::Sense::hover())
                    .on_hover_text(format!("{n} {label}"));
                left += w + 10.;
            }
        }
        let content = rect(b.left(), b.top() + 50., b.width(), y - b.top() - 61.);
        if state.article || info.images.is_empty() {
            let body = if text.is_empty() {
                "This post has no public text preview. Open it on X to see more."
            } else {
                text
            };
            self.scroll_text(content, body, "post-copy");
            return None;
        }
        if !state.initial_photo {
            state.slide = post.photo.min(info.images.len() - 1);
            state.initial_photo = true;
        }
        let media = if !mixed {
            content
        } else if content.width() >= 410. {
            let width = content.width() * 0.48;
            let copy = rect(
                content.left() + width + 15.,
                content.top(),
                content.width() - width - 15.,
                content.height(),
            );
            self.text(
                copy,
                text,
                14.,
                p.secondary,
                false,
                (copy.height() / 18.).floor() as usize,
            );
            rect(content.left(), content.top(), width, content.height())
        } else {
            let h = self.text(
                rect(content.left(), content.top(), content.width(), 54.),
                text,
                14.,
                p.secondary,
                false,
                3,
            );
            rect(
                content.left(),
                content.top() + h + 10.,
                content.width(),
                content.height() - h - 10.,
            )
        };
        self.gallery(state, media, &info.images, None)
    }

    pub(super) fn thread(
        &mut self,
        state: &mut State,
        info: &media::Card,
        thread: &ThreadLink,
    ) -> Option<Action> {
        let p = self.p;
        let b = self.area();
        let short = format!("https://redd.it/{}", thread.id);
        let sub = thread.community.as_deref();
        let community = sub.map_or_else(|| "Reddit thread".into(), |name| format!("r/{name}"));
        let top = rect(b.left(), b.top(), b.width() - 37., 28.);
        let has_image = !info.images.is_empty();
        let can_switch = has_image && !info.detail.is_empty();
        let room = if can_switch {
            top.width() - 44.
        } else {
            top.width()
        };
        let width = (w::text_width(self.ui, &community, font(13., true)) + 24.).min(room);
        let chip = rect(top.left(), top.top(), width, 28.);
        self.draw
            .rect_filled(chip, 14, self.ink.gamma_multiply(0.13));
        self.text(
            chip.shrink2(eg::vec2(11., 0.)),
            &community,
            13.,
            self.ink,
            true,
            1,
        );
        if let Some(sub) = sub {
            if self
                .hit("sub", chip, "Browse community on Reddit")
                .clicked()
            {
                open(self.ui, &format!("https://www.reddit.com/r/{sub}/"))
            }
        }
        if self.icon(
            "short-link",
            rect(b.right() - 29., b.top(), 29., 28.),
            i::LINK,
            "Copy short link to the post",
        ) {
            self.copy(state, &short)
        }
        let raw = info.title.trim_end_matches(" - Reddit");
        let maybe = raw
            .split_once(": ")
            .filter(|(label, _)| label.eq_ignore_ascii_case(&community));
        let title = maybe.map_or(raw, |(_, t)| t);
        let title = if title.is_empty() || title == "Reddit" {
            "Open the discussion on Reddit"
        } else {
            title
        };
        let y = b.bottom() - 32.;
        let narrow = b.width() < 352.;
        let available = rect(b.left(), b.top() + 37., b.width(), y - b.top() - 48.);
        let gallery = has_image && !state.article;
        let mut area = available;
        let mut action = None;
        if gallery && !narrow {
            let width = (area.width() * 0.40).min(181.);
            let cover = rect(b.right() - width, area.top(), width, area.height());
            action = self.gallery(state, cover, &info.images, None);
            area.max.x = cover.left() - 11.;
        }
        let h = self.text(
            area,
            title,
            if narrow { 15. } else { 17. },
            p.text,
            true,
            if narrow && gallery {
                2
            } else if narrow {
                4
            } else {
                3
            },
        );
        if self
            .hit(
                "thread-title",
                rect(area.left(), area.top(), area.width(), h),
                title,
            )
            .clicked()
        {
            open(self.ui, self.url)
        }
        let body = rect(
            area.left(),
            area.top() + h + 6.,
            area.width(),
            area.height() - h - 7.,
        );
        if gallery && narrow {
            action = self.gallery(state, body, &info.images, None);
        } else if !info.detail.is_empty() && body.height() > 17. {
            self.scroll_text(body, &info.detail, "thread-text")
        }
        if can_switch {
            let switch = rect(
                chip.right() + 7.,
                chip.top(),
                (top.right() - chip.right() - 7.).min(98.),
                28.,
            );
            if self.button(
                "switch",
                switch,
                if state.article {
                    i::IMAGES
                } else {
                    i::FILE_TEXT
                },
                if state.article { "Gallery" } else { "Text" },
                "Switch between post and gallery",
                false,
            ) {
                state.article = !state.article
            }
        }
        let width = if narrow { 33. } else { 135. };
        let comments = rect(b.right() - width, y, width, 32.);
        let sort = rect(
            b.left(),
            y,
            (comments.left() - b.left() - 7.).min(212.),
            32.,
        );
        self.draw.rect_filled(sort, 7, p.input);
        let options = [
            ("Best", "best", "Reddit’s recommended comments first"),
            ("Top", "top", "Highest-rated comments first"),
            ("New", "new", "Most recent comments first"),
        ];
        let w = sort.width() / 3.;
        let mut order = state.mode.unwrap_or(0).min(2);
        for (n, (label, _, hint)) in options.iter().enumerate() {
            let option = rect(sort.left() + n as f32 * w, y, w, 32.);
            let r = self.hit(("order", n), option, hint);
            if r.clicked() {
                order = n;
                state.mode = Some(n)
            }
            if n == order || r.hovered() {
                self.draw.rect_filled(
                    option.shrink(1.),
                    6,
                    if n == order {
                        self.ink.gamma_multiply(0.16)
                    } else {
                        p.hover
                    },
                );
            }
            self.centred(
                option,
                label,
                12.,
                if n == order { self.ink } else { p.secondary },
            );
        }
        if !has_image && info.detail.is_empty() && body.height() >= 18. {
            let hint = if thread.comment.is_some() {
                "Linked comment"
            } else {
                options[order].2
            };
            let lines = if narrow && body.height() >= 36. { 2 } else { 1 };
            self.text(
                rect(
                    body.left(),
                    body.top(),
                    body.width(),
                    body.height().min(36.),
                ),
                hint,
                13.,
                p.muted,
                false,
                lines,
            );
        }
        if self.button(
            "comments",
            comments,
            i::MESSAGE_CIRCLE,
            "Comments",
            "Open sorted comments on Reddit",
            true,
        ) {
            open(self.ui, &thread.url(options[order].1))
        }
        action
    }
}
