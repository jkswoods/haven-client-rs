use super::*;
use w::dialog as d;

fn time(seconds: f64) -> String {
    let s = seconds.max(0.) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
pub(super) fn playback_available(audio: &Controls) -> bool {
    !audio.deaf.load(Relaxed) && !audio.output_fault.load(Relaxed) && !audio.stop.load(Relaxed)
}
impl Queue {
    fn up_next(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        rights: Rights,
        audio: &Controls,
        offer: &uploads::Offer,
    ) -> Option<Action> {
        let mut action = None;
        let enabled = playback_available(audio);
        ui.horizontal_wrapped(|ui| {
            ui.label(bold(format!("Up next · {}", self.next.len()), 15.));
            if self.busy.is_some() {
                ui.spinner();
            }
            if self.confirm.is_none() {
                self.uploads
                    .add(ui, offer, self.busy.is_none() && self.next.len() < 200);
            }
            if rights.manage
                && self.next.len() > 1
                && w::hand(ui.add_enabled(self.busy.is_none(), eg::Button::new("Shuffle")))
                    .clicked()
            {
                action = Some(Action::Shuffle);
            }
            if !self.next.is_empty()
                && w::hand(ui.selectable_label(self.matching, "My files"))
                    .on_hover_text("Match local files to upcoming tracks")
                    .clicked()
            {
                self.matching = !self.matching;
            }
        });
        if self.next.is_empty() && !offer.share {
            d::hint(ui, p, "Use /play in the call’s chat to add a track.");
        }
        let ready = self
            .next
            .iter()
            .filter(|entry| self.copies.has(entry))
            .count();
        if self.matching && !self.next.is_empty() {
            d::hint(ui, p, "Choose a file per track or match several by filename. Up to 12 files play locally in queue order, five minutes and 20 MiB each.");
            if self.next.len().saturating_sub(ready) > 1
                && w::hand(ui.add_enabled(
                    enabled && self.copies.can_add(),
                    eg::Button::new("Match several…"),
                ))
                .on_hover_text("Select your files and review unique matches before using them")
                .clicked()
            {
                self.output_epoch
                    .get_or_insert_with(|| audio.mixer.lock().unwrap().output_epoch);
                self.note = self.copies.match_files(ui.ctx(), &self.next);
            }
            if !enabled {
                d::hint(
                    ui,
                    p,
                    "Undeafen and check your output before matching files.",
                );
            }
        }
        if ready > 0 {
            ui.horizontal(|ui| {
                ui.label(
                    R::new(format!("{ready} matched for this call"))
                        .size(13.)
                        .color(p.secondary),
                );
                if w::hand(ui.button("Forget upcoming")).clicked() {
                    self.copies.retain(|e| Some(e) == self.current.as_ref());
                }
            });
        }
        for (index, entry) in self.next.iter().enumerate() {
            ui.push_id(&entry.id, |ui| {
                ui.horizontal(|ui| {
                    ui.label(R::new((index + 1).to_string()).color(p.muted));
                    let controls = if self.matching {
                        104.
                    } else if rights.manage {
                        139.
                    } else {
                        6.
                    };
                    ui.allocate_ui_with_layout(
                        eg::vec2((ui.available_width() - controls).max(56.), 36.),
                        eg::Layout::top_down(eg::Align::Min),
                        |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 0.;
                            ui.add(eg::Label::new(bold(&entry.title, 14.)).truncate())
                                .on_hover_text(&entry.title);
                            ui.add(
                                eg::Label::new(R::new(&entry.who).color(p.secondary).size(12.))
                                    .truncate(),
                            );
                        },
                    );
                    if self.matching {
                        if self.copies.has(entry) {
                            if w::hand(ui.button("Forget"))
                                .on_hover_text("Remove my file for this entry")
                                .clicked()
                            {
                                self.copies.retain(|e| e != entry);
                            }
                        } else if w::hand(ui.add_enabled(
                            enabled && self.copies.can_add(),
                            eg::Button::new("Choose…"),
                        ))
                        .clicked()
                        {
                            self.output_epoch
                                .get_or_insert_with(|| audio.mixer.lock().unwrap().output_epoch);
                            self.note = self.copies.choose(ui.ctx(), entry);
                        }
                    } else if rights.manage {
                        ui.add_enabled_ui(self.busy.is_none(), |ui| {
                            ui.spacing_mut().item_spacing.x = 2.;
                            if ui
                                .add_enabled_ui(index > 0, |ui| {
                                    w::tool(ui, p, i::ARROW_UP, "Move up", false).clicked()
                                })
                                .inner
                            {
                                action = Some(Action::Move(index, index.saturating_sub(1)));
                            }
                            if ui
                                .add_enabled_ui(index + 1 < self.next.len(), |ui| {
                                    w::tool(ui, p, i::ARROW_DOWN, "Move down", false).clicked()
                                })
                                .inner
                            {
                                action = Some(Action::Move(index, index + 1));
                            }
                            if w::tool(ui, p, i::TRASH_2, "Remove from queue", false).clicked() {
                                action = Some(Action::Remove(index));
                            }
                        });
                    }
                });
            });
        }
        action
    }

    fn timeline(&self, ui: &mut eg::Ui, controls: bool) -> Option<Action> {
        let mut action = None;
        let clock = self.clock.as_ref()?;
        let mut pos = clock.time();
        if let Some(end) = clock.duration.or(self.local_duration) {
            ui.horizontal(|ui| {
                ui.label(R::new(time(pos)).monospace());
                ui.spacing_mut().slider_width = (ui.available_width() - 78.).max(60.);
                if controls && self.following {
                    let r = w::hand(ui.add(eg::Slider::new(&mut pos, 0.0..=end).show_value(false)));
                    if r.drag_stopped() || r.changed() && !r.dragged() {
                        action = Some(Action::Seek(pos));
                    }
                    r.on_hover_text("Seek for the room");
                } else {
                    ui.add(
                        eg::ProgressBar::new((pos / end) as f32)
                            .desired_width(ui.spacing().slider_width)
                            .desired_height(6.),
                    );
                }
                ui.label(R::new(time(end)).monospace());
            });
        } else {
            ui.label(R::new(time(pos)).monospace());
        }

        action
    }

    fn local_player(&mut self, ui: &mut eg::Ui, p: Palette, audio: &Controls) {
        let Some(current) = self.current.as_ref() else {
            return;
        };
        let loading = self.pending.is_some() || self.copies.has(current);
        if self.following || loading {
            ui.horizontal_wrapped(|ui| {
                if loading {
                    ui.spinner();
                    if w::hand(ui.button("Cancel")).clicked() {
                        self.stop(audio);
                    }
                } else {
                    if w::hand(ui.button("Stop listening"))
                        .on_hover_text("Stop here and forget upcoming files")
                        .clicked()
                    {
                        self.stop(audio);
                    }
                    ui.spacing_mut().slider_width = 90.;
                    let level = self.level.get_or_insert(40);
                    if w::hand(
                        ui.add(
                            eg::Slider::new(level, 0..=100)
                                .suffix("%")
                                .text("My volume"),
                        ),
                    )
                    .changed()
                    {
                        self.align(audio, false);
                    }
                }
            });
        } else if self.clock.is_some() {
            let enabled = playback_available(audio) && self.copies.can_add();
            if w::hand(ui.add_enabled(enabled, eg::Button::new("Sync my file…")))
                .on_hover_text("Choose a copy of this track, up to 5 minutes and 20 MiB")
                .clicked()
            {
                self.output_epoch
                    .get_or_insert_with(|| audio.mixer.lock().unwrap().output_epoch);
                self.note = self.copies.choose(ui.ctx(), current);
            }
            d::hint(
                ui,
                p,
                if enabled {
                    "Your copy plays only here. Nothing is uploaded."
                } else if !playback_available(audio) {
                    "Undeafen and check your output before listening."
                } else {
                    "Wait for the current choice or forget an upcoming file."
                },
            );
        }
    }

    fn room_controls(&mut self, ui: &mut eg::Ui, p: Palette, rights: Rights) -> Option<Action> {
        let current = self.current.as_ref()?;
        let confirmed = self.confirm.as_ref() == Some(&current.id);
        let mut action = None;
        w::caption(ui, p, "ROOM CONTROLS");
        self.advance_option(ui, p, rights.user);
        if self.following {
            let mut keys = self.media_keys.is_some();
            if w::hand(ui.checkbox(&mut keys, "Use media keys for this track")).changed() {
                self.media_keys = keys.then(Instant::now);
            }
            if keys {
                d::hint(
                    ui,
                    p,
                    "Play/Pause and Next control the whole room while you listen here.",
                );
            }
        }
        if confirmed {
            d::hint(ui, p, "Stop this track and clear the queue for everyone?");
            ui.horizontal(|ui| {
                if w::hand(ui.button("Cancel")).clicked() {
                    self.confirm = None;
                }
                if w::hand(ui.button(R::new("Stop and clear").color(p.danger))).clicked() {
                    action = Some(Action::Clear);
                }
            });
        } else {
            ui.add_enabled_ui(self.busy.is_none(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    if self.following {
                        let playing = self.clock.as_ref().is_some_and(|c| c.playing);
                        if w::hand(ui.button(if playing {
                            "Pause for all"
                        } else {
                            "Resume for all"
                        }))
                        .clicked()
                        {
                            action = Some(Action::Toggle);
                        }
                    }
                    if w::hand(ui.button("Skip for all")).clicked() {
                        action = Some(Action::Skip);
                    }
                    if w::hand(ui.button("Clear…")).clicked() {
                        self.confirm = self.current.as_ref().map(|e| e.id.clone());
                    }
                });
            });
        }

        action
    }

    fn now_playing(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        rights: Rights,
        audio: &Controls,
        offer: &uploads::Offer,
    ) -> Option<Action> {
        let current = self.current.as_ref().unwrap();
        let controls = rights.controls(current);

        let label = if self.clock.as_ref().is_some_and(|c| !c.playing) {
            "Paused"
        } else {
            "Now playing"
        };
        w::caption(
            ui,
            p,
            &format!("{label}  ·  Added by {}", preview(&current.who, 32)),
        );
        ui.add(eg::Label::new(bold(&current.title, 17.)).truncate())
            .on_hover_text(&current.title);
        let seek = self.timeline(ui, controls);
        if let Some(upload) = &offer.listen {
            let ready =
                playback_available(audio) && std::sync::Arc::strong_count(&self.decoder) == 1;
            let mut use_file = false;
            ui.horizontal(|ui| {
                use_file = w::hand(ui.add_enabled(ready, eg::Button::new("Play chat file")))
                    .on_hover_text(
                        "Download just this upload from the current chat and follow the room",
                    )
                    .clicked();
                ui.add(eg::Label::new(R::new(&upload.name).color(p.secondary)).truncate())
                    .on_hover_text(&upload.name);
            });
            if use_file {
                return Some(Action::ListenUpload(upload.clone()));
            }
        }
        self.local_player(ui, p, audio);
        if controls {
            ui.separator();
            self.room_controls(ui, p, rights).or(seek)
        } else {
            self.advance_option(ui, p, rights.user);
            None
        }
    }

    fn contents(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        rights: Rights,
        audio: &Controls,
        offer: &uploads::Offer,
    ) -> Option<Action> {
        ui.spacing_mut().item_spacing.y = 9.;
        if self.uploads.picking {
            return self
                .uploads
                .draw(ui, p, offer, self.busy.is_none() && self.next.len() < 200);
        }
        if self.copies.reviewing() {
            self.copies
                .review_files(ui, p, &self.next, playback_available(audio));
            return None;
        }
        if self.current.is_none() {
            d::group(ui, p, |ui| {
                ui.label(bold("Nothing queued", 16.));
                self.uploads.add(ui, offer, self.busy.is_none());
                d::hint(
                    ui,
                    p,
                    "Use /play in this call’s chat. Match a local file to listen in sync.",
                );
            });
            if !self.note.is_empty() {
                d::hint(ui, p, self.note);
            }
            return None;
        }
        let mut action = None;
        d::group(ui, p, |ui| {
            action = self.now_playing(ui, p, rights, audio, offer);
        });
        if !self.note.is_empty() {
            d::hint(ui, p, self.note);
        }
        self.up_next(ui, p, rights, audio, offer).or(action)
    }
    pub(super) fn draw(
        &mut self,
        ctx: &eg::Context,
        p: Palette,
        rights: Rights,
        audio: &Controls,
        session: Instant,
        offer: &uploads::Offer,
    ) -> Option<Action> {
        let mut action = None;
        let mut done = false;
        let area = ctx.content_rect().size();
        let width = (area.x - 60.).clamp(220., 536.);
        let height = (area.y - 64.).clamp(160., 560.);
        let response = d::modal(ctx, eg::Id::new(("listening", session)), p).show(ctx, |ui| {
            eg::Frame::new().inner_margin(16).show(ui, |ui| {
                ui.set_width(width);
                // A review can be taller than an empty queue or a single-row picker.
                // Size the scroll viewport from the window on every step.
                ui.set_max_height(height);
                ui.horizontal(|ui| {
                    ui.label(w::glyph(i::MUSIC_2, 18., p.accent));
                    ui.label(bold("Listen Together", 19.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        done = d::done(ui, p)
                    });
                });
                ui.add_space(8.);
                action = eg::ScrollArea::vertical()
                    .max_height(height - 44.)
                    .auto_shrink([false, true])
                    .id_salt((
                        "queue",
                        self.copies.reviewing(),
                        self.uploads.picking,
                        self.uploads.selected.is_some(),
                    ))
                    .show(ui, |ui| self.contents(ui, p, rights, audio, offer))
                    .inner;
            });
        });
        if done || response.should_close() {
            self.open = false;
            self.copies.cancel_review();
            self.uploads = Default::default();
            self.confirm = None;
            return None;
        }
        action
    }
}
