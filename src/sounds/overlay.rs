//! A non-activating, click-through native viewport. A press belongs to one
//! call (or a private rehearsal), one server session and one slot layout.
use super::{
    platform::{Binding, Gesture, Screen, Shortcuts},
    *,
};
use crate::SessionId;

const WHEEL_TITLE: &str = "Haven · Soundboard";

#[cfg(target_os = "windows")]
fn transparent_background() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowLongW, GetWindowThreadProcessId, SetLayeredWindowAttributes,
        GWL_EXSTYLE, LWA_COLORKEY, WS_EX_LAYERED,
    };
    // Click-through winit windows are layered. Some Windows GL drivers present
    // clear pixels as opaque black. Reserve pure black for the empty pixels
    // outside the wheel and chips. The wheel itself uses opaque navy surfaces.
    let title: Vec<u16> = WHEEL_TITLE.encode_utf16().chain([0]).collect();
    let mut pid = 0;
    // SAFETY: the title is NUL terminated. Only operate on our own layered
    // viewport while it exists on the UI thread. Win32 owns the window handle.
    unsafe {
        let window = FindWindowW(std::ptr::null(), title.as_ptr());
        !window.is_null()
            && GetWindowThreadProcessId(window, &mut pid) != 0
            && pid == std::process::id()
            && GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_LAYERED != 0
            && SetLayeredWindowAttributes(window, 0, 255, LWA_COLORKEY) != 0
    }
}

