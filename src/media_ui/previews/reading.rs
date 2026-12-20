use super::*;

impl Panel<'_> {
    fn related(&self, region: eg::Rect, names: &[String], projects: bool) {
        let mut x = region.left();
        for (n, tag) in names.iter().enumerate() {
            let width = w::text_width(self.ui, tag, font(12., true)) + 20.;
            if x + width > region.right() {
                continue;
            }
            let bounds = rect(x, region.top(), width, 24.);
            let hint = if projects {
                format!("Browse {tag} projects on GitHub")
            } else {
                format!("Look up {tag} on Urban Dictionary")
            };
            let r = self.hit(("related", n), bounds, &hint);
            let alpha = if r.hovered() || r.has_focus() {
                0.24
            } else {
                0.10
            };
            self.draw
                .rect_filled(bounds, 12, self.ink.gamma_multiply(alpha));
            self.centred(bounds, tag, 12., self.ink);
            if r.clicked() {
                let url = if projects {
                    format!("https://github.com/topics/{tag}")
                } else {
                    links::word_link(tag)
                };
                open(self.ui, &url);
            }
            x += width + 6.;
        }
    }

    pub(super) fn github(
        &mut self,
        state: &mut State,
        info: &media::Card,
        repo: &Repo,
        data: Option<&Data>,
        access: &Access,
    ) {
        let github = match data {
            Some(Data::Github(g)) => Some(g),
            _ => None,
        };
        let b = self.area();
        let p = self.p;
        let left = b.left();
        let top = b.top() + 3.;
        let bottom = b.bottom() - 32.;
        let topic = github.and_then(|g| g.topic.as_ref());
        let wide = b.width() >= 365.;
        let name = if let Some((pull, n)) = repo.thread {
            format!("{}   {} #{n}", repo.slug, if pull { "PR" } else { "Issue" })
        } else {
            repo.slug.clone()
        };
        let avatar = rect(left, top, 43., 43.);
        if let Some(src) = github.and_then(|g| g.avatar.as_deref()) {
            self.image(avatar, src, 96, 10);
        } else {
            self.draw
                .rect_filled(avatar, 10, self.ink.gamma_multiply(0.12));
            w::icon(&self.draw, avatar.center(), i::CODE, 22., self.ink);
        }
        let title = rect(left + 54., top - 1., b.width() - 54., 24.);
        let r = self.hit("repository", title, &format!("Open {}", repo.slug));
        self.text(
            title,
            &name,
            if wide { 18. } else { 15. },
            if r.hovered() { self.ink } else { p.text },
            true,
            1,
        );
        if r.clicked() {
            open(self.ui, &format!("https://github.com/{}", repo.slug))
        }
        let mut meta = Vec::new();
        if let Some(issue) = topic {
            meta.extend([
                issue.state.to_uppercase(),
                format!("@{}", issue.author),
                format!("{} comments", issue.comments),
            ]);
        } else if let Some(repo) = github {
            for s in [&repo.language, &repo.license, &repo.branch] {
                if !s.is_empty() {
                    meta.push(s.clone())
                }
            }
        } else {
            meta.push("Repository".into())
        }
        self.text(
            rect(left + 54., top + 24., b.width() - 54., 19.),
            &meta.join("   ·   "),
            12.5,
            p.secondary,
            false,
            1,
        );
        let article = rect(left, top + 53., b.width(), bottom - top - 60.);
        if state.article && github.is_some() {
            if let Some(issue) = topic {
                self.scroll_text(
                    article,
                    if issue.body.is_empty() {
                        &issue.title
                    } else {
                        &issue.body
                    },
                    "issue-body",
                );
            } else {
                let key = Query::Readme(repo.slug.clone());
                match self.app.media.lookup(&key, self.visible) {
                    Load::Ready(data) => {
                        if let Data::Readme(text) = data.as_ref() {
                            self.scroll_text(article, text, "readme")
                        }
                    }
                    Load::Failed(reason) => {
                        if self.button(
                            "retry-readme",
                            rect(left, article.top() + 4., article.width().min(148.), 30.),
                            i::REFRESH_CW,
                            "Retry README",
                            &reason,
                            false,
                        ) {
                            self.app.media.retry_lookup(&key)
                        }
                    }
                    Load::Waiting => {
                        self.text(article, "Loading README…", 13., p.muted, false, 1);
                    }
                }
            }
        } else {
            let summary = if let Some(issue) = topic {
                &issue.title
            } else if repo.thread.is_some() {
                &info.title
            } else if let Some(data) = github {
                &data.summary
            } else if !info.detail.is_empty() {
                &info.detail
            } else {
                &info.title
            };
            let h = self.text(
                article,
                summary,
                14.,
                p.secondary,
                false,
                if wide { 2 } else { 4 },
            );
            let link = rect(
                left,
                article.top(),
                article.width(),
                h.min(article.height()),
            );
            if !summary.is_empty() && self.hit("summary", link, summary).clicked() {
                open(self.ui, self.url)
            }
            if let Some(g) = github.filter(|_| repo.thread.is_none() && article.height() >= h + 30.)
            {
                self.related(
                    rect(left, article.top() + h + 8., b.width(), 24.),
                    &g.tags,
                    true,
                );
            }
        }
        let copy_width = if wide { 112. } else { 32. };
        let copy_area = rect(b.right() - copy_width, bottom, copy_width, 32.);
        let clone = format!("https://github.com/{}.git", repo.slug);
        if self.button(
            "clone",
            copy_area,
            i::COPY,
            "Copy clone",
            "Copy HTTPS clone URL",
            false,
        ) {
            self.copy(state, &clone)
        }
        let room = copy_area.left() - left - 7.;
        if let Some(g) = github {
            let read_width = if room < 204. { 32. } else { 104. };
            let read = rect(copy_area.left() - 7. - read_width, bottom, read_width, 32.);
            let label = if state.article {
                "Overview"
            } else if topic.is_some() {
                "Details"
            } else {
                "README"
            };
            if self.button(
                "article",
                read,
                if state.article {
                    i::ARROW_LEFT
                } else {
                    i::FILE_TEXT
                },
                label,
                label,
                true,
            ) {
                state.article = !state.article
            }
            self.repo_stats(g, repo, rect(left, bottom, read.left() - left - 6., 32.));
        } else {
            self.extra(
                rect(left, bottom, room.min(172.), 32.),
                state,
                access,
                "Load project details",
            )
        }
    }
    fn repo_stats(&self, g: &Repository, repo: &Repo, b: eg::Rect) {
        let mut x = b.left();
        for (path, value, icon, label) in [
            ("stargazers", g.stars, i::STAR, "stars"),
            ("forks", g.forks, i::GIT_FORK, "forks"),
        ] {
            let text = count(value);
            let width = w::text_width(self.ui, &text, font(13., true)) + 26.;
            if x + width > b.right() {
                break;
            }
            let bounds = rect(x, b.top(), width, b.height());
            let r = self.hit(path, bounds, &format!("{value} {label}"));
            let color = if r.hovered() {
                self.ink
            } else {
                self.p.secondary
            };
            w::icon(
                &self.draw,
                bounds.left_center() + eg::vec2(9., 0.),
                icon,
                16.,
                if path == "stargazers" && !crate::theme::light(self.p.card) {
                    C::from_rgb(246, 193, 101)
                } else {
                    color
                },
            );
            self.text(
                rect(x + 23., b.top(), width - 23., b.height()),
                &text,
                13.,
                color,
                true,
                1,
            );
            if r.clicked() {
                open(self.ui, &format!("https://github.com/{}/{path}", repo.slug))
            }
            x += width + 10.;
        }
    }

    pub(super) fn urban(
        &mut self,
        state: &mut State,
        info: &media::Card,
        term: &str,
        definition: Option<u64>,
        data: Option<&Data>,
        access: &Access,
    ) {
        let entries = match data {
            Some(Data::Word(list)) => list.as_slice(),
            _ => &[],
        };
        let n = entries.len();
        let index = state
            .definition
            .or_else(|| entries.iter().position(|d| Some(d.id) == definition))
            .unwrap_or_default()
            .min(n.saturating_sub(1));
        let entry = entries.get(index);
        let p = self.p;
        let b = self.area();
        let left = b.left();
        let top = b.top();
        let bottom = b.bottom() - 32.;
        let title_width = b.width() - if n > 1 { 113. } else { 0. };
        self.text(
            rect(left, top, title_width, 33.),
            term,
            if title_width < 129. { 19. } else { 23. },
            p.text,
            true,
            1,
        );
        self.draw.rect_filled(
            rect(
                left,
                top + 33.,
                title_width.min(w::text_width(self.ui, term, font(23., true))),
                3.,
            ),
            2,
            self.ink,
        );
        if n > 1 {
            let prev = rect(b.right() - 104., top + 2., 28., 28.);
            let next = rect(b.right() - 28., top + 2., 28., 28.);
            self.centred(
                rect(prev.right(), prev.top(), 48., 28.),
                &format!("{}/{}", index + 1, n),
                12.,
                p.secondary,
            );
            if self.icon(
                "previous-definition",
                prev,
                i::CHEVRON_LEFT,
                "Previous definition",
            ) {
                state.definition = Some((index + n - 1) % n);
                state.example = false;
            }
            if self.icon("next-definition", next, i::CHEVRON_RIGHT, "Next definition") {
                state.definition = Some((index + 1) % n);
                state.example = false;
            }
        }
        let example = state.example && entry.is_some_and(|d| !d.example.is_empty());
        let body = if let Some(d) = entry {
            if example {
                &d.example
            } else {
                &d.text
            }
        } else if !info.detail.is_empty() {
            &info.detail
        } else {
            "Choose a definition to see its meaning and examples."
        };
        let mut area = rect(left, top + 49., b.width(), bottom - top - 59.);
        if let Some(d) = entry.filter(|d| !example && !d.related.is_empty()) {
            // Use spare space for related words. A long definition gets
            // the whole reading area instead of losing lines to controls.
            let height = self
                .draw
                .layout(
                    body.to_owned(),
                    font(14., false),
                    p.secondary,
                    (b.width() - 10.).max(1.),
                )
                .size()
                .y;
            if height + 36. <= area.height() {
                area.max.y = area.top() + height + 5.;
                self.related(
                    rect(left, area.top() + height + 10., b.width(), 24.),
                    &d.related,
                    false,
                );
            }
        }
        self.scroll_text(area, body, ("definition-body", index, example));
        if let Some(d) = entry {
            self.entry_footer(state, b, d, example, body)
        } else {
            self.extra(
                rect(left, bottom, b.width().min(190.), 32.),
                state,
                access,
                "Load definitions",
            )
        }
    }
    fn entry_footer(
        &self,
        state: &mut State,
        b: eg::Rect,
        entry: &Definition,
        example: bool,
        body: &str,
    ) {
        let y = b.bottom() - 32.;
        let copy = rect(b.right() - 31., y, 31., 31.);
        if self.icon("copy-definition", copy, i::COPY, "Copy displayed text") {
            self.copy(state, body)
        }
        let mut right = copy.left() - 5.;
        if !entry.example.is_empty() {
            let width = if b.width() < 267. { 34. } else { 112. };
            let label = if example { "Definition" } else { "Example" };
            right -= width;
            if self.button(
                "example",
                rect(right, y, width, 32.),
                if example {
                    i::ARROW_LEFT
                } else {
                    i::MESSAGE_SQUARE
                },
                label,
                label,
                true,
            ) {
                state.example = !example
            }
        }
        let mut by = if entry.author.is_empty() {
            "Community definition".to_owned()
        } else {
            format!("by {}", entry.author)
        };
        if entry.up > 0 || entry.down > 0 {
            by.push_str(&format!(
                "    ↑ {}   ↓ {}",
                count(entry.up),
                count(entry.down)
            ))
        }
        let author = rect(b.left(), y, right - b.left() - 6., 32.);
        self.text(author, &by, 12., self.p.muted, false, 1);
        if self.hit("definition-source", author, &by).clicked() {
            if let Some(mut src) = media::external(self.url) {
                if entry.id != 0 {
                    let term = src
                        .query_pairs()
                        .find(|(k, _)| k == "term")
                        .map(|(_, s)| s.into_owned())
                        .unwrap_or_default();
                    src.query_pairs_mut()
                        .clear()
                        .append_pair("term", &term)
                        .append_pair("defid", &entry.id.to_string());
                }
                open(self.ui, src.as_str());
            }
        }
    }
}
