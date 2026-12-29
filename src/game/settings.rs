use super::*;
use crate::{
    icons as i,
    theme::{bold, Palette},
    widgets as w, C, R,
};
use serde_json::json;

/// Run a short sample when the preview comes into view, then let the
/// settings page sleep. Real callers always follow their own voice activity.
pub(super) fn preview_motion(ui: &eg::Ui, slot: eg::Rect) -> bool {
    if !ui.is_rect_visible(slot) || crate::motion::reduced(ui.ctx()) {
        return false;
    }
    let frame = ui.ctx().cumulative_frame_nr();
    let now = ui.input(|i| i.time);
    let key = ui.id().with("call-wave-preview");
    ui.data_mut(|data| {
        let (last, start) = data.get_temp_mut_or_insert_with(key, || (frame, now));
        if frame.saturating_sub(*last) > 1 {
            *start = now;
        }
        *last = frame;
        now - *start < 2.
    })
}

impl Overlay {
    pub fn settings(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        active: &mut App,
        other_call: Option<&App>,
    ) {
        let prefs = self.prefs.get_or_insert_with(Prefs::load);
        let before = *prefs;
        let available = !cfg!(target_os = "linux")
            || (std::env::var_os("WAYLAND_DISPLAY").is_none()
                && !std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s == "wayland"));
        ui.label(bold("Show people in your call", 16.));
        if !available {
            ui.colored_label(p.secondary,"Call overlays need an X11 session on Linux. The in-app voice list is still available.");
        } else if let Some(Err(message)) = &self.pointer {
            ui.colored_label(p.danger, message);
        }
        ui.add_enabled_ui(available, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.;
                for (mode, label) in [
                    (Mode::Fullscreen, "Full screen"),
                    (Mode::Background, "Other apps"),
                    (Mode::Always, "Always"),
                    (Mode::Off, "Off"),
                ] {
                    w::hand(ui.selectable_value(&mut prefs.mode, mode, label));
                }
            });
        });
        let desc = match prefs.mode {
            Mode::Fullscreen => "Appears over a full-screen or borderless app. For windowed games, choose Other apps.",
            Mode::Background => "Appears whenever you switch away from Haven, including windowed games.",
            Mode::Always => "Appears throughout a call, including over Haven.",
            Mode::Off => "The in-game call list is hidden. Your soundboard shortcut is unchanged.",
        };
        ui.label(R::new(desc).size(13.).color(p.secondary));
        ui.add_space(4.);
        let width = ui.available_width();
        let height = (width * 0.43).clamp(164., 226.);
        let (rect, _) = ui.allocate_exact_size(eg::vec2(width, height), eg::Sense::hover());
        if let Some(texture) = active.art.texture(ui, rect) {
            w::picture(ui.painter(), rect, texture, p.radius);
            ui.painter()
                .rect_filled(rect, p.radius, C::from_black_alpha(38));
        } else {
            ui.painter().rect_filled(rect, p.radius, p.rail);
        }
        // The backdrop lives in the visible window. Resolve callers and
        // avatars against the server hosting the call, just like the overlay.
        let app = other_call
            .filter(|_| active.call.is_none())
            .unwrap_or(active);
        let people = [
            json!({"username":"You","id":app.identity["id"]}),
            json!({"username":"Maya"}),
            json!({"username":"Ellis"}),
        ];
        let demo = || {
            [Status::Quiet, Status::Talking(68), Status::Muted]
                .into_iter()
                .enumerate()
                .map(|(n, status)| Row {
                    user: &people[n],
                    label: name(&people[n]),
                    status,
                    own: n == 0,
                })
                .collect()
        };
        let mut rows = match &app.call {
            Some(call) if call.joined() && !app.prefs.streamer => callers(app, call),
            Some(_) => Vec::new(),
            None => demo(),
        };
        let extra = select(&mut rows, *prefs, 3);
        let inset = rect.shrink(10.);
        let messages = if prefs.messages && prefs.names && app.call.is_none() {
            std::collections::VecDeque::from([chat::Line::sample()])
        } else {
            Default::default()
        };
        let size = prefs.size(rows.len() + usize::from(extra > 0) + 2 * messages.len());
        let scale = (prefs.scale as f32 / 110.)
            .min(inset.width() * 0.68 / size.x)
            .min(inset.height() / size.y);
        let sample = prefs
            .corner
            .align()
            .align_size_within_rect(size * scale, inset);
        paint::list(ui, sample, app, *prefs, &rows, extra, &messages);
        if rows.is_empty() && messages.is_empty() && prefs.mode != Mode::Off {
            let label = if app.prefs.streamer {
                "Hidden in Streamer Mode"
            } else if app.call.as_ref().is_some_and(|c| !c.joined()) {
                "Joining voice…"
            } else if prefs.speakers_only {
                "No one speaking"
            } else {
                "No callers to show"
            };
            let text =
                ui.painter()
                    .layout_no_wrap(label.into(), eg::FontId::proportional(13.), C::WHITE);
            let hint = eg::Rect::from_center_size(rect.center(), text.size());
            ui.painter().rect_filled(
                hint.expand2(eg::vec2(11., 6.)),
                15,
                C::from_black_alpha(170),
            );
            ui.painter().galley(hint.min, text, C::WHITE);
        }
        if prefs.mode == Mode::Off {
            ui.painter()
                .rect_filled(rect, p.radius, C::from_black_alpha(140));
            ui.painter().text(
                rect.center(),
                eg::Align2::CENTER_CENTER,
                "Overlay off",
                eg::FontId::proportional(15.),
                C::WHITE,
            );
        }
        for (corner, label) in [
            (Corner::TopLeft, "Top left"),
            (Corner::TopRight, "Top right"),
            (Corner::BottomLeft, "Bottom left"),
            (Corner::BottomRight, "Bottom right"),
        ] {
            let box_rect = corner
                .align()
                .align_size_within_rect(rect.size() * 0.5, rect);
            let r = ui.interact(box_rect, ui.id().with(label), eg::Sense::click());
            r.widget_info(|| {
                eg::WidgetInfo::selected(
                    eg::WidgetType::Button,
                    true,
                    corner == prefs.corner,
                    label,
                )
            });
            let r = w::hand(r).on_hover_text(label);
            if r.clicked() {
                prefs.corner = corner;
            }
            if r.hovered() || r.has_focus() || corner == prefs.corner {
                let offset = eg::vec2(
                    if corner.right() { -1. } else { 1. },
                    if corner.bottom() { -1. } else { 1. },
                );
                let point = box_rect.center() - box_rect.size() * 0.5 * offset + offset * 6.;
                let color = if corner == prefs.corner {
                    C::from_rgb(124, 255, 194)
                } else {
                    C::WHITE
                };
                ui.painter().add(eg::Shape::line(
                    vec![
                        point + eg::vec2(17. * offset.x, 0.),
                        point,
                        point + eg::vec2(0., 17. * offset.y),
                    ],
                    eg::Stroke::new(2.5_f32, color),
                ));
            }
        }
        ui.label(
            R::new("Choose a corner in the preview to move the list.")
                .color(p.muted)
                .size(12.),
        );
        ui.add_space(4.);
        for (label, value, range) in [
            ("Size", &mut prefs.scale, 75..=150),
            ("Opacity", &mut prefs.opacity, 20..=100),
        ] {
            ui.horizontal(|ui| {
                ui.add_sized([70., 22.], eg::Label::new(label).halign(eg::Align::LEFT));
                ui.spacing_mut().slider_width = (ui.available_width() - 72.).max(80.);
                ui.add(eg::Slider::new(value, range).suffix("%"));
            });
        }
        ui.add_space(3.);
        w::dialog::switch(
            ui,
            p,
            &mut prefs.speakers_only,
            "Show only people who are speaking",
        );
        w::dialog::switch(ui, p, &mut prefs.names, "Show names beside avatars");
        w::dialog::switch(ui, p, &mut prefs.show_me, "Include me");
        ui.add_enabled_ui(prefs.names && prefs.mode != Mode::Off, |ui| {
            w::dialog::switch(
                ui,
                p,
                &mut prefs.messages,
                "Show messages from the call channel",
            );
        });
        ui.label(R::new(if !prefs.names{"Turn on names to show messages."}else{"Shows up to two new public messages for seven seconds. Respects your notification settings."}).size(12.).color(p.muted));
        ui.add_space(3.);
        ui.horizontal_top(|ui|{
            ui.label(w::glyph(i::EYE_OFF,16.,p.muted));
            ui.label(R::new("Hidden while you share a screen in Haven. Some exclusive full-screen games block overlays.").size(12.5).color(p.muted));
        });
        ui.separator();
        ui.label(bold("Floating controls", 16.));
        w::dialog::switch(
            ui,
            p,
            &mut prefs.auto_panel,
            "Show call controls when I switch apps",
        );
        ui.label(R::new("Hidden over full-screen games unless you pin the panel. Use the pop-out button beside Leave call at any time.").size(12.5).color(p.muted));
        if self.failed {
            ui.colored_label(p.danger, "Couldn’t save these preferences on this device.");
        }
        if w::hand(ui.button("Reset overlay")).clicked() {
            *prefs = Prefs::default();
        }
        self.dirty |= *prefs != before;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_stops_and_never_substitutes_for_a_quiet_call() {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let p = Palette::default();
        p.apply(&ctx);
        let prefs = Prefs {
            speakers_only: true,
            show_me: false,
            ..Default::default()
        };
        let mut overlay = Overlay {
            prefs: Some(prefs),
            ..Default::default()
        };
        let mut app = App {
            identity: json!({"id":1,"username":"Local"}),
            ..App::default()
        };
        let mut preview = |app: &mut App, other: Option<&App>, t, label: &str| {
            let input = eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(340., 480.),
                )),
                time: Some(t),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| overlay.settings(ui, p, app, other));
            let mut labels = vec![];
            let mut bars = vec![];
            for item in output.shapes {
                match item.shape {
                    eg::Shape::Text(s) => labels.push(s.galley.text().to_owned()),
                    eg::Shape::Rect(r) if r.fill == C::from_rgb(107, 243, 187) => bars.push(r.rect),
                    _ => {}
                }
            }
            assert!(labels.iter().any(|text| text == label), "{labels:?}");
            if app.call.is_some() || other.is_some() {
                assert!(!labels
                    .iter()
                    .any(|text| matches!(text.as_str(), "Maya" | "Ellis")));
            }
            bars
        };
        let start = preview(&mut app, None, 0., "Maya");
        assert_eq!(start.len(), 5);
        assert_ne!(start, preview(&mut app, None, 0.12, "Maya"));
        let still = preview(&mut app, None, 2.1, "Maya");
        assert_eq!(still, preview(&mut app, None, 2.8, "Maya"));
        let mut call = Voice::test_call();
        call.roster = (2..=8)
            .map(|id| json!({"id":id,"username":format!("Guest {id}")}))
            .collect();
        app.call = Some(call);
        assert!(preview(&mut app, None, 3., "No one speaking").is_empty());
        app.call
            .as_mut()
            .unwrap()
            .receive("voice-speaking", &json!({"userId":8,"speaking":true}));
        assert_eq!(preview(&mut app, None, 3.1, "Guest 8").len(), 5);
        let mut other = App {
            identity: json!({"id":8, "username":"Other server"}),
            ..Default::default()
        };
        assert_eq!(preview(&mut other, Some(&app), 3.15, "Guest 8").len(), 5);
        app.call.as_mut().unwrap().roster[6]["isMuted"] = json!(true);
        assert!(preview(&mut app, None, 3.2, "No one speaking").is_empty());
        app.prefs.streamer = true;
        assert!(preview(&mut other, Some(&app), 3.3, "Hidden in Streamer Mode").is_empty());
    }
}
