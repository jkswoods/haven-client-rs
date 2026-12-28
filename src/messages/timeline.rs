//! Variable-height scrolling. Row heights outside the working set are hints.
//! Preserve a pixel in one real message while the hints become measurements.
//! Neither message text nor images are copied into the geometry cache.
use super::{adjacent, bold, dm, eg, s, time_ui, title, Action, App, Layout, Palette, Value};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    pub message: i64,
    pub delta: f32,
}

#[derive(Default)]
pub(crate) struct Timeline {
    live: Window,
    search: Window,
    around: Window,
    pub resume: Option<Place>,
}
impl Timeline {
    pub fn return_live(&mut self) {
        self.live = std::mem::take(&mut self.around);
        self.changed();
    }
    pub fn following(&self) -> bool {
        matches!(self.live.position, Position::End)
    }
    pub fn reading(&self, around: bool) -> Option<Place> {
        let win = if around { &self.around } else { &self.live };
        match win.position {
            Position::Content { at, delta } => Some(Place {
                message: win.rows.get(at)?.id?,
                delta,
            }),
            Position::Start => Some(Place {
                message: win.rows.first()?.id?,
                delta: -48.,
            }),
            _ => None,
        }
    }
    pub fn changed(&mut self) {
        self.live.dirty = true;
        self.search.dirty = true;
        self.around.dirty = true;
    }
}

#[derive(Default)]
struct Window {
    rows: Vec<Row>,
    starts: Vec<f32>,
    position: Position,
    previous_len: usize,
    deferred: Option<f32>,
    unread: Option<i64>,
    layout: Layout,
    query: String,
    remote: bool,
    dirty: bool,
    day: i64,
    #[cfg(test)]
    rendered: usize,
}

struct Row {
    index: usize,
    id: Option<i64>,
    leading: Option<Leading>,
    clock: Option<String>,
    height: f32,
    body: f32,
}

enum Leading {
    Grouped,
    Gap,
    Day(String),
    Unread,
}

impl Leading {
    fn for_row(
        current: &Value,
        previous: Option<&Value>,
        layout: Layout,
        searching: bool,
        unread: Option<i64>,
    ) -> Self {
        if !searching && unread.is_some() && current["id"].as_i64() == unread {
            return Self::Unread;
        }
        let date = time_ui::day(s(current, "created_at"));
        if !date.is_empty() && previous.is_none_or(|m| time_ui::day(s(m, "created_at")) != date) {
            return Self::Day(date);
        }
        if !searching && layout != Layout::Braid && previous.is_some_and(|m| adjacent(m, current)) {
            Self::Grouped
        } else {
            Self::Gap
        }
    }
    fn show(&self, ui: &mut eg::Ui, p: Palette, layout: Layout) {
        let (label, fg, line) = match self {
            Self::Grouped => return,
            Self::Gap => {
                ui.add_space(if layout == Layout::Compact { 4. } else { p.gap });
                return;
            }
            Self::Day(name) => (name.as_str(), p.muted, p.line),
            Self::Unread => ("New messages", p.danger, p.danger.gamma_multiply(0.6)),
        };
        let (rect, _) =
            ui.allocate_exact_size(eg::vec2(ui.available_width(), 35.), eg::Sense::hover());
        let painter = ui.painter();
        let bounds = painter
            .text(
                rect.center(),
                eg::Align2::CENTER_CENTER,
                label,
                eg::FontId::new(11.5, eg::FontFamily::Name("Semibold".into())),
                fg,
            )
            .expand(12.);
        painter.hline(rect.left()..=bounds.left(), rect.center().y, (1., line));
        painter.hline(bounds.right()..=rect.right(), rect.center().y, (1., line));
    }
}
#[derive(Clone, Copy, Debug, Default)]
enum Position {
    #[default]
    End,
    Start,
    Content {
        at: usize,
        delta: f32,
    },
    Center(usize),
}
#[derive(Clone, Copy)]
struct View<'a> {
    rows: &'a [Value],
    query: &'a str,
    remote: bool,
    around: bool,
    unread: Option<i64>,
    layout: Layout,
    header: f32,
}
impl View<'_> {
    fn searching(self) -> bool {
        !self.query.is_empty()
    }
    fn live(self) -> bool {
        !self.around && !self.searching()
    }
}
impl Window {
    fn locate(&self, y: f32) -> usize {
        self.starts
            .partition_point(|v| *v <= y)
            .saturating_sub(1)
            .min(self.rows.len().saturating_sub(1))
    }
    fn total(&self) -> f32 {
        self.starts.last().copied().unwrap_or_default()
    }
    fn refresh_from(&mut self, index: usize) {
        self.starts.resize(self.rows.len() + 1, 0.);
        let mut y = self.starts[index];
        for (start, row) in self.starts[index + 1..].iter_mut().zip(&self.rows[index..]) {
            y += row.height;
            *start = y;
        }
    }
    fn offset(&self, pos: Position, header: f32, height: f32) -> f32 {
        let max = (self.total() + header - height).max(0.);
        match pos {
            Position::Start => 0.,
            Position::End => max,
            Position::Content { at, delta } => {
                header + self.starts[at] + self.rows[at].body + delta
            }
            Position::Center(at) => {
                header + self.starts[at] + ((self.rows[at].height - height) * 0.5).min(0.)
            }
        }
        .clamp(0., max)
    }
    fn remember(&mut self, offset: f32, header: f32, height: f32, live: bool) {
        self.position = if live && offset + height + 2. >= self.total() + header {
            Position::End
        } else if self.rows.is_empty() || !live && offset < 1. {
            Position::Start
        } else {
            let mut at = self.locate(offset - header);
            // Prefer the first visible line of text. The row above it may
            // have a large photo whose caption is already out of sight.
            if self.starts[at] + self.rows[at].body < offset - header - 1.
                && at + 1 < self.rows.len()
                && self.starts[at + 1] + self.rows[at + 1].body < offset - header + height - 14.
            {
                at += 1;
            }
            Position::Content {
                at,
                delta: offset - header - self.starts[at] - self.rows[at].body,
            }
        };
    }