#[derive(PartialEq, Eq, Clone)]
struct Route {
    session: u64,
    call: Option<Instant>,
    binding: Binding,
    revision: u64,
    numbers: bool,
    size: u32,
}
impl Route {
    fn new(app: &App) -> Option<Self> {
        let b = &app.board;
        if !app.connected
            || app.prefs.streamer
            || !app.addons.wheel()
            || !b.prefs.enabled
            || b.recorder.active()
            || (b.open
                && (matches!(b.tab, Tab::Add | Tab::Triggers)
                    || b.folders.organizing()
                    || b.assigning))
        {
            return None;
        }
        let private = b.open && b.tab == Tab::Game;
        let call = if private {
            None
        } else {
            if !app.board_ready() {
                return None;
            }
            Some(app.call.as_ref()?.start)
        };
        let SessionId(session) = app.session_id;
        Some(Self {
            session,
            call,
            binding: b.prefs.shortcut.clone(),
            revision: b.revision,
            numbers: b.prefs.numbers,
            size: b.prefs.size,
        })
    }
}
struct Aim {
    start: eg::Pos2,
    centre: eg::Pos2,
    active: bool,
    delta: eg::Vec2,
    choice: Option<usize>,
    keyed: bool,
    threshold: f32,
}
impl Aim {
    fn new(start: eg::Pos2, centre: eg::Pos2, threshold: f32) -> Self {
        Self {
            start,
            centre,
            active: start.distance(centre) < threshold * 0.74,
            threshold,
            choice: None,
            keyed: false,
            delta: eg::Vec2::ZERO,
        }
    }
    fn point(&mut self, point: eg::Pos2) {
        if self.keyed {
            return;
        }
        // The pointer is never warped. An off-centre press (even on a
        // populated wedge) stays neutral until a deliberate move into the wheel.
        if !self.active {
            if point.distance(self.start) < self.threshold * 0.5
                || point.distance(self.centre) > self.threshold / 0.39
            {
                return;
            }
            self.active = true;
        }
        self.delta = point - self.centre;
        let length = self.delta.length();
        // Hysteresis at the centre and between adjacent wedges avoids
        // vibrating between two choices when the cursor is on a boundary.
        if length < self.threshold * 0.74 {
            self.choice = None;
            return;
        }
        if let Some(old) = self.choice {
            let angle = old as f32 * std::f32::consts::FRAC_PI_4 - std::f32::consts::FRAC_PI_2;
            if self.delta.normalized().dot(eg::Vec2::angled(angle)) > 0.902 {
                return;
            }
        }
        if length >= self.threshold {
            self.choice = Some(radial::pick(self.delta))
        }
    }
    fn key(&mut self, id: usize) {
        self.choice = (!self.keyed || self.choice != Some(id)).then_some(id);
        // Stay in keyboard mode after a second press cancels the selection.
        // Pointer drift in the game must never undo an intentional cancellation.
        self.keyed = true;
        self.delta = eg::Vec2::ZERO;
    }
}
struct Hud {
    #[cfg(target_os = "windows")]
    keyed: bool,
    aim: Aim,
    page: Page,
    dwell: Option<(usize, Instant)>,
    began: Instant,
    drawn: bool,
    top: eg::Pos2,
    extent: eg::Vec2,
    numbers: bool,
    numbers_busy: bool,
    escape: bool,
    blocked: bool,
    toast: Option<(Instant, String, bool)>,
}
impl Hud {
    fn new(screen: Screen, scale: f32, size: u32, numbers: bool, escape: bool) -> Self {
        let dpi = scale * screen.scale;
        let factor = (size as f32 / 100.)
            .min(screen.bounds.height() / (585. * dpi))
            .min(screen.bounds.width() / (540. * dpi));
        let extent = eg::vec2(530., 565.) * factor;
        let centre = screen.bounds.center();
        let top = eg::Pos2::ZERO + centre.to_vec2() / dpi - extent * 0.5;
        let aim = Aim::new(screen.pointer, centre, 214. * 0.39 * factor * dpi);
        Self {
            #[cfg(target_os = "windows")]
            keyed: false,
            aim,
            page: Page::default(),
            dwell: None,
            began: Instant::now(),
            drawn: false,
            top,
            extent,
            numbers,
            numbers_busy: false,
            escape,
            blocked: false,
            toast: None,
        }
    }
    fn navigate(&mut self, item: &Item, board: &mut Board, keyed: bool) {
        self.page.advance(item, board);
        board.set_game_sounds(self.page.sounds(board));
        // A wedge changes meaning when we enter a folder. Require a fresh
        // selection before release can ever broadcast the sound underneath.
        let start = self.aim.centre + self.aim.delta;
        self.aim = Aim::new(start, self.aim.centre, self.aim.threshold);
        self.aim.keyed = keyed;
        self.dwell = None;
        self.drawn = false;
        self.began = Instant::now();
    }
    fn choose(&mut self, n: usize, board: &mut Board) {
        self.dwell = None;
        if let Some(item) = self
            .page
            .items(board)
            .get(n)
            .and_then(Option::as_ref)
            .filter(|item| item.sound().is_none())
        {
            self.navigate(item, board, true);
        } else if n < COUNT {
            self.aim.key(n);
        }
    }
    fn point(&mut self, pt: eg::Pos2, board: &mut Board) {
        self.aim.point(pt);
        let Some(n) = self.aim.choice.filter(|_| !self.aim.keyed) else {
            self.dwell = None;
            return;
        };
        let entries = self.page.items(board);
        let Some(item) = entries[n].as_ref().filter(|item| item.sound().is_none()) else {
            self.dwell = None;
            return;
        };
        match self.dwell {
            Some((slot, since)) if slot == n => {
                if since.elapsed() >= Duration::from_millis(340) {
                    self.navigate(item, board, false);
                }
            }
            _ => self.dwell = Some((n, Instant::now())),
        }
    }

