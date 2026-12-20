use super::*;

impl Panel<'_> {
    pub(super) fn workshop(
        &mut self,
        state: &mut State,
        info: &media::Card,
        id: u64,
        extra: Option<&Data>,
        access: &Access,
    ) -> Option<Action> {
        let item = match extra {
            Some(Data::Workshop(w)) => Some(w),
            _ => None,
        };
        let b = self.area();
        let p = self.p;
        let compact = b.width() < 345.;
        let title = item.map_or_else(
            || info.title.trim_start_matches("Steam Workshop::"),
            |g| g.name.as_str(),
        );
        let title = if title.is_empty() {
            "Workshop item"
        } else {
            title
        };
        let label = rect(b.left(), b.top(), b.width(), 24.);
        self.text(
            label,
            title,
            if compact { 16. } else { 19. },
            p.text,
            true,
            1,
        );
        if self.hit("item", label, title).clicked() {
            open(self.ui, &links::workshop_url(id))
        }
        let meta = rect(b.left(), label.bottom(), b.width(), 21.);
        if let Some(g) = item {
            let mut fields = vec![];
            if !g.app.is_empty() {
                fields.push(g.app.clone())
            }
            if !g.tag.is_empty() {
                fields.push(g.tag.clone())
            }
            if g.size > 0 {
                fields.push(if g.size < 1_000_000 {
                    format!("{} KB", g.size.div_ceil(1000))
                } else {
                    format!("{:.1} MB", g.size as f64 / 1_000_000.)
                })
            }
            let detail = fields.join("   ·   ");
            self.text(meta, &detail, 12.5, p.secondary, false, 1);
            if g.app_id > 0
                && self
                    .hit("game", meta, &format!("Open game on Steam   ·   {detail}"))
                    .clicked()
            {
                open(
                    self.ui,
                    &format!("https://store.steampowered.com/app/{}/", g.app_id),
                )
            }
        } else {
            let description = if info.detail.is_empty() {
                format!("Workshop item {id}")
            } else {
                info.detail.clone()
            };
            self.text(meta, &description, 12.5, p.secondary, false, 1);
        }
        let cover = rect(b.left(), b.top() + 51., b.width(), b.height() - 95.);
        let y = b.bottom() - 33.;
        let open_w = if compact { 33. } else { 105. };
        let view = rect(b.right() - open_w, y, open_w, 33.);
        if self.button(
            "visit",
            view,
            i::EXTERNAL_LINK,
            "View item",
            "Open in the Steam Workshop",
            true,
        ) {
            open(self.ui, &links::workshop_url(id))
        }
        let Some(g) = item else {
            self.extra(
                rect(b.left(), y, (b.width() - open_w - 8.).min(206.), 33.),
                state,
                access,
                "Load Workshop details",
            );
            return self.gallery(state, cover, &info.images, None);
        };
        let has_list = !g.items.is_empty();
        let mut right = view.left() - 6.;
        if has_list || !g.description.is_empty() {
            let label = if state.article {
                "Gallery".into()
            } else if has_list {
                format!("{} required", g.items.len())
            } else {
                "Details".into()
            };
            let width = if b.width() < 242. { 33. } else { 117. };
            right -= width;
            if self.button(
                "details",
                rect(right, y, width, 33.),
                if state.article { i::IMAGES } else { i::PUZZLE },
                &label,
                "Review item requirements and description",
                false,
            ) {
                state.article = !state.article
            }
        }
        let stats = rect(b.left(), y, right - b.left() - 6., 33.);
        let users = count(g.subscribers);
        if stats.width() > 27. {
            w::icon(
                &self.draw,
                stats.left_center() + eg::vec2(8., 0.),
                i::USERS,
                15.,
                self.ink,
            );
            let counts = if stats.width() > 205. {
                format!("{users} subscribers   ·   {} saves", count(g.favourites))
            } else if stats.width() > 131. {
                format!("{users} subscribed")
            } else {
                users
            };
            self.text(
                rect(stats.left() + 21., y, stats.width() - 21., 33.),
                &counts,
                12.5,
                p.secondary,
                true,
                1,
            );
            self.ui
                .interact(stats, self.id.with("workshop-stats"), eg::Sense::hover())
                .on_hover_text(format!(
                    "{} subscriptions   ·   {} favourites",
                    g.subscribers, g.favourites
                ));
        }
        if state.article {
            self.requirements(cover, g);
            return None;
        }
        let images = if g.gallery.is_empty() {
            &info.images
        } else {
            &g.gallery
        };
        self.gallery(state, cover, images, None)
    }

    fn requirements(&mut self, area: eg::Rect, item: &Workshop) {
        let p = self.p;
        let mut child = self.ui.new_child(
            eg::UiBuilder::new()
                .id_salt(self.id.with("items"))
                .max_rect(area)
                .layout(eg::Layout::top_down(eg::Align::Min)),
        );
        child.set_clip_rect(area.intersect(self.draw.clip_rect()));
        eg::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(area.height())
            .show(&mut child, |ui| {
                ui.set_width((area.width() - 10.).max(1.));
                if !item.items.is_empty() {
                    ui.label(bold("Required items", 14.).color(p.text));
                    for (id, title) in &item.items {
                        let r = ui.add(
                            eg::Label::new(R::new(title).size(13.5).color(p.link))
                                .truncate()
                                .selectable(false)
                                .sense(eg::Sense::click()),
                        );
                        if w::hand(r)
                            .on_hover_text(format!("Open {title} in Workshop"))
                            .clicked()
                        {
                            open(ui, &links::workshop_url(*id))
                        }
                    }
                    ui.add_space(6.);
                }
                if !item.description.is_empty() {
                    ui.label(R::new(&item.description).size(13.5).color(p.secondary));
                }
            });
    }
}
