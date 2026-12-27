//! A view over the live Haven memberships, never a second message store.
//! Conversation and account IDs are local to their server. Keep the session
//! generation as well so a queued click cannot cross a new sign-in.
use super::*;
use crate::{chat::direct_peer, motion, people::display, rooms::room_label};
use serde_json::Value;
use std::collections::VecDeque;

mod list;
#[cfg(any(test, feature = "preview-examples"))]
mod sample;
#[cfg(test)]
mod tests;

const SPLIT: f32 = 748.;

#[derive(Default)]
pub(super) struct Directory {
    owner: Option<u64>,
    query: String,
    unread: bool,
    focus: bool,
    browse: bool,
    folded: bool,
    reveal: bool,
    cursor: Option<Key>,
    opened_unread: Option<Key>,
    opening: Option<i64>,
    pending: Option<VecDeque<String>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    session: u64,
    account: i64,
    room: i64,
    peer: i64,
}

struct Row<'a> {
    key: Key,
    app: &'a App,
    room: &'a Value,
    person: &'a Value,
    name: &'a str,
    server: &'a str,
    unread: u64,
    pinned: bool,
}

enum Action {
    Open { key: Key, unread: bool },
    Close,
    Compose,
    LoadSaved,
    Server(String),
}

fn member(app: &App) -> Option<i64> {
    if !app.connected || app.retry.is_some() || app.prefs.streamer || app.guest() {
        return None;
    }
    app.identity["id"].as_i64().filter(|id| *id > 0)
}

impl Key {
    fn of(app: &App, room: &Value) -> Option<Self> {
        let account = member(app)?;
        Some(Self {
            session: app.session_id.0,
            account,
            room: room["id"].as_i64()?,
            peer: direct_peer(room, account)?,
        })
    }
}

impl Desktop {
    pub(super) fn browsing_directs(&self) -> bool {
        self.direct.as_ref().is_some_and(|d| d.browse)
    }

    fn available_to_load(&self, server: &Server) -> bool {
        self.current != server.origin
            && self
                .session(&server.origin)
                .is_none_or(|a| !a.connected && a.rx.is_none() && !a.guest())
    }

    // This is an explicit action, never startup work. Limit concurrent vault
    // prompts and connections, and leave the foreground server and draft alone.
    fn load_saved(&mut self, dir: &mut Directory, ctx: &eg::Context) {
        let Some(queue) = &mut dir.pending else {
            return;
        };
        if self.prefs.streamer || queue.is_empty() {
            return;
        }
        let mut waiting = self
            .parked
            .values()
            .filter(|app| app.nav.defer_room && !app.connected)
            .count();
        for _ in 0..4 {
            if waiting >= 2 {
                return;
            }
            let Some(host) = queue.pop_front() else {
                return;
            };
            if !self
                .saved
                .servers
                .iter()
                .any(|s| s.origin == host && self.available_to_load(s))
            {
                continue;
            }
            let mut app = App {
                host: host.clone(),
                host_fixed: true,
                prefs: self.prefs,
                ..Default::default()
            };
            app.nav.defer_room = true;
            app.media.background(true);
            app.resume();
            if app.rx.is_some() {
                waiting += 1;
                self.parked.insert(host, app);
                ctx.request_repaint();
            }
        }
        if !queue.is_empty() {
            ctx.request_repaint();
        }
    }

    fn direct_sessions(&self) -> impl Iterator<Item = &App> {
        std::iter::once(&self.active)
            .chain(self.parked.values())
            .filter(|a| {
                !self.prefs.streamer
                    && !a.host.is_empty()
                    && member(a).is_some()
                    && self
                        .session(&a.host)
                        .is_some_and(|owner| owner.session_id.0 == a.session_id.0)
            })
    }

    fn server_name<'a>(&'a self, origin: &'a str) -> &'a str {
        // Two servers may call themselves the same thing. Make the difference
        // visible before a click, including in a compact conversation header.
        if let Some(server) = self.saved.servers.iter().find(|s| s.origin == origin) {
            if !self
                .saved
                .servers
                .iter()
                .any(|s| s.origin != origin && s.name().eq_ignore_ascii_case(server.name()))
            {
                return server.name();
            }
        }
        origin.split_once("://").map_or(origin, |(_, name)| name)
    }

