use super::*;
use crate::widgets::dialog;

impl Desktop {
    pub(super) fn direct_list(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        dir: &mut Directory,
        side: bool,
    ) -> Option<Action> {
        let lang = self.prefs.language;
        let mut action = None;
        ui.spacing_mut().item_spacing.y = 8.;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let compose = member(&self.active).is_some();
            let width = ui.available_width() - if compose { 70. } else { 35. };
            let (title, _) = ui.allocate_exact_size(
                eg::vec2(width, if side { 39. } else { 46. }),
                eg::Sense::hover(),
            );
            let mut label = title;
            if !side {
                w::icon(
                    ui.painter(),
                    title.left_center() + eg::vec2(15., 0.),
                    i::MESSAGES_SQUARE,
                    26.,
                    p.accent,
                );
                label.min.x += 40.;
            }
            room_label(
                ui,
                label,
                lang.tr("Direct Messages"),
                if side { 17. } else { 23. },
                p.text,
                true,
            );
            if compose {
                let caption = format!(
                    "{} · {}",
                    lang.tr("New message"),
                    self.server_name(&self.active.host)
                );
                if w::tool(ui, p, i::PENCIL, &caption, false).clicked() {
                    action = Some(Action::Compose);
                }
            }
            if w::tool(ui, p, i::X, lang.tr("Close"), false).clicked() {
                action = Some(Action::Close);
            }
        });
        let hot = ui.is_enabled() && ui.memory(|m| m.top_modal_layer().is_none());
        let search = dialog::search_field(
            ui,
            p,
            &mut dir.query,
            ui.available_width(),
            lang.tr("Find a person or server"),
            !side && hot,
        );
        if dir.focus && hot {
            search.request_focus();
            dir.focus = false;
        }
        let mut reset = search.changed();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            reset |= dialog::tab(ui, p, &mut dir.unread, false, lang.tr("All"));
            reset |= dialog::tab(ui, p, &mut dir.unread, true, lang.tr("Unread"));
            if !side
                && dir.pending.is_none()
                && self.saved.servers.iter().any(|s| self.available_to_load(s))
            {
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    if w::hand(ui.link(lang.tr("Connect saved servers"))).clicked() {
                        action = Some(Action::LoadSaved);
                    }
                });
            }
        });
        if reset {
            dir.cursor = None;
        }
        let rows = self.direct_rows(dir);
        let focused = search.has_focus() || search.lost_focus();
        let keyboard = hot && focused;
        let mut selected = dir
            .cursor
            .and_then(|key| rows.iter().position(|r| r.key == key))
            .unwrap_or(0);
        let mut reveal = std::mem::take(&mut dir.reveal) || reset;
        if keyboard && !rows.is_empty() {
            if ui.input_mut(|i| i.consume_key(eg::Modifiers::NONE, eg::Key::ArrowDown)) {
                selected = (selected + 1) % rows.len();
                reveal = true;
            }
            if ui.input_mut(|i| i.consume_key(eg::Modifiers::NONE, eg::Key::ArrowUp)) {
                selected = (selected + rows.len() - 1) % rows.len();
                reveal = true;
            }
            if ui.input_mut(|i| i.consume_key(eg::Modifiers::NONE, eg::Key::Enter)) {
                action = Some(rows[selected].open());
            }
            dir.cursor = Some(rows[selected].key);
        }
        if hot
            && (focused || !side && !ui.ctx().egui_wants_keyboard_input())
            && ui.input_mut(|i| i.consume_key(eg::Modifiers::NONE, eg::Key::Escape))
        {
            if dir.query.is_empty() {
                action = Some(Action::Close);
            } else {
                dir.query.clear();
                dir.cursor = None;
            }
        }
        let active = Key::of(&self.active, &self.active.active);
        let h = if side { 55. } else { 62. };
        let mut scroll = eg::ScrollArea::vertical()
            .id_salt(("direct-rows", side))
            .scroll_bar_visibility(eg::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .auto_shrink([false, false]);
        if reset {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            if rows.is_empty() {
                ui.add_space(if side { 12. } else { 26. });
                ui.vertical_centered(|ui| {
                    let text = if !dir.query.trim().is_empty() {
                        "No matching conversations"
                    } else if dir.unread {
                        "No unread conversations"
                    } else {
                        "No conversations yet"
                    };
                    ui.label(bold(lang.tr(text), 15.).color(p.secondary));
                    if !dir.unread && dir.query.is_empty() {
                        if member(&self.active).is_some() {
                            if w::hand(ui.link(lang.tr("Start a conversation"))).clicked() {
                                action = Some(Action::Compose);
                            }
                        } else {
                            ui.label(
                                R::new(lang.tr("Choose a server to see your direct messages."))
                                    .color(p.muted)
                                    .size(13.),
                            );
                        }
                    }
                });
                ui.add_space(12.);
            }
            // Interact only with visible rows. The IDs, keyboard cursor and
            // scroll destinations belong to conversations, not list positions.
            let area = ui.available_rect_before_wrap();
            let top = area.top();
            let clipped = ui.clip_rect();
            let first = ((clipped.top() - top) / h).floor().max(0.) as usize;
            let end = (((clipped.bottom() - top) / h).ceil().max(0.) as usize).min(rows.len());
            let bounds = |index: usize| {
                eg::Rect::from_min_size(
                    eg::pos2(area.left(), top + h * index as f32),
                    eg::vec2(area.width(), h - 2.),
                )
            };
            if reveal && !rows.is_empty() {
                let target = bounds(selected);
                // A keyboard wrap can cross hundreds of contacts in one step.
                if motion::reduced(ui.ctx())
                    || (target.center().y - clipped.center().y).abs() > clipped.height()
                {
                    ui.scroll_to_rect_animation(target, None, eg::style::ScrollAnimation::none());
                } else {
                    ui.scroll_to_rect(target, None);
                }
            }
            for (index, row) in rows.iter().enumerate().take(end).skip(first) {
                let rect = bounds(index);
                let picked = active == Some(row.key);
                if row.show(
                    ui,
                    p,
                    rect,
                    side,
                    picked,
                    search.has_focus() && selected == index,
                    self.images.get(&row.app.host),
                ) {
                    action = Some(row.open());
                }
            }
            if !rows.is_empty() {
                ui.allocate_space(eg::vec2(area.width(), h * rows.len() as f32));
            }
            let mut heading = false;
            let query = dir.query.trim().to_lowercase();
            for server in &self.saved.servers {
                let session = self.session(&server.origin);
                if session.is_some_and(|a| member(a).is_some() || a.guest()) {
                    continue;
                }
                if !query.is_empty()
                    && !server.name().to_lowercase().contains(&query)
                    && !server.origin.to_lowercase().contains(&query)
                {
                    continue;
                }
                if !heading {
                    ui.add_space(12.);
                    w::caption(ui, p, lang.tr("Other servers"));
                    heading = true;
                }
                let busy = session.is_some_and(|a| a.rx.is_some() || a.retry.is_some());
                let (rect, r) =
                    ui.allocate_exact_size(eg::vec2(ui.available_width(), 40.), eg::Sense::click());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                if r.hovered() || r.has_focus() {
                    ui.painter().rect_filled(rect, 7, p.hover);
                }
                let at = rect.left_center() + eg::vec2(18., 0.);
                w::icon(
                    ui.painter(),
                    at,
                    if busy { i::REFRESH_CW } else { i::GLOBE },
                    16.,
                    p.secondary,
                );
                let mut text = rect;
                text.min.x += 34.;
                text.max.x -= 29.;
                room_label(
                    ui,
                    text,
                    self.server_name(&server.origin),
                    14.,
                    p.secondary,
                    false,
                );
                w::icon(
                    ui.painter(),
                    rect.right_center() - eg::vec2(14., 0.),
                    i::CHEVRON_RIGHT,
                    15.,
                    p.muted,
                );
                let tip = format!(
                    "{} · {}",
                    lang.tr(if busy {
                        "Connecting to Haven…"
                    } else {
                        "Sign in"
                    }),
                    server.origin
                );
                r.widget_info(|| eg::WidgetInfo::labeled(eg::WidgetType::Button, true, &tip));
                if w::hand(r).on_hover_text(tip).clicked() {
                    action = Some(Action::Server(server.origin.clone()));
                }
            }
        });
        action
    }
}

