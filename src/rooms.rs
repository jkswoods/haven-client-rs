use crate::widgets::EditMenu as _;
use crate::{
    chat::preview,
    dm, eg,
    extensions::catalog::Layout,
    flag, icons as i,
    people::display,
    s,
    theme::{bold, Palette},
    title, widgets as w, App, C, R,
};
use serde_json::{json, Value};
use std::{
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};

const VOICE_HEIGHT: f32 = 27.;

mod order;
pub(crate) mod pins;
pub(crate) use order::Personal;
mod search;
#[cfg(test)]
mod tests;
pub(crate) use search::Search;

// Only keep the order and headings for the current filter and channel list.
// Read unread counts, voice rosters and permissions from the current channel.
#[derive(Default)]
pub(crate) struct RoomIndex {
    query: Option<String>,
    groups: Vec<RoomGroup>,
}

impl RoomIndex {
    fn update(&mut self, channels: &[Value], prefs: &Personal, query: &str) {
        if self.query.as_deref() != Some(query) {
            self.groups = room_groups(channels, &query.to_lowercase());
            prefs.apply(channels, &mut self.groups);
            self.query = Some(query.to_owned());
        }
    }
}

struct RoomGroup {
    dm: bool,
    key: String,
    label: String,
    channels: Vec<usize>,
}

impl RoomGroup {
    fn new(dm: bool, name: &str) -> Self {
        Self {
            dm,
            key: format!("{dm}:{name}"),
            label: name.to_uppercase(),
            channels: Vec::new(),
        }
    }
}

fn room_groups(channels: &[Value], query: &str) -> Vec<RoomGroup> {
    let mut groups = Vec::new();
    let mut categories = std::collections::HashMap::new();
    let mut direct = RoomGroup::new(true, "Direct messages");
    for (index, ch) in channels.iter().enumerate() {
        if !query.is_empty() && !title(ch).to_lowercase().contains(query) {
            continue;
        }
        if flag(ch, "is_dm") {
            direct.channels.push(index);
            continue;
        }
        let name = s(ch, "category");
        let group = *categories.entry(name).or_insert_with(|| {
            groups.push(RoomGroup::new(false, name));
            groups.len() - 1
        });
        groups[group].channels.push(index);
    }
    if !direct.channels.is_empty() || query.is_empty() {
        groups.push(direct);
    }
    groups
}

fn room_name(c: &Value) -> &str {
    if flag(c, "is_dm") && !flag(c, "is_group") {
        s(&c["dm_target"], "username")
    } else {
        s(c, "name")
    }
}
fn room_icon(c: &Value) -> char {
    if flag(c, "is_group") {
        i::USERS_ROUND
    } else if flag(c, "is_dm") {
        i::AT_SIGN
    } else if flag(c, "is_private") {
        i::LOCK_KEYHOLE
    } else if flag(c, "is_calendar") {
        i::CALENDAR
    } else if flag(c, "is_forum") {
        i::MESSAGES_SQUARE
    } else if c["text_enabled"] == 0 {
        i::VOLUME_2
    } else {
        i::HASH
    }
}
pub(crate) fn room_label(ui: &eg::Ui, rect: eg::Rect, text: &str, size: f32, fg: C, strong: bool) {
    let font = if strong {
        eg::FontId::new(size, eg::FontFamily::Name("Semibold".into()))
    } else {
        eg::FontId::proportional(size)
    };
    let mut job = eg::text::LayoutJob::simple_singleline(text.to_string(), font, fg);
    job.wrap = eg::text::TextWrapping::truncate_at_width(rect.width().max(1.));
    let label = ui.fonts_mut(|f| f.layout_job(job));
    let at = rect.left_center() - eg::vec2(0., label.size().y * 0.5);
    ui.painter_at(rect).galley(at, label, fg);
}
pub fn counter(ui: &eg::Ui, at: eg::Pos2, count: u64, fg: C, bg: C) -> f32 {
    let label = if count > 99 {
        "99+".into()
    } else {
        count.to_string()
    };
    let width = (label.len() as f32 * 6.8 + 10.).max(18.);
    let rect = eg::Rect::from_center_size(at - eg::vec2(width * 0.5, 0.), eg::vec2(width, 18.));
    ui.painter().rect_filled(rect, 9, bg);
    ui.painter().text(
        rect.center(),
        eg::Align2::CENTER_CENTER,
        label,
        eg::FontId::new(11., eg::FontFamily::Name("Semibold".into())),
        fg,
    );
    width
}
impl App {
    pub fn cycle_room(&mut self, forward: bool, unread_only: bool) {
        self.nav.rooms.update(&self.channels, &self.personal, "");
        let list = self
            .nav
            .rooms
            .groups
            .iter()
            .flat_map(|group| &group.channels)
            .map(|&i| &self.channels[i])
            .filter(|c| c["code"].is_string())
            .collect::<Vec<_>>();
        if list.len() < 2 {
            return;
        }
        let current = list
            .iter()
            .position(|c| c["code"] == self.active["code"])
            .unwrap_or(0);
        let target = (1..list.len())
            .map(|step| {
                let n = if forward {
                    current + step
                } else {
                    current + list.len() - step
                };
                list[n % list.len()]
            })
            .find(|c| !unread_only || c["unreadCount"].as_u64().is_some_and(|n| n > 0));
        if let Some(ch) = target {
            self.search.clear();
            self.nav.reveal_room = true;
            self.select(ch.clone());
        }
    }

