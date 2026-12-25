use super::{Cue, Group, Notifications, Options};
use crate::{eg, icons as i, theme::Palette, widgets as w, R};

impl Notifications {
    pub fn page(&mut self, ui: &mut eg::Ui, p: Palette, device: &str) {
        let before = self.prefs.clone();
        w::dialog::group(ui, p, |ui| {
            w::dialog::switch(ui, p, &mut self.prefs.desktop, "Desktop alerts");
            ui.colored_label(p.muted,"Show calls, DMs, mentions and replies while Haven is in the background. Names and messages stay private.");
            if self.prefs.desktop {
                w::dialog::switch(
                    ui,
                    p,
                    &mut self.prefs.channel_alerts,
                    "Include other channel messages",
                );
                if let Some(note) = super::alerts::status() {
                    ui.colored_label(p.secondary, note);
                }
            }
        });
        ui.add_space(5.);
        w::dialog::group(ui, p, |ui| {
            if w::dialog::switch(ui, p, &mut self.prefs.enabled, "Notification sounds").changed()
                && !self.prefs.enabled
            {
                self.player.stop();
            }
            ui.horizontal(|ui| {
                ui.label(w::glyph(i::VOLUME_2, 17., p.secondary));
                ui.label(R::new("Volume").color(p.secondary).size(13.));
                ui.spacing_mut().slider_width = (ui.available_width() - 66.).max(80.);
                if ui
                    .add(eg::Slider::new(&mut self.prefs.volume, 0..=100).suffix("%"))
                    .changed()
                    && self.prefs.volume == 0
                {
                    self.player.stop();
                }
            });
        });
        ui.add_space(4.);
        ui.horizontal(|ui| {
            w::caption(ui, p, "Play sounds for");
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                w::caption(ui, p, "Preview")
            });
        });
        // Keep even the widest cue selector clear of the switch at 520 px.
        let preview = 190.;
        ui.spacing_mut().item_spacing.y = 5.;
        for (group, name) in Group::LIST {
            ui.push_id(group, |ui| {
                ui.horizontal(|ui| {
                    let mut active = !self.prefs.disabled.contains(&group);
                    let size = eg::vec2((ui.available_width() - preview - 12.).max(110.), 30.);
                    ui.allocate_ui_with_layout(size, eg::Layout::top_down(eg::Align::Min), |ui| {
                        if !self.prefs.enabled {
                            ui.disable();
                        }
                        if w::dialog::switch(ui, p, &mut active, name).changed() {
                            if active {
                                self.prefs.disabled.remove(&group);
                            } else {
                                self.prefs.disabled.insert(group);
                            }
                        }
                    });
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.;
                        let mut options = Cue::ALL.iter().copied().filter(|v| v.group() == group);
                        let Some(first) = options.next() else { return };
                        let cue = self.selected.entry(group).or_insert(first);
                        if w::tool(ui, p, i::PLAY, &format!("Preview {}", cue.title()), true)
                            .clicked()
                        {
                            self.player.play(device, *cue, self.prefs.volume);
                        }
                        let width = ui.available_width().min(148.);
                        if options.next().is_some() {
                            eg::ComboBox::from_id_salt("sample")
                                .width(width)
                                .selected_text(cue.title())
                                .show_ui(ui, |ui| {
                                    for value in
                                        Cue::ALL.iter().copied().filter(|v| v.group() == group)
                                    {
                                        w::hand(ui.selectable_value(cue, value, value.title()));
                                    }
                                })
                                .response
                                .on_hover_cursor(eg::CursorIcon::PointingHand);
                        } else {
                            ui.add_sized(
                                [width, 24.],
                                eg::Label::new(R::new(first.title()).color(p.secondary)).truncate(),
                            );
                        }
                    });
                });
            });
        }
        ui.separator();
        ui.add_enabled_ui(self.prefs.enabled, |ui| {
            w::dialog::switch(
                ui,
                p,
                &mut self.prefs.speech,
                "Read incoming /tts messages aloud",
            );
        });
        if self.prefs.speech {
            ui.label(R::new("Only in the channel you’re viewing. Uses the system output. Type /tts:stop to interrupt.").color(p.secondary).size(13.));
            if cfg!(target_os = "linux") {
                ui.colored_label(p.muted, "Requires eSpeak NG or eSpeak.");
            }
            if self.speech.failed {
                ui.colored_label(
                    p.danger,
                    "Speech isn’t available. Check your system voices.",
                );
            }
        }
        if self.player.failed() {
            ui.colored_label(p.danger, "Check the output device in Voice settings.");
        }
        if self.failed {
            ui.colored_label(p.danger, "Couldn’t save these settings on this device.");
        }
        ui.label(
            R::new("Local previews play even when muted. Sounds by ElevenLabs · elevenlabs.io")
                .color(p.muted)
                .size(12.),
        );
        ui.horizontal(|ui| {
            if w::hand(ui.button("Reset to defaults")).clicked() {
                self.prefs = Options::default();
            }
        });
        self.dirty |= before != self.prefs;
        if !ui.input(|i| i.pointer.any_down()) {
            self.flush();
        }
    }
    pub fn flush(&mut self) {
        if self.dirty {
            self.failed = self.prefs.save().is_err();
            self.dirty = false;
        }
    }
}