    fn sync(&mut self, view: View<'_>) {
        let day = time::OffsetDateTime::now_utc().unix_timestamp() / 86400;
        let new_query = self.query != view.query || self.remote != view.remote;
        let changed = self.dirty
            || self.layout != view.layout
            || self.unread != view.unread
            || self.day != day;
        if !new_query && !changed && self.previous_len == view.rows.len() {
            return;
        }
        if !view.live() && (self.rows.is_empty() || new_query) {
            self.position = Position::Start;
        }
        // Most updates append a single message. Keep existing positions and
        // measured heights without walking or cloning the earlier history.
        let append = !new_query
            && !changed
            && !view.searching()
            && self.previous_len < view.rows.len()
            && self.previous_len == self.rows.len()
            && self
                .rows
                .last()
                .is_some_and(|r| r.id.is_some() && view.rows[r.index]["id"].as_i64() == r.id);
        let mut previous = HashMap::new();
        let mut preserve = None;
        if !append {
            if let Position::Content { at, delta } = self.position {
                // If the anchor was deleted use the nearest surviving neighbour.
                preserve = Some((at, delta, self.rows.get(at).and_then(|r| r.id)));
            }
            if !new_query {
                for item in self.rows.drain(..) {
                    if let Some(id) = item.id {
                        previous.insert(id, (item.height, item.body));
                    }
                }
            } else {
                self.rows.clear();
            }
        }
        let first = self.rows.len();
        let filter = if view.searching() && !view.remote {
            Some(view.query.to_lowercase())
        } else {
            None
        };
        let estimate = match view.layout {
            Layout::Compact => 40.,
            Layout::Braid => 79.,
            _ => 54.,
        };
        for (index, msg) in view.rows.iter().enumerate().skip(first) {
            if filter
                .as_ref()
                .is_some_and(|v| !dm::readable(msg).to_lowercase().contains(v))
            {
                continue;
            }
            let id = msg["id"].as_i64();
            let (height, body) = id
                .and_then(|id| previous.remove(&id))
                .unwrap_or((estimate, 0.));
            self.rows.push(Row {
                index,
                id,
                leading: None,
                clock: None,
                height,
                body,
            });
        }
        if let Some((old, delta, id)) = preserve {
            self.position = if self.rows.is_empty() {
                if view.live() {
                    Position::End
                } else {
                    Position::Start
                }
            } else {
                let at = self
                    .rows
                    .iter()
                    .position(|v| v.id == id)
                    .unwrap_or(old.min(self.rows.len() - 1));
                Position::Content { at, delta }
            }
        }
        self.refresh_from(first);
        self.previous_len = view.rows.len();
        self.unread = view.unread;
        self.layout = view.layout;
        if new_query {
            view.query.clone_into(&mut self.query);
        }
        self.remote = view.remote;
        self.day = day;
        self.dirty = false;
    }
}

pub(super) struct Frame {
    pub action: Option<(Value, Action)>,
    pub older: Option<i64>,
    pub more: bool,
    pub focused: Option<i64>,
    pub inner: eg::Rect,
    pub remaining: f32,
    prefix_shift: f32,
}

