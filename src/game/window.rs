//! Create every overlay without activation. The Windows wheel can explicitly
//! request focus for the duration of a shortcut after its window is ready.
use crate::eg;

#[cfg(any(target_os = "windows", test))]
mod focus;
#[cfg(target_os = "windows")]
pub(super) mod windows;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlayWindow {
    Wheel,
    GameWheel,
    Callers,
    Controls,
}

impl OverlayWindow {
    fn title(self) -> &'static str {
        match self {
            Self::Wheel => "Haven · Soundboard",
            Self::GameWheel => "Haven · Soundboard in game",
            Self::Callers => "Haven · In call",
            Self::Controls => "Haven · Call controls",
        }
    }

    fn id(self) -> eg::ViewportId {
        eg::ViewportId::from_hash_of(match self {
            Self::Wheel => "haven-game-wheel",
            Self::GameWheel => "haven-game-wheel-input",
            Self::Callers => "haven-call-overlay",
            Self::Controls => "haven-call-controls",
        })
    }

    fn passive(self) -> bool {
        matches!(self, Self::Wheel | Self::Callers)
    }

    fn builder(self) -> eg::ViewportBuilder {
        eg::ViewportBuilder::default()
            .with_title(self.title())
            .with_decorations(false)
            .with_active(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_has_shadow(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_mouse_passthrough(self.passive())
    }

    pub(crate) fn show(
        self,
        ctx: &eg::Context,
        position: Option<eg::Pos2>,
        size: eg::Vec2,
        mut paint: impl FnMut(&mut eg::Ui),
    ) {
        let mut builder = self.builder().with_inner_size(size);
        if let Some(position) = position {
            builder = builder.with_position(position);
        }
        ctx.show_viewport_immediate(self.id(), builder, |root, class| {
            if class != eg::ViewportClass::Immediate {
                return;
            }
            let ctx = root.ctx();
            // egui starts a new pass counter when a hidden overlay reopens,
            // even when it has exactly the same id, position and dimensions.
            let first = ctx.cumulative_pass_nr() == 0;
            if first && self.passive() {
                #[cfg(target_os = "macos")]
                super::display::prepare_window(self.title());
                ctx.send_viewport_cmd(eg::ViewportCommand::MousePassthrough(true));
            }
            #[cfg(target_os = "windows")]
            windows::prepare(root, self, first);
            paint(root);
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mouse {
    Waiting,
    Absolute,
    Relative,
    Cancel,
}

/// A normal wheel and the confirmation after playback stay click-through.
/// Only the held Windows game wheel can borrow focus.
#[derive(Default)]
pub(crate) struct WheelFocus {
    #[cfg(target_os = "windows")]
    hold: Option<focus::Hold<windows::Windows>>,
}

impl WheelFocus {
    pub(crate) fn window(&self) -> OverlayWindow {
        #[cfg(target_os = "windows")]
        if self.hold.is_some() {
            return OverlayWindow::GameWheel;
        }
        OverlayWindow::Wheel
    }

    pub(crate) fn show(&mut self) {
        #[cfg(target_os = "windows")]
        if let Some(hold) = &mut self.hold {
            hold.show();
        }
    }

    pub(crate) fn poll(&mut self) -> Mouse {
        #[cfg(target_os = "windows")]
        if let Some(hold) = &mut self.hold {
            return hold.poll();
        }
        Mouse::Absolute
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_held_game_wheel_and_controls_receive_pointer_input() {
        use OverlayWindow::*;
        assert_ne!(Wheel.id(), GameWheel.id());
        for (window, passive) in [
            (Wheel, true),
            (GameWheel, false),
            (Callers, true),
            (Controls, false),
        ] {
            let builder = window.builder();
            assert_eq!(builder.title.as_deref(), Some(window.title()));
            assert_eq!(builder.transparent, Some(true));
            assert_eq!(builder.has_shadow, Some(false));
            assert_eq!(builder.decorations, Some(false));
            assert_eq!(builder.active, Some(false));
            assert_eq!(builder.taskbar, Some(false));
            assert_eq!(builder.window_level, Some(eg::WindowLevel::AlwaysOnTop));
            assert_eq!(builder.mouse_passthrough, Some(passive));
        }
    }

    #[test]
    fn closing_and_reopening_repeats_setup_without_changing_focus() {
        let ctx = eg::Context::default();
        ctx.set_embed_viewports(false);
        eg::Context::set_immediate_viewport_renderer(|ctx, mut viewport| {
            let mut input = eg::RawInput {
                viewport_id: viewport.ids.this,
                ..Default::default()
            };
            input.viewports.entry(viewport.ids.this).or_default();
            let _ = ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
        });
        let render = |visible: bool| {
            ctx.run_ui(eg::RawInput::default(), |ui| {
                if visible {
                    for window in [
                        OverlayWindow::Wheel,
                        OverlayWindow::GameWheel,
                        OverlayWindow::Callers,
                        OverlayWindow::Controls,
                    ] {
                        window.show(ui.ctx(), None, eg::vec2(282., 99.), |_| {});
                    }
                }
            })
        };
        for first in [true, false, true] {
            let output = render(true);
            for window in [
                OverlayWindow::Wheel,
                OverlayWindow::GameWheel,
                OverlayWindow::Callers,
                OverlayWindow::Controls,
            ] {
                let commands = &output.viewport_output[&window.id()].commands;
                assert!(!commands
                    .iter()
                    .any(|cmd| matches!(cmd, eg::ViewportCommand::Focus)));
                assert_eq!(
                    commands
                        .iter()
                        .any(|cmd| matches!(cmd, eg::ViewportCommand::MousePassthrough(true))),
                    first && window.passive()
                );
            }
            if !first {
                assert_eq!(render(false).viewport_output.len(), 1);
            }
        }
    }
}