    fn direct_rows<'a>(&'a self, dir: &Directory) -> Vec<Row<'a>> {
        let query = dir.query.trim().to_lowercase();
        let mut rows = Vec::new();
        for app in self.direct_sessions() {
            let server = self.server_name(&app.host);
            for &index in &app.unread().contacts {
                let Some(room) = app.channels.get(index) else {
                    continue;
                };
                let Some(key) = Key::of(app, room) else {
                    continue;
                };
                let unread = room["unreadCount"].as_u64().unwrap_or(0);
                if dir.unread && unread == 0 {
                    continue;
                }
                let person = app.dm_person(room);
                let person = if person["id"] == key.peer {
                    person
                } else {
                    &room["dm_target"]
                };
                let mut name = display(person).trim();
                if name.is_empty() {
                    name = display(&room["dm_target"]).trim();
                }
                if name.is_empty() {
                    continue;
                }
                if !query.is_empty() {
                    let terms = format!(
                        "{} {} {} {} {} {}",
                        name,
                        s(person, "username"),
                        display(&room["dm_target"]),
                        server,
                        app.nav.server,
                        app.host
                    )
                    .to_lowercase();
                    if !query
                        .split_whitespace()
                        .all(|q| terms.contains(q.trim_start_matches('@')))
                    {
                        continue;
                    }
                }
                rows.push(Row {
                    key,
                    app,
                    room,
                    person,
                    name,
                    server,
                    unread,
                    pinned: app.personal.pinned(room),
                });
            }
        }
        // Message IDs have no ordering across independent servers. Keep a
        // selected chat in place as reading it clears the count in All.
        rows.sort_by_cached_key(|r| {
            (
                !r.pinned,
                r.unread == 0 && dir.opened_unread != Some(r.key),
                r.name.to_lowercase(),
                r.server.to_lowercase(),
                r.app.host.as_str(),
                r.key.room,
            )
        });
        rows
    }

    fn open_direct(&mut self, key: Key) -> bool {
        let Some((host, room)) = self.direct_sessions().find_map(|app| {
            if app.session_id.0 != key.session {
                return None;
            }
            app.channels
                .iter()
                .find(|c| Key::of(app, c) == Some(key))
                .map(|ch| (app.host.clone(), ch.clone()))
        }) else {
            return false;
        };
        self.switch_session(host);
        if Key::of(&self.active, &self.active.active) != Some(key)
            || self.active.active["code"] != room["code"]
        {
            self.active.select(room);
        }
        self.active.nav.narrow = false;
        self.active.nav.composer_focus = true;
        true
    }

    pub(super) fn direct_button(&mut self, ui: &mut eg::Ui, p: Palette) {
        if self.prefs.streamer {
            return;
        }
        let label = self.prefs.language.tr("Direct Messages");
        let count = self
            .direct_sessions()
            .map(|a| a.unread().direct)
            .fold(0u64, u64::saturating_add);
        let selected = self.direct.is_some();
        let (area, r) = ui.allocate_exact_size(eg::vec2(68., 49.), eg::Sense::click());
        let lit = selected || r.hovered() || r.has_focus();
        let t = motion::smooth(motion::toggle(
            ui.ctx(),
            r.id.with("direct"),
            lit,
            motion::HOVER,
        ));
        let rect = eg::Rect::from_center_size(area.center(), eg::Vec2::splat(44.));
        ui.painter().rect_filled(
            rect,
            (22. - t * 9.) as u8,
            p.input.lerp_to_gamma(p.accent, t),
        );
        w::icon(
            ui.painter(),
            rect.center(),
            i::MESSAGES_SQUARE,
            22.,
            p.secondary.lerp_to_gamma(p.on_accent, t),
        );
        if selected {
            ui.painter().rect_filled(
                eg::Rect::from_center_size(area.left_center(), eg::vec2(8., 33.)),
                4,
                p.accent,
            );
        }
        if count > 0 {
            counter(
                ui,
                rect.right_bottom() + eg::vec2(4., -4.),
                count,
                if crate::theme::light(p.danger) {
                    C::BLACK
                } else {
                    C::WHITE
                },
                p.danger,
            );
        }
        r.widget_info(|| {
            eg::WidgetInfo::selected(eg::WidgetType::SelectableLabel, true, selected, label)
        });
        if w::hand(r).on_hover_text(label).clicked() {
            if self.direct.as_ref().is_some_and(|d| d.browse) {
                self.direct = None;
            } else {
                self.show_directs();
            }
        }
    }

    pub(super) fn show_directs(&mut self) {
        if self.prefs.streamer || self.active.prefs.streamer {
            return;
        }
        let dir = self.direct.get_or_insert_with(Default::default);
        dir.browse = true;
        dir.focus = true;
        self.active.nav.narrow = false;
    }

    pub(super) fn workspace(&mut self, root: &mut eg::Ui, p: Palette) {
        if self.prefs.streamer
            || self
                .direct
                .as_ref()
                .and_then(|dir| dir.owner)
                .is_some_and(|owner| owner != self.active.session_id.0)
        {
            self.direct = None;
        }
        let Some(mut dir) = self.direct.take() else {
            self.active.render(root);
            return;
        };
        if !dir.browse && Key::of(&self.active, &self.active.active).is_none() {
            // A channel link or notification can take us out of a DM.
            self.active.render(root);
            return;
        }
        let ctx = root.ctx().clone();
        let wide = root.available_width() >= SPLIT;
        dir.owner = Some(self.active.session_id.0);
        self.load_saved(&mut dir, &ctx);
        let mut action = None;
        if dir.browse {
            if self.active.call.is_some() {
                eg::Panel::bottom("dm-call")
                    .frame(eg::Frame::new().fill(p.nav).inner_margin(8))
                    .show_inside(root, |ui| self.active.account(ui, p));
            }
            eg::CentralPanel::default()
                .frame(eg::Frame::new().fill(p.bg))
                .show_inside(root, |ui| {
                    let width = (ui.available_width() - 32.).clamp(220., 644.);
                    let rect = ui.available_rect_before_wrap();
                    let dy = if rect.height() > 570. { 28. } else { 10. };
                    let content = eg::Rect::from_center_size(
                        rect.center(),
                        eg::vec2(width, rect.height() - 2. * dy),
                    );
                    ui.scope_builder(eg::UiBuilder::new().max_rect(content), |ui| {
                        action = self.direct_list(ui, p, &mut dir, false);
                    });
                });
            if self.active.connected {
                if let Some(peer) = self.active.session_windows(&ctx, p) {
                    if self.active.identity["id"] == peer {
                        // Notes to yourself live in the regular server sidebar.
                        return;
                    }
                    dir.opening = Some(peer);
                }
                // An existing contact opens immediately. A new DM needs an
                // acknowledgement and a refreshed list of live memberships.
                if let Some(peer) = dir.opening {
                    if let Some(key) =
                        Key::of(&self.active, &self.active.active).filter(|key| key.peer == peer)
                    {
                        dir.query.clear();
                        dir.unread = false;
                        action = Some(Action::Open {
                            key,
                            unread: self.active.active["unreadCount"].as_u64().unwrap_or(0) > 0,
                        });
                    } else if self.active.nav.dm_request != Some(peer)
                        && self.active.nav.pending.is_empty()
                    {
                        dir.opening = None;
                    }
                }
            }
        } else {
            if wide && !dir.folded {
                eg::Panel::left("direct-messages")
                    .exact_size(270.)
                    .resizable(false)
                    .frame(
                        eg::Frame::new()
                            .fill(p.nav)
                            .inner_margin(eg::Margin::symmetric(10, 6)),
                    )
                    .show_inside(root, |ui| {
                        eg::Panel::bottom("dm-account")
                            .frame(
                                eg::Frame::new()
                                    .fill(p.nav)
                                    .inner_margin(eg::Margin::symmetric(0, 4)),
                            )
                            .show_inside(ui, |ui| self.active.account(ui, p));
                        action = self.direct_list(ui, p, &mut dir, true);
                    });
            }
            self.active.nav.direct = Some(crate::chat::DirectView {
                server: self.server_name(&self.active.host).to_owned(),
                compact: !wide,
            });
            std::mem::swap(&mut self.active.nav.folded, &mut dir.folded);
            self.active.render(root);
            std::mem::swap(&mut self.active.nav.folded, &mut dir.folded);
            self.active.nav.direct = None;
            if !wide && std::mem::take(&mut self.active.nav.narrow) {
                dir.browse = true;
                dir.focus = true;
                ctx.request_repaint();
            }
        }
        match action {
            Some(Action::Close) => return,
            Some(Action::LoadSaved) if dir.pending.is_none() => {
                dir.pending = Some(
                    self.saved
                        .servers
                        .iter()
                        .filter(|s| self.available_to_load(s))
                        .map(|s| s.origin.clone())
                        .collect(),
                );
                ctx.request_repaint();
            }
            Some(Action::Compose) if member(&self.active).is_some() => {
                self.active.profiles.new_dm = true;
                self.active.profiles.find.clear();
                ctx.request_repaint();
            }
            Some(Action::Server(host)) if self.saved.servers.iter().any(|s| s.origin == host) => {
                self.switch(host);
                return;
            }
            Some(Action::Open { key, unread }) if self.open_direct(key) => {
                dir.opening = None;
                dir.owner = Some(key.session);
                dir.opened_unread = (unread || dir.opened_unread == Some(key)).then_some(key);
                dir.cursor = Some(key);
                dir.browse = false;
                dir.folded = false;
                dir.reveal = true;
                ctx.request_repaint();
            }
            _ => {}
        }
        if !self.prefs.streamer {
            self.direct = Some(dir);
        }
    }
}
