//! A click-through call list. It is driven by the joined voice session,
//! independently of the selected server, chat channel and soundboard.
mod chat;
pub(crate) use chat::Chat;
mod controls;
mod display;
pub use controls::{Pin, Return};
pub(crate) use display::wheel_screen;
mod paint;
mod settings;
mod window;
use crate::{
    configuration, eg, flag, people::display as name, sounds::platform::Pointer, voice::Voice, App,
    Value,
};
use display::Display;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};
pub(crate) use window::{Mouse as WheelMouse, OverlayWindow, WheelFocus};

const LIMIT: usize = 8;
const ROW: f32 = 39.;
const WIDTH: f32 = 196.;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
enum Mode {
    #[default]
    Fullscreen,
    Background,
    Always,
    Off,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}
impl Corner {
    fn align(self) -> eg::Align2 {
        match self {
            Self::TopLeft => eg::Align2::LEFT_TOP,
            Self::TopRight => eg::Align2::RIGHT_TOP,
            Self::BottomLeft => eg::Align2::LEFT_BOTTOM,
            Self::BottomRight => eg::Align2::RIGHT_BOTTOM,
        }
    }
    fn right(self) -> bool {
        matches!(self, Self::TopRight | Self::BottomRight)
    }
    fn bottom(self) -> bool {
        matches!(self, Self::BottomLeft | Self::BottomRight)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    mode: Mode,
    corner: Corner,
    scale: u32,
    opacity: u32,
    speakers_only: bool,
    names: bool,
    show_me: bool,
    auto_panel: bool,
    messages: bool,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            mode: Mode::Fullscreen,
            corner: Corner::default(),
            scale: 100,
            opacity: 72,
            speakers_only: false,
            names: true,
            show_me: true,
            auto_panel: true,
            messages: false,
        }
    }
}

