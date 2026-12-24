//! Keep the quick mic menu and full settings in the same order.
use super::{bold, eg, i, w, Palette, Preset, R};
use crate::voice::effects::Settings;

fn choice(ui: &mut eg::Ui, p: Palette, preset: Preset, selected: bool, width: f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(eg::vec2(width, 29.), eg::Sense::click());
    response.widget_info(|| {
        eg::WidgetInfo::selected(
            eg::WidgetType::SelectableLabel,
            response.enabled(),
            selected,
            preset.label(),
        )
    });
    let hover = response.hovered() || response.has_focus();
    let (fill, ink) = if selected {
        (p.accent, p.on_accent)
    } else if hover {
        (p.hover, p.text)
    } else {
        (p.input, p.secondary)
    };
    let radius = p.radius.min(7);
    ui.painter().rect_filled(rect, radius, fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            radius,
            eg::Stroke::new(1_f32, ink),
            eg::StrokeKind::Inside,
        );
    }
    let size = if width < 92. { 12. } else { 13. };
    let font = eg::FontId::new(size, eg::FontFamily::Name("Semibold".into()));
    let text = ui
        .painter()
        .layout_no_wrap(preset.label().into(), font, ink);
    let check = selected && text.size().x + 30. <= width;
    let start = rect.center() - text.size() * 0.5 + eg::vec2(if check { 9. } else { 0. }, 0.);
    if check {
        w::icon(
            ui.painter(),
            eg::pos2(start.x - 11., rect.center().y),
            i::CHECK,
            14.,
            ink,
        );
    }
    ui.painter().galley(start, text, ink);
    w::hand(response)
        .on_hover_text(preset.description())
        .clicked()
}

pub(super) fn picker(ui: &mut eg::Ui, p: Palette, selected: &mut Preset) -> bool {
    let mut clicked = false;
    ui.scope(|ui| {
        let width = ui.available_width();
        let columns = if width < 306. { 2 } else { 4 };
        let captions = width >= 474.;
        let gap = 5.;
        let caption_width = if captions { 62. } else { 0. };
        let cell = (width - caption_width + gap) / columns as f32 - gap;
        ui.spacing_mut().item_spacing = eg::vec2(gap, gap);
        for (name, group) in ["Pitch", "Voices", "Digital", "Space", "Neural"]
            .into_iter()
            .zip(Preset::GRID.as_chunks::<4>().0)
        {
            if !captions && group[0].neural() {
                ui.label(bold("Neural voices", 12.).color(p.muted));
            }
            for row in group.chunks(columns) {
                ui.horizontal(|ui| {
                    if captions {
                        ui.add_sized(
                            [caption_width - gap, 29.],
                            eg::Label::new(bold(name, 12.).color(p.muted)).halign(eg::Align::Min),
                        );
                    }
                    for &preset in row {
                        let chosen = *selected == preset
                            || (preset == Preset::Scouser && selected.scouser());
                        if choice(ui, p, preset, chosen, cell) {
                            if !chosen {
                                *selected = preset;
                            }
                            clicked = true;
                        }
                    }
                });
            }
        }
        if selected.scouser() {
            ui.horizontal_wrapped(|ui| {
                ui.label(bold("Scouser", 13.).color(p.secondary));
                for (preset, name) in [
                    (Preset::Scouser, "Classic"),
                    (Preset::NeuralScouser, "Neural"),
                ] {
                    clicked |= w::hand(ui.selectable_value(selected, preset, name))
                        .on_hover_text(preset.description())
                        .clicked();
                }
            });
        }
    });
    clicked
}

