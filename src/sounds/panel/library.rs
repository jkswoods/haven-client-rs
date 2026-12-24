use super::*;

#[derive(Clone, Copy)]
enum Action {
    Move,
    Place,
    Unpin,
    Edit,
}

fn actions(ui: &mut eg::Ui, pinned: bool, action: &mut Option<Action>) {
    for (item, text) in [
        (Action::Edit, "Edit sound"),
        (Action::Move, "Move to folder…"),
        (
            Action::Place,
            if pinned {
                "Move on wheel"
            } else {
                "Place on wheel"
            },
        ),
        (Action::Unpin, "Remove from wheel"),
    ] {
        if !pinned && matches!(item, Action::Unpin) {
            continue;
        }
        if w::hand(ui.button(text)).clicked() {
            *action = Some(item);
            ui.close();
        }
    }
}

impl Board {
    pub(super) fn library_panel(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        height: f32,
        scope: &Scope<'_>,
    ) {
        let full = self.tab == Tab::Library;
        let mut visible = vec![];
        ui.set_width(ui.available_width());
        let target = scope
            .call
            .filter(|c| scope.allowed && c.joined() && !c.audio.silent())
            .map(|c| c.name.as_str());
        let to_voice = target.is_some();
        let top = ui.cursor().top();
        let Some(items) = self.library_rows(ui, p, height, target) else {
            return;
        };
        // Leave a whole number of rows visible at rest. When scrolling we
        // still clip at the list boundary so controls below remain clear.
        let row_height = if full { 44. } else { 38. };
        let gap = ui.spacing().item_spacing.y;
        let space = height - (ui.cursor().top() - top);
        let rows = ((space + gap) / (row_height + gap)).floor().max(1.);
        let folder_count = items.partition_point(|item| matches!(item, Item::Folder(_)));
        let cols = if full && self.query.trim().is_empty() {
            ((ui.available_width() - 8.) / 143.).floor().clamp(1., 3.) as usize
        } else {
            1
        };
        let cols = cols.min(folder_count.max(1));
        let folders = folder_count.div_ceil(cols);
        eg::ScrollArea::vertical()
            .id_salt(("sounds", full, cols, self.library_location()))
            .auto_shrink([false, false])
            .max_height(rows * (row_height + gap) - gap)
            .show_rows(
                ui,
                row_height,
                folders + items.len() - folder_count,
                |ui, range| {
                    for index in range {
                        if index < folders {
                            let start = index * cols;
                            let group = &items[start..(start + cols).min(folder_count)];
                            let (rect, _) = ui.allocate_exact_size(
                                eg::vec2(ui.available_width() - 8., row_height),
                                eg::Sense::hover(),
                            );
                            let span = (rect.width() + 8.) / cols as f32;
                            let mut opened = false;
                            for (col, folder) in group.iter().enumerate() {
                                let Item::Folder(path) = folder else { continue };
                                let bounds = eg::Rect::from_min_size(
                                    rect.min + eg::vec2(col as f32 * span, 0.),
                                    eg::vec2(span - 8., row_height),
                                );
                                if self.folder_row(ui, p, path, bounds, full) {
                                    opened = true;
                                    break;
                                }
                            }
                            if opened {
                                break;
                            }
                            continue;
                        }
                        let Item::Sound(id) = items[index - folders + folder_count] else {
                            continue;
                        };
                        if full {
                            visible.push(id);
                        }
                        self.sound_row(ui, p, id, row_height, to_voice, scope);
                        if self.folders.organizing() || self.tab != Tab::Library && full {
                            visible.clear();
                            break;
                        }
                    }
                },
            );
        if full {
            self.visible_sounds(visible);
        }
    }

