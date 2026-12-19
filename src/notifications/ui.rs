use super::{Cue, Group, Notifications, Options};
use crate::{
    eg, icons as i,
    theme::{bold, Palette},
    widgets as w, R,
};

impl Notifications {
    pub fn show(&mut self, ctx: &eg::Context, p: Palette, device: &str) {
        if !self.open {
            return;
        }
        let before = self.prefs.clone();
        let mut close = false;
        let modal = eg::Modal::new("notification-sounds".into())
            .frame(w::panel(p))
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 72.).min(460.));
                ui.horizontal(|ui| {
                    ui.label(bold("Notification sounds", 21.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::tool(ui, p, i::X, "Close", false).clicked();
                    });
                });
                ui.add_space(4.);
                w::dim(p).inner_margin(10).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let mut muted = !self.prefs.enabled;
                        if w::hand(ui.checkbox(&mut muted, "Mute all")).changed() {
                            self.prefs.enabled = !muted;
                            if muted {
                                self.player.stop();
                            }
                        }
                        ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 110.).clamp(96., 204.);
                            if ui
                                .add(eg::Slider::new(&mut self.prefs.volume, 0..=100).suffix("%"))
                                .changed()
                                && self.prefs.volume == 0
                            {
                                self.player.stop()
                            }
                            ui.label(w::glyph(i::VOLUME_2, 17., p.secondary));
                        });
                    });
                });
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    w::caption(ui, p, "Play sounds for");
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        w::caption(ui, p, "Preview")
                    });
                });
                let errors = u8::from(self.player.failed()) + u8::from(self.failed);
                let height =
                    (ctx.screen_rect().height() - 287. - 25. * f32::from(errors)).max(105.);
                eg::ScrollArea::vertical()
                    .id_salt("action-audio")
                    .auto_shrink([false, true])
                    .max_height(height)
                    .show(ui, |ui| {
                        let compact = height < 340.;
                        if compact {
                            ui.spacing_mut().item_spacing.y = 3.;
                        }
                        for (group, name) in Group::LIST {
                            ui.push_id(group, |ui| {
                                ui.horizontal(|ui| {
                                    let mut active = !self.prefs.disabled.contains(&group);
                                    ui.add_enabled_ui(self.prefs.enabled, |ui| {
                                        if w::hand(ui.checkbox(&mut active, name)).changed() {
                                            if active {
                                                self.prefs.disabled.remove(&group);
                                            } else {
                                                self.prefs.disabled.insert(group);
                                            }
                                        }
                                    });
                                    ui.with_layout(
                                        eg::Layout::right_to_left(eg::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 5.;
                                            let mut options = Cue::ALL
                                                .iter()
                                                .copied()
                                                .filter(|v| v.group() == group);
                                            let Some(first) = options.next() else { return };
                                            let cue = self.selected.entry(group).or_insert(first);
                                            if w::tool(
                                                ui,
                                                p,
                                                i::PLAY,
                                                &format!("Preview {}", cue.title()),
                                                true,
                                            )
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
                                                        for value in Cue::ALL
                                                            .iter()
                                                            .copied()
                                                            .filter(|v| v.group() == group)
                                                        {
                                                            w::hand(ui.selectable_value(
                                                                cue,
                                                                value,
                                                                value.title(),
                                                            ));
                                                        }
                                                    })
                                                    .response
                                                    .on_hover_cursor(eg::CursorIcon::PointingHand);
                                            } else {
                                                ui.add_sized(
                                                    [width, 24.],
                                                    eg::Label::new(
                                                        R::new(first.title()).color(p.secondary),
                                                    )
                                                    .truncate(),
                                                );
                                            }
                                        },
                                    );
                                });
                            });
                        }
                    });
                ui.separator();
                if self.player.failed() {
                    ui.colored_label(p.danger, "Check the output device in Voice settings.");
                }
                if self.failed {
                    ui.colored_label(p.danger, "Couldn’t save these settings on this device.");
                }
                ui.label(
                    R::new(
                        "Local previews play even when muted. Sounds by ElevenLabs · elevenlabs.io",
                    )
                    .color(p.muted)
                    .size(12.),
                );
                ui.horizontal(|ui| {
                    if w::hand(ui.button("Reset to defaults")).clicked() {
                        self.prefs = Options::default();
                    }
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close |= w::labeled(ui, p, i::CHECK, "Done", true, 104., 34.).clicked()
                    });
                });
            });
        self.open = !(close || modal.should_close());
        self.dirty |= before != self.prefs;
        if self.dirty && (!self.open || !ctx.input(|i| i.pointer.any_down())) {
            self.failed = self.prefs.save().is_err();
            self.dirty = false;
        }
    }
}