pub(super) fn adjust(ui: &mut eg::Ui, p: Palette, options: &mut Settings) {
    let preset = options.preset;
    ui.label(R::new(preset.description()).size(13.).color(p.secondary));
    if preset == Preset::NeuralScouser {
        w::dialog::switch(ui, p, &mut options.pronunciation, "Change pronunciation").on_hover_text(
            "Record one take, then switch this on and off to compare it. Try saying “Turn back at the first bus stop.”",
        );
        if options.pronunciation {
            ui.label(
                R::new("Experimental · Shifts some vowels and softens t and k sounds. Adds 30 ms.")
                    .size(12.)
                    .color(p.muted),
            );
        }
    } else if preset.neural() {
        ui.label(
            R::new("A local model recreates your voice as you speak.")
                .size(12.)
                .color(p.muted),
        );
    }
    if preset == Preset::Off {
        return;
    }
    ui.horizontal(|ui| {
        let pitch = preset.pitch_range();
        ui.label(if pitch.is_some() { "Pitch" } else { "Strength" });
        let reserve = if pitch.is_some() { 119. } else { 66. };
        ui.spacing_mut().slider_width = (ui.available_width() - reserve).clamp(58., 242.);
        let accent = preset == Preset::NeuralScouser && options.pronunciation;
        let amount = options.amount_mut();
        let range = pitch.clone().unwrap_or(5..=100);
        let slider = w::hand(ui.add(eg::Slider::new(amount, range).show_value(false)));
        if accent {
            slider.on_hover_text(
                "Try 90% for everyday speech or 100% for a broader Liverpool accent.",
            );
        }
        let value = if pitch.is_some() {
            let sign = if preset.lower() { "−" } else { "+" };
            let unit = if *amount == 1 {
                "semitone"
            } else {
                "semitones"
            };
            format!("{sign}{amount} {unit}")
        } else {
            format!("{amount}%")
        };
        ui.label(bold(value, 13.).color(p.accent));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call_ui::CallSettings;

    fn context() -> (eg::Context, Palette) {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let p = Palette::default();
        p.apply(&ctx);
        (ctx, p)
    }

    fn locate(frame: &eg::FullOutput, name: &str) -> eg::Pos2 {
        frame
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                eg::Shape::Text(text) if text.galley.text() == name => {
                    let bounds = eg::Rect::from_min_size(text.pos, text.galley.size());
                    assert!(
                        shape.clip_rect.expand(1.).contains_rect(bounds),
                        "{name} clipped at {bounds:?} in {:?}",
                        shape.clip_rect
                    );
                    Some(bounds.center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {name}"))
    }

    fn pointer(pos: eg::Pos2, button: eg::PointerButton, pressed: bool) -> Vec<eg::Event> {
        vec![
            eg::Event::PointerMoved(pos),
            eg::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: eg::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn all_presets_can_be_selected_at_narrow_and_full_widths() {
        let (ctx, p) = context();
        for width in [258., 306., 320., 348., 376., 598.] {
            let mut active = Preset::Off;
            let frame = |active: &mut Preset, events| {
                ctx.run_ui(
                    eg::RawInput {
                        screen_rect: Some(eg::Rect::from_min_size(
                            eg::Pos2::ZERO,
                            eg::vec2(width, 430.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |root| {
                        eg::CentralPanel::default()
                            .frame(eg::Frame::NONE)
                            .show_inside(root, |ui| {
                                picker(ui, p, active);
                                assert!(ui.min_rect().width() <= width + 1.);
                            });
                    },
                )
            };
            for preset in Preset::GRID.iter().copied().rev() {
                let pos = locate(&frame(&mut active, vec![]), preset.label());
                for down in [true, false] {
                    frame(&mut active, pointer(pos, eg::PointerButton::Primary, down));
                }
                assert_eq!(active, preset);
                if preset == Preset::Scouser {
                    for (label, voice) in [
                        ("Neural", Preset::NeuralScouser),
                        ("Classic", Preset::Scouser),
                    ] {
                        let frame_output = frame(&mut active, vec![]);
                        let pos = frame_output
                            .shapes
                            .iter()
                            .rev()
                            .find_map(|shape| match &shape.shape {
                                eg::Shape::Text(t) if t.galley.text() == label => {
                                    Some(t.pos + t.galley.size() * 0.5)
                                }
                                _ => None,
                            })
                            .unwrap();
                        for down in [true, false] {
                            frame(&mut active, pointer(pos, eg::PointerButton::Primary, down));
                        }
                        assert_eq!(active, voice);
                    }
                }
            }
        }
    }

    #[test]
    fn quick_menu_selects_a_voice_without_changing_the_mute_preference() {
        let (ctx, p) = context();
        let mut settings = CallSettings::default();
        settings.devices.join_muted = true;
        let rect = eg::Rect::from_min_size(eg::pos2(210., 435.), eg::vec2(28., 28.));
        let mut frame = |events| {
            ctx.run_ui(
                eg::RawInput {
                    screen_rect: Some(eg::Rect::from_min_size(
                        eg::Pos2::ZERO,
                        eg::vec2(520., 480.),
                    )),
                    events,
                    ..Default::default()
                },
                |root| {
                    eg::CentralPanel::default().show_inside(root, |ui| {
                        let mic = ui.allocate_rect(rect, eg::Sense::click());
                        settings.effect_menu(&mic, p, None);
                    });
                },
            )
        };
        frame(vec![]);
        for down in [true, false] {
            frame(pointer(rect.center(), eg::PointerButton::Secondary, down));
        }
        for _ in 0..4 {
            frame(vec![]);
        }
        let output = frame(vec![]);
        for preset in Preset::GRID {
            let pos = locate(&output, preset.label());
            assert!(pos.x < 520. && pos.y < 480.);
        }
        locate(&output, "Adjust and test…");
        let pos = locate(&output, "Scouser");
        for down in [true, false] {
            frame(pointer(pos, eg::PointerButton::Primary, down));
        }
        for _ in 0..3 {
            frame(vec![]);
        }
        let pos = locate(&frame(vec![]), "Neural");
        for down in [true, false] {
            frame(pointer(pos, eg::PointerButton::Primary, down));
        }
        assert_eq!(settings.devices.input.effect.preset, Preset::NeuralScouser);
        assert!(settings.devices.join_muted);
    }
}
