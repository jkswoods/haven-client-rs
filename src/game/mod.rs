//! A click-through call list. It is driven by the joined voice session,
//! independently of the selected server, chat channel and soundboard.
mod controls;
mod display;
pub use controls::{Pin, Return};
#[cfg(target_os = "macos")]
pub(crate) use display::prepare_window;
pub(crate) use display::wheel_screen;
mod paint;
mod settings;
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

const TITLE: &str = "Haven · In call";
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
            ROW * count.clamp(1, LIMIT + 1) as f32,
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
    Talking,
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

fn status(deaf: bool, muted: bool, silent_here: bool, talking: bool) -> Status {
    if deaf {
        Status::Deaf
    } else if silent_here {
        Status::LocalMute
    } else if muted {
        Status::Muted
    } else if talking {
        Status::Talking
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
            call.audio.speaking.load(Relaxed),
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
                call.speaking(id),
            ),
            own: false,
        });
    }
    list
}

fn select(rows: &mut Vec<Row<'_>>, prefs: Prefs) -> usize {
    rows.retain(|row| {
        (prefs.show_me || !row.own)
            && (!prefs.speakers_only
                || matches!(row.status, Status::Talking | Status::SpeakingMuted))
    });
    // Keep the normal roster stable. In a large call substitute a hidden
    // speaker for the last quiet row, leaving all other positions unchanged.
    let extra = rows.len().saturating_sub(LIMIT);
    if extra != 0 {
        let (visible, other) = rows.split_at_mut(LIMIT);
        let mut quiet = visible
            .iter_mut()
            .rev()
            .filter(|r| !matches!(r.status, Status::Talking | Status::SpeakingMuted));
        for speaker in other.iter().filter(|r| r.status == Status::Talking) {
            let Some(slot) = quiet.next() else { break };
            *slot = *speaker;
        }
        rows.truncate(LIMIT);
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
    window: Option<eg::Rect>,
}
impl Overlay {
    pub fn update(&mut self, ctx: &eg::Context, owner: Option<&mut App>) -> Option<Return> {
        if self.dirty && !ctx.input(|i| i.pointer.primary_down()) {
            self.failed = self.prefs.as_ref().is_some_and(|p| p.save().is_err());
            self.dirty = false;
        }
        let previous = self.window.take();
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
        if let Some((screen, full)) = self.screen {
            if !app.prefs.streamer
                && (prefs.mode == Mode::Always
                    || !focused
                        && (prefs.mode == Mode::Background
                            || prefs.mode == Mode::Fullscreen && full))
                && !call.screen.live()
                && !call.screen.choosing()
                && !call.screen.requesting()
            {
                self.draw(ctx, app, call, screen, prefs, previous);
            }
        }
        self.panel.show(
            ctx,
            app,
            self.screen.map(|(s, _)| s),
            auto && !fullscreen,
            prefs.corner,
        )
    }
    fn draw(
        &mut self,
        ctx: &eg::Context,
        app: &App,
        call: &Voice,
        screen: Display,
        prefs: Prefs,
        previous: Option<eg::Rect>,
    ) {
        let mut list = callers(app, call);
        let extra = select(&mut list, prefs);
        if list.is_empty() {
            return;
        }
        let count = list.len() + usize::from(extra > 0);
        let Some(bounds) = prefs.place(screen, count, ctx.zoom_factor()) else {
            return;
        };
        self.window = Some(bounds);
        let builder = eg::ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_active(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_mouse_passthrough(true)
            .with_position(bounds.min)
            .with_inner_size(bounds.size());
        ctx.show_viewport_immediate(
            eg::ViewportId::from_hash_of("haven-call-overlay"),
            builder,
            |root, class| {
                let ctx = &root.ctx().clone();
                if class != eg::ViewportClass::Immediate {
                    return;
                }
                if previous != Some(bounds) {
                    #[cfg(target_os = "macos")]
                    display::prepare_window(TITLE);
                    ctx.send_viewport_cmd(eg::ViewportCommand::MousePassthrough(true));
                }
                eg::CentralPanel::default()
                    .frame(eg::Frame::NONE)
                    .show_inside(root, |ui| {
                        paint::list(ui, ui.max_rect(), app, prefs, &list, extra);
                    });
            },
        );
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
        assert_eq!(status(false, false, false, true), Status::Talking);
        assert_eq!(status(false, true, false, true), Status::Muted);
        assert_eq!(status(false, false, true, true), Status::LocalMute);
        assert_eq!(status(true, true, true, true), Status::Deaf);
    }
    #[test]
    fn only_move_rows_when_someone_out_of_view_speaks() {
        let mut rows: Vec<_> = (0..12)
            .map(|i| Row {
                user: &Value::Null,
                label: if i == 10 { "speaker" } else { "other" },
                status: if i == 10 || i == 0 {
                    Status::Talking
                } else {
                    Status::Quiet
                },
                own: i == 0,
            })
            .collect();
        let mut prefs = Prefs::default();
        assert_eq!(select(&mut rows, prefs), 4);
        assert_eq!(rows[LIMIT - 1].label, "speaker");
        prefs.speakers_only = true;
        prefs.show_me = false;
        assert_eq!(select(&mut rows, prefs), 0);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label, "speaker");
    }
}