    fn sound_row(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        id: usize,
        row_height: f32,
        to_voice: bool,
        scope: &Scope<'_>,
    ) {
        let full = self.tab == Tab::Library;
        let clip = &self.list[id];
        let number = self.position(id);
        let (rect, _) = ui.allocate_exact_size(
            eg::vec2(ui.available_width() - 8., row_height),
            eg::Sense::hover(),
        );
        let queued = self.queued(id);
        let playing = self.playback.filter(|(k, _, _, _)| *k == id);
        let failure = match self.sample(id) {
            Some(Sample::Failed(e)) => Some(*e),
            _ => None,
        };
        let wide = rect.width() > 526.;
        let edit_width = if wide { 72. } else { 30. };
        let space = if full {
            120. + edit_width + if to_voice { 36. } else { 0. }
        } else {
            0.
        };
        let mut row = rect;
        row.max.x -= space;
        let response = ui.interact(
            row,
            ui.id().with(("select", &clip.path)),
            eg::Sense::click(),
        );
        let selected = self.selected == Some(id);
        let tint = number.map_or(p.muted, |n| radial::colour(n, p.bg));
        let draw = ui.painter();
        response.widget_info(|| {
            eg::WidgetInfo::selected(
                eg::WidgetType::SelectableLabel,
                response.enabled(),
                selected,
                &clip.name,
            )
        });
        let hot = crate::motion::toggle(
            ui.ctx(),
            response.id.with("hover"),
            response.hovered() || response.has_focus(),
            crate::motion::HOVER,
        );
        if selected || hot > 0. || playing.is_some() {
            draw.rect_filled(
                rect,
                8,
                if selected || playing.is_some() {
                    p.active
                } else {
                    p.bg.lerp_to_gamma(p.hover, hot)
                },
            );
        }
        if response.has_focus() {
            draw.rect_stroke(
                row,
                8,
                eg::Stroke::new(1_f32, p.accent),
                eg::StrokeKind::Inside,
            );
        }
        let icon = rect.left_center() + eg::vec2(19., 0.);
        if let Some(n) = number {
            draw.rect_filled(
                eg::Rect::from_center_size(icon, eg::Vec2::splat(23.)),
                6,
                p.rail.lerp_to_gamma(tint, 0.10),
            );
            draw.text(
                icon,
                eg::Align2::CENTER_CENTER,
                (n + 1).to_string(),
                eg::FontId::proportional(13.),
                tint,
            );
        } else {
            w::icon(draw, icon, i::MUSIC_2, 16., p.muted);
        }
        let right = row.right_center() - eg::vec2(10., 0.);
        let mut extra = 0.;
        if full && row.width() > 349. {
            extra = 100.;
            if let Some(clip) = self.audio(id) {
                radial::waveform(
                    draw,
                    right - eg::vec2(140., 0.),
                    &clip.peaks,
                    82.,
                    17.,
                    if selected { p.accent } else { tint },
                );
            }
        }
        let edit = self.prefs.edits.get(&clip.path);
        let (caption, ink) = match self.sample(id) {
            Some(Sample::Ready(_)) if edit.is_some() => {
                let e = edit.unwrap();
                (
                    format!("{:.1}s", (e.end_ms - e.start_ms) as f32 * 0.001),
                    p.accent,
                )
            }
            Some(Sample::Ready(a)) => (
                if a.clipped {
                    "30s+".into()
                } else {
                    format!("{:.1}s", a.duration())
                },
                p.muted,
            ),
            Some(Sample::Loading(_)) => ("…".into(), p.muted),
            _ => (String::new(), p.muted),
        };
        let caption = if row.width() < 165. {
            String::new()
        } else {
            caption
        };
        draw.text(
            right,
            eg::Align2::RIGHT_CENTER,
            &caption,
            eg::FontId::proportional(12.),
            ink,
        );
        let pos = icon + eg::vec2(20., 0.);
        let available = right.x - pos.x - extra - if caption.is_empty() { 0. } else { 53. };
        let mut text = eg::text::LayoutJob::simple_singleline(
            self.row_name(id),
            eg::FontId::proportional(14.),
            p.text,
        );
        text.wrap.max_width = available.max(20.);
        text.wrap.max_rows = 1;
        text.wrap.overflow_character = Some('…');
        let line = draw.layout_job(text);
        draw.galley(pos - eg::vec2(0., line.size().y / 2.), line, p.text);
        let tip = if let Some(e) = failure {
            e.message()
        } else {
            &clip.name
        };
        let mut action = None;
        if full {
            response.context_menu(|ui| actions(ui, number.is_some(), &mut action));
        }
        let select = w::hand(response).on_hover_text(tip).clicked();
        let mut request = None;

        if full {
            let mut buttons = ui.new_child(
                eg::UiBuilder::new()
                    .id_salt(("quick-play", &clip.path))
                    .max_rect(eg::Rect::from_min_max(row.right_top(), rect.right_bottom()))
                    .layout(eg::Layout::right_to_left(eg::Align::Center)),
            );
            buttons.spacing_mut().item_spacing.x = 4.;
            let stopping = queued || playing.is_some_and(|(_, _, _, private)| private != to_voice);
            let (glyph, label, tip) = if stopping {
                (i::SQUARE_STOP, "Stop", "Stop playback")
            } else if let Some(err) = failure {
                if err.retryable() {
                    (i::REFRESH_CW, "Retry", err.message())
                } else {
                    (i::CIRCLE_ALERT, "Info", err.message())
                }
            } else if to_voice {
                (i::PLAY, "Play", "Play to everyone in this call")
            } else {
                (i::PLAY, "Play", "Only you will hear this")
            };
            let play = w::labeled(
                &mut buttons,
                p,
                glyph,
                label,
                stopping || selected && failure.is_none(),
                78.,
                31.,
            )
            .on_hover_text(tip);
            if play.clicked() {
                request = Some(!to_voice)
            }
            if to_voice {
                let previewing = playing.is_some_and(|(_, _, _, private)| private);
                if w::tool(
                    &mut buttons,
                    p,
                    if previewing {
                        i::SQUARE_STOP
                    } else {
                        i::HEADPHONES
                    },
                    if previewing {
                        "Stop preview"
                    } else {
                        "Preview privately"
                    },
                    previewing,
                )
                .clicked()
                {
                    request = Some(true);
                }
            }
            let edit_requested = if wide {
                w::labeled(&mut buttons, p, i::PENCIL, "Edit", false, edit_width, 31.)
                    .on_hover_text("Edit sound")
                    .clicked()
            } else {
                w::tool(&mut buttons, p, i::PENCIL, "Edit sound", false).clicked()
            };

            if edit_requested {
                action = Some(Action::Edit);
            }
            let more = w::tool(&mut buttons, p, i::ELLIPSIS, "More sound actions", false);
            eg::Popup::menu(&more).show(|ui| actions(ui, number.is_some(), &mut action));
        }
        match action {
            Some(Action::Move) => self.move_sound(id),
            Some(Action::Place) => {
                self.select(id);
                self.folders.reset();
                self.tab = Tab::Wheel;
                self.assigning = true;
            }
            Some(Action::Unpin) => {
                if let Some(slot) = number {
                    self.place(slot, None);
                }
            }
            Some(Action::Edit) => self.edit_sound(id, scope, ui.ctx()),
            None => {
                if select {
                    self.select(id);
                }
                if let Some(private) = request {
                    self.request(id, scope, private);
                }
            }
        }
    }
}