    fn room_button(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        ch: &Value,
        compact: bool,
        rect: eg::Rect,
        choice: &mut Option<(String, order::Change)>,
    ) -> bool {
        if self.nav.reveal_room && self.active["code"] == ch["code"] {
            ui.scroll_to_rect(rect, None);
        }
        if !ui.is_rect_visible(rect) {
            return false;
        }
        let dm = flag(ch, "is_dm");
        let selected = self.active["code"] == ch["code"];
        let count = ch["unreadCount"].as_u64().unwrap_or_default();
        let r = ui.interact(
            rect,
            ui.id().with(("room", s(ch, "code"))),
            eg::Sense::click(),
        );
        let back = if selected {
            p.active
        } else if r.hovered() || r.has_focus() {
            p.hover
        } else {
            p.nav
        };
        let tint = if selected {
            p.accent
        } else if r.hovered() || count > 0 {
            p.text
        } else {
            p.secondary
        };
        ui.painter().rect_filled(rect, 8, back);
        let mark = rect.left_center()
            + eg::vec2(
                if ch["parent_channel_id"].is_number() {
                    36.
                } else if dm {
                    20.
                } else {
                    17.
                },
                0.,
            );
        if dm && !flag(ch, "is_group") {
            let user = self.dm_person(ch);
            self.avatar_at(
                ui,
                p,
                user,
                eg::Rect::from_center_size(mark, eg::Vec2::splat(if compact { 23. } else { 27. })),
                back,
                true,
            );
        } else {
            w::icon(
                ui.painter(),
                mark,
                room_icon(ch),
                17.,
                if selected { p.accent } else { p.muted },
            );
        }
        let mut right = rect.right_center() - eg::vec2(8., 0.);
        if count > 0 {
            right.x -= counter(ui, right, count, p.on_accent, p.accent) + 5.;
        } else if self.nav.drafts.contains_key(s(ch, "code")) {
            w::icon(
                ui.painter(),
                right - eg::vec2(7., 0.),
                i::PENCIL,
                13.,
                p.muted,
            );
            right.x -= 20.;
        }
        let names = ch["voiceUsers"].as_array().is_some_and(|a| !a.is_empty());
        let headcount = ch["_voiceCount"].as_u64().unwrap_or(0);
        if names || headcount > 0 {
            if !names {
                right.x -= counter(
                    ui,
                    right,
                    headcount,
                    p.success,
                    p.success.gamma_multiply(0.12),
                ) + 1.;
            }
            w::icon(
                ui.painter(),
                right - eg::vec2(8., 0.),
                i::VOLUME_2,
                14.,
                p.success,
            );
            right.x -= 21.;
        }
        for (show, icon) in [
            (self.personal.pinned(ch), i::PIN),
            (self.room_quiet(ch), i::BELL_OFF),
        ] {
            if show {
                w::icon(ui.painter(), right - eg::vec2(7., 0.), icon, 13., p.muted);
                right.x -= 18.;
            }
        }
        let mut text = rect;
        text.min.x = mark.x + if dm { 21. } else { 17. };
        text.max.x = right.x;
        room_label(ui, text, room_name(ch), 14., tint, selected || count > 0);
        let r = w::hand(r);
        let mut open = false;
        if r.secondary_clicked() || r.context_menu_opened() {
            r.context_menu(|ui| {
                if w::hand(ui.button(if dm {
                    "Open conversation"
                } else {
                    "Open channel"
                }))
                .clicked()
                {
                    open = true;
                    ui.close();
                }
                if w::hand(ui.button(if dm {
                    self.prefs.language.tr("Copy name")
                } else {
                    self.prefs.language.tr("Copy channel name")
                }))
                .clicked()
                {
                    ui.ctx().copy_text(room_name(ch).to_owned());
                    ui.close();
                }
                self.arrange_menu(ui, ch, choice);
            });
        }
        let tip = s(ch, "topic");
        let r = if tip.is_empty() {
            r
        } else {
            r.on_hover_ui(|ui| {
                ui.label(preview(tip, 180));
            })
        };
        r.clicked() || open
    }
    fn room_voice(
        &self,
        ui: &mut eg::Ui,
        p: Palette,
        ch: &Value,
        room: eg::Rect,
        watch: &mut Option<i64>,
    ) -> Option<(i64, eg::Rect)> {
        let list = ch["voiceUsers"].as_array().filter(|a| !a.is_empty())?;
        let call = self
            .call
            .as_ref()
            .filter(|v| ch["code"] == v.code && v.joined());
        let mut chosen = None;
        let gap = ui.spacing().item_spacing.y;
        let step = VOICE_HEIGHT + gap;
        let top = room.bottom() + gap;
        let first = ((ui.clip_rect().top() - top) / step).floor() as usize;
        let end = ((ui.clip_rect().bottom() - top) / step).ceil() as usize;
        for (n, user) in list.iter().enumerate().take(end).skip(first) {
            let rect = eg::Rect::from_min_size(
                eg::pos2(room.left(), top + n as f32 * step),
                eg::vec2(room.width(), VOICE_HEIGHT),
            );
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let id = user["id"].as_i64();
            let key = ui
                .id()
                .with(("roster", s(ch, "code"), id.unwrap_or(-(n as i64))));
            let r = ui.interact(rect, key, eg::Sense::click());
            let peer = call.zip(id.filter(|uid| self.identity["id"] != *uid));
            let muted =
                peer.is_some_and(|(c, id)| c.audio.mixer.lock().unwrap().level(id).silent());
            let silent = muted || flag(user, "isMuted") || flag(user, "isDeafened");
            let voice = call
                .zip(id)
                .filter(|_| !silent)
                .and_then(|(c, id)| c.speaker_level(id).map(|level| (id, level)));
            let speaking = voice.is_some();
            let center = rect.left_center() + eg::vec2(40., 0.);
            let avatar = self.person(&user["id"]).unwrap_or(user);
            if r.hovered() {
                ui.painter().rect_filled(rect, 7, p.hover);
            }
            self.avatar_at(
                ui,
                p,
                avatar,
                eg::Rect::from_center_size(center, eg::Vec2::splat(20.)),
                p.nav,
                false,
            );
            if speaking {
                self.avatar_shape(avatar).outline(
                    ui.painter(),
                    eg::Rect::from_center_size(center, eg::Vec2::splat(22.)),
                    eg::Stroke::new(1.5_f32, p.success),
                );
            }
            let mut area = rect;
            area.min.x = center.x + 17.;
            area.max.x -= 24.;
            if let Some(uid) = id.filter(|uid| {
                !self.prefs.streamer
                    && self.identity["id"] != *uid
                    && match call {
                        Some(c) => c.screen.remote.contains_key(uid),
                        None => {
                            ch["code"] == self.active["code"]
                                && self.nav.live_in_channel.contains(uid)
                        }
                    }
            }) {
                let badge = eg::Rect::from_center_size(
                    area.right_center() - eg::vec2(18., 0.),
                    eg::vec2(36., 18.),
                );
                area.max.x -= 42.;
                let live = ui.interact(badge.expand(2.), r.id.with("live"), eg::Sense::click());
                let selected = call.is_some_and(|c| c.screen.watching_screen(uid));
                let color = if selected { p.accent } else { p.danger };
                ui.painter().rect_filled(
                    badge,
                    5.,
                    color.gamma_multiply(if live.hovered() { 0.27 } else { 0.14 }),
                );
                ui.painter().text(
                    badge.center(),
                    eg::Align2::CENTER_CENTER,
                    "LIVE",
                    eg::FontId::proportional(11.),
                    color,
                );
                if call.is_some() {
                    if w::hand(live)
                        .on_hover_text(if selected {
                            "Stop watching"
                        } else {
                            "Watch screen and join the viewer list"
                        })
                        .clicked()
                    {
                        *watch = Some(uid);
                    }
                } else {
                    live.on_hover_text("Join voice to watch this screen");
                }
            }
            room_label(
                ui,
                area,
                display(user),
                13.,
                if speaking { p.success } else { p.muted },
                false,
            );
            let mark = rect.right_center() - eg::vec2(15., 0.);
            if silent {
                w::icon(
                    ui.painter(),
                    mark,
                    if muted {
                        i::VOLUME_X
                    } else if flag(user, "isDeafened") {
                        i::HEADPHONE_OFF
                    } else {
                        i::MIC_OFF
                    },
                    13.,
                    p.muted,
                );
            } else if let Some((id, level)) = voice {
                crate::motion::speaking_wave(
                    ui.painter(),
                    eg::Rect::from_center_size(mark, eg::Vec2::splat(15.)),
                    p.success,
                    id,
                    level,
                    true,
                );
            }
            if r.secondary_clicked() || r.context_menu_opened() {
                r.context_menu(|ui| {
                    if id.is_some_and(|uid| uid > 0)
                        && !self.prefs.streamer
                        && w::hand(ui.button(self.prefs.language.tr("View profile"))).clicked()
                    {
                        chosen = id.map(|uid| (uid, rect));
                        ui.close();
                    }
                    if w::hand(ui.button(self.prefs.language.tr("Copy name"))).clicked() {
                        ui.ctx().copy_text(display(user).to_owned());
                        ui.close();
                    }
                    let Some((call, id)) = peer else { return };
                    ui.separator();
                    ui.set_width(276.);
                    ui.label(bold(preview(display(user), 30), 14.));
                    ui.label(
                        R::new(if muted {
                            "Muted for you"
                        } else {
                            "Only affects what you hear"
                        })
                        .size(12.)
                        .color(p.muted),
                    );
                    w::dim(p).inner_margin(5).show(ui, |ui| {
                        crate::call_ui::participant_controls(ui, p, call, id);
                    });
                });
            }
            let r = w::hand(r);
            if r.clicked() {
                chosen = id.map(|uid| (uid, rect))
            } else if peer.is_some() {
                r.on_hover_text(if muted {
                    "Muted for you · Right-click to adjust"
                } else {
                    "Right-click for volume and mute"
                });
            }
        }
        chosen
    }
    fn room_list(&mut self, ui: &mut eg::Ui, p: Palette, layout: Layout) {
        let split = matches!(layout, Layout::Tabs | Layout::Focus | Layout::Slate);
        let guest = self.guest();
        if guest {
            self.nav.selected = 0;
        }
        if split && !guest {
            ui.horizontal(|ui| {
                for (index, label) in [
                    self.prefs.language.tr("Channels"),
                    self.prefs.language.tr("Messages"),
                ]
                .iter()
                .enumerate()
                {
                    w::hand(ui.selectable_value(&mut self.nav.selected, index as u8, *label));
                }
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.edit(
                eg::TextEdit::singleline(&mut self.search)
                    .desired_width(ui.available_width() - if guest { 20. } else { 52. })
                    .hint_text(self.prefs.language.tr("Find a channel"))
                    .margin(eg::Margin::symmetric(8, 7)),
            );
            if guest {
                return;
            }
            let r = w::tool(
                ui,
                p,
                i::PLUS,
                self.prefs.language.tr("Join or create a channel"),
                false,
            );
            let popup = r.id.with("channel-menu");
            if r.clicked() {
                eg::Popup::toggle_id(ui.ctx(), popup)
            }
            eg::Popup::from_response(&r)
                .id(popup)
                .open_memory(None)
                .align(eg::RectAlign::BOTTOM_START)
                .layout(eg::Layout::top_down_justified(eg::Align::Min))
                .close_behavior(eg::PopupCloseBehavior::CloseOnClick)
                .show(|ui| {
                    ui.set_min_width(165.);
                    if ui.button(self.prefs.language.tr("Join by code")).clicked() {
                        self.nav.add = Some(false);
                        self.nav.extra.clear()
                    }
                    if ui
                        .button(self.prefs.language.tr("Create channel"))
                        .clicked()
                    {
                        self.nav.add = Some(true);
                        self.nav.extra.clear()
                    }
                    if self.group_enabled()
                        && w::hand(ui.button(self.prefs.language.tr("New group message"))).clicked()
                    {
                        self.open_group_menu(false, false);
                    }
                    if w::hand(ui.button(self.prefs.language.tr("New message"))).clicked() {
                        self.profiles.new_dm = true;
                        self.profiles.find.clear();
                    }
                    if ui
                        .button(self.prefs.language.tr("Refresh channels"))
                        .clicked()
                    {
                        self.emit("get-channels", json!({}));
                    }
                });
        });
        let mut pick = None;
        let mut profile = None;
        self.group_button(ui, p);
        let mut watch = None;
        let mut choice = None;
        let query = self.search.trim();
        self.nav.rooms.update(&self.channels, &self.personal, query);
        let filtering = !query.is_empty();
        let width = ui.available_width();
        eg::ScrollArea::vertical()
            .id_salt(("rooms", self.session_id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                ui.set_width(ui.available_width().min(width));
                let mut any = false;
                let compact = layout == Layout::Compact;
                let gap = ui.spacing().item_spacing.y;
                let mut header = None;
                for group in &self.nav.rooms.groups {
                    let dm = group.dm;
                    if guest && dm || split && dm != (self.nav.selected == 1) {
                        continue;
                    }
                    let key = &group.key;
                    let folded = self.nav.collapsed.contains(key) && !filtering;
                    ui.add_space(9.);
                    // Measure the first category with the current theme. All
                    // subsequent categories have the same one-line header.
                    let start = ui.next_widget_position();
                    if let Some(size) = header.filter(|&size| {
                        !dm && !ui.is_rect_visible(eg::Rect::from_min_size(start, size))
                    }) {
                        ui.allocate_space(size);
                    } else {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 1.;
                            let (rect, r) = ui.allocate_exact_size(
                                eg::vec2(ui.available_width() - if dm { 27. } else { 0. }, 25.),
                                eg::Sense::click(),
                            );
                            let fg = if r.hovered() { p.secondary } else { p.muted };
                            w::icon(
                                ui.painter(),
                                rect.left_center() + eg::vec2(8., 0.),
                                if folded {
                                    i::CHEVRON_RIGHT
                                } else {
                                    i::CHEVRON_DOWN
                                },
                                13.,
                                fg,
                            );
                            let mut area = rect;
                            area.min.x += 20.;
                            let label = if dm {
                                self.prefs.language.tr("DIRECT MESSAGES")
                            } else if group.label.is_empty() {
                                self.prefs.language.tr("CHANNELS")
                            } else {
                                group.label.as_str()
                            };
                            room_label(ui, area, label, 11., fg, true);
                            if w::hand(r).clicked() && !self.nav.collapsed.remove(key) {
                                self.nav.collapsed.insert(key.clone());
                            }
                            if dm
                                && w::tool_at(
                                    ui,
                                    p,
                                    i::PLUS,
                                    self.prefs.language.tr("New direct message"),
                                    false,
                                    25.,
                                    16.,
                                    p.muted,
                                )
                                .clicked()
                            {
                                self.profiles.new_dm = true;
                                self.profiles.find.clear();
                                self.nav.narrow = false;
                            }
                        });
                        header = Some(eg::vec2(
                            ui.available_width(),
                            ui.next_widget_position().y - start.y - gap,
                        ));
                    }
                    if dm
                        && group.channels.is_empty()
                        && !folded
                        && w::hand(
                            ui.add(
                                eg::Button::new(
                                    R::new(self.prefs.language.tr("Start a conversation"))
                                        .size(13.)
                                        .color(p.muted),
                                )
                                .frame(false),
                            ),
                        )
                        .clicked()
                    {
                        self.profiles.new_dm = true;
                        self.profiles.find.clear();
                        self.nav.narrow = false;
                    }
                    let height = if compact {
                        29.
                    } else if dm {
                        39.
                    } else {
                        34.
                    };
                    // Reserve the category once. Room and participant hit
                    // targets use stable IDs independent of the clipped rows.
                    let area = ui.available_rect_before_wrap();
                    let mut y = area.top();
                    for &index in &group.channels {
                        let ch = &self.channels[index];
                        any = true;
                        if folded
                            && self.active["code"] != ch["code"]
                            && ch["unreadCount"].as_u64().unwrap_or(0) == 0
                        {
                            continue;
                        }
                        let count = ch["voiceUsers"].as_array().map_or(0, Vec::len);
                        let top = y;
                        y += height + gap + (VOICE_HEIGHT + gap) * count as f32;
                        // A keyboard jump still needs the offscreen room's rect.
                        if !self.nav.reveal_room
                            && (top > ui.clip_rect().bottom() || y < ui.clip_rect().top())
                        {
                            continue;
                        }
                        let room = eg::Rect::from_min_size(
                            eg::pos2(area.left(), top),
                            eg::vec2(area.width(), height),
                        );
                        if self.room_button(ui, p, ch, compact, room, &mut choice) {
                            pick = Some(ch.clone())
                        }
                        if let Some(id) = self.room_voice(ui, p, ch, room, &mut watch) {
                            profile = Some(id)
                        }
                    }
                    if y > area.top() {
                        ui.allocate_space(eg::vec2(area.width(), y - area.top() - gap));
                    }
                }
                if !any && filtering {
                    ui.colored_label(p.muted, self.prefs.language.tr("No matching channels"));
                }
            });
        self.nav.reveal_room = false;
        if let Some((code, action)) = choice {
            self.change_room(&code, action);
        }
        if let (Some(id), Some(c)) = (watch, &mut self.call) {
            c.screen.toggle_screen(id, ui.ctx());
            self.nav.narrow = false;
        } else if let Some(c) = pick {
            self.select(c)
        }
        if let Some((id, rect)) = profile {
            self.profile_at(id, rect)
        }
    }

    pub fn call_status(&mut self, ui: &mut eg::Ui, p: Palette) {
        let Some(c) = self.call.as_ref() else { return };
        let elapsed = c.start.elapsed().as_secs();
        let joined = c.joined();
        let fault = c.audio.unavailable() || c.push_mute.failed;
        let mut devices = false;
        let fg = if fault { p.danger } else { p.success };
        let mut leave = false;
        let mut panel = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            ui.label(w::glyph(i::AUDIO_LINES, 17., fg));
            let label = if !joined {
                self.prefs.language.tr("Joining voice…")
            } else if c.push_mute.failed {
                self.prefs.language.tr("Mute key offline")
            } else if fault {
                self.prefs.language.tr("Check devices")
            } else if c.audio.push_mute.held() {
                self.prefs.language.tr("Push to mute")
            } else {
                self.prefs.language.tr("Voice connected")
            };
            if fault {
                devices = w::hand(ui.link(bold(label, 13.).color(fg))).clicked();
            } else {
                ui.label(bold(label, 13.).color(fg)).on_hover_ui(|ui| {
                    ui.label(c.connection_hint());
                });
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                leave = w::tool_at(
                    ui,
                    p,
                    i::PHONE_OFF,
                    self.prefs.language.tr("Disconnect voice"),
                    false,
                    26.,
                    16.,
                    p.danger,
                )
                .clicked();
                if joined {
                    panel = w::tool_at(
                        ui,
                        p,
                        i::PANELS_TOP_LEFT,
                        if c.panel.pinned() {
                            self.prefs.language.tr("Hide floating controls")
                        } else {
                            self.prefs.language.tr("Pop out call controls")
                        },
                        c.panel.pinned(),
                        26.,
                        16.,
                        p.secondary,
                    )
                    .clicked();
                }
            });
        });
        let effect = self.devices.devices.input.effect.preset;
        let mut show_effects = false;
        ui.horizontal(|ui| {
            if effect != crate::voice::effects::Preset::Off {
                let action = ui.add(
                    eg::Button::new(bold(effect.label(), 12.).color(p.accent))
                        .fill(p.active)
                        .corner_radius(6),
                );
                show_effects = w::hand(action)
                    .on_hover_text(self.prefs.language.tr("Change or turn off voice effect"))
                    .clicked();
            }
            if c.audio.clipping() {
                ui.label(bold(self.prefs.language.tr("Clips on"), 12.).color(p.accent))
                    .on_hover_text(
                    "Buffering incoming audio locally. Use More call actions to stop and clear it.",
                );
            }
            let label = format!(
                "{}  ·  {}:{:02}",
                preview(&c.name, 16),
                elapsed / 60,
                elapsed % 60
            );
            ui.add(eg::Label::new(R::new(&label).size(12.).color(p.secondary)).truncate())
                .on_hover_text(label);
        });
        if !c.audio.silent() {
            let color = if c.audio.gate_open.load(Relaxed) {
                p.success
            } else {
                p.muted
            };
            ui.add(
                eg::ProgressBar::new((c.audio.level.load(Relaxed) as f32 / 100.).min(1.))
                    .fill(color)
                    .desired_height(3.),
            );
        }
        if self.devices.global_talk() {
            if !self.devices.talk_note.is_empty() {
                if w::hand(ui.link(self.prefs.language.tr("Push-to-talk key unavailable")))
                    .on_hover_text(&self.devices.talk_note)
                    .clicked()
                {
                    self.open_input_mode();
                }
            } else if !c.audio.silent() {
                let active = c.audio.held();
                let key = self.devices.global_key.unwrap_or(8);
                let label = if active {
                    format!("F{key} · Talking")
                } else {
                    format!("Hold F{key} · Any app")
                };
                ui.label(
                    R::new(label)
                        .size(12.)
                        .color(if active { p.success } else { p.muted }),
                );
            }
        }
        if devices {
            self.open_audio_devices();
        }
        if show_effects {
            self.open_voice_effects()
        }
        if joined {
            self.call_actions(ui, p);
        }
        if panel {
            if let Some(call) = &mut self.call {
                call.panel.toggle();
            }
        }
        if leave {
            self.call = None;
        }
    }
    pub(crate) fn account(&mut self, ui: &mut eg::Ui, p: Palette) {
        if self.call.is_some() {
            self.call_status(ui, p);
            ui.add_space(2.);
        }
        self.addons.controls(ui);
        let mut open = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            let (rect, r) = ui.allocate_exact_size(
                eg::vec2((ui.available_width() - 93.).max(60.), 41.),
                eg::Sense::click(),
            );
            let back = if r.hovered() { p.hover } else { p.nav };
            ui.painter().rect_filled(rect, 7, back);
            self.avatar_at(
                ui,
                p,
                &self.identity,
                eg::Rect::from_center_size(
                    rect.left_center() + eg::vec2(17., 0.),
                    eg::Vec2::splat(32.),
                ),
                back,
                true,
            );
            let mut top = rect;
            top.min.x += 41.;
            top.max.y = rect.center().y + 1.;
            let mut bot = top;
            bot.min.y = top.max.y - 1.;
            bot.max.y = rect.max.y;
            let who = display(&self.identity);
            room_label(
                ui,
                top,
                if who.is_empty() { &self.user } else { who },
                13.4,
                p.text,
                true,
            );
            let status = self.status_of(&self.identity);
            let text = s(&self.identity, "statusText");
            room_label(
                ui,
                bot,
                if text.is_empty() {
                    status.label()
                } else {
                    text
                },
                11.5,
                p.muted,
                false,
            );
            open = w::hand(r)
                .on_hover_text(self.prefs.language.tr("Profile and status"))
                .clicked()
                .then_some(rect);
            let call = self.call.as_ref();
            let mute = call.map_or(self.devices.devices.join_muted, |c| {
                c.audio.mute.load(Relaxed)
            });
            let deaf = call.is_some_and(|c| c.audio.deaf.load(Relaxed));
            let fault = call.is_some_and(|c| c.audio.unavailable());
            let title = match (call.is_some(), mute, deaf) {
                _ if fault => self.prefs.language.tr("Check audio devices"),
                (true, _, true) => self.prefs.language.tr("Undeafen to use the microphone"),
                (true, true, _) => self.prefs.language.tr("Unmute"),
                (true, false, _) => self.prefs.language.tr("Mute"),
                (false, true, _) => self.prefs.language.tr("Join with microphone on"),
                (false, false, _) => self.prefs.language.tr("Join muted"),
            };
            let mic = w::tool_at(
                ui,
                p,
                if mute || deaf { i::MIC_OFF } else { i::MIC },
                title,
                false,
                28.,
                17.,
                if mute || deaf { p.danger } else { p.secondary },
            )
            .on_hover_text(self.prefs.language.tr("Right-click for the voice changer"));
            let show_effects = self.devices.effect_menu(&mic, p, call);
            if let Some(c) = call {
                if mic.clicked() && !deaf && !fault {
                    c.mute(!mute)
                }
                if w::tool_at(
                    ui,
                    p,
                    if deaf {
                        i::HEADPHONE_OFF
                    } else {
                        i::HEADPHONES
                    },
                    if deaf {
                        self.prefs.language.tr("Undeafen")
                    } else {
                        self.prefs.language.tr("Deafen")
                    },
                    false,
                    28.,
                    17.,
                    if deaf { p.danger } else { p.secondary },
                )
                .clicked()
                {
                    c.deafen(!deaf)
                }
            } else {
                if mic.clicked() {
                    self.devices.devices.join_muted = !mute;
                    self.devices.save()
                }
                if w::tool_at(
                    ui,
                    p,
                    i::HEADPHONES,
                    self.prefs.language.tr("Voice settings"),
                    false,
                    28.,
                    17.,
                    p.secondary,
                )
                .clicked()
                {
                    self.open_voice();
                    self.nav.narrow = false
                }
            }
            if mic.clicked() && fault {
                self.open_audio_devices();
            }
            if show_effects {
                self.open_voice_effects();
                self.nav.narrow = false;
            }
            if w::tool_at(
                ui,
                p,
                i::SETTINGS,
                self.prefs.language.tr("Settings"),
                false,
                28.,
                17.,
                p.secondary,
            )
            .clicked()
            {
                self.nav.settings = true;
                self.nav.narrow = false;
            }
        });
        if let Some(rect) = open {
            self.nav.narrow = false;
            if let Some(id) = self.identity["id"].as_i64() {
                self.profile_at(id, rect)
            }
        }
    }
    fn sidebar(&mut self, ui: &mut eg::Ui, p: Palette, layout: Layout) {
        // Reserve the server header before the texture arrives so the
        // channel or caller under the pointer stays put.
        let has_banner = !self.nav.banner.is_empty();
        let banner = self.profile_picture(ui.ctx(), &self.nav.banner, 550);
        let fg = if banner.is_some() { C::WHITE } else { p.text };
        let (rect, r) = ui.allocate_exact_size(
            eg::vec2(ui.available_width(), if has_banner { 86. } else { 44. }),
            eg::Sense::click(),
        );
        if let Some(tex) = banner {
            w::picture(ui.painter(), rect, &tex, 9);
            ui.painter().rect_filled(rect, 9, C::from_black_alpha(100));
        } else if has_banner || r.hovered() {
            ui.painter()
                .rect_filled(rect, 7, if r.hovered() { p.hover } else { p.card });
        }
        let title = self.nav.server.clone();
        let server = if title.is_empty() {
            "Haven"
        } else {
            title.as_str()
        };
        let mut label = rect.shrink2(eg::vec2(7., 0.));
        label.max.x -= 24.;
        if rect.height() > 50. {
            label.min.y = label.max.y - 38.;
        }
        room_label(ui, label, server, 16., fg, true);
        w::icon(
            ui.painter(),
            label.right_center() + eg::vec2(13., 0.),
            i::CHEVRON_DOWN,
            15.,
            fg,
        );
        let popup = ui.id().with("server-actions");
        let r = w::hand(r);
        if r.clicked() {
            eg::Popup::toggle_id(ui.ctx(), popup)
        }
        eg::Popup::from_response(&r)
            .id(popup)
            .open_memory(None)
            .align(eg::RectAlign::BOTTOM_START)
            .layout(eg::Layout::top_down_justified(eg::Align::Min))
            .close_behavior(eg::PopupCloseBehavior::CloseOnClick)
            .show(|ui| {
                ui.set_min_width(180.);
                ui.label(bold(preview(server, 30), 14.));
                ui.separator();
                self.server_quiet_menu(ui);
                if ui
                    .button(self.prefs.language.tr("Themes and plugins"))
                    .clicked()
                {
                    self.addons.open = true;
                    self.nav.narrow = false;
                }
                if self.can_admin()
                    && w::hand(ui.button(self.prefs.language.tr("Server settings"))).clicked()
                {
                    self.nav.manage = true;
                    ui.close();
                }
                if ui
                    .button(self.prefs.language.tr("Voice settings"))
                    .clicked()
                {
                    self.open_voice();
                    self.nav.narrow = false;
                }
                if ui.button(self.prefs.language.tr("Settings")).clicked() {
                    self.nav.settings = true;
                    self.nav.narrow = false;
                }
                if ui
                    .button(self.prefs.language.tr("Copy server address"))
                    .clicked()
                {
                    ui.ctx().copy_text(self.host.clone())
                }
                ui.separator();
                if ui
                    .button(R::new(self.prefs.language.tr("Sign out…")).color(p.danger))
                    .clicked()
                {
                    self.nav.signout = true;
                    self.nav.narrow = false;
                }
            });
        eg::Panel::bottom("my-account")
            .frame(
                eg::Frame::new()
                    .fill(p.nav)
                    .inner_margin(eg::Margin::symmetric(0, 4)),
            )
            .show_inside(ui, |ui| self.account(ui, p));
        self.room_list(ui, p, layout);
    }
    fn right_panel(&mut self, ui: &mut eg::Ui, p: Palette) {
        let mut jump = None;
        let mut user = None;
        let mut pop = false;
        eg::ScrollArea::vertical()
            .id_salt(("people", self.session_id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(pins) = &self.nav.pins {
                    ui.horizontal(|ui| {
                        ui.label(bold(self.prefs.language.tr("Pinned messages"), 16.));
                        if self.movable_pins() {
                            pop = w::tool(
                                ui,
                                p,
                                i::MAXIMIZE_2,
                                self.prefs.language.tr("Pop out pins"),
                                false,
                            )
                            .clicked();
                        }
                    });
                    ui.separator();
                    if pins.is_empty() {
                        ui.colored_label(
                            p.muted,
                            self.prefs.language.tr("No pins in this channel."),
                        );
                    }
                    for pin in pins {
                        let unchecked = flag(pin, "_unchecked_preview");
                        let text = crate::messages::sensitivity::summary(pin);
                        ui.label(
                            bold(s(pin, "username"), 13.)
                                .color(self.name_color(&pin["user_id"], p)),
                        );
                        if w::hand(
                            ui.add(
                                eg::Label::new(if unchecked {
                                    self.prefs.language.tr("Open the original message")
                                } else {
                                    &text
                                })
                                .wrap()
                                .selectable(false)
                                .sense(eg::Sense::click()),
                            ),
                        )
                        .clicked()
                        {
                            jump = pin["id"].as_i64();
                        }
                        if unchecked && crate::inbox::valid(pin) && !self.prefs.streamer {
                            ui.push_id(pin["id"].as_i64(), |ui| {
                                crate::messages::sensitivity::peek(ui, &text)
                            });
                        }
                        ui.separator();
                    }
                } else {
                    if self.manage_group(ui) {
                        self.nav.member_drawer = false;
                        return;
                    }
                    user = self.member_list(ui, p);
                }
            });
        if pop {
            self.pop_pins();
        }
        if let Some(id) = jump {
            self.nav.pins = None;
            self.history(None, Some(id));
        }
        if let Some((id, rect)) = user {
            self.profile_at(id, rect);
        }
    }

    fn header(&mut self, ui: &mut eg::Ui, p: Palette, narrow: bool, members: bool, room: bool) {
        let dm = flag(&self.active, "is_dm");
        let voice_ok = self.voice_enabled();
        let voice = self.call.is_some();
        let compact_call = if narrow || self.nav.folded {
            crate::call_ui::CallMenu::for_app(self).filter(|menu| menu.available())
        } else {
            None
        };
        let media = self.can_browse_shared_media();
        if media
            && ui.memory(|m| m.top_modal_layer().is_none())
            && w::command_shift(ui.ctx(), eg::Key::G)
        {
            self.browse_shared_media(None);
        }
        let sounds = self.addons.wheel() && (!voice || narrow || self.nav.folded);
        let mut find_key = false;
        if ui.memory(|m| m.top_modal_layer().is_none())
            && ui.input_mut(|s| s.consume_key(eg::Modifiers::COMMAND, eg::Key::F))
        {
            self.nav.find = true;
            self.nav.focus_find = true;
            find_key = true;
        }
        let show_find = ui.available_width() > 620. || self.nav.find || !self.filter.is_empty();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let (icon, hint) = if !narrow {
                (i::PANEL_LEFT, "Toggle sidebar")
            } else if self.nav.direct.is_some() {
                (i::ARROW_LEFT, "Direct Messages")
            } else {
                (i::MENU, "Browse channels")
            };
            if w::tool(ui, p, icon, self.prefs.language.tr(hint), false).clicked() {
                if narrow {
                    self.nav.narrow = true
                } else {
                    self.nav.folded = !self.nav.folded;
                }
            }
            let available = ui.available_width();
            let tight = available < 435.;
            // Keep the waveform beside More whenever the call strip is hidden.
            let show_sounds = sounds && (voice || !tight);
            let controls = (if voice || voice_ok { 34. } else { 0. })
                + (if media { 34. } else { 0. })
                + (if dm { 34. } else { 0. })
                + (if compact_call.is_some() { 34. } else { 0. })
                + if show_sounds { 34. } else { 0. };
            let find_w = if show_find && !tight {
                (available * 0.21).clamp(112., 180.)
            } else {
                34.
            };
            let inbox = !self.prefs.streamer;
            let label_space =
                (available - controls - 68. - find_w - 18. - if inbox { 34. } else { 0. }).max(34.);
            let (rect, r) = ui.allocate_exact_size(
                eg::vec2(label_space, 36.),
                if dm {
                    eg::Sense::click()
                } else {
                    eg::Sense::hover()
                },
            );
            let name = if self.active.is_null() {
                self.prefs.language.tr("Welcome to Haven")
            } else {
                room_name(&self.active)
            };
            let mut label = rect;
            if rect.width() > 85. {
                if dm && !flag(&self.active, "is_group") {
                    self.avatar_at(
                        ui,
                        p,
                        self.dm_person(&self.active),
                        eg::Rect::from_center_size(
                            rect.left_center() + eg::vec2(16., 0.),
                            eg::Vec2::splat(29.),
                        ),
                        p.bg,
                        true,
                    );
                    label.min.x += 39.;
                } else {
                    w::icon(
                        ui.painter(),
                        rect.left_center() + eg::vec2(13., 0.),
                        room_icon(&self.active),
                        21.,
                        p.muted,
                    );
                    label.min.x += 30.;
                }
            }
            let title_w = w::text_width(ui, name, eg::FontId::proportional(17.)) + 8.;
            let topic = s(&self.active, "topic");
            if !topic.is_empty() && label.width() > title_w + 98. {
                let left = label.left() + title_w + 7.;
                ui.painter()
                    .vline(left, (rect.top() + 9.)..=(rect.bottom() - 9.), w::stroke(p));
                let mut detail = label;
                detail.min.x = left + 15.;
                room_label(ui, detail, topic, 13., p.muted, false);
                label.max.x = left - 3.;
            }
            let r = if let Some(view) = &self.nav.direct {
                let split = label.top() + 20.;
                let mut detail = label;
                label.max.y = split;
                detail.min.y = split;
                room_label(ui, label, name, 15., p.text, true);
                room_label(ui, detail, &view.server, 12., p.secondary, false);
                r.on_hover_text(format!("{name} · {}\n{}", view.server, self.host))
            } else {
                room_label(ui, label, name, 16., p.text, true);
                r
            };
            if dm {
                if let Some(id) = self.active["dm_target"]["id"].as_i64() {
                    if w::hand(r).on_hover_text(self.prefs.language.tr("View profile")).clicked() {
                        self.profile_at(id, rect)
                    }
                }
            } else if !topic.is_empty() {
                r.on_hover_text(topic);
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                if flag(&self.active, "is_calendar") {
                    ui.label(w::glyph(i::CALENDAR, 16., p.secondary));
                } else if show_find && !tight {
                    self.find_messages(ui, find_w, find_key);
                } else if w::tool(
                    ui,
                    p,
                    i::SEARCH,
                    &format!("{}   {}", self.prefs.language.tr("Search messages"), w::shortcut("F")),
                    self.nav.find,
                )
                .clicked()
                {
                    self.nav.find = !self.nav.find;
                    self.nav.focus_find = self.nav.find;
                }
                if inbox {
                    let r = w::tool(
                        ui,
                        p,
                        i::INBOX,
                        &format!(
                            "{}   {}", self.prefs.language.tr("Inbox, saved messages and reminders"),
                            w::shortcut("Shift + U")
                        ),
                        self.inbox.open(),
                    );
                    if self.inbox.has_items() {
                        ui.painter().circle_filled(
                            r.rect.right_top() + eg::vec2(-4., 4.),
                            4.,
                            p.accent,
                        );
                    }
                    if r.clicked()
                        || (ui.memory(|m| m.top_modal_layer().is_none())
                            && w::command_shift(ui.ctx(), eg::Key::U))
                    {
                        self.open_inbox(false);
                    }
                }
                if media
                    && w::tool(
                        ui,
                        p,
                        i::IMAGES,
                        &format!("{}   {}", self.prefs.language.tr("Shared media"), w::shortcut("Shift + G")),
                        self.media.browser.is_some(),
                    )
                    .clicked()
                {
                    self.browse_shared_media(None);
                }
                let count = self.online();
                let hint = format!("{}  ·  {count} {}",self.prefs.language.tr("Members"),self.prefs.language.tr("online"));
                if w::tool(ui, p, i::USERS, &hint, members && self.nav.pins.is_none()).clicked() {
                    if room {
                        self.nav.members = Some(!members || self.nav.pins.is_some());
                    } else {
                        self.nav.member_drawer = !members;
                    }
                    self.nav.pins = None;
                }
                let pin = w::tool(ui, p, i::PIN, self.prefs.language.tr("Pinned messages"), self.nav.pins.is_some());
                self.nav.motion.paint_pin(ui.ctx(), pin.rect.center(), p);
                if pin.clicked() {
                    self.nav.member_drawer = false;
                    if self.nav.pins.is_some() {
                        self.nav.pins = None
                    } else {
                        self.nav.pins = Some(vec![]);
                        self.emit("get-pinned-messages", json!({"code":self.active["code"]}));
                    }
                }
                if dm
                    && w::tool(
                        ui,
                        p,
                        i::LOCK_KEYHOLE,
                        self.prefs.language.tr("Encryption and verification"),
                        self.dm.open,
                    )
                    .clicked()
                {
                    self.dm.show(&self.active)
                }
                if let Some(menu) = compact_call {
                    self.header_call_menu(ui, p, menu);
                }
                if show_sounds
                    && self
                        .board
                        .control(ui, p, crate::sounds::Surface::Header, self.call.as_ref())
                {
                    self.board.open_list()
                }
                if voice {
                    if w::tool_at(
                        ui,
                        p,
                        i::PHONE_OFF,
                        self.prefs.language.tr("Leave voice"),
                        false,
                        30.,
                        18.,
                        p.danger,
                    )
                    .clicked()
                    {
                        self.call = None;
                    }
                } else if voice_ok {
                    let tip = if self.nav.other_voice {
                        self.prefs.language.tr("Already in voice on another server")
                    } else {
                        self.prefs.language.tr("Join voice · Right-click for server relay")
                    };
                    let join=w::tool_at(
                        ui,
                        p,
                        i::PHONE_CALL,
                        tip,
                        false,
                        30.,
                        18.,
                        if self.nav.other_voice {
                            p.muted
                        } else {
                            p.success
                        },
                    );
                    if join.clicked(){self.join_voice()}
                    if !self.nav.other_voice {
                        join.context_menu(|ui|{
                            ui.set_max_width(248.);
                            ui.label(bold(self.prefs.language.tr("Large calls"),14.));
                            ui.label(self.prefs.language.tr("Allow this server to forward your voice and any video you choose to share for this call. Use only with servers you trust."));
                            ui.small(self.prefs.language.tr("Standard connections still apply for older callers or if this room doesn’t use a relay."));
                            ui.add_space(6.);
                            if w::hand(ui.button(self.prefs.language.tr("Join with server relay"))).clicked(){
                                ui.close();
                                self.join_call(true);
                            }
                        });
                    }
                }
            });
        });
        if !flag(&self.active, "is_calendar")
            && ui.available_width() < 470.
            && (self.nav.find || !self.filter.is_empty())
        {
            ui.horizontal(|ui| {
                self.find_messages(ui, ui.available_width() - 8., find_key);
            });
        }
    }
    pub fn chat(&mut self, root: &mut eg::Ui) {
        let ctx = &root.ctx().clone();
        let p = self.colors();
        let layout = self.addons.layout;
        let available = root.available_width();
        let narrow = self
            .nav
            .direct
            .as_ref()
            .map_or(available < 722., |d| d.compact);
        if !narrow {
            self.nav.narrow = false;
        }
        let compact = matches!(layout, Layout::Compact | Layout::Chrome);
        let side = if compact {
            215.
        } else if layout == Layout::Slate {
            265.
        } else {
            241.
        };
        if self.nav.direct.is_none() && !narrow && !self.nav.folded {
            eg::Panel::left("channels")
                .exact_size(side)
                .resizable(false)
                .frame(
                    eg::Frame::new()
                        .fill(p.nav)
                        .inner_margin(eg::Margin::symmetric(10, 6)),
                )
                .show_inside(root, |ui| self.sidebar(ui, p, layout));
        }
        let width = root.available_width();
        let room = width > 716.;
        // A desktop sidebar preference must not turn into a blocking modal
        // when the window is resized. Only a click opens the small drawer.
        let members = if room {
            self.nav.member_drawer = false;
            self.nav
                .members
                .unwrap_or(width > 800. && layout != Layout::Focus && !flag(&self.active, "is_dm"))
        } else {
            self.nav.member_drawer
        };
        eg::Panel::top("channel")
            .frame(
                eg::Frame::new()
                    .fill(p.bg)
                    .inner_margin(eg::Margin::symmetric(12, 9)),
            )
            .show_inside(root, |ui| {
                self.header(ui, p, narrow, members, room);
            });
        let thread = self.thread_panel(root, p);
        if !thread && (members || self.nav.pins.is_some()) && room {
            eg::Panel::right("context")
                .exact_size(223.)
                .resizable(false)
                .frame(
                    eg::Frame::new()
                        .fill(p.nav)
                        .inner_margin(eg::Margin::symmetric(10, 12)),
                )
                .show_inside(root, |ui| self.right_panel(ui, p));
        }
        self.screen_panel(root, p);
        if flag(&self.active, "is_calendar") {
            self.calendar_area(root, p);
        } else {
            self.message_area(root, p, layout);
        }
        if narrow && self.nav.narrow && self.nav.direct.is_none() {
            let r = eg::Modal::new("rooms-drawer".into())
                .frame(
                    eg::Frame::new()
                        .fill(p.nav)
                        .inner_margin(12)
                        .corner_radius(12),
                )
                .show(ctx, |ui| {
                    ui.set_width(275.);
                    ui.set_height(ctx.content_rect().height() - 74.);
                    self.sidebar(ui, p, layout);
                });
            if r.should_close() {
                self.nav.narrow = false;
            }
        }
        if !room && !self.inbox.open() && (self.nav.member_drawer || self.nav.pins.is_some()) {
            let r = eg::Modal::new("members-drawer".into())
                .frame(
                    eg::Frame::new()
                        .fill(p.nav)
                        .inner_margin(14)
                        .corner_radius(12),
                )
                .show(ctx, |ui| {
                    ui.set_width(280.);
                    ui.set_height(ctx.content_rect().height() - 92.);
                    ui.horizontal(|ui| {
                        ui.label(bold(
                            if self.nav.pins.is_some() {
                                "Pins"
                            } else {
                                self.prefs.language.tr("Members")
                            },
                            18.,
                        ));
                        ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                            if w::tool(ui, p, i::X, self.prefs.language.tr("Close"), false)
                                .clicked()
                            {
                                self.nav.member_drawer = false;
                                self.nav.pins = None;
                            }
                        });
                    });
                    self.right_panel(ui, p);
                });
            if r.should_close() || self.profiles.card.is_some() {
                self.nav.member_drawer = false;
                self.nav.pins = None;
            }
        }
        self.pinned_window(ctx, p);
        self.dialogs(ctx, p);
        self.group_dialog(ctx, p);
        self.bot_dialog(ctx, p);
    }
}

#[test]
fn cycling_follows_sidebar_grouping_and_keeps_drafts() {
    let mut app = App {
        channels: vec![
            json!({"code":"a","category":"Studio"}),
            json!({"code":"dm","is_dm":1,"unreadCount":2}),
            json!({"code":"b","category":"Practice"}),
            json!({"code":"c","category":"Studio","unreadCount":1}),
        ],
        ..Default::default()
    };
    app.active = app.channels[0].clone();
    app.draft = "unfinished".into();
    for (fwd, unread, expected) in [
        (true, false, "c"),
        (true, false, "b"),
        (false, true, "c"),
        (true, true, "dm"),
        (true, false, "a"),
    ] {
        app.cycle_room(fwd, unread);
        assert_eq!(app.active["code"], expected);
    }
    assert_eq!(app.draft, "unfinished");
    app.cycle_room(false, true);
    assert_eq!(app.active["code"], "dm");
    assert_eq!(app.nav.selected, 1);
}
