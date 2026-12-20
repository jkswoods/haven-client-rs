//! All editable fields use egui's own selection, clipboard and undo handling.
//! Menu actions follow the same input path as the corresponding shortcuts.
use crate::eg;
use eg::{text_edit::TextEditOutput, Id, Key, Modifiers, Response, TextEdit, Ui, ViewportCommand};

pub(crate) trait EditMenu {
    fn edit(&mut self, editor: TextEdit<'_>) -> Response;
    fn secret(&mut self, editor: TextEdit<'_>) -> Response;
    fn composer_edit(
        &mut self,
        editor: TextEdit<'_>,
        paste_image: Option<&mut bool>,
    ) -> TextEditOutput;
}
impl EditMenu for Ui {
    fn edit(&mut self, editor: TextEdit<'_>) -> Response {
        show(self, editor, false, None).response.response
    }
    fn secret(&mut self, editor: TextEdit<'_>) -> Response {
        show(self, editor, true, None).response.response
    }
    fn composer_edit(
        &mut self,
        editor: TextEdit<'_>,
        paste_image: Option<&mut bool>,
    ) -> TextEditOutput {
        show(self, editor, false, paste_image)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
}
impl Action {
    fn shortcut(self) -> (Modifiers, Key) {
        use Action::*;
        match self {
            Undo => (Modifiers::COMMAND, Key::Z),
            Redo => (Modifiers::COMMAND | Modifiers::SHIFT, Key::Z),
            Cut => (Modifiers::COMMAND, Key::X),
            Copy => (Modifiers::COMMAND, Key::C),
            Paste => (Modifiers::COMMAND, Key::V),
            Delete => (Modifiers::NONE, Key::Delete),
            SelectAll => (Modifiers::COMMAND, Key::A),
        }
    }
    fn apply(self, field: &Response) {
        field.request_focus();
        let ctx = &field.ctx;
        match self {
            Self::Cut => ctx.send_viewport_cmd(ViewportCommand::RequestCut),
            Self::Copy => ctx.send_viewport_cmd(ViewportCommand::RequestCopy),
            Self::Paste => ctx.send_viewport_cmd(ViewportCommand::RequestPaste),
            _ => ctx.data_mut(|d| {
                d.insert_temp(command_id(), (field.id, self));
            }),
        }
        ctx.request_repaint();
    }
}
fn command_id() -> Id {
    Id::new("pending-text-edit")
}
pub(crate) fn input(ctx: &eg::Context, input: &mut eg::RawInput) {
    let pending = ctx.data_mut(|d| {
        let command = d.get_temp::<(Id, Action)>(command_id());
        if command.is_some() {
            d.remove::<(Id, Action)>(command_id());
        }
        command
    });
    let Some((id, action)) = pending else { return };
    if !ctx.memory(|m| m.has_focus(id)) || !input.focused {
        return;
    }
    let (modifiers, key) = action.shortcut();
    // A menu click is a discrete action. Don't leave a synthetic key held.
    for pressed in [false, true] {
        input.events.insert(
            0,
            eg::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            },
        );
    }
}

fn show(
    ui: &mut Ui,
    editor: TextEdit<'_>,
    secret: bool,
    paste_image: Option<&mut bool>,
) -> TextEditOutput {
    // Preserve a selection when the secondary click is inside it, including
    // a backwards selection, even if the editor moved its caret.
    let selection = if ui.input(|i| i.pointer.button_pressed(eg::PointerButton::Secondary)) {
        ui.memory(|m| m.focused()).and_then(|id| {
            let state = TextEdit::load_state(ui.ctx(), id)?;
            let range = state.cursor.char_range()?;
            (range.primary.index != range.secondary.index).then(|| (id, range, state.undoer()))
        })
    } else {
        None
    };
    let mut out = editor.show(ui);
    let field = &out.response;
    if !field.enabled() {
        return out;
    }
    if let Some((_, range, undo)) =
        selection.filter(|(id, _, _)| *id == field.id && field.hovered())
    {
        let [a, b] = range.sorted_cursors();
        if out
            .state
            .cursor
            .char_range()
            .is_some_and(|at| (a.index..=b.index).contains(&at.primary.index))
        {
            out.state.cursor.set_char_range(Some(range));
            out.state.set_undoer(undo);
            out.cursor_range = out.state.cursor.range(&out.galley);
            out.state.clone().store(ui.ctx(), field.id);
        }
    }
    field.context_menu(|ui| {
        use Action::*;
        ui.set_min_width(164.);
        let text = out.galley.text();
        let range = out.state.cursor.char_range().unwrap_or_default();
        let selected = range.primary.index != range.secondary.index;
        let (can_undo, can_redo) = if secret {
            (false, false)
        } else {
            let history = out.state.undoer();
            let now = (range, text.to_owned());
            (history.has_undo(&now), history.has_redo(&now))
        };
        let mut item = |ui: &mut Ui, action: Action, label: &str, enabled: bool| {
            let (mods, key) = action.shortcut();
            let keys = ui
                .ctx()
                .format_shortcut(&eg::KeyboardShortcut::new(mods, key));
            let button = eg::Button::new(label).shortcut_text(keys);
            if super::hand(ui.add_enabled(enabled, button)).clicked() {
                if !secret && matches!(action, Cut | Paste | Delete) {
                    // Give each menu edit its own undo step, even for rapid clicks.
                    let mut history = out.state.undoer();
                    history.add_undo(&(range, text.to_owned()));
                    out.state.set_undoer(history);
                    out.state.clone().store(ui.ctx(), field.id);
                }
                ui.close();
                action.apply(field);
            }
        };
        if !secret {
            item(ui, Undo, "Undo", can_undo);
            item(ui, Redo, "Redo", can_redo);
            ui.separator();
            item(ui, Cut, "Cut", selected);
            item(ui, Copy, "Copy", selected);
        }
        item(ui, Paste, "Paste", true);
        if let Some(paste) = paste_image {
            let keys = ui.ctx().format_shortcut(&eg::KeyboardShortcut::new(
                Modifiers::COMMAND | Modifiers::SHIFT,
                Key::I,
            ));
            if super::hand(ui.add(eg::Button::new("Paste image").shortcut_text(keys))).clicked() {
                *paste = true;
                ui.close();
                field.request_focus();
            }
        }
        item(ui, Delete, "Delete", selected);
        ui.separator();
        item(ui, SelectAll, "Select all", !text.is_empty());
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use eg::text::{CCursor, CCursorRange};

    #[derive(Default)]
    struct Field {
        ctx: eg::Context,
        value: String,
        secret: bool,
    }
    impl Field {
        fn frame(&mut self, events: Vec<eg::Event>) -> eg::FullOutput {
            let mut raw = eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(500., 400.),
                )),
                events,
                ..Default::default()
            };
            input(&self.ctx, &mut raw);
            self.ctx.run_ui(raw, |root| {
                eg::CentralPanel::default().show_inside(root, |ui| {
                    let edit = TextEdit::singleline(&mut self.value)
                        .id(Id::new("field"))
                        .password(self.secret)
                        .desired_width(270.)
                        .margin(6)
                        .char_limit(16);
                    if self.secret {
                        ui.secret(edit);
                    } else {
                        ui.edit(edit);
                    }
                });
            })
        }
        fn select(&mut self, a: usize, b: usize) {
            self.frame(vec![]);
            let id = Id::new("field");
            let mut state = TextEdit::load_state(&self.ctx, id).unwrap();
            state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
            state.store(&self.ctx, id);
            self.ctx.memory_mut(|m| m.request_focus(id));
            self.frame(vec![]);
        }
        fn click(&mut self, pos: eg::Pos2, button: eg::PointerButton) -> eg::FullOutput {
            let pointer = |pressed| {
                vec![
                    eg::Event::PointerMoved(pos),
                    eg::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]
            };
            self.frame(pointer(true));
            self.frame(pointer(false))
        }
        fn open(&mut self) -> eg::FullOutput {
            self.click(eg::pos2(27., 21.), eg::PointerButton::Secondary);
            self.frame(vec![]);
            self.frame(vec![])
        }
        fn locate(out: &eg::FullOutput, name: &str) -> Option<eg::Pos2> {
            out.shapes.iter().find_map(|s| match &s.shape {
                eg::Shape::Text(t) if t.galley.text() == name => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
        }
        fn choose(&mut self, label: &str) -> eg::FullOutput {
            let menu = self.open();
            let pos = Self::locate(&menu, label).unwrap_or_else(|| panic!("missing {label}"));
            self.click(pos, eg::PointerButton::Primary)
        }
    }

    #[test]
    fn right_click_keeps_selection_and_edits_through_the_focused_field() {
        let mut f = Field {
            value: "hello 🌏".into(),
            ..Default::default()
        };
        f.select(5, 0);
        let out = f.choose("Copy");
        assert!(out.viewport_output[&eg::ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::RequestCopy));
        let copied = f.frame(vec![eg::Event::Copy]);
        assert!(copied
            .platform_output
            .commands
            .iter()
            .any(|c| matches!(c,eg::OutputCommand::CopyText(v) if v=="hello")));
        let out = f.choose("Paste");
        assert!(out.viewport_output[&eg::ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::RequestPaste));
        f.frame(vec![eg::Event::Paste("hi".into())]);
        assert_eq!(f.value, "hi 🌏");
        f.choose("Select all");
        f.frame(vec![]);
        f.choose("Delete");
        f.frame(vec![]);
        assert!(f.value.is_empty());
        f.choose("Undo");
        f.frame(vec![]);
        assert_eq!(f.value, "hi 🌏");
        f.choose("Redo");
        f.frame(vec![]);
        assert!(f.value.is_empty());
    }
    #[test]
    fn secret_fields_can_paste_but_never_offer_copy_or_cut() {
        let mut f = Field {
            value: "abcdef".into(),
            secret: true,
            ..Default::default()
        };
        f.select(0, 6);
        let menu = f.open();
        for (name, visible) in [
            ("Copy", false),
            ("Cut", false),
            ("Paste", true),
            ("Select all", true),
        ] {
            assert_eq!(Field::locate(&menu, name).is_some(), visible);
        }
    }
}