impl Row<'_> {
    fn open(&self) -> Action {
        Action::Open {
            key: self.key,
            unread: self.unread > 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        rect: eg::Rect,
        side: bool,
        active: bool,
        cursor: bool,
        icon: Option<&eg::TextureHandle>,
    ) -> bool {
        let id = ui.id().with(("direct", self.key));
        let r = ui.interact(rect, id, eg::Sense::click());
        let hovered = r.hovered() || r.has_focus();
        let t = motion::smooth(motion::toggle(
            ui.ctx(),
            id.with("over"),
            hovered,
            motion::HOVER,
        ));
        let base = if side { p.nav } else { p.bg };
        let back = if active {
            p.active
        } else {
            base.lerp_to_gamma(p.hover, t)
        };
        ui.painter().rect_filled(rect, 9, back);
        if active {
            ui.painter().rect_filled(
                eg::Rect::from_center_size(
                    rect.left_center() + eg::vec2(2., 0.),
                    eg::vec2(3., 22.),
                ),
                2,
                p.accent,
            );
        }
        if cursor || r.has_focus() {
            ui.painter().rect_stroke(
                rect.shrink(0.75),
                9,
                eg::Stroke::new(1.25_f32, p.accent),
                eg::StrokeKind::Inside,
            );
        }
        let size = if side { 35. } else { 40. };
        let avatar = eg::Rect::from_center_size(
            rect.left_center() + eg::vec2(11. + size * 0.5, 0.),
            eg::Vec2::splat(size),
        );
        self.app.avatar_at(ui, p, self.person, avatar, back, true);
        let mut right = rect.right() - 10.;
        if self.unread > 0 {
            right -= counter(
                ui,
                eg::pos2(right, rect.center().y),
                self.unread,
                p.on_accent,
                p.accent,
            ) + 7.;
        } else if self.app.nav.drafts.contains_key(s(self.room, "code")) {
            w::icon(
                ui.painter(),
                eg::pos2(right - 8., rect.center().y),
                i::PENCIL,
                14.,
                p.muted,
            );
            right -= 23.;
        }
        if self.pinned {
            w::icon(
                ui.painter(),
                eg::pos2(right - 8., rect.center().y),
                i::PIN,
                14.,
                p.secondary,
            );
            right -= 22.;
        }
        let x = avatar.right() + 11.;
        let center = rect.center().y;
        let title = eg::Rect::from_min_max(eg::pos2(x, center - 20.), eg::pos2(right, center + 1.));
        room_label(
            ui,
            title,
            self.name,
            if side { 14. } else { 15.5 },
            if active { p.accent } else { p.text },
            active || self.unread > 0,
        );
        let detail =
            eg::Rect::from_min_max(eg::pos2(x, center + 1.), eg::pos2(right, center + 20.));
        let mark = detail.left_center() + eg::vec2(7., 0.);
        if let Some(icon) = icon {
            w::picture(
                ui.painter(),
                eg::Rect::from_center_size(mark, eg::Vec2::splat(14.)),
                icon,
                5,
            );
        } else {
            w::icon(ui.painter(), mark, i::GLOBE, 13., p.muted);
        }
        let mut server = detail;
        server.min.x += 19.;
        room_label(ui, server, self.server, 12.5, p.secondary, false);
        let label = format!("{} · {}\n{}", self.name, self.server, self.app.host);
        r.widget_info(|| {
            eg::WidgetInfo::selected(eg::WidgetType::SelectableLabel, true, active, &label)
        });
        w::hand(r).on_hover_text(label).clicked()
    }
}
