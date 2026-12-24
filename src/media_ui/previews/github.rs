use super::*;

impl Panel<'_> {
    pub(super) fn github_thread(
        &mut self,
        state: &mut State,
        info: &media::Card,
        (slug, pull, number): (&str, bool, u32),
        data: Option<&Data>,
        access: &Access,
    ) {
        let b = self.area();
        let p = self.p;
        let narrow = b.width() < 330.;
        let topic = match data {
            Some(Data::GithubThread(t)) => Some(t),
            _ => None,
        };
        let kind = if pull { "PR" } else { "Issue" };
        let reference = format!("{slug}#{number}");
        let project = format!("https://github.com/{slug}");
        let mut x = b.left();
        let y = b.top();
        if let Some(t) = topic {
            let color = match t.state {
                "Merged" => self.ink,
                "Open" => p.success,
                "Closed" => p.danger,
                _ => p.secondary,
            };
            let width = w::text_width(self.ui, t.state, font(12., true)) + 19.;
            let pill = rect(x, y + 1., width, 24.);
            self.draw.rect_filled(pill, 12, color.gamma_multiply(0.14));
            self.centred(pill, t.state, 12., color);
            x += width + 9.;
        }
        let copy = rect(b.right() - 28., y - 1., 28., 28.);
        if self.icon("reference", copy, i::COPY, &format!("Copy {reference}")) {
            self.copy(state, &reference);
        }
        let repo = rect(x, y, copy.left() - x - 6., 26.);
        let link = self.hit("repository", repo, &format!("Open {slug}"));
        let mut label = format!("{kind} #{number}  ·  {slug}");
        if w::text_width(self.ui, &label, font(12.5, true)) > repo.width() {
            label = format!("{kind} #{number}");
        }
        self.text(
            repo,
            &label,
            12.5,
            if link.hovered() {
                self.ink
            } else {
                p.secondary
            },
            true,
            1,
        );
        if link.clicked() {
            open(self.ui, &project)
        }

        let bottom = b.bottom() - 32.;
        let article = rect(b.left(), y + 32., b.width(), bottom - y - 40.);
        if let Some(thread) = topic.filter(|_| state.article) {
            self.scroll_text(article, &thread.body, "discussion");
        } else {
            let title = topic
                .map(|t| t.title.as_str())
                .or_else(|| info.title.split(" · ").next().filter(|s| !s.is_empty()))
                .unwrap_or(&label);
            let h = self.text(
                article,
                title,
                if narrow { 16. } else { 18. },
                p.text,
                true,
                if narrow { 3 } else { 2 },
            );
            if self
                .hit("thread-title", article.with_max_y(article.top() + h), title)
                .clicked()
            {
                open(self.ui, self.url)
            }
            let meta = article.top() + h + 5.;
            if let Some(thread) = topic {
                let by = if thread.author.is_empty() {
                    String::new()
                } else {
                    format!("@{}   ·   ", thread.author)
                };
                let comments = if thread.comments == 1 {
                    "1 comment".to_owned()
                } else {
                    format!("{} comments", count(thread.comments))
                };
                self.text(
                    rect(b.left(), meta, b.width(), 20.),
                    &format!("{by}{comments}"),
                    13.,
                    p.secondary,
                    false,
                    1,
                );
                let mut left = b.left();
                if meta + 44. <= article.bottom() + 1. {
                    for label in &thread.labels {
                        let width = w::text_width(self.ui, label, font(12., true)) + 16.;
                        if left + width > b.right() {
                            break;
                        }
                        let pill = rect(left, meta + 24., width, 21.);
                        self.draw.rect_filled(pill, 6, p.input);
                        self.centred(pill, label, 12., p.secondary);
                        left += width + 6.;
                    }
                }
            } else {
                self.text(
                    article.with_min_y(meta),
                    &info.detail,
                    13.,
                    p.secondary,
                    false,
                    2,
                );
            }
        }
        let width = if b.width() < 229. { 34. } else { 117. };
        let visit = rect(b.right() - width, bottom, width, 32.);
        let action = if pull { "Open PR" } else { "Open issue" };
        if self.button("open-thread", visit, i::EXTERNAL_LINK, action, action, true) {
            open(self.ui, self.url)
        }
        let room = visit.left() - b.left() - 7.;
        let Some(topic) = topic else {
            self.extra(
                rect(b.left(), bottom, room.min(152.), 32.),
                state,
                access,
                "Load details",
            );
            return;
        };
        let mut end = visit.left() - 7.;
        if !topic.body.is_empty() {
            let width = if pull && room < 258. {
                34.
            } else {
                108_f32.min(room)
            };
            end -= width;
            let caption = if state.article { "Overview" } else { "Details" };
            if self.button(
                "details",
                rect(end, bottom, width, 32.),
                if state.article {
                    i::ARROW_LEFT
                } else {
                    i::FILE_TEXT
                },
                caption,
                caption,
                false,
            ) {
                state.article = !state.article
            }
            end -= 7.;
        }
        if let Some((files, added, removed)) = topic.changes {
            let text = format!(
                "{} {}",
                count(files),
                if files == 1 { "file" } else { "files" }
            );
            let hint = format!("Files changed · {text}, +{added} −{removed}");
            let region = rect(b.left(), bottom, end - b.left(), 32.);
            let hit = self.hit("files", region, &hint);
            let ink = if hit.hovered() || hit.has_focus() {
                self.ink
            } else {
                p.secondary
            };
            let deltas = [
                (format!("+{}", count(added)), p.success),
                (format!("−{}", count(removed)), p.danger),
            ];
            let metrics = deltas.map(|(label, color)| {
                let width = w::text_width(self.ui, &label, font(12.5, true)) + 1.;
                (label, color, width)
            });
            let space = metrics[0].2 + metrics[1].2 + 12.;
            let label = if region.width() >= space + 95. {
                "Files changed"
            } else {
                &text
            };
            let width = w::text_width(self.ui, label, font(12.5, true)) + 2.;
            self.text(region, label, 12.5, ink, true, 1);
            let mut x = b.left() + width + 6.;
            if width + space <= region.width() {
                for (label, color, width) in metrics {
                    self.text(rect(x, bottom, width, 32.), &label, 12.5, color, true, 1);
                    x += width + 6.;
                }
            }
            if hit.clicked() {
                open(self.ui, &format!("{project}/pull/{number}/files"))
            }
        }
    }
}