impl Window {
    fn draw_rows(
        &mut self,
        ui: &mut eg::Ui,
        viewport: eg::Rect,
        view: View<'_>,
        app: &App,
        p: Palette,
        frame: &mut Frame,
    ) {
        ui.spacing_mut().item_spacing.y = 0.;
        if view.header > 0. {
            let (zone, _) = ui.allocate_exact_size(
                eg::vec2(ui.available_width(), view.header),
                eg::Sense::hover(),
            );
            if ui.is_rect_visible(zone) {
                let mut header = ui.new_child(eg::UiBuilder::new().max_rect(zone));
                if app.nav.loading {
                    header.spinner();
                } else if crate::widgets::hand(header.button("Load older messages")).clicked() {
                    frame.older = app.messages.first().and_then(|v| v["id"].as_i64());
                }
            }
        }
        if self.rows.is_empty() {
            if !app.nav.loading {
                ui.add_space(18.);
                ui.label(
                    bold(
                        if view.searching() {
                            "No results".into()
                        } else {
                            title(&app.active)
                        },
                        21.,
                    )
                    .color(p.text),
                );
                ui.colored_label(
                    p.muted,
                    if view.searching() {
                        "Try another search."
                    } else {
                        "No messages yet."
                    },
                );
            }
            return;
        }
        let pad = if self.deferred.is_some() {
            0.
        } else {
            (viewport.height() * 0.32).clamp(90., 300.)
        };
        let start = self.locate(viewport.top() - view.header - pad);
        let end = self.locate(viewport.bottom() - view.header + pad);
        let first = self.locate(viewport.top() - view.header);
        let top = ui.cursor().top();
        let prefix = self.starts[first];
        ui.add_space(prefix);
        // Pre-measure newly encountered rows above the viewport offscreen.
        // Keep the visible origin unchanged this frame, then account for the
        // difference in next frame's scroll offset. A long message that was
        // estimated short can never paint over the top of the visible feed.
        let mut measure = ui.new_child(
            eg::UiBuilder::new()
                .id_salt("measure")
                .max_rect(ui.max_rect())
                .invisible(),
        );
        let mut changed = false;
        let mut next = start;
        while next < self.rows.len() {
            // Keep a small margin for hover tools. Taller overscan is only
            // useful while learning the heights of newly encountered rows.
            if next >= first
                && self.rows[next].leading.is_some()
                && ui.cursor().top() - top + view.header > viewport.bottom() + 40.
            {
                break;
            }
            if next > end && ui.cursor().top() - top + view.header > viewport.bottom() + pad {
                break;
            }
            let offscreen = next < first;
            if offscreen && self.rows[next].leading.is_some() {
                next += 1;
                continue;
            }
            let ui = if offscreen { &mut measure } else { &mut *ui };
            let prev = next.checked_sub(1).map(|i| &view.rows[self.rows[i].index]);
            let row = &mut self.rows[next];
            let msg = &view.rows[row.index];
            let leading = row.leading.get_or_insert_with(|| {
                Leading::for_row(msg, prev, view.layout, view.searching(), view.unread)
            });
            let y = ui.cursor().top();
            leading.show(ui, p, view.layout);
            let clock = (!matches!(leading, Leading::Grouped)).then(|| {
                row.clock
                    .get_or_insert_with(|| time_ui::clock(s(msg, "created_at")))
                    .as_str()
            });
            let before = ui.cursor().top();
            let key = (
                app.session_id,
                s(&app.active, "code"),
                view.searching(),
                row.id,
                if row.id.is_none() { row.index } else { 0 },
            );
            let (action, body) = ui
                .push_id(key, |ui| {
                    app.row(ui, p, view.layout, msg, view.searching(), clock)
                })
                .inner;
            if let Some(action) = action {
                frame.action = Some((msg.clone(), action));
            }
            let measured = (ui.cursor().top() - y).max(1.);
            changed |= (row.height - measured).abs() > 0.01;
            row.height = measured;
            row.body = (before - y) + body;
            next += 1;
        }
        #[cfg(test)]
        {
            self.rendered = next - start;
        }
        if changed {
            self.refresh_from(start);
            frame.prefix_shift = self.starts[first] - prefix;
        }
        ui.add_space((self.total() - self.starts[next]).max(0.));
    }
}

