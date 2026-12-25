use super::*;
use crate::{flag, theme::bold, Value, R};
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct Options {
    pub delivery: Delivery,
    pub(super) saved: HashMap<String, Delivery>,
    pub(super) sheet: Option<Sheet>,
    pub(super) anchor: Option<eg::Rect>,
    pub(super) commands: commands::Catalog,
    pub(crate) schedule: schedule::Schedule,
    pub(super) song: Option<commands::Search>,
    pub(super) slash: commands::Suggest,
    pub(super) selection: Range<usize>,
    pub(super) feedback: Option<(Instant, String)>,
    pub(super) polls: polls::Pending,
}
impl Options {
    pub(crate) fn rotate_draft(&mut self, old: &str, new: &str) {
        if let Some(delivery) = self.saved.remove(old) {
            self.saved.insert(new.into(), delivery);
        }
    }
    pub(crate) fn has_saved_delivery(&self, code: &str) -> bool {
        self.saved.contains_key(code)
    }
    pub(crate) fn close_popups(&mut self) {
        self.sheet = None;
        self.slash = Default::default();
        self.feedback = None;
    }
    pub(crate) fn switch(&mut self, from: &str, to: &str, drafted: bool) {
        let delivery = std::mem::take(&mut self.delivery);
        if drafted && !delivery.plain() && !from.is_empty() {
            self.saved.insert(from.into(), delivery);
        } else {
            self.saved.remove(from);
        }
        self.delivery = self.saved.remove(to).unwrap_or_default();
        self.sheet = None;
        self.anchor = None;
        self.song = None;
        self.slash = Default::default();
        self.feedback = None;
        self.selection = 0..0;
        self.schedule.switched();
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tool {
    File,
    Paste,
    Screenshot,
    Voice,
    Emoji,
    Gif,
    Stickers,
    Poll,
    Time,
    Format,
    Personas,
    Commands,
    Timer,
    Silent,
    Official,
    Schedule,
}
pub(super) enum Sheet {
    Timer(u32),
    Time(timestamps::Clock),
    Command(String),
    Format,
    Personas(Box<personas::Personas>),
    Gallery(gallery::Gallery),
    Poll(polls::Poll),
    Schedule,
    Music,
}
impl Sheet {
    fn heading(&self, dm: bool) -> (&'static str, char) {
        match self {
            Self::Timer(_) => {
                if dm {
                    ("Burn after reading", i::TIMER)
                } else {
                    ("Disappearing message", i::TIMER)
                }
            }
            Self::Time(_) => ("Insert a timestamp", i::CLOCK),
            Self::Personas(_) => ("Post as a persona", i::USER_ROUND_PEN),
            Self::Format => ("Format text", i::TYPE),
            Self::Command(_) => ("Slash commands", i::SLASH),
            Self::Gallery(g) if g.sticker => ("Stickers", i::STICKER),
            Self::Gallery(_) => ("Choose a GIF", i::CLAPPERBOARD),
            Self::Poll(_) => ("Create a poll", i::CHART_NO_AXES_COLUMN),
            Self::Schedule => ("Scheduled messages", i::CALENDAR_CLOCK),
            Self::Music => ("Play in call", i::MUSIC_2),
        }
    }
}
struct Entry {
    tool: Tool,
    icon: char,
    text: &'static str,
    active: bool,
    group: u8,
}
fn entry(ui: &mut eg::Ui, p: Palette, e: &Entry, height: f32) -> bool {
    let (rect, r) =
        ui.allocate_exact_size(eg::vec2(ui.available_width(), height), eg::Sense::click());
    r.widget_info(|| {
        eg::WidgetInfo::selected(eg::WidgetType::Button, r.enabled(), e.active, e.text)
    });
    let hover = r.hovered() || r.has_focus();
    if hover || e.active {
        ui.painter()
            .rect_filled(rect, 7, if e.active { p.active } else { p.hover });
    }
    let tint = if e.active || hover {
        p.accent
    } else {
        p.secondary
    };
    w::icon(
        ui.painter(),
        rect.left_center() + eg::vec2(18., 0.),
        e.icon,
        17.,
        tint,
    );
    ui.painter().text(
        rect.left_center() + eg::vec2(39., 0.),
        eg::Align2::LEFT_CENTER,
        e.text,
        eg::FontId::proportional(14.),
        if e.active { p.accent } else { p.text },
    );
    if e.active {
        w::icon(
            ui.painter(),
            rect.right_center() - eg::vec2(17., 0.),
            i::CHECK,
            16.,
            p.accent,
        );
    }
    w::hand(r).clicked()
}
impl App {
    fn menu_items(&self) -> Vec<Entry> {
        use Tool::*;
        let mut items = Vec::new();
        let text = self.text_post();
        let media = self.can_upload() && self.files.accepts_more();
        let dm = flag(&self.active, "is_dm");
        let d = self.options.delivery;
        let mut add = |tool, icon, label, group, active| {
            items.push(Entry {
                tool,
                icon,
                text: self.prefs.language.tr(label),
                group,
                active,
            })
        };
        if media {
            add(File, i::PAPERCLIP, "Attach a file", 0, false);
            add(Paste, i::CLIPBOARD_PASTE, "Paste image", 0, false);
            if self.files.pending.is_none() {
                if !self.prefs.streamer {
                    add(Screenshot, i::MONITOR, "Take screenshot", 0, false);
                }
                add(Voice, i::MIC, "Record voice note", 0, false);
            }
        }
        if text {
            add(Emoji, i::SMILE, "Emoji", 1, false);
            add(Gif, i::CLAPPERBOARD, "GIF", 1, false);
            if self.active["media_enabled"] != 0 && self.active["media_enabled"] != false {
                add(Stickers, i::STICKER, "Stickers", 1, false);
            }
            if !dm {
                add(Poll, i::CHART_NO_AXES_COLUMN, "Create poll", 1, false);
            }
            add(Time, i::CLOCK, "Insert timestamp", 1, false);
            add(Format, i::TYPE, "Format text", 1, false);
            add(Commands, i::SLASH, "Slash commands", 1, false);
            if self.persona_allowed() {
                add(Personas, i::USER_ROUND_PEN, "Post as a persona", 1, false);
            }
        }
        if dm {
            add(Timer, i::TIMER, "Burn after reading", 2, d.burn != 0);
        } else if self.channel_permission("send_self_destruct") {
            add(Timer, i::TIMER, "Disappearing message", 2, d.disappear != 0);
        }
        add(Silent, i::BELL_OFF, "Send silently", 2, d.silent);
        if self.channel_permission("highlight_messages") {
            add(Official, i::BADGE_CHECK, "Official message", 2, d.highlight);
        }
        if self.can_schedule() {
            add(Schedule, i::CALENDAR_CLOCK, "Schedule message", 2, false);
        }
        items
    }
    pub(super) fn message_menu_popup(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        clip: &eg::Response,
        id: eg::Id,
    ) -> Option<Tool> {
        if !eg::Popup::is_id_open(ui.ctx(), id) {
            return None;
        }
        let available = clip.rect.top() - ui.ctx().content_rect().top() - 50.;
        let compact = available < 420.;
        let items = self.menu_items();
        let row = (((available - 24.) / items.len().max(1) as f32).floor() - 1.).clamp(28., 32.);
        let mut picked = None;
        eg::Popup::from_response(clip)
            .id(id)
            .open_memory(None)
            .align(eg::RectAlign::TOP_START)
            .layout(eg::Layout::top_down_justified(eg::Align::Min))
            .close_behavior(eg::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(if compact { 242. } else { 254. });
                // egui defaults a new Area to 400 points. Allow the full menu
                // above the button on taller displays and scroll on short ones.
                ui.set_max_height(available.max(110.));
                ui.spacing_mut().scroll = eg::style::ScrollStyle::thin();
                eg::ScrollArea::vertical()
                    .max_height(available.max(110.))
                    .auto_shrink([false, true])
                    .id_salt("plus-scroll")
                    .show(ui, |ui| {
                        let mut group = None;
                        ui.spacing_mut().item_spacing.y = 1.;
                        for item in items {
                            if group.is_some_and(|g| item.group != g) {
                                ui.separator();
                            }
                            group = Some(item.group);
                            if entry(ui, p, &item, row) {
                                picked = Some(item.tool);
                            }
                        }
                    });
            });
        picked
    }
    pub(super) fn show_option(&mut self, tool: Tool, ctx: &eg::Context) {
        use Tool::*;
        if !self.menu_items().iter().any(|e| e.tool == tool) {
            return;
        }
        self.options.selection = cursor(ctx, self.composer_id(), &self.draft);
        let d = &mut self.options.delivery;
        self.options.sheet = match tool {
            Emoji => {
                self.picker.open(Target::Message);
                None
            }
            Voice => {
                self.begin_note();
                None
            }
            Gif | Stickers => Some(Sheet::Gallery(gallery::Gallery::new(
                tool == Stickers,
                String::new(),
            ))),
            Format => Some(Sheet::Format),
            Personas => Some(Sheet::Personas(Box::new(personas::Personas::open(self)))),
            Commands => Some(Sheet::Command(String::new())),
            Time => Some(Sheet::Time(timestamps::Clock::new(0))),
            Poll => Some(Sheet::Poll(polls::Poll::new(""))),
            Timer => Some(Sheet::Timer(if flag(&self.active, "is_dm") {
                if d.burn != 0 {
                    d.burn
                } else {
                    10
                }
            } else if d.disappear != 0 {
                d.disappear
            } else {
                60
            })),
            Silent => {
                d.silent = !d.silent;
                self.nav.composer_focus = true;
                None
            }
            Official => {
                d.highlight = !d.highlight;
                self.nav.composer_focus = true;
                None
            }
            Schedule => {
                self.start_schedule();
                Some(Sheet::Schedule)
            }
            File | Paste | Screenshot => None,
        };
    }
    pub(super) fn insert_option(&mut self, ctx: &eg::Context, text: &str) {
        let id = self.composer_id();
        insert(
            ctx,
            id,
            &mut self.draft,
            self.options.selection.clone(),
            text,
        );
        self.nav.composer_focus = true;
    }
    pub(super) fn inform(&mut self, text: impl Into<String>) {
        self.options.feedback = Some((Instant::now(), text.into()));
    }
    pub(crate) fn composer_feedback(&mut self, ui: &mut eg::Ui, p: Palette) {
        if let Some((when, text)) = &self.options.feedback {
            if when.elapsed() < Duration::from_secs(5) {
                ui.label(R::new(text).size(13.).color(p.secondary));
                ui.ctx()
                    .request_repaint_after(Duration::from_secs(5).saturating_sub(when.elapsed()));
            } else {
                self.options.feedback = None;
            }
        }
    }
    pub(crate) fn composer_packet(&mut self, event: &str, data: &Value) {
        match event {
            "session-info" | "bots-changed" | "bot-commands-updated" | "roles-updated" => {
                self.options.commands = Default::default()
            }
            "music-search-results" => {
                if let Some(search) = &mut self.options.song {
                    search.receive(data);
                }
            }
            "new-message" | "error-msg" => self.poll_receipt(event, data),
            _ => {}
        }
    }
    pub(crate) fn composer_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        self.check_schedule();
        self.check_poll();
        if !self.can_post() {
            self.options.sheet = None;
            return;
        }
        let Some(mut sheet) = self.options.sheet.take() else {
            return;
        };
        let dm = flag(&self.active, "is_dm");
        let (label, icon) = sheet.heading(dm);
        let mut close = false;
        let modal = eg::Modal::new(self.composer_id().with(label))
            .frame(w::panel(p))
            .show(ctx, |ui| {
                let cap = if matches!(sheet, Sheet::Gallery(_)) {
                    604.
                } else if matches!(sheet, Sheet::Timer(_)) {
                    410.
                } else {
                    502.
                };
                ui.set_max_height((ctx.content_rect().height() - 72.).clamp(205., 590.));
                ui.spacing_mut().scroll = eg::style::ScrollStyle::thin();
                ui.set_width((ctx.content_rect().width() - 80.).clamp(260., cap));
                ui.horizontal(|ui| {
                    ui.label(w::glyph(icon, 21., p.accent));
                    ui.label(bold(self.prefs.language.tr(label), 19.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::tool(ui, p, i::X, "Close", false).clicked();
                    });
                });
                ui.add_space(7.);
                let height = (ctx.content_rect().height() - 140.).clamp(138., 512.);
                let done = match &mut sheet {
                    Sheet::Gallery(g) => g.ui(ui, p, self, height),
                    Sheet::Command(filter) => self.command_list(ui, p, filter, height),
                    _ => {
                        eg::ScrollArea::vertical()
                            .auto_shrink([false, true])
                            .id_salt(label)
                            .max_height(height)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width() - 10.);
                                match &mut sheet {
                                    Sheet::Personas(page) => page.ui(ui, p, self),
                                    Sheet::Format => self.format_text(ui, p),
                                    Sheet::Timer(seconds) => self.timer(ui, p, dm, seconds),
                                    Sheet::Time(clock) => clock.ui(ui, p, self),
                                    Sheet::Poll(poll) => self.poll_editor(ui, p, poll),
                                    Sheet::Schedule => self.schedule_editor(ui, p),
                                    Sheet::Music => self.song_results(ui, p),
                                    _ => false,
                                }
                            })
                            .inner
                    }
                };
                close |= done;
            });
        if matches!(sheet, Sheet::Schedule) && self.options.schedule.busy()
            || !close && !modal.should_close()
        {
            self.options.sheet = Some(sheet);
        } else if self.options.sheet.is_none() {
            self.nav.composer_focus = true;
        }
    }
    fn timer(&mut self, ui: &mut eg::Ui, p: Palette, dm: bool, seconds: &mut u32) -> bool {
        if !dm && !self.channel_permission("send_self_destruct") {
            return true;
        }
        let choices = if dm {
            [5, 10, 30, 60, 300]
        } else {
            [10, 60, 600, 3600, 86400]
        };
        ui.label(if dm{"The timer starts when a recipient reveals the message."}else{"Haven deletes this message for everyone after the selected time, starting when you send it."});
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            for interval in choices {
                w::hand(ui.selectable_value(seconds, interval, delivery::length(interval)));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Custom");
            ui.add(
                eg::DragValue::new(seconds)
                    .range(1..=if dm { 300 } else { 86400 })
                    .suffix(" seconds"),
            );
        });
        ui.add_space(6.);
        ui.label(
            R::new("Applies to the next message. Recipients can still keep copies.")
                .size(13.)
                .color(p.secondary),
        );
        ui.add_space(6.);
        let current = if dm {
            &mut self.options.delivery.burn
        } else {
            &mut self.options.delivery.disappear
        };
        let mut done = false;
        ui.horizontal_wrapped(|ui| {
            if w::labeled(ui, p, i::CHECK, "Set timer", true, 140., 35.).clicked() {
                *current = *seconds;
                done = true;
            }
            if *current != 0 && w::hand(ui.button("Remove timer")).clicked() {
                *current = 0;
                done = true;
            }
        });
        done
    }
    fn format_text(&mut self, ui: &mut eg::Ui, p: Palette) -> bool {
        ui.label(
            R::new("Wrap your selection or insert a placeholder.")
                .size(13.)
                .color(p.secondary),
        );
        let range = self.options.selection.clone();
        let selected = self
            .draft
            .chars()
            .skip(range.start)
            .take(range.len())
            .collect::<String>();
        for (icon, title, mark) in [
            (i::BOLD, "Bold", "**"),
            (i::ITALIC, "Italic", "_"),
            (i::STRIKETHROUGH, "Strikethrough", "~~"),
            (i::CODE, "Inline code", "`"),
            (i::EYE_OFF, "Spoiler", "||"),
        ] {
            if entry(
                ui,
                p,
                &Entry {
                    tool: Tool::Format,
                    icon,
                    text: title,
                    active: false,
                    group: 0,
                },
                32.,
            ) {
                let val = if selected.is_empty() {
                    "text"
                } else {
                    &selected
                };
                self.insert_option(ui.ctx(), &format!("{mark}{val}{mark}"));
                if selected.is_empty() {
                    let id = self.composer_id();
                    if let Some(mut state) = eg::TextEdit::load_state(ui.ctx(), id) {
                        let start = range.start + mark.len();
                        state.cursor.set_char_range(Some(CCursorRange::two(
                            CCursor::new(start),
                            CCursor::new(start + 4),
                        )));
                        state.store(ui.ctx(), id);
                    }
                }
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plus_menu_tracks_the_current_conversation_and_grants() {
        let mut app = App::default();
        app.packet(
            "session-info",
            &json!({"id":1,"globalPermissions":["send_self_destruct","upload_files"]}),
        );
        app.active = json!({"code":"abcdefgh","media_enabled":1});
        let items = |app: &App| app.menu_items().iter().map(|i| i.tool).collect::<Vec<_>>();
        let list = items(&app);
        for tool in [
            Tool::Gif,
            Tool::Voice,
            Tool::Poll,
            Tool::File,
            Tool::Timer,
            Tool::Schedule,
        ] {
            assert!(list.contains(&tool));
        }
        assert!(!list.contains(&Tool::Official));
        app.active["media_enabled"] = json!(0);
        assert!(!items(&app).contains(&Tool::File));
        app.packet(
            "roles-updated",
            &json!({"globalPermissions":["highlight_messages"]}),
        );
        assert!(items(&app).contains(&Tool::Official));
        assert!(!items(&app).contains(&Tool::Timer));
        app.active["is_dm"] = json!(1);
        assert!(items(&app).contains(&Tool::Timer));
        for tool in [Tool::Official, Tool::Schedule, Tool::Poll] {
            assert!(!items(&app).contains(&tool));
        }
    }
}
