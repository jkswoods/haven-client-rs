use crate::widgets::EditMenu as _;
mod commands;
mod delivery;
mod gallery;
mod menu;
mod personas;
mod polls;
mod schedule;
pub(crate) mod timestamps;
mod writing;
use crate::{
    dm, eg,
    emoji::{self, Target},
    files::Pending,
    icons as i,
    messages::Action,
    rich, s,
    theme::Palette,
    title, widgets as w, App,
};
pub(crate) use delivery::Delivery;
use eg::text::{CCursor, CCursorRange};
pub(crate) use menu::Options;
use menu::{Sheet, Tool};
use serde_json::json;
use std::{
    ops::Range,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Completion {
    selected: usize,
    dismissed: String,
    prefix: String,
}
fn cursor(ctx: &eg::Context, id: eg::Id, draft: &str) -> Range<usize> {
    let n = draft.chars().count();
    let [start, end] = eg::TextEdit::load_state(ctx, id)
        .and_then(|s| s.cursor.char_range())
        .unwrap_or_else(|| CCursorRange::one(CCursor::new(n)))
        .sorted_cursors();
    start.index.min(n)..end.index.min(n)
}
fn insert(ctx: &eg::Context, id: eg::Id, draft: &mut String, range: Range<usize>, value: &str) {
    let byte = |n| {
        draft
            .char_indices()
            .nth(n)
            .map(|(i, _)| i)
            .unwrap_or(draft.len())
    };
    let pos = range.start + value.chars().count();
    draft.replace_range(byte(range.start)..byte(range.end), value);
    let mut state = eg::TextEdit::load_state(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(pos))));
    state.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
}
fn partial(draft: &str, caret: usize) -> Option<(&str, Range<usize>)> {
    let byte = draft
        .char_indices()
        .nth(caret)
        .map_or(draft.len(), |(i, _)| i);
    let before = &draft[..byte];
    let at = before.rfind([':', '@', '#'])?;
    let token = &before[at..];
    if before[..at]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() || c == '/')
        || (token.starts_with('#')
            && before[..at]
                .split_whitespace()
                .next_back()
                .is_some_and(|word| word.contains("://"))
            && !before[..at].ends_with(char::is_whitespace))
        || token.len() > 65
        || token[1..]
            .chars()
            .any(|c| !c.is_alphanumeric() && !"_+-.".contains(c))
        || (token.starts_with(':') && token.len() < 2)
    {
        return None;
    }
    Some((token, before[..at].chars().count()..caret))
}
pub(crate) fn clipboard() -> Result<Pending, String> {
    use image::ImageEncoder;
    let mut clip = arboard::Clipboard::new().map_err(|_| "Clipboard unavailable.")?;
    let data = clip
        .get_image()
        .map_err(|_| "Copy an image to the clipboard first.")?;
    if data.width > 12288
        || data.height > 12288
        || data.width.saturating_mul(data.height) > 23_000_000
    {
        return Err("Clipboard image too large.".into());
    }
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            &data.bytes,
            data.width as u32,
            data.height as u32,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|_| "Couldn’t read that image.")?;
    if bytes.len() > 32 * 1024 * 1024 {
        return Err("Clipboard image is larger than 32 MiB.".into());
    }
    Ok(Pending::Pasted(bytes.into()))
}
impl App {
    fn composer_id(&self) -> eg::Id {
        eg::Id::new(("composer", self.session_id, s(&self.active, "code")))
    }
    pub fn show_picker(&mut self, ctx: &eg::Context, p: Palette) {
        if let Some((target, code)) = self.picker.show(ctx, p, &self.media) {
            if !self.can_post() {
                return;
            }
            match target {
                Target::Message => {
                    let id = self.composer_id();
                    let range = cursor(ctx, id, &self.draft);
                    insert(ctx, id, &mut self.draft, range, &code);
                    self.nav.composer_focus = true
                }
                Target::Reaction(m) => self.action(ctx, m, Action::React(code)),
            }
        }
    }
    fn complete(&mut self, ui: &mut eg::Ui, id: eg::Id, p: Palette) -> bool {
        let range = cursor(ui.ctx(), id, &self.draft);
        let Some((token, replace)) = partial(&self.draft, range.end).filter(|_| range.is_empty())
        else {
            self.complete = Completion::default();
            return false;
        };
        let prefix = token[1..].to_lowercase();
        if self.complete.dismissed == token {
            return false;
        }
        if self.complete.prefix != token {
            self.complete = Completion {
                prefix: token.to_owned(),
                ..Default::default()
            }
        }
        let emote = token.starts_with(':');
        let channel = token.starts_with('#');
        let options = if channel {
            writing::channels(&self.channels, &prefix)
        } else if emote {
            emoji::completions(&self.media, &prefix, &self.picker)
        } else {
            self.nav
                .mentions
                .iter()
                .chain(self.people.iter())
                .filter_map(|u| {
                    let name = u["username"].as_str()?;
                    let login = u["loginName"].as_str().unwrap_or(name);
                    (name.to_lowercase().starts_with(&prefix)
                        || login.to_lowercase().starts_with(&prefix))
                    .then(|| (format!("@{login}"), name.to_owned()))
                })
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .take(7)
                .collect()
        };
        if options.is_empty() {
            return false;
        }
        let n = options.len();
        let active = &mut self.complete.selected;
        *active = (*active).min(n - 1);
        let key = |key| ui.input_mut(|k| k.consume_key(eg::Modifiers::NONE, key));
        if key(eg::Key::Escape) {
            self.complete.dismissed = token.to_owned();
            return false;
        }
        if key(eg::Key::ArrowDown) {
            *active = (*active + 1) % n;
        }
        if key(eg::Key::ArrowUp) {
            *active = (*active + n - 1) % n;
        }
        let mut choose = key(eg::Key::Tab) || key(eg::Key::Enter);
        eg::Frame::new()
            .fill(p.card)
            .stroke(w::stroke(p))
            .inner_margin(6)
            .corner_radius(p.radius)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 1.;
                let max_width = ui.available_width();
                for (n, (code, label)) in options.iter().enumerate() {
                    let (rect, r) =
                        ui.allocate_exact_size(eg::vec2(max_width, 30.), eg::Sense::click());
                    if r.hovered() && ui.input(|i| i.pointer.delta() != eg::Vec2::ZERO) {
                        *active = n;
                    }
                    if n == *active {
                        ui.painter().rect_filled(rect, 6, p.active);
                    }
                    if emote {
                        emoji::paint(
                            ui,
                            &self.media,
                            code,
                            eg::Rect::from_center_size(
                                rect.left_center() + eg::vec2(18., 0.),
                                eg::Vec2::splat(21.),
                            ),
                        );
                    } else {
                        w::icon(
                            ui.painter(),
                            rect.left_center() + eg::vec2(18., 0.),
                            if channel { i::HASH } else { i::AT_SIGN },
                            16.,
                            p.accent,
                        );
                    }
                    ui.painter_at(rect).text(
                        rect.left_center() + eg::vec2(39., 0.),
                        eg::Align2::LEFT_CENTER,
                        label,
                        eg::FontId::proportional(14.),
                        if *active == n { p.accent } else { p.secondary },
                    );
                    if r.is_pointer_button_down_on() {
                        self.options.slash.selecting = true;
                    }
                    if w::hand(r).clicked() {
                        choose = true;
                        *active = n;
                    }
                }
            });
        if choose {
            let code = &options[*active].0;
            if emote {
                self.picker.remember(code)
            }
            insert(ui.ctx(), id, &mut self.draft, replace, &format!("{code} "));
            self.complete = Completion::default();
            self.nav.composer_focus = true;
        }
        !choose
    }
    pub fn input_bar(&mut self, ui: &mut eg::Ui, p: Palette) {
        let id = self.composer_id();
        let focus = ui.memory(|m| m.has_focus(id));
        let popup = id.with("message-options");
        let available = ui.memory(|m| m.top_modal_layer().is_none())
            && !eg::Popup::is_id_open(ui.ctx(), popup)
            && self.options.sheet.is_none()
            && !self.picker.visible()
            && self.note.is_none()
            && !self.files.picture.open()
            && !self.board.open
            && !self.addons.open;
        if self.files.pending.is_none() && crate::files::sticker(self.draft.trim()) {
            self.sticker_draft(ui, p, available);
            return;
        }
        // Pressing a suggestion temporarily removes focus from the editor.
        // Keep it present until the matching pointer-up can select the row.
        let selecting = std::mem::take(&mut self.options.slash.selecting);
        let suggestions = available
            && ((focus || selecting) && self.complete_slash(ui, id, p)
                || (focus || selecting) && self.complete(ui, id, p));
        let list = available && focus && writing::list(ui.ctx(), id, &mut self.draft, suggestions);
        let key = |key| ui.input_mut(|k| k.consume_key(eg::Modifiers::NONE, key));
        let mut paste = false;
        let mut screenshot = false;
        if available {
            screenshot = !self.prefs.streamer && w::command_shift(ui.ctx(), eg::Key::P);
            if self.text_post()
                && ui.input_mut(|k| k.consume_key(eg::Modifiers::COMMAND, eg::Key::E))
            {
                self.picker.open(Target::Message);
            }
            if focus && key(eg::Key::Escape) {
                self.nav.reply = None;
                self.files.pending = None
            }
            if focus && self.draft.is_empty() && !suggestions && key(eg::Key::ArrowUp) {
                if let Some(m) = self
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m["user_id"] == self.identity["id"] && !dm::protected(m))
                {
                    self.action(ui.ctx(), m.clone(), Action::Edit)
                }
            }
            if !self.files.busy() && self.can_upload() {
                paste = ui.input_mut(|s| {
                    s.consume_key(eg::Modifiers::COMMAND | eg::Modifiers::SHIFT, eg::Key::I)
                });
                let paths = ui.input_mut(|s| {
                    std::mem::take(&mut s.raw.dropped_files)
                        .into_iter()
                        .filter_map(|f| f.path)
                        .collect::<Vec<_>>()
                });
                if !paths.is_empty() {
                    self.attach_paths(paths);
                }
            }
        }
        let mut schedule = available
            && focus
            && self.can_schedule()
            && ui.input_mut(|i| i.consume_key(eg::Modifiers::COMMAND, eg::Key::Enter));
        let submit = available && focus && !schedule && key(eg::Key::Enter);
        self.delivery_chips(ui, p);
        let mut send = false;
        let enabled = !self.files.busy();
        let mut choose_file = false;
        eg::Frame::new()
            .fill(p.input)
            .stroke(eg::Stroke::new(
                1_f32,
                if focus {
                    p.accent.gamma_multiply(0.42)
                } else {
                    p.line
                },
            ))
            .inner_margin(eg::Margin::symmetric(9, 7))
            .corner_radius(13)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                // Match the attachment button, gap, right controls and edit margins.
                // Measure once and hand the same galley to the editor on clean frames.
                let wrap = (ui.available_width() - 33. - 4. - 90. - 6.).max(42.);
                let (galley, mut decor) =
                    rich::layout(ui, &self.media, &self.draft, p, 15., wrap, true);
                let height = (galley.size().y + 12.).ceil().clamp(34., 132.);
                let mut measured = Some(galley);
                ui.allocate_ui_with_layout(
                    eg::vec2(ui.available_width(), height),
                    eg::Layout::left_to_right(eg::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        let clip = ui
                            .add_enabled_ui(enabled, |ui| {
                                w::tool_at(
                                    ui,
                                    p,
                                    i::CIRCLE_PLUS,
                                    self.prefs.language.tr("More message options"),
                                    eg::Popup::is_id_open(ui.ctx(), popup),
                                    33.,
                                    22.,
                                    p.secondary,
                                )
                            })
                            .inner;
                        self.options.anchor = Some(clip.rect);
                        if clip.clicked() || clip.secondary_clicked() {
                            eg::Popup::toggle_id(ui.ctx(), popup);
                        }
                        if let Some(action) = self.message_menu_popup(ui, p, &clip, popup) {
                            eg::Popup::close_all(ui.ctx());
                            match action {
                                Tool::File => choose_file = true,
                                Tool::Paste => paste = true,
                                Tool::Screenshot => screenshot = true,
                                tool => self.show_option(tool, ui.ctx()),
                            }
                        }
                        let width = (ui.available_width() - 90.).max(48.);
                        let editor = if !self.text_post() {
                            ui.add_sized(
                                [width, 34.],
                                eg::Label::new(self.prefs.language.tr("Media only")).truncate(),
                            )
                        } else {
                            eg::ScrollArea::vertical()
                                .id_salt(("input", id))
                                .max_height(height)
                                .min_scrolled_height(height)
                                .max_width(width)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let mut layout =
                                        |ui: &eg::Ui, text: &dyn eg::TextBuffer, width: f32| {
                                            let text = text.as_str();
                                            if let Some(galley) = measured
                                                .take()
                                                .filter(|_| (width - wrap).abs() < 0.25)
                                            {
                                                return galley;
                                            }
                                            let (g, d) = rich::layout(
                                                ui,
                                                &self.media,
                                                text,
                                                p,
                                                15.,
                                                width,
                                                true,
                                            );
                                            decor = d;
                                            g
                                        };
                                    let image = (available
                                        && self.can_upload()
                                        && self.files.accepts_more())
                                    .then_some(&mut paste);
                                    let edit = ui.composer_edit(
                                        eg::TextEdit::multiline(&mut self.draft)
                                            .id(id)
                                            .desired_rows(1)
                                            .desired_width(width - 6.)
                                            .frame(eg::Frame::NONE)
                                            .font(eg::FontId::proportional(15.))
                                            .return_key(eg::KeyboardShortcut::new(
                                                eg::Modifiers::SHIFT,
                                                eg::Key::Enter,
                                            ))
                                            .hint_text(format!("Message {}", title(&self.active)))
                                            .margin(eg::Margin::symmetric(3, 6))
                                            .layouter(&mut layout),
                                        image,
                                    );
                                    if !self.draft.is_empty() {
                                        decor.paint(
                                            ui,
                                            &self.media,
                                            &edit.galley,
                                            edit.galley_pos,
                                            edit.text_clip_rect,
                                            false,
                                        );
                                    }
                                    edit.response.response
                                })
                                .inner
                        };
                        if editor.changed()
                            && !self.draft.is_empty()
                            && self
                                .nav
                                .sent_typing
                                .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
                        {
                            self.emit("typing", json!({"code":self.active["code"]}));
                            self.nav.sent_typing = Some(Instant::now());
                        }
                        if self.nav.composer_focus && available {
                            editor.request_focus();
                            self.nav.composer_focus = false
                        }
                        // egui normally drops focus before we can consume Escape
                        // or Tab. Keep both keys in the draft while a list is open.
                        if (suggestions || list) && editor.has_focus() {
                            ui.memory_mut(|m| {
                                m.set_focus_lock_filter(
                                    id,
                                    eg::EventFilter {
                                        tab: true,
                                        escape: suggestions,
                                        horizontal_arrows: true,
                                        vertical_arrows: true,
                                    },
                                )
                            });
                        }
                        if self.text_post()
                            && w::tool_at(
                                ui,
                                p,
                                i::SMILE,
                                &format!("Emoji   {}", w::shortcut("E")),
                                self.picker.visible(),
                                32.,
                                21.,
                                p.secondary,
                            )
                            .clicked()
                        {
                            self.picker.open(Target::Message)
                        }
                        if enabled
                            && self.retry.is_none()
                            && self.can_upload()
                            && self.draft.is_empty()
                            && self.files.pending.is_none()
                        {
                            if w::tool_at(
                                ui,
                                p,
                                i::MIC,
                                "Record a voice note…",
                                false,
                                34.,
                                20.,
                                p.secondary,
                            )
                            .clicked()
                            {
                                self.begin_note();
                            }
                            return;
                        }
                        let ready = enabled
                            && self.retry.is_none()
                            && (!self.draft.trim().is_empty() || self.files.pending.is_some());
                        let (rect, r) = ui.allocate_exact_size(
                            eg::Vec2::splat(34.),
                            if ready {
                                eg::Sense::click()
                            } else {
                                eg::Sense::hover()
                            },
                        );
                        ui.painter().rect_filled(
                            rect,
                            9,
                            if ready {
                                if r.hovered() {
                                    p.accent.gamma_multiply(0.85)
                                } else {
                                    p.accent
                                }
                            } else {
                                p.hover
                            },
                        );
                        w::icon(
                            ui.painter(),
                            rect.center(),
                            i::SEND_HORIZONTAL,
                            18.,
                            if ready { p.on_accent } else { p.muted },
                        );
                        if ready {
                            let tip = if self.can_schedule() {
                                schedule |= r.secondary_clicked();
                                format!(
                                    "Send · Enter\nNew line · Shift + Enter\nSchedule · {}",
                                    w::shortcut("Enter")
                                )
                            } else {
                                "Send · Enter\nNew line · Shift + Enter".into()
                            };
                            send = w::hand(r).on_hover_text(tip).clicked();
                        }
                    },
                );
            });
        if choose_file {
            if let Some(paths) = rfd::FileDialog::new()
                .set_title("Attach files")
                .pick_files()
            {
                self.attach_paths(paths);
            }
        }
        if paste {
            self.files.paste(ui.ctx().clone());
        }
        if screenshot {
            self.begin_screenshot(ui.ctx());
            return;
        }
        if schedule {
            self.show_option(Tool::Schedule, ui.ctx());
        } else if send || submit {
            self.submit();
            self.complete = Completion::default();
            self.nav.composer_focus = true;
        }
    }
}
#[test]
fn completion_replaces_unicode_selection_only() {
    let ctx = eg::Context::default();
    let mut text = "🙂 go :wa now".to_owned();
    let (prefix, range) = partial(&text, 8).unwrap();
    assert_eq!(prefix, ":wa");
    insert(&ctx, eg::Id::new(1), &mut text, range, "👋🏽");
    assert_eq!(text, "🙂 go 👋🏽 now");
    assert_eq!(cursor(&ctx, eg::Id::new(1), &text), 7..7);
    assert!(partial("https://", 8).is_none());
    assert!(partial("mail@x", 6).is_none());
}

#[test]
fn narrow_composer_grows_for_wrapping_and_stops_before_the_feed_disappears() {
    let ctx = eg::Context::default();
    crate::theme::fonts(&ctx);
    let mut app = App::default();
    let mut measure = |text: &str| {
        app.draft = text.into();
        let mut height = 0.;
        let _ = ctx.run_ui(
            eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(422., 480.),
                )),
                ..Default::default()
            },
            |root| {
                eg::CentralPanel::default().show_inside(root, |ui| {
                    height = ui
                        .scope(|ui| app.input_bar(ui, Palette::default()))
                        .response
                        .rect
                        .height();
                });
            },
        );
        height
    };
    let line = measure("Hello");
    let wrapped = measure("I’ve got the first round. See you there!");
    let many = measure(&"A few more words\n".repeat(30));
    assert!(
        wrapped > line + 9. && wrapped < line + 56.,
        "{line} {wrapped}"
    );
    assert!(many > wrapped && many < 166., "{many}");
    assert_eq!(measure("Hello"), line);
}