impl Timeline {
    pub(super) fn draw(
        &mut self,
        app: &App,
        ui: &mut eg::Ui,
        p: Palette,
        layout: Layout,
        latest: bool,
    ) -> Frame {
        let searching = !app.filter.is_empty();
        let view = View {
            rows: if searching {
                app.nav.lookup.as_deref().unwrap_or(&app.messages)
            } else {
                &app.messages
            },
            query: &app.filter,
            remote: searching && app.nav.lookup.is_some(),
            around: app.nav.current_slice,
            unread: app.nav.unread_start,
            layout,
            header: if !searching && (app.nav.loading || app.nav.older) {
                38.
            } else {
                0.
            },
        };
        let window = if searching {
            &mut self.search
        } else if view.around {
            &mut self.around
        } else {
            &mut self.live
        };
        window.sync(view);
        let mut frame = Frame {
            action: None,
            older: None,
            more: false,
            focused: None,
            inner: eg::Rect::NOTHING,
            remaining: 0.,
            prefix_shift: 0.,
        };
        if latest && view.live() {
            window.position = Position::End;
        }
        if !searching && !app.nav.loading {
            if let Some(place) = self.resume.take() {
                if let Some(at) = window.rows.iter().position(|r| r.id == Some(place.message)) {
                    window.position = Position::Content {
                        at,
                        delta: place.delta,
                    };
                }
            }
        }
        if let Some(anchor) = app.nav.anchor.filter(|_| !searching && !app.nav.loading) {
            if let Some(at) = window.rows.iter().position(|r| r.id == Some(anchor)) {
                window.position = Position::Center(at);
                frame.focused = Some(anchor);
            }
        }
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        let mut forward = false;
        if !ui.ctx().egui_wants_keyboard_input()
            && ui.memory(|m| m.top_modal_layer().is_none())
            && !app.nav.loading
        {
            let key = |k| ui.input_mut(|i| i.consume_key(eg::Modifiers::NONE, k));
            let height = ui.available_height();
            if key(eg::Key::Home) {
                window.position = Position::Start;
            } else if key(eg::Key::End) {
                window.position = Position::End;
                forward = true;
            } else {
                let dir = if key(eg::Key::PageDown) {
                    1.
                } else if key(eg::Key::PageUp) {
                    -1.
                } else {
                    0.
                };
                forward = dir > 0.;
                if dir != 0. {
                    let y = window.offset(window.position, view.header, height)
                        + dir * (height - 54.).max(70.);
                    window.remember(
                        y.clamp(0., (window.total() + view.header - height).max(0.)),
                        view.header,
                        height,
                        view.live(),
                    );
                }
            }
        }
        let position = window.position;
        let offset = window.offset(position, view.header, ui.available_height());
        let mut result = eg::ScrollArea::vertical()
            .id_salt((
                "thread",
                app.session_id,
                s(&app.active, "code"),
                searching,
                view.around,
            ))
            .auto_shrink([false, false])
            // A docked stream and a multiline composer can leave less than
            // egui's 64px minimum. Measure and paint the same viewport, or
            // a feed pinned to its end will request a layout pass forever.
            .min_scrolled_height(0.)
            .animated(false)
            .vertical_scroll_offset(offset)
            .show_viewport(ui, |ui, viewport| {
                window.draw_rows(ui, viewport, view, app, p, &mut frame)
            });
        let height = result.inner_rect.height();
        let displayed_max = (result.content_size.y - height).max(0.);
        let max = (window.total() + view.header - height).max(0.);
        let target = window.offset(position, view.header, height);
        // egui applies wheel/trackpad input after the content closure. Keep
        // that motion when compensating for newly measured rows above us.
        let motion = result.state.offset.y - offset.min(displayed_max)
            + window.deferred.take().unwrap_or_default();
        let mut resolved = (target + motion).clamp(0., max);
        if (target - offset - frame.prefix_shift).abs() > 0.6 && !window.rows.is_empty() {
            ui.ctx()
                .request_discard("Position a newly measured message");
            if ui.ctx().will_discard() {
                window.deferred = Some(motion);
                resolved = target;
            }
            ui.ctx().request_repaint();
        }
        window.remember(resolved, view.header, height, view.live());
        result.state.offset.y = resolved;
        result.state.store(ui.ctx(), result.id);
        frame.inner = result.inner_rect;
        frame.remaining = (max - resolved).max(0.);
        if view.around
            && !searching
            && !app.nav.loading
            && frame.remaining < 92.
            && (forward || (wheel < -0.5 && ui.rect_contains_pointer(result.inner_rect)))
        {
            frame.more = true;
        }
        // Load another page only on an actual upward scroll near the start.
        if motion < -0.5
            && resolved < 90.
            && !searching
            && app.nav.older
            && !app.nav.loading
            && !ui.ctx().will_discard()
        {
            frame.older = app.messages.first().and_then(|m| m["id"].as_i64());
        }
        frame
    }
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
