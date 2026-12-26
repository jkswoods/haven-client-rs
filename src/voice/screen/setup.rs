//! Set the hardware capture cap before opening the OS picker. Application
//! discovery is local and runs only when the user asks to share audio.
use super::{
    frame::{Quality, Resolution},
    game_audio::{self, Application, Choices},
    Screens,
};
use crate::{
    eg, icons as i,
    theme::{bold, Palette},
    widgets::{self as w, dialog},
    R,
};

pub(super) const AUDIO_FAILED: &str =
    "App audio stopped. Choose the app again or share without sound.";

#[derive(Default)]
pub(super) struct Options {
    pub quality: Quality,
    pub selected: Option<Application>,
    apps: Option<Vec<Application>>,
    pending: Option<Choices>,
}
impl Options {
    pub fn clear_apps(&mut self) {
        self.finish_scan();
        self.selected = None;
    }
    pub fn finish_scan(&mut self) {
        self.apps = None;
        self.pending = None;
    }
    fn scan(&mut self, ctx: &eg::Context) {
        self.clear_apps();
        self.pending = Some(game_audio::scan(ctx.clone()));
    }
    fn audio(&mut self, ui: &mut eg::Ui, p: Palette) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Finding applications…");
                    });
                    return;
                }
                result => {
                    self.pending = None;
                    self.apps = Some(result.unwrap_or_default());
                }
            }
        }
        let mut enabled = self.apps.is_some();
        if dialog::switch(ui, p, &mut enabled, "Include sound from one app").changed() {
            if enabled {
                self.scan(ui.ctx());
            } else {
                self.clear_apps();
            }
        }
        let Some(apps) = &self.apps else {
            ui.label(
                R::new("Video only. Your microphone keeps its current setting.")
                    .color(p.secondary)
                    .size(13.),
            );
            return;
        };
        let mut refresh = false;
        ui.horizontal(|ui| {
            let current = self
                .selected
                .as_ref()
                .map_or("Choose an application", |a| a.label.as_str());
            let combo = eg::ComboBox::from_id_salt("game-audio-app")
                .width((ui.available_width() - 48.).max(140.))
                .height(164.)
                .truncate()
                .selected_text(current.to_owned())
                .show_ui(ui, |ui| {
                    ui.set_max_width(300.);
                    for app in apps {
                        let title = if cfg!(target_os = "linux") {
                            format!("{}  ·  {} / {}", app.label, app.pid, app.stream)
                        } else {
                            format!("{}  ·  {}", app.label, app.pid)
                        };
                        if w::hand(
                            ui.add(
                                eg::Button::selectable(self.selected.as_ref() == Some(app), &title)
                                    .truncate(),
                            ),
                        )
                        .on_hover_text(title)
                        .clicked()
                        {
                            self.selected = Some(app.clone());
                            ui.close()
                        }
                    }
                });
            w::hand(combo.response);
            refresh = w::tool(ui, p, i::REFRESH_CW, "Refresh applications", false).clicked();
        });
        let hint = if apps.is_empty() {
            if cfg!(target_os = "linux") {
                "Play audio first. Check that pactl and parec are installed."
            } else {
                "Open the application and refresh the list."
            }
        } else if cfg!(target_os = "linux") {
            "Only the selected playback stream will be shared."
        } else {
            "All sound from that app can be heard, even if you share a different window."
        };
        ui.label(R::new(hint).color(p.secondary).size(13.));
        if refresh {
            self.scan(ui.ctx());
        }
    }
    fn ready(&self) -> bool {
        self.pending.is_none()
            && self
                .apps
                .as_ref()
                .is_none_or(|apps| self.selected.as_ref().is_some_and(|a| apps.contains(a)))
    }
    fn tuning(&mut self, ui: &mut eg::Ui, p: Palette, cap: Option<u32>) {
        w::caption(ui, p, "Quality");
        ui.horizontal_wrapped(|ui| {
            for size in [Resolution::Standard, Resolution::Full, Resolution::Quad] {
                dialog::tab(
                    ui,
                    p,
                    &mut self.quality.size,
                    size,
                    &format!("{}p", size.height()),
                );
            }
            ui.separator();
            for rate in [15, 30, 60].into_iter().filter(|v| *v <= cap.unwrap_or(60)) {
                dialog::tab(ui, p, &mut self.quality.fps, rate, &format!("{rate} fps"));
            }
        });
        const RATES: [Option<u32>; 8] = [
            None,
            Some(500),
            Some(1000),
            Some(2000),
            Some(4000),
            Some(6000),
            Some(8000),
            Some(10000),
        ];
        if cap.is_some() {
            // A nested ComboBox would dismiss the stream popup.
            w::caption(ui, p, "Bitrate in Mbps");
            ui.horizontal_wrapped(|ui| {
                for rate in RATES {
                    let title = rate.map_or("Auto".into(), |k| format!("{}", k as f32 / 1000.));
                    dialog::tab(ui, p, &mut self.quality.kbps, rate, &title);
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            let label = |kbps: Option<u32>| {
                kbps.map_or("Auto".to_owned(), |n| format!("{} Mbps", n as f32 / 1000.))
            };
            ui.label("Bitrate");
            let combo = eg::ComboBox::from_id_salt("bitrate")
                .width(100.)
                .selected_text(label(self.quality.kbps))
                .show_ui(ui, |ui| {
                    for kbps in RATES {
                        w::hand(ui.selectable_value(&mut self.quality.kbps, kbps, label(kbps)));
                    }
                });
            w::hand(combo.response);
            ui.label(R::new("per connection · VP8").size(12.).color(p.muted));
        });
    }
    fn controls(&mut self, ui: &mut eg::Ui, p: Palette) {
        self.tuning(ui, p, None);
        ui.label(
            R::new(
                if self.quality.fps == 60 || self.quality.size == Resolution::Quad {
                    "High CPU and upload usage. Actual frame rate depends on your device."
                } else {
                    "Try 30 fps for games or 15 fps to save bandwidth."
                },
            )
            .size(13.)
            .color(p.secondary),
        );
        ui.add_space(6.);
        self.audio(ui, p);
    }
    pub fn summary(&self, ui: &mut eg::Ui, p: Palette) {
        let name = self.selected.as_ref().map_or("Video only".to_owned(), |a| {
            format!("Audio from {}", a.label)
        });
        let text = format!(
            "{}p  ·  {} fps  ·  {name}",
            self.quality.size.height(),
            self.quality.fps
        );
        ui.add(eg::Label::new(R::new(&text).color(p.accent).size(13.)).truncate())
            .on_hover_text(text);
    }
}

impl Options {
    fn dialog(&mut self, ctx: &eg::Context, p: Palette, allowed: bool) -> (bool, bool) {
        let mut cancel = false;
        let mut pick = false;
        let response = dialog::modal(ctx, "screen-options".into(), p).show(ctx, |ui| {
            eg::Frame::new().inner_margin(18).show(ui, |ui| {
                ui.set_width((ctx.content_rect().width() - 78.).clamp(270., 480.));
                ui.horizontal(|ui| {
                    ui.label(w::glyph(i::MONITOR, 21., p.accent));
                    ui.label(bold("Share your screen", 20.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        cancel = w::tool(ui, p, i::X, "Cancel", false).clicked();
                    });
                });
                ui.add_space(6.);
                eg::ScrollArea::vertical()
                    .id_salt("share-quality")
                    .max_height((ctx.content_rect().height() - 187.).clamp(97., 287.))
                    .show(ui, |ui| {
                        self.controls(ui, p);
                    });
                ui.add_space(12.);
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    pick = ui
                        .add_enabled_ui(allowed && self.ready(), |ui| {
                            w::labeled(ui, p, i::MONITOR, "Choose screen…", true, 168., 34.)
                                .clicked()
                        })
                        .inner;
                    cancel |= w::hand(ui.button("Cancel")).clicked();
                });
            });
        });
        (cancel || response.should_close(), pick)
    }
}
#[cfg(feature = "preview-examples")]
pub(crate) fn example_share(ctx: &eg::Context, p: Palette) {
    let app = game_audio::example();
    let mut options = Options {
        selected: Some(app.clone()),
        apps: Some(vec![app]),
        ..Default::default()
    };
    options.dialog(ctx, p, true);
}
impl Screens {
    pub(super) fn stream_controls(&mut self, ui: &mut eg::Ui, p: Palette) {
        let Some(source) = self.local.as_ref().filter(|s| s.live()) else {
            return;
        };
        let Some(cap) = source.cap() else { return };
        let button = w::tool(ui, p, i::SLIDERS_HORIZONTAL, "Stream quality", false);
        eg::Popup::menu(&button)
            .close_behavior(eg::PopupCloseBehavior::CloseOnClickOutside)
            .frame(w::panel(p).inner_margin(14))
            .show(|ui| {
                ui.set_width((ui.ctx().content_rect().width() - 74.).clamp(228., 374.));
                self.live_settings(ui, p, cap);
            });
    }
    fn live_settings(&mut self, ui: &mut eg::Ui, p: Palette, cap: u32) {
        let Some(source) = self.local.as_ref().filter(|s| s.live()) else {
            return;
        };
        ui.label(bold("Stream quality", 17.));
        ui.label(
            R::new("VP8 · Software encoder")
                .size(13.)
                .color(p.secondary),
        );
        // Keep the controls stationary while the live counters change.
        let was = self.options.quality;
        self.options.tuning(ui, p, Some(cap));
        if was != self.options.quality && !source.adjust(self.options.quality) {
            self.options.quality = was;
        }
        ui.separator();
        if let Some((stats, connections)) = source.output() {
            let (width, height) = stats.size;
            ui.horizontal_wrapped(|ui| {
                ui.label(bold(format!("{width} × {height}"), 14.));
                ui.label(format!("{:.0} fps", stats.fps));
                ui.label(format!("{:.2} Mbps", stats.mbps)).on_hover_text(
                    "Encoded video per connection. Excludes audio and network overhead.",
                );
            });
            if connections > 1 {
                let mbps = stats.mbps * connections as f32;
                ui.label(R::new(format!("About {mbps:.2} Mbps up across {connections} connections")).size(13.).color(p.secondary))
                    .on_hover_text("One video copy per direct connection and one for the relay. Excludes sound, retransmissions and overhead.");
            }
            let target = self.options.quality.period().as_secs_f32() * 1000.;
            let (hint, color) = if stats.blocked > 0 {
                ("The send queue is busy. Try a lower bitrate.", p.danger)
            } else if stats.work_ms > target {
                (
                    "The encoder is behind. Lower resolution or frame rate.",
                    p.danger,
                )
            } else if stats.limited > 0 {
                ("The bitrate limit is skipping frames.", p.secondary)
            } else {
                ("Still images use fewer frames.", p.secondary)
            };
            let work = if stats.fps > 0. {
                format!("{:.1} ms/frame. ", stats.work_ms)
            } else {
                String::new()
            };
            ui.label(R::new(format!("{work}{hint}")).color(color).size(13.));
        } else {
            dialog::hint(ui, p, "Output appears while video is being sent.");
        }

        dialog::hint(
            ui,
            p,
            if cap < 60 {
                "Changes apply now. Restart sharing for a higher capture rate."
            } else {
                "Changes apply to this stream immediately."
            },
        );
    }
    pub(super) fn configure(&mut self, ctx: &eg::Context, p: Palette) {
        let (cancel, pick) = self.options.dialog(ctx, p, self.has_streams);
        if cancel {
            self.stop()
        } else if pick && self.options.ready() {
            self.pick_window(ctx)
        }
    }
}

#[test]
fn quality_popup_changes_only_this_stream_without_touching_the_source_or_camera() {
    use crate::widgets::dialog::harness::Dialog;
    for size in [eg::vec2(520., 480.), eg::vec2(1320., 800.)] {
        let (mut screens, mut rx) = super::tests::viewer();
        screens.synthetic();
        let source = screens.local.as_ref().unwrap().clone();
        screens.options.quality.fps = 30;
        source.publish(screens.options.quality);
        let mut d = Dialog::new(screens, size, |s, ctx, p| {
            eg::Window::new("Screen")
                .default_width(414.)
                .show(ctx, |ui| s.stream_controls(ui, p));
        });
        d.click(&i::SLIDERS_HORIZONTAL.to_string());
        assert!(d.visible("VP8 · Software encoder"));
        assert!(!d.visible("60 fps"));
        d.click("1080p");
        assert_eq!(d.item.options.quality.size, Resolution::Full);
        d.click("15 fps");
        assert_eq!(d.item.options.quality.fps, 15);
        d.click("2");
        assert_eq!(d.item.options.quality.kbps, Some(2000));
        assert!(source.live() && !d.item.has_camera());
        assert!(rx.try_recv().is_err());
    }
}
