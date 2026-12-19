use super::{bytes_label, Editor, Edits, Original, Tool};
use crate::{
    eg, icons as i,
    theme::{bold, Palette},
    widgets as w, R,
};

impl Editor {
    fn tools(&mut self, ui: &mut eg::Ui, p: Palette) {
        let redo = ui.input_mut(|k| {
            k.consume_key(eg::Modifiers::COMMAND | eg::Modifiers::SHIFT, eg::Key::Z)
        });
        let undo = ui.input_mut(|k| k.consume_key(eg::Modifiers::COMMAND, eg::Key::Z));
        if redo || undo {
            self.undo(redo);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (tool, name, icon, help) in [
                (
                    Tool::Crop,
                    "Crop",
                    i::CROP,
                    "Drag a crop or resize its edges. Double-click to show the full image.",
                ),
                (
                    Tool::Cover,
                    "Cover",
                    i::SQUARE,
                    "Draw a solid, opaque box over private details.",
                ),
                (
                    Tool::Arrow,
                    "Arrow",
                    i::MOVE_UP_RIGHT,
                    "Drag from the tail to the tip of an arrow.",
                ),
            ] {
                let chosen = self.tool == tool;
                let (rect, response) =
                    ui.allocate_exact_size(eg::vec2(83., 32.), eg::Sense::click());
                response.widget_info(|| {
                    eg::WidgetInfo::selected(eg::WidgetType::SelectableLabel, true, chosen, name)
                });
                if chosen || response.hovered() {
                    ui.painter().rect_filled(
                        rect,
                        p.radius,
                        if chosen { p.active } else { p.hover },
                    );
                }
                let fg = if chosen { p.accent } else { p.text };
                w::icon(
                    ui.painter(),
                    eg::pos2(rect.left() + 16., rect.center().y),
                    icon,
                    16.,
                    fg,
                );
                ui.painter().text(
                    eg::pos2(rect.left() + 30., rect.center().y),
                    eg::Align2::LEFT_CENTER,
                    name,
                    eg::FontId::proportional(14.),
                    fg,
                );
                if w::hand(response).on_hover_text(help).clicked() {
                    self.tool = tool;
                    self.drag = None;
                }
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!self.future.is_empty(), |ui| {
                        w::tool(
                            ui,
                            p,
                            i::REDO_2,
                            &format!("Redo  {}", w::shortcut("Shift + Z")),
                            false,
                        )
                    })
                    .inner
                    .clicked()
                {
                    self.undo(true);
                }
                if ui
                    .add_enabled_ui(!self.history.is_empty(), |ui| {
                        w::tool(
                            ui,
                            p,
                            i::UNDO_2,
                            &format!("Undo  {}", w::shortcut("Z")),
                            false,
                        )
                    })
                    .inner
                    .clicked()
                {
                    self.undo(false);
                }
                ui.separator();
                if w::tool(ui, p, i::ROTATE_CW, "Rotate right", false).clicked() {
                    let mut next = self.edits.clone();
                    next.turns = (next.turns + 1) % 4;
                    self.commit(next);
                }
            });
        });
    }
    fn footer(&mut self, ui: &mut eg::Ui, p: Palette, source: &Original) -> bool {
        ui.horizontal(|ui|{
            let mut compact=self.edits.compact;
            if w::hand(ui.checkbox(&mut compact,"Compact")).on_hover_text("Fit within 1920 × 1920, keeping proportions. Uses JPEG for opaque images and PNG for transparency.").changed(){
                self.commit(Edits{compact,..self.edits.clone()});
            }
            let (w,h)=self.edits.output_size();
            let mode=if self.edits.compact{"up to 1920 px"}else{"lossless PNG"};
            ui.label(R::new(format!("{w} × {h}  ·  {mode}")).color(p.secondary).size(13.));
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|{
                if w::hand(ui.button("Reset")).on_hover_text("Clear all edits").clicked(){
                    self.commit(Edits::new(source.pixels.dimensions()));
                }
            });
        });
        ui.separator();
        let mut cancel = false;
        ui.horizontal(|ui| {
            let available = (ui.available_width() - 210.).max(70.);
            let caption = if let Some(e) = self.error {
                e
            } else if self.saving.is_some() {
                "Preparing your copy…"
            } else {
                "Applies to this draft only"
            };
            ui.add_sized(
                [available, 32.],
                eg::Label::new(
                    R::new(caption)
                        .color(if self.error.is_some() {
                            p.danger
                        } else {
                            p.secondary
                        })
                        .size(13.),
                )
                .wrap(),
            );
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                if self.saving.is_some() {
                    ui.add(eg::Spinner::new().size(22.));
                } else if w::labeled(ui, p, i::CHECK, "Apply", true, 100., 34.)
                    .on_hover_text("Replace this draft with a new copy without metadata")
                    .clicked()
                {
                    self.save(source, ui.ctx());
                }
                cancel = w::hand(ui.button("Cancel")).clicked();
            });
        });
        cancel
    }
    pub(super) fn dialog(&mut self, ctx: &eg::Context, p: Palette, source: &Original) -> bool {
        let mut cancel = false;
        let modal = eg::Modal::new("picture-editor".into())
            .frame(w::panel(p))
            .show(ctx, |ui| {
                let screen = ctx.screen_rect().size();
                ui.set_width((screen.x - 76.).clamp(384., 878.));
                ui.horizontal(|ui| {
                    ui.label(bold("Edit image", 21.));
                    let dims = source.pixels.dimensions();
                    ui.label(
                        R::new(format!(
                            "{} × {}  ·  {}",
                            dims.0,
                            dims.1,
                            bytes_label(source.size)
                        ))
                        .color(p.muted)
                        .size(12.),
                    );
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        cancel = w::tool(ui, p, i::X, "Discard changes", false).clicked()
                    });
                });
                ui.add_enabled_ui(self.saving.is_none(), |ui| {
                    self.tools(ui, p);
                    let height = (screen.y - 288. - if self.error.is_some() { 32. } else { 0. })
                        .clamp(134., 568.);
                    self.canvas(ui, p, source.pixels.dimensions(), &source.texture, height);
                    let tip = if self.edits.covers.len() + self.edits.arrows.len() >= 48
                        && self.tool != Tool::Crop
                    {
                        "Undo a mark before adding another."
                    } else {
                        match self.tool {
                            Tool::Crop => {
                                "Drag to crop. Move or resize the frame. Double-click to reset."
                            }
                            Tool::Cover => "Drag a solid box over anything you want to hide.",
                            Tool::Arrow => "Drag towards the detail you want to point out.",
                        }
                    };
                    ui.add(eg::Label::new(R::new(tip).size(13.).color(p.secondary)).truncate())
                        .on_hover_text(tip);
                });
                cancel |= self.footer(ui, p, source);
            });
        cancel || modal.should_close()
    }
}