    fn note(&mut self, text: impl Into<String>, ok: bool) {
        self.toast = Some((Instant::now(), text.into(), ok));
    }
    fn draw(&mut self, ctx: &eg::Context, app: &App, private: bool) {
        let builder = eg::ViewportBuilder::default()
            .with_title(WHEEL_TITLE)
            .with_decorations(false)
            .with_active(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_mouse_passthrough(true)
            .with_position(self.top)
            .with_inner_size(self.extent);
        ctx.show_viewport_immediate(
            eg::ViewportId::from_hash_of("haven-game-wheel"),
            builder,
            |root, class| {
                let ctx = &root.ctx().clone();
                if class != eg::ViewportClass::Immediate {
                    return;
                }
                if !self.drawn {
                    #[cfg(target_os = "macos")]
                    crate::game::prepare_window(WHEEL_TITLE);
                    ctx.send_viewport_cmd(eg::ViewportCommand::MousePassthrough(true));
                    ctx.send_viewport_cmd(eg::ViewportCommand::OuterPosition(self.top));
                }
                #[cfg(target_os = "windows")]
                if !self.keyed {
                    self.keyed = transparent_background();
                }
                let p = Palette::default();
                eg::CentralPanel::default()
                    .frame(eg::Frame::NONE)
                    .show_inside(root, |ui| {
                        let rect = ui.max_rect();
                        let c = rect.center();
                        let unit = (rect.width() / 530.).min(rect.height() / 565.);
                        let chip = |y: f32, icon: char, caption: &str, tint: C| {
                            let draw = ui.painter();
                            let font = eg::FontId::new(
                                14. * unit,
                                eg::FontFamily::Name("Semibold".into()),
                            );
                            let mut job = eg::text::LayoutJob::simple_singleline(
                                caption.into(),
                                font,
                                p.text,
                            );
                            job.wrap.max_width = rect.width() - 84. * unit;
                            job.wrap.max_rows = 1;
                            job.wrap.overflow_character = Some('…');
                            let line = draw.layout_job(job);
                            let bounds = eg::Rect::from_center_size(
                                c + eg::vec2(0., y * unit),
                                eg::vec2(line.size().x + 60. * unit, 36. * unit),
                            );
                            draw.rect_filled(
                                bounds,
                                20,
                                C::from_rgba_unmultiplied(13, 18, 30, 245),
                            );
                            draw.rect_stroke(
                                bounds,
                                20,
                                eg::Stroke::new(1_f32, tint.gamma_multiply(0.56)),
                                eg::StrokeKind::Inside,
                            );
                            w::icon(
                                draw,
                                bounds.left_center() + eg::vec2(20. * unit, 0.),
                                icon,
                                17. * unit,
                                tint,
                            );
                            draw.galley(
                                bounds.left_center() + eg::vec2(37. * unit, -line.size().y * 0.5),
                                line,
                                p.text,
                            );
                            bounds.left_center() + eg::vec2(20. * unit, 0.)
                        };
                        if let Some((start, text, ok)) = &self.toast {
                            let destination = chip(
                                175.,
                                if *ok { i::AUDIO_LINES } else { i::VOLUME_X },
                                text,
                                if *ok { p.accent } else { p.secondary },
                            );
                            if *ok
                                && app.board.playing()
                                && start.elapsed().as_secs_f32() < crate::motion::TRAVEL
                            {
                                let items = self.page.items(&app.board);
                                radial::Wheel {
                                    deck: &app.board,
                                    items: &items,
                                    caption: self.page.caption(&app.board),
                                    live: true,
                                    hover: self.aim.choice,
                                    selected: None,
                                    pointer: None,
                                    theme: p,
                                }
                                .fold(
                                    ctx,
                                    c,
                                    214. * unit,
                                    destination,
                                    *start,
                                );
                            }
                            return;
                        }
                        let muted = self.blocked;
                        if private {
                            chip(
                                -249.,
                                i::HEADPHONES,
                                "Practice  ·  Only you can hear this",
                                p.link,
                            );
                        } else if muted {
                            chip(
                                -249.,
                                i::MIC_OFF,
                                "Sharing paused  ·  Release to cancel",
                                p.danger,
                            );
                        } else if let Some(call) = &app.call {
                            chip(
                                -249.,
                                i::RADIO,
                                &format!("Voice  ·  {}", crate::chat::preview(&call.name, 35)),
                                p.accent,
                            );
                        }
                        let items = self.page.items(&app.board);
                        let wheel = radial::Wheel {
                            deck: &app.board,
                            items: &items,
                            caption: self.page.caption(&app.board),
                            live: true,
                            hover: self.aim.choice,
                            selected: None,
                            pointer: Some(self.aim.delta),
                            theme: p,
                        };
                        let t = crate::motion::progress(ctx, self.began, crate::motion::TAP);
                        wheel.paint(ui, c, 214. * unit * (0.94 + 0.06 * crate::motion::ease(t)));
                        let aim = &self.aim;
                        let selected = aim.choice.and_then(|n| items[n].as_ref());
                        let ready = selected
                            .and_then(Item::sound)
                            .and_then(|id| app.board.audio(id))
                            .is_some();
                        let hint = if aim.choice.is_none() {
                            if self.page.nested() && self.numbers {
                                if items[COUNT - 2] == Some(Item::More) {
                                    "7 next page    ·    8 back    ·    Release to cancel"
                                } else {
                                    "8 back    ·    Release to cancel"
                                }
                            } else if aim.keyed {
                                "Press 1–8 to choose    ·    Release to cancel"
                            } else if self.numbers_busy {
                                "Number keys busy    ·    Move to choose"
                            } else if self.numbers {
                                "Move or press 1–8    ·    0 stops    ·    Release to cancel"
                            } else {
                                "Move to choose    ·    Release here to cancel"
                            }
                        } else if selected.is_some_and(|item| item.sound().is_none()) {
                            "Keep pointing to open    ·    Release to cancel"
                        } else if !ready {
                            if selected.and_then(Item::sound).is_some_and(|id| {
                                matches!(app.board.sample(id), None | Some(Sample::Loading(_)))
                            }) {
                                "Loading sound…    ·    Release to cancel"
                            } else {
                                "Sound unavailable    ·    Release to cancel"
                            }
                        } else if !private && muted {
                            "Release and try again when unmuted"
                        } else if aim.keyed {
                            if self.escape {
                                "Release to play    ·    Esc cancels"
                            } else {
                                "Release to play    ·    Repeat number to cancel"
                            }
                        } else {
                            "Release to play    ·    Move back to centre to cancel"
                        };
                        chip(249., i::KEYBOARD, hint, p.secondary);
                        self.drawn = true;
                    });
            },
        );
        let folding = self.toast.as_ref().is_some_and(|(start, _, ok)| {
            *ok && start.elapsed().as_secs_f32() < crate::motion::TRAVEL
        }) && !crate::motion::reduced(ctx);
        ctx.request_repaint_after(Duration::from_millis(if folding {
            16
        } else if self.toast.is_some() {
            80
        } else {
            12
        }));
    }
}

#[derive(Default)]
pub struct Overlay {
    screenshot_enabled: bool,
    pub(crate) screenshot_error: String,
    route: Option<Route>,
    talk: Option<talk::Target>,
    talk_error: String,
    shortcuts: Option<Shortcuts>,
    hud: Option<Hud>,
    error: String,
}
impl Overlay {
    pub(crate) fn screenshot(&mut self, ctx: &eg::Context, app: &App, owner: &App) -> bool {
        if !app.prefs.global_screenshot && !self.screenshot_enabled {
            self.screenshot_error.clear();
            return false;
        }
        // The game wheel may belong to a call on a different server. Its
        // existing binding always takes precedence over the capture hotkey.
        let trigger = platform::screenshot_key();
        let conflict = owner.board.enabled()
            && owner.addons.wheel()
            && owner.board.prefs.shortcut.hotkey() == Some(trigger);
        let requested = app.prefs.global_screenshot
            && app.can_screenshot()
            && !app.board.recorder.active()
            && !owner.board.recorder.active()
            && !owner
                .call
                .as_ref()
                .is_some_and(|c| c.screen.live() || c.screen.choosing() || c.screen.requesting());
        let releasing = !conflict
            && self
                .route
                .as_ref()
                .is_some_and(|route| route.binding.hotkey() == Some(trigger));
        if releasing && requested {
            // update() will release the previous route at the end of this
            // frame. Wait a pass so registration cannot race that unbind.
            ctx.request_repaint();
            return false;
        }
        let enabled = requested && !conflict;
        if enabled != self.screenshot_enabled {
            self.screenshot_enabled = enabled;
            let mut bind = || {
                if enabled && self.shortcuts.is_none() {
                    self.shortcuts = Some(Shortcuts::new(ctx)?);
                }
                if let Some(keys) = &mut self.shortcuts {
                    keys.bind_screenshot(enabled)?;
                }
                Ok::<(), String>(())
            };
            self.screenshot_error = bind().err().unwrap_or_default();
        }
        if conflict && requested {
            self.screenshot_error =
                "The soundboard uses this shortcut. Change its binding first.".into();
        } else if !requested {
            self.screenshot_error.clear();
        }
        self.shortcuts.as_ref().is_some_and(|k| k.take_screenshot())
            && enabled
            && self.hud.is_none()
            && !app.files.picture.open()
            && !app.board.open
            && !app.addons.open
            && ctx.memory(|m| m.top_modal_layer().is_none())
    }
    fn bind(&mut self, ctx: &eg::Context, route: Option<Route>) -> Result<(), String> {
        self.hud = None;
        self.error.clear();
        self.route = route;
        if let Some(keys) = &mut self.shortcuts {
            keys.clear()
        }
        let Some(target) = &self.route else {
            return Ok(());
        };
        if self.shortcuts.is_none() {
            self.shortcuts = Some(Shortcuts::new(ctx)?)
        }
        self.shortcuts
            .as_mut()
            .unwrap()
            .register(&target.binding, ctx)
    }
    fn bind_voice(&mut self, ctx: &eg::Context, app: &App) -> Result<(), String> {
        let Some(target) = &self.talk else {
            return Ok(());
        };
        let Some(call) = &app.call else { return Ok(()) };
        if self.shortcuts.is_none() {
            self.shortcuts = Some(Shortcuts::new(ctx)?);
        }
        self.shortcuts
            .as_mut()
            .unwrap()
            .bind_talk(&target.binding(), &call.audio)
    }
    pub fn update(&mut self, ctx: &eg::Context, app: &mut App, current_call: bool) {
        let focused = ctx.input(|i| i.focused);
        let conflict =
            app.devices.global_talk() && app.board.prefs.shortcut.conflicts(app.devices.global_key);
        let target = Route::new(app).filter(|r| {
            !conflict
                && !(focused && (r.binding.ordinary_click() || ctx.egui_wants_keyboard_input()))
        });
        let talk = talk::Target::new(app, current_call).filter(|_| !app.board.recorder.active());
        if target != self.route || talk != self.talk {
            // Release before registering so a slot edit or call change can
            // never inherit an active press. Leave push to talk usable if
            // an older soundboard preference conflicts with its shortcut.
            if let Some(keys) = &mut self.shortcuts {
                keys.release_talk();
            }
            if target != self.route {
                app.board.set_game_sounds([None; COUNT]);
                if let Err(error) = self.bind(ctx, target) {
                    self.error = error;
                }
            }
            self.talk = talk;
            self.talk_error = self.bind_voice(ctx, app).err().unwrap_or_default();
        }
        app.devices.talk_note.clone_from(&self.talk_error);
        if self.talk.is_some() {
            let allowed = ctx.memory(|m| m.top_modal_layer().is_none())
                && self.hud.is_none()
                && !app.devices.open
                && !app.board.open
                && !app.addons.open
                && app.note.is_none()
                && !app.files.picture.open()
                && !app.nav.settings;
            if self
                .shortcuts
                .as_ref()
                .is_some_and(|keys| keys.refresh_talk(allowed))
            {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
        }
        app.board.shortcut_note = self.error.clone();
        let Some(route) = &self.route else { return };
        let Some(keys) = &mut self.shortcuts else {
            return;
        };
        let private = route.call.is_none();
        let blocked = !private && app.call.as_ref().is_none_or(|c| c.audio.silent());
        if let Some(hud) = &mut self.hud {
            hud.blocked |= blocked;
        }
        while let Some(action) = keys.next() {
            match action {
                Gesture::Begin => {
                    if self.hud.as_ref().is_some_and(|h| h.toast.is_none()) {
                        continue;
                    }
                    if !private && ctx.input(|i| i.focused) && ctx.egui_wants_keyboard_input() {
                        continue;
                    }
                    let Some(screen) = crate::game::wheel_screen(&keys.pointer) else {
                        app.board.shortcut_note =
                            "Couldn’t find the display under the pointer.".into();
                        continue;
                    };
                    let numbers = route.numbers && keys.numbers();
                    app.board.set_game_sounds([None; COUNT]);
                    let mut hud = Hud::new(
                        screen,
                        ctx.zoom_factor(),
                        route.size,
                        numbers,
                        keys.escape(),
                    );
                    hud.blocked = blocked;
                    hud.numbers_busy = route.numbers && !numbers;
                    self.hud = Some(hud);
                }
                Gesture::Choose(n) => {
                    if let Some(h) = self.hud.as_mut().filter(|h| h.toast.is_none()) {
                        h.choose(n, &mut app.board)
                    }
                }
                Gesture::Cancel => {
                    keys.release_numbers();
                    self.hud = None;
                }
                Gesture::Stop => {
                    keys.release_numbers();
                    if let Some(h) = self.hud.as_mut().filter(|h| h.toast.is_none()) {
                        app.board.stop(app.call.as_ref());
                        h.note("Stopped", false);
                    }
                }
                Gesture::Release => {
                    keys.release_numbers();
                    let Some(h) = self.hud.as_mut().filter(|h| h.toast.is_none()) else {
                        continue;
                    };
                    if let Some(pt) = keys.pointer.location() {
                        h.aim.point(pt)
                    }
                    if !h.drawn
                        || h.began.elapsed() > Duration::from_secs(9)
                        || h.aim.choice.is_none()
                    {
                        self.hud = None;
                        continue;
                    }
                    let items = h.page.items(&app.board);
                    let Some(id) = h
                        .aim
                        .choice
                        .and_then(|i| items[i].as_ref())
                        .and_then(Item::sound)
                    else {
                        self.hud = None;
                        continue;
                    };
                    // A missing clip never queues a delayed transmission. Check
                    // the permission, mute and joined state again at release.
                    if !private
                        && (h.blocked
                            || !app.board_ready()
                            || app.call.as_ref().is_none_or(|c| c.audio.silent()))
                    {
                        h.note("Sharing paused", false);
                        continue;
                    }
                    match app.board.play(
                        id,
                        app.call.as_ref(),
                        &app.devices.devices.output,
                        private,
                    ) {
                        Ok(()) => {
                            let mode = if private { "Preview" } else { "Playing" };
                            h.note(
                                format!(
                                    "{mode}  ·  {}",
                                    crate::chat::preview(app.board.sound_title(id), 34)
                                ),
                                true,
                            );
                        }
                        Err(e) => h.note(e, false),
                    }
                }
            }
        }
        if self.hud.as_ref().is_none_or(|h| h.toast.is_some()) {
            app.board.set_game_sounds([None; COUNT]);
        }
        if let Some(h) = &mut self.hud {
            if let Some((since, _, _)) = &h.toast {
                if since.elapsed() > Duration::from_millis(760) {
                    self.hud = None;
                    return;
                }
            } else {
                if h.began.elapsed() > Duration::from_secs(9) {
                    keys.release_numbers();
                    self.hud = None;
                    app.board.set_game_sounds([None; COUNT]);
                    return;
                }
                if let Some(pt) = keys.pointer.location() {
                    h.point(pt, &mut app.board)
                }
            }
            h.draw(ctx, app, private);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_folder_gesture_never_also_selects_the_sound_beneath_it() {
        let centre = eg::pos2(960., 540.);
        let mut hud = Hud::new(
            Screen {
                bounds: eg::Rect::from_center_size(centre, eg::vec2(1920., 1080.)),
                pointer: centre,
                scale: 1.,
            },
            1.,
            100,
            true,
            true,
        );
        let mut b = Board::default();
        b.list.push(Clip {
            name: "Cheers - Bell".into(),
            path: "/sounds/chime.wav".into(),
            level: 1.,
        });
        b.first_eight();
        let point = centre - eg::vec2(0., 122.);
        hud.point(point, &mut b);
        assert!(hud.dwell.is_some());
        hud.dwell.as_mut().unwrap().1 -= Duration::from_secs(1);
        hud.point(point, &mut b);
        assert!(hud.page.nested());
        assert_eq!(b.folders.game[0], Some(0));
        hud.point(point, &mut b);
        assert!(hud.aim.choice.is_none());
        hud.point(centre, &mut b);
        hud.point(point, &mut b);
        assert_eq!(hud.aim.choice, Some(0));
        hud.choose(7, &mut b);
        assert!(!hud.page.nested());
        assert!(b.folders.game.iter().all(Option::is_none));
        hud.choose(0, &mut b);
        assert!(hud.page.nested());
        hud.point(centre + eg::vec2(130., 0.), &mut b);
        assert!(hud.aim.choice.is_none());
        hud.choose(0, &mut b);
        assert_eq!(hud.aim.choice, Some(0));
    }
    #[test]
    fn centre_cancels_and_a_locked_mouse_cannot_override_number_keys() {
        let mut a = Aim::new(eg::pos2(120., 80.), eg::pos2(120., 80.), 40.);
        a.point(eg::pos2(130., 81.));
        assert!(a.choice.is_none());
        a.point(eg::pos2(120., 10.));
        assert_eq!(a.choice, Some(0));
        a.point(eg::pos2(120., 48.));
        assert_eq!(a.choice, Some(0));
        a.point(a.start);
        assert!(a.choice.is_none());
        a.key(5);
        a.point(eg::pos2(270., 80.));
        assert_eq!(a.choice, Some(5));
        a.key(5);
        a.point(eg::pos2(80., 200.));
        assert_eq!(a.choice, None);
    }
    #[test]
    fn edge_does_not_arm_until_the_pointer_enters_the_visible_wheel() {
        let bounds = eg::Rect::from_min_size(eg::Pos2::ZERO, eg::vec2(1920., 1080.));
        let mut h = Hud::new(
            Screen {
                pointer: eg::pos2(2., 2.),
                bounds,
                scale: 1.,
            },
            1.,
            100,
            false,
            false,
        );
        assert!(bounds.contains_rect(eg::Rect::from_min_size(h.top, h.extent)));
        h.aim.point(eg::pos2(8., 15.));
        assert!(h.aim.choice.is_none());
        let c = h.top + h.extent * 0.5;
        h.aim.point(c + eg::vec2(0., 112.));
        assert_eq!(h.aim.choice, Some(4));
        h.aim.point(c);
        assert_eq!(h.aim.choice, None);
    }
    #[test]
    fn centres_on_the_display_regardless_of_cursor_position_and_zoom() {
        let pointer = eg::pos2(-1510., 540.);
        let bounds = eg::Rect::from_min_size(eg::pos2(-1920., 0.), eg::vec2(1920., 1080.));
        let h = Hud::new(
            Screen {
                pointer,
                bounds,
                scale: 1.25,
            },
            1.1,
            95,
            true,
            true,
        );
        assert!(h.aim.centre.distance(bounds.center()) < 0.01);
        assert!(
            ((h.top.to_vec2() + h.extent * 0.5) * 1.375 - bounds.center().to_vec2()).length()
                < 0.01
        );
    }
    #[test]
    fn holding_over_a_wedge_needs_deliberate_movement() {
        let centre = eg::pos2(960., 540.);
        let start = centre + eg::vec2(120., 0.);
        let mut aim = Aim::new(start, centre, 84.);
        aim.point(start);
        aim.point(start + eg::vec2(2., -1.));
        assert_eq!(aim.choice, None);
        aim.point(centre + eg::vec2(0., -144.));
        assert_eq!(aim.choice, Some(0));
        aim.point(centre);
        assert_eq!(aim.choice, None);
    }
    #[test]
    fn placement_fits_negative_secondary_screen() {
        let bounds = eg::Rect::from_min_max(eg::pos2(-1920., -800.), eg::pos2(0., 280.));
        let h = Hud::new(
            Screen {
                pointer: bounds.center(),
                bounds,
                scale: 1.5,
            },
            1.,
            130,
            false,
            false,
        );
        let centre = (h.top.to_vec2() + h.extent * 0.5) * 1.5;
        assert!((centre - bounds.center().to_vec2()).length() < 0.01);
        assert!(h.extent.y * 1.5 < bounds.height());
    }
}