impl Prefs {
    fn load() -> Self {
        let mut value: Self = fs::read(configuration().join("call-overlay.json"))
            .ok()
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default();
        value.scale = value.scale.clamp(75, 150);
        value.opacity = value.opacity.clamp(20, 100);
        value
    }
    fn save(&self) -> std::io::Result<()> {
        fs::create_dir_all(configuration())?;
        fs::write(
            configuration().join("call-overlay.json"),
            serde_json::to_vec(self)?,
        )
    }
    fn size(&self, count: usize) -> eg::Vec2 {
        eg::vec2(
            if self.names { WIDTH } else { 52. },
            ROW * count.clamp(1, LIMIT + 1 + 4) as f32,
        )
    }
    fn place(&self, display: Display, count: usize, zoom: f32) -> Option<eg::Rect> {
        let dpi = display.scale * zoom;
        let area = display.bounds;
        if !area.is_finite()
            || area.width() < 160.
            || area.height() < 120.
            || !(0.25..=12.).contains(&dpi)
        {
            return None;
        }
        let inset = (18. * dpi).min(area.width().min(area.height()) * 0.08);
        let available = area.shrink(inset);
        let size = self.size(count);
        let factor = (self.scale as f32 / 100. * dpi)
            .min(available.width() / size.x)
            .min(available.height() / size.y);
        let pixels = self
            .corner
            .align()
            .align_size_within_rect(size * factor, available);
        Some(eg::Rect::from_min_size(
            eg::Pos2::ZERO + pixels.min.to_vec2() / dpi,
            pixels.size() / dpi,
        ))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Status {
    Quiet,
    Talking(u8),
    Muted,
    Deaf,
    LocalMute,
    SpeakingMuted,
}
#[derive(Clone, Copy)]
struct Row<'a> {
    user: &'a Value,
    label: &'a str,
    status: Status,
    own: bool,
}

fn status(deaf: bool, muted: bool, silent_here: bool, level: Option<u8>) -> Status {
    if deaf {
        Status::Deaf
    } else if silent_here {
        Status::LocalMute
    } else if muted {
        Status::Muted
    } else if let Some(level) = level {
        Status::Talking(level)
    } else {
        Status::Quiet
    }
}

fn callers<'a>(app: &'a App, call: &'a Voice) -> Vec<Row<'a>> {
    let me = &app.identity;
    let mut own = Row {
        label: name(me),
        user: me,
        status: status(
            call.audio.deaf.load(Relaxed),
            call.audio.silent(),
            false,
            me["id"].as_i64().and_then(|id| call.speaker_level(id)),
        ),
        own: true,
    };
    if call.audio.muted_speech() {
        own.status = Status::SpeakingMuted;
        own.label = "You’re muted";
    }
    let mut list = vec![own];
    let mut seen = std::collections::HashSet::new();
    for peer in &call.roster {
        let Some(id) = peer["id"].as_i64() else {
            continue;
        };
        if me["id"] == id || !seen.insert(id) {
            continue;
        }
        let local = call.audio.mixer.lock().unwrap().level(id).silent();
        let user = app.person(&peer["id"]).unwrap_or(peer);
        list.push(Row {
            label: if name(user).is_empty() {
                name(peer)
            } else {
                name(user)
            },
            user,
            status: status(
                flag(peer, "isDeafened"),
                flag(peer, "isMuted"),
                local,
                call.speaker_level(id),
            ),
            own: false,
        });
    }
    list
}

fn select(rows: &mut Vec<Row<'_>>, prefs: Prefs, limit: usize) -> usize {
    rows.retain(|row| {
        (prefs.show_me || !row.own)
            && (!prefs.speakers_only
                || matches!(row.status, Status::Talking(_) | Status::SpeakingMuted))
    });
    // Keep the normal roster stable. In a large call substitute a hidden
    // speaker for the last quiet row, leaving all other positions unchanged.
    let extra = rows.len().saturating_sub(limit);
    if extra != 0 {
        let (visible, other) = rows.split_at_mut(limit);
        let mut quiet = visible
            .iter_mut()
            .rev()
            .filter(|r| !matches!(r.status, Status::Talking(_) | Status::SpeakingMuted));
        for speaker in other
            .iter()
            .filter(|r| matches!(r.status, Status::Talking(_)))
        {
            let Some(slot) = quiet.next() else { break };
            *slot = *speaker;
        }
        rows.truncate(limit);
    }
    extra
}

#[derive(Default)]
pub struct Overlay {
    prefs: Option<Prefs>,
    dirty: bool,
    failed: bool,
    pointer: Option<Result<Pointer, String>>,
    last: Option<(Instant, Mode, bool, Instant)>,
    screen: Option<(Display, bool)>,
    panel: controls::Panel,
}
impl Overlay {
    pub fn update(&mut self, ctx: &eg::Context, owner: Option<&mut App>) -> Option<Return> {
        if self.dirty && !ctx.input(|i| i.pointer.primary_down()) {
            self.failed = self.prefs.as_ref().is_some_and(|p| p.save().is_err());
            self.dirty = false;
        }
        let Some(app) = owner.filter(|a| {
            a.connected
                && a.call
                    .as_ref()
                    .is_some_and(|c| c.joined() && !c.audio.stop.load(Relaxed))
        }) else {
            self.last = None;
            self.screen = None;
            self.pointer = None;
            self.panel.closed();
            return None;
        };
        let call = app.call.as_ref()?;
        let prefs = *self.prefs.get_or_insert_with(Prefs::load);
        let focused = ctx.input(|i| i.focused);
        let auto = prefs.auto_panel && !focused;
        if !auto
            && !call.panel.pinned()
            && (prefs.mode == Mode::Off || focused && prefs.mode != Mode::Always)
        {
            if let Some(call) = app.call.as_mut() {
                call.overlay_chat.visible(false, Instant::now());
            }
            self.last = None;
            self.screen = None;
            self.panel.closed();
            return None;
        }
        let now = Instant::now();
        if !self.last.is_some_and(|(id, mode, focus, at)| {
            id == call.start
                && mode == prefs.mode
                && focused == focus
                && now.saturating_duration_since(at) < Duration::from_millis(500)
        }) {
            self.last = Some((call.start, prefs.mode, focused, now));
            self.screen = self
                .pointer
                .get_or_insert_with(Pointer::connect)
                .as_ref()
                .ok()
                .and_then(|pointer| display::detect(pointer, focused));
        }
        let fullscreen = self.screen.is_some_and(|(_, full)| full);
        let shown = self.screen.filter(|(_, full)| {
            !app.prefs.streamer
                && (prefs.mode == Mode::Always
                    || !focused
                        && (prefs.mode == Mode::Background
                            || prefs.mode == Mode::Fullscreen && *full))
                && !call.screen.live()
                && !call.screen.choosing()
                && !call.screen.requesting()
        });
        let messages = shown.is_some()
            && prefs.messages
            && prefs.names
            && app.identity["status"] != "dnd"
            && app
                .channels
                .iter()
                .find(|v| v["code"] == call.code)
                .is_some_and(|room| crate::chat::public_channel(room, &app.channels));
        if let Some(delay) = app.call.as_mut()?.overlay_chat.visible(messages, now) {
            ctx.request_repaint_after(delay);
        }
        if let Some((screen, _)) = shown {
            if app.game_mode == crate::desktop::GameMode::Parked {
                ctx.request_repaint_after(Duration::from_millis(90));
            }
            Self::draw(ctx, app, app.call.as_ref()?, screen, prefs);
        }
        self.panel.show(
            ctx,
            app,
            self.screen.map(|(s, _)| s),
            auto && !fullscreen,
            prefs.corner,
        )
    }
    fn draw(ctx: &eg::Context, app: &App, call: &Voice, screen: Display, prefs: Prefs) {
        let mut list = callers(app, call);
        let extra = select(&mut list, prefs, LIMIT);
        let messages = &call.overlay_chat.items;
        if list.is_empty() && messages.is_empty() {
            return;
        }
        let count = list.len() + usize::from(extra > 0) + 2 * messages.len();
        let Some(bounds) = prefs.place(screen, count, ctx.zoom_factor()) else {
            return;
        };
        OverlayWindow::Callers.show(ctx, Some(bounds.min), bounds.size(), |root| {
            eg::CentralPanel::default()
                .frame(eg::Frame::NONE)
                .show_inside(root, |ui| {
                    paint::list(ui, ui.max_rect(), app, prefs, &list, extra, messages);
                });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scales_and_positions_on_negative_mixed_dpi_displays() {
        for (w, h, dpi) in [(3840., 2160., 2.), (1280., 720., 1.25), (320., 240., 1.)] {
            let area = eg::Rect::from_min_size(eg::pos2(-w, -h), eg::vec2(w, h));
            let display = Display {
                bounds: area,
                scale: dpi,
            };
            for corner in [
                Corner::TopLeft,
                Corner::TopRight,
                Corner::BottomLeft,
                Corner::BottomRight,
            ] {
                let prefs = Prefs {
                    corner,
                    scale: 150,
                    ..Default::default()
                };
                let rect = prefs.place(display, 10, 1.1).unwrap();
                let positioned = eg::Rect::from_min_size(
                    eg::Pos2::ZERO + rect.min.to_vec2() * dpi * 1.1,
                    rect.size() * dpi * 1.1,
                );
                assert!(area.contains_rect(positioned));
                assert!(
                    (if corner.right() {
                        area.right() - positioned.right()
                    } else {
                        positioned.left() - area.left()
                    }) <= 18. * dpi * 1.1 + 0.05
                );
                assert!(
                    (if corner.bottom() {
                        area.bottom() - positioned.bottom()
                    } else {
                        positioned.top() - area.top()
                    }) <= 18. * dpi * 1.1 + 0.05
                );
            }
        }
    }
    #[test]
    fn mute_and_deafen_suppress_stale_speech() {
        assert_eq!(status(false, false, false, Some(43)), Status::Talking(43));
        assert_eq!(status(false, true, false, Some(43)), Status::Muted);
        assert_eq!(status(false, false, true, Some(43)), Status::LocalMute);
        assert_eq!(status(true, true, true, Some(43)), Status::Deaf);
    }
    #[test]
    fn only_move_rows_when_someone_out_of_view_speaks() {
        let mut rows: Vec<_> = (0..12)
            .map(|i| Row {
                user: &Value::Null,
                label: if i == 10 { "speaker" } else { "other" },
                status: if i == 10 || i == 0 {
                    Status::Talking(35)
                } else {
                    Status::Quiet
                },
                own: i == 0,
            })
            .collect();
        let mut prefs = Prefs::default();
        let mut preview = rows.clone();
        assert_eq!(select(&mut preview, prefs, 3), 9);
        assert_eq!(preview[2].label, "speaker");
        assert_eq!(select(&mut rows, prefs, LIMIT), 4);
        assert_eq!(rows[LIMIT - 1].label, "speaker");
        prefs.speakers_only = true;
        prefs.show_me = false;
        assert_eq!(select(&mut rows, prefs, LIMIT), 0);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label, "speaker");
    }
}
