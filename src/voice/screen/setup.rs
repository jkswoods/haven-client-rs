//! Pick the surface first. The same private preview hosts quality, sound
//! and final consent. Exploring the app list never opens an audio input.
mod broadcast;
mod change;
mod quality;
mod review;
mod sound;
use super::{
    frame::{Quality, Resolution},
    game_audio::{self, Application, Check, Signal},
    Screens,
};
use crate::{
    eg, icons as i,
    theme::{bold, Palette},
    widgets::{self as w, dialog},
    R,
};
#[cfg(feature = "preview-examples")]
pub(crate) use review::example_share;
use sound::Picker;
use std::time::{Duration, Instant};

pub(super) const AUDIO_FAILED: &str =
    "Couldn’t start app audio. Choose the app again or share without sound.";

pub(super) struct Options {
    pub quality: Quality,
    pub selected: Option<Application>,
    pub parent: isize,
    pub cap: u32,
    pub preview_since: Option<Instant>,
    pub started: Option<Instant>,
    picker: Option<Picker>,
    check: Option<Check>,
    adjusting: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            quality: Quality {
                fps: 30,
                ..Default::default()
            },
            selected: None,
            parent: 0,
            cap: 30,
            preview_since: None,
            started: None,
            picker: None,
            check: None,
            adjusting: false,
        }
    }
}

impl Options {
    pub fn clear_apps(&mut self) {
        self.close_editor();
        self.preview_since = None;
        self.parent = 0;
        self.started = None;
        self.selected = None;
    }
    pub fn reset_preview(&mut self) {
        self.leave_preview();
        self.preview_since = None;
        self.cap = self.quality.fps.max(30);
    }
    /// Stop listening when leaving the preview. Completed results belong
    /// to the selected app until the user changes it or starts another test.
    fn leave_preview(&mut self) {
        self.picker = None;
        self.adjusting = false;
        if !matches!(self.checked(), Some(Signal::Checked(_) | Signal::Failed)) {
            self.check = None;
        }
    }
    fn checked(&self) -> Option<Signal> {
        self.check.as_ref().map(Check::signal)
    }
    pub fn close_editor(&mut self) {
        self.picker = None;
        self.check = None;
        self.adjusting = false;
    }
    pub fn editing(&self) -> bool {
        self.picker.is_some() || self.adjusting
    }
    pub fn ready(&self) -> bool {
        !self.editing() && self.quality.fps <= self.cap && self.checked() != Some(Signal::Failed)
    }
    fn quality_label(&self) -> String {
        format!(
            "{}p  ·  {} fps  ·  {}",
            self.quality.size.height(),
            self.quality.fps,
            self.quality.kbps.map_or_else(
                || "Auto".to_owned(),
                |n| format!("{} Mbps", n as f32 / 1000.)
            )
        )
    }
    fn tuning(&mut self, ui: &mut eg::Ui, p: Palette, cap: u32) {
        w::caption(ui, p, "Resolution");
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
        });
        ui.add_space(5.);
        w::caption(ui, p, "Frame rate");
        ui.horizontal_wrapped(|ui| {
            for rate in [15, 30, 60].into_iter().filter(|v| *v <= cap) {
                dialog::tab(ui, p, &mut self.quality.fps, rate, &format!("{rate} fps"));
            }
        });
        ui.add_space(5.);
        w::caption(ui, p, "Bitrate in Mbps");
        ui.horizontal_wrapped(|ui| {
            for rate in [
                None,
                Some(500),
                Some(1000),
                Some(2000),
                Some(4000),
                Some(6000),
                Some(8000),
                Some(10000),
            ] {
                let title = rate.map_or("Auto".into(), |k| format!("{}", k as f32 / 1000.));
                dialog::tab(ui, p, &mut self.quality.kbps, rate, &title);
            }
        });
    }
}

impl Screens {
    pub(super) fn stream_controls(&mut self, ui: &mut eg::Ui, p: Palette) {
        let Some(source) = self.local.as_ref().filter(|s| s.live()) else {
            return;
        };
        let Some(cap) = source.cap() else { return };
        let button = if ui.available_width() > 524. {
            let q = self.options.quality;
            let summary = format!("{}p · {} fps", q.size.height(), q.fps);
            w::hand(
                ui.add(
                    eg::Button::new((
                        w::glyph(i::SLIDERS_HORIZONTAL, 15., p.secondary),
                        bold(&summary, 13.),
                    ))
                    .min_size(eg::vec2(135., 30.))
                    .corner_radius(8),
                ),
            )
            .on_hover_text("Stream quality")
        } else {
            w::tool(ui, p, i::SLIDERS_HORIZONTAL, "Stream quality", false)
        };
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
        self.options.tuning(ui, p, cap);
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
