#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use crate::widgets::EditMenu as _;
mod access;
mod account;
mod admin;
#[cfg(test)]
mod bench;
mod bots;
mod calendar;
mod call_ui;
mod chat;
mod composer;
mod connection;
mod desktop;
mod discussions;
mod dm;
mod emoji;
mod extensions;
mod files;
mod game;
pub mod icons;
mod inbox;
mod joining;
mod language;
mod media;
mod media_ui;
mod messages;
mod motion;
mod notes;
mod notifications;
mod outbox;
mod people;
mod picture;
mod preferences;
mod protocol;
mod rich;
mod rooms;
mod sounds;
mod streamer;
mod terms;
mod time_ui;
mod tray;
mod updates;
pub mod widgets;
use eframe::egui::{self as eg, Color32 as C, RichText as R};
use protocol::Event;
use serde_json::{json, Value};
use std::sync::mpsc::{self, Receiver};
const MAIN: C = C::from_rgb(22, 31, 44);
#[cfg(test)]
fn configuration() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("haven-native-test-{}", std::process::id()))
}
#[cfg(not(test))]
fn configuration() -> std::path::PathBuf {
    #[cfg(feature = "preview-examples")]
    if let Some(root) = media::examples::STORAGE.get() {
        return root.clone();
    }
    directories::ProjectDirs::from("org", "HavenClient", "Haven Native")
        .unwrap()
        .config_dir()
        .to_owned()
}
fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn flag(v: &Value, k: &str) -> bool {
    v[k] == true || v[k] == 1
}
fn title(c: &Value) -> String {
    if flag(c, "is_dm") {
        if flag(c, "is_group") {
            format!("@ {}", s(c, "name"))
        } else {
            format!("@{}", s(&c["dm_target"], "username"))
        }
    } else {
        format!("#{}", s(c, "name"))
    }
}
#[derive(Clone, Copy, Hash)]
struct SessionId(u64);
impl Default for SessionId {
    fn default() -> Self {
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self(COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}
#[derive(Default)]
struct App {
    prefs: preferences::Preferences,
    access: access::Access,
    security: account::Security,
    access_rights: admin::Access,
    admin: admin::State,
    warnings: admin::warnings::Warnings,
    media: media::Media,
    picker: emoji::Picker,
    complete: composer::Completion,
    options: composer::Options,
    session_id: SessionId,
    dm: dm::Identity,
    groups: dm::GroupMenus,
    floating_dm: Option<dm::Floating>,
    agreement: terms::Agreement,
    entry: joining::Entry,
    signin_help: Option<joining::Help>,
    files: files::Files,
    nav: chat::State,
    personal: rooms::Personal,
    bots: bots::Bots,
    feed: messages::Timeline,
    discussions: discussions::Discussions,
    calendar: calendar::Calendar,
    feedback: notifications::Feedback,
    receipts: messages::receipts::Receipts,
    role_choice: Option<messages::role_menu::Choice>,
    selection: messages::manage::Selection,
    outbox: outbox::Outbox,
    inbox: inbox::Inbox,
    player: notes::Player,
    note: Option<sounds::Note>,
    board: sounds::Board,
    addons: extensions::Manager,
    applied: Option<theme::Palette>,
    token: String,
    call: Option<voice::Voice>,
    game_mode: desktop::GameMode,
    devices: call_ui::CallSettings,
    identity: Value,
    host: String,
    host_fixed: bool,
    window_handle: isize,
    user: String,
    password: String,
    accepted: bool,
    challenge: String,
    status: String,
    connected: bool,
    wake: connection::Wake,
    retry: Option<connection::Retry>,
    tx: Option<protocol::CommandSender>,
    rx: Option<Receiver<Event>>,
    channels: Vec<Value>,
    active: Value,
    messages: Vec<Value>,
    draft: String,
    search: String,
    art: desktop::Backdrop,
    people: Vec<Value>,
    profiles: people::Profiles,
    filter: String,
}
impl App {
    fn login(&mut self) {
        let (host, code) = match joining::target(&self.host) {
            Ok((h, code)) => (h, code),
            Err(e) => {
                self.status = e;
                return;
            }
        };
        self.host = host;
        self.prepare_invite(code);
        let totp = !self.challenge.is_empty();
        let password = std::mem::take(&mut self.password);
        if !totp {
            self.dm.derive(password.clone());
        }
        let body = if totp {
            json!({"challengeToken":self.challenge,"code":password})
        } else {
            json!({"username":self.user.trim(),"password":password,"ageVerified":self.accepted,"eulaVersion":"2.0"})
        };
        self.authenticate(if totp { "totp/validate" } else { "login" }, body)
    }
    fn authenticate(&mut self, endpoint: &'static str, body: Value) {
        let host = self.host.clone();
        let (send, rx) = mpsc::channel();
        let (tx, recv) = protocol::commands();
        self.rx = Some(rx);
        self.tx = Some(tx);
        self.status = "Connecting…".into();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let action = || -> Result<(), String> {
                let v = protocol::authenticate(&host, endpoint, body)?;
                let token = s(&v, "token").to_string();
                if send.send(Event::Login(v)).is_err() {
                    return Ok(());
                }
                wake.request();
                if !token.is_empty() {
                    protocol::session_ui(&host, token, send.clone(), recv, &wake)?
                }
                Ok(())
            };
            if let Err(e) = action() {
                let _ = send.send(Event::Failure(e));
                wake.request();
            }
        });
    }
    fn emit(&self, event: &'static str, body: Value) {
        if let Some(tx) = &self.tx {
            let _ = tx.send((event, body));
        }
    }
    fn request(&self, event: &'static str, body: Value) -> u64 {
        let (id, command) = protocol::request(event, body);
        if let Some(tx) = &self.tx {
            let _ = tx.send(command);
        }
        id
    }
    fn receive(&mut self, e: Event) {
        if !self.check_restore(&e) {
            return;
        }
        match e {
            Event::Connecting => self.access.connecting(),
            Event::Failure(reason) => self.failed(reason),
            Event::Rejected => self.auth_ended(),
            Event::Reply(id, value) => {
                if self
                    .call
                    .as_ref()
                    .is_some_and(|call| call.relay_reply(id, &value))
                    || self.deletion_reply(id, &value)
                    || self.warnings.response(id, &value)
                    || self.rating_reply(id, &value)
                    || self.role_result(id, &value)
                    || self.management_result(id, &value)
                    || self.bot_reply(id, &value)
                    || self.catalog_reply(id, &value)
                    || self.sidebar_reply(id, &value)
                    || self.receipt_response(id, &value)
                    || self.groups.response(id, &value)
                    || self.calendar.response(id, &value)
                    || self.discussion_ack(id, &value)
                {
                    return;
                }
                if self.options.schedule.accepts(id) {
                    self.schedule_reply(value);
                } else {
                    self.admin.response(&self.access_rights, id, value);
                }
            }
            Event::Login(v) => {
                self.token = s(&v, "token").into();
                self.identity = v["user"].clone();
                if !s(&self.identity, "username").is_empty() {
                    self.user = s(&self.identity, "username").to_owned();
                }
                self.challenge = s(&v, "challengeToken").into();
                if !self.challenge.is_empty() {
                    self.status = "Enter your authentication code.".into();
                    self.rx = None;
                    self.tx = None;
                } else if let Some(tx) = self.access.resume_commands() {
                    self.tx = Some(tx);
                } else {
                    let _ = std::fs::create_dir_all(configuration());
                    let _ = std::fs::write(configuration().join("server"), &self.host);
                    self.status = "Loading channels…".into()
                }
            }
            Event::ScreenAck(ack) => {
                if let Some(call) = &mut self.call {
                    call.screen.acknowledge(ack);
                }
            }
            Event::Packet(mut v) if v[0] == "channel-media" && v[1].is_object() => {
                self.channel_index(v[1].take())
            }
            Event::Packet(v) => self.packet(v[0].as_str().unwrap_or_default(), &v[1]),
        }
    }
    fn disconnect(&mut self) {
        use zeroize::Zeroize;
        self.token.zeroize();
        self.password.zeroize();
        *self = Self {
            prefs: self.prefs,
            access: access::Access::with_remember(self.access.remember),
            host: self.host.clone(),
            host_fixed: self.host_fixed,
            user: self.user.clone(),
            art: std::mem::take(&mut self.art),
            ..Default::default()
        };
        self.refresh_saved();
    }
    fn signin(&mut self, root: &mut eg::Ui) {
        let lang = self.prefs.language;
        let p = self.colors();
        eg::CentralPanel::default()
            .frame(eg::Frame::new().fill(p.nav))
            .show_inside(root, |ui| {
                let size = ui.available_size();
                if let Some((label, step)) = self.access.progress() {
                    // A saved sign-in needs neither the form nor its large
                    // background texture. Keep Cancel stationary at every step.
                    ui.add_space(((size.y - 136.) * 0.5).max(0.));
                    ui.vertical_centered(|ui| {
                        ui.label(theme::bold("H A V E N", 16.).color(p.accent));
                        ui.add_space(10.);
                        ui.label(theme::bold(lang.tr(label), 19.).color(p.text));
                        ui.add_space(5.);
                        let (bar, _) = ui.allocate_exact_size(eg::vec2(116., 4.), eg::Sense::hover());
                        for i in 0..3 {
                            let rect = eg::Rect::from_min_size(
                                bar.min + eg::vec2(i as f32 * 40., 0.), eg::vec2(36., 4.));
                            ui.painter().rect_filled(rect, 2, if i < step { p.accent } else { p.line });
                        }
                        ui.add_space(13.);
                        if widgets::hand(ui.link(lang.tr("Cancel"))).clicked()
                            || (ui.is_enabled() && ui.memory(|m| m.top_modal_layer().is_none())
                                && ui.input_mut(|i| i.consume_key(eg::Modifiers::NONE, eg::Key::Escape)))
                        {
                            self.disconnect();
                        }
                    });
                    return;
                }
                let art_width = if size.x > 720. { size.x - 458. } else { 0. };
                let mut form = ui.max_rect();
                if art_width > 0. {
                    let rect = eg::Rect::from_min_size(form.min, eg::vec2(art_width, size.y));
                    if let Some(tex) = self.art.texture(ui, rect) {
                        let uv = widgets::cover(tex.size_vec2(), rect.size());
                        let center = (0.84 - uv.width() * 0.16)
                            .min(1. - uv.width() / 2.)
                            .max(uv.width() / 2.);
                        ui.painter().image(
                            tex.id(),
                            rect,
                            eg::Rect::from_center_size(eg::pos2(center, 0.5), uv.size()),
                            C::WHITE,
                        );
                    }
                    form.min.x += art_width;
                }
                let mut ui =
                    ui.new_child(eg::UiBuilder::new().id_salt(self.session_id).max_rect(form));
                let width = (form.width() - 62.).clamp(270., 346.);
                let left = ((form.width() - width) / 2.).max(0.);
                eg::ScrollArea::vertical()
                    .id_salt("sign-in")
                    .auto_shrink([false, false])
                    .show(&mut ui, |ui| {
                        let challenge = !self.challenge.is_empty();
                        ui.add_space(
                            ((size.y - if challenge { 320. } else { 542. }) * 0.5).max(17.),
                        );
                        ui.horizontal_top(|ui| {
                            ui.add_space((left - 8.).max(0.));
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                ui.horizontal(|ui| {
                                    ui.add(eg::Label::new(
                                        theme::bold("H A V E N", 14.).color(p.accent),
                                    ));
                                    ui.label(R::new("NATIVE").size(11.).color(p.muted));
                                });
                                ui.add_space(16.);
                                let busy=self.rx.is_some();
                                if self.signin_help.is_some() && !challenge && !busy {
                                    self.show_signin_help(ui,p);
                                    return;
                                }
                                if self.entry.open && !challenge {
                                    ui.label(theme::bold(lang.tr("Join Haven"),26.).color(p.text));
                                    ui.add_enabled_ui(!busy, |ui|self.join_fields(ui,p,width));
                                    if busy && widgets::hand(ui.link(lang.tr("Cancel"))).clicked(){self.disconnect();}
                                    ui.colored_label(p.secondary,&self.status);
                                    return;
                                }
                                ui.label(
                                    theme::bold(
                                        if challenge {
                                            lang.tr("Verify your login")
                                        } else {
                                            lang.tr("Welcome back")
                                        },
                                        30.,
                                    )
                                    .color(p.text),
                                );
                                ui.label(
                                    R::new(if challenge {
                                        lang.tr("Use your authentication app.")
                                    } else {
                                        lang.tr("Sign in to your Haven server.")
                                    })
                                    .size(14.)
                                    .color(p.muted),
                                );
                                ui.add_space(15.);
                                let prev = self.host.clone();
                                ui.add_enabled_ui(!busy, |ui| {
                                    if !challenge {
                                        ui.label(theme::bold(lang.tr("Server address"), 13.));
                                        if self.host_fixed {
                                            ui.horizontal(|ui| {
                                                ui.label(widgets::glyph(
                                                    icons::GLOBE,
                                                    15.,
                                                    p.muted,
                                                ));
                                                ui.add(
                                                    eg::Label::new(
                                                        R::new(&self.host).color(p.secondary),
                                                    )
                                                    .truncate(),
                                                )
                                                .on_hover_text(&self.host);
                                            });
                                        } else {
                                            ui.edit(
                                                eg::TextEdit::singleline(&mut self.host)
                                                    .desired_width(width - 20.)
                                                    .hint_text("https://")
                                                    .margin(10),
                                            );
                                        }
                                        if self.host != prev {
                                            self.accepted = false;
                                            self.entry=Default::default();
                                            use zeroize::Zeroize;
                                            self.password.zeroize();
                                        }
                                        ui.add_space(5.);
                                        ui.horizontal_wrapped(|ui| {
                                            if widgets::hand(ui.link(lang.tr("Create account or join as a guest"))).clicked(){self.begin_join();}
                                            if widgets::hand(ui.link(lang.tr("Sign-in help"))).clicked(){self.begin_signin_help();}
                                        });
                                        ui.label(theme::bold(lang.tr("Username"), 13.));
                                        ui.edit(
                                            eg::TextEdit::singleline(&mut self.user)
                                                .desired_width(width - 20.)
                                                .margin(10),
                                        );
                                        ui.add_space(5.);
                                    }
                                    ui.label(theme::bold(
                                        if challenge {
                                            lang.tr("Authentication code")
                                        } else {
                                            lang.tr("Password")
                                        },
                                        13.,
                                    ));
                                    let field = ui.secret(
                                        eg::TextEdit::singleline(&mut self.password)
                                            .password(!challenge)
                                            .id_salt(("credential", self.session_id, challenge))
                                            .desired_width(width - 20.)
                                            .margin(10),
                                    );
                                    ui.add_space(6.);
                                    if !challenge {
                                        widgets::hand(ui.checkbox(
                                            &mut self.accepted,
                                            lang.tr("I’m 18 or older and accept the terms."),
                                        ));
                                        self.terms_button(ui);
                                        widgets::hand(ui.checkbox(
                                            &mut self.access.remember,
                                            lang.tr("Keep me signed in on this device"),
                                        )).on_hover_text("Save this server session in the system credential store. Your password and authentication codes stay out of storage.");
                                    }
                                    ui.add_space(10.);
                                    let ready = self.accepted
                                        && !self.password.is_empty()
                                        && !self.user.trim().is_empty()
                                        && !self.host.trim().is_empty();
                                    let clicked = ui
                                        .add_enabled_ui(ready, |ui| {
                                            widgets::labeled(
                                                ui,
                                                p,
                                                icons::ARROW_RIGHT,
                                                if challenge { lang.tr("Verify") } else { lang.tr("Sign in") },
                                                true,
                                                width,
                                                42.,
                                            )
                                        })
                                        .inner
                                        .clicked();
                                    if ready
                                        && (clicked
                                            || (field.lost_focus()
                                                && ui.input(|k| k.key_pressed(eg::Key::Enter))))
                                    {
                                        self.login()
                                    }
                                });
                                if (challenge || busy) && widgets::hand(ui.link(lang.tr("Cancel"))).clicked()
                                {
                                    self.disconnect();
                                }
                                if self.access.saved && !challenge && !busy {
                                    ui.horizontal_wrapped(|ui|{
                                        if widgets::hand(ui.link(lang.tr("Reconnect"))).clicked(){self.resume();}
                                        if widgets::hand(ui.link(lang.tr("Forget saved sign-in"))).clicked(){
                                            match access::forget(&self.host){
                                                Ok(())=>{self.access.saved=false;self.status.clear();}
                                                Err(e)=>self.status=e.into(),
                                            }
                                        }
                                    });
                                }
                                ui.add_space(6.);
                                ui.colored_label(
                                    if self.rx.is_some() {
                                        p.accent
                                    } else {
                                        p.danger
                                    },
                                    &self.status,
                                );
                            });
                        });
                    });
            });
    }
}
impl App {
    fn pump(&mut self, ctx: &eg::Context) {
        self.wake.bind(ctx);
        self.security_tick("", &Value::Null);
        self.addons.wake.bind(ctx);
        for count in 1..=150 {
            let Some(rx) = self.rx.as_ref() else { break };
            match rx.try_recv() {
                Ok(e) => self.receive(e),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.failed("Connection closed.".into());
                    break;
                }
            }
            if count == 150 {
                ctx.request_repaint();
            }
        }
        self.try_connection(ctx);
        self.nav.motion.expire(ctx);
        self.poll_session(ctx);
        self.check_role_choice(ctx);
        self.expire_messages(ctx);
        self.unlock_messages();
        if !self.game_mode.active() {
            self.media.poll(ctx);
        }
        self.poll_listening(ctx);
        self.update_linked_activity();
        self.poll_avatar(ctx);
        if !self.nav.typing.is_empty() {
            let now = std::time::Instant::now();
            self.nav.typing.retain(|_, until| *until > now);
        }
        // Sockets and media wake the UI. Keep fast polling for calls and
        // local background work only, with a slow safety tick when idle.
        if self.connected || self.rx.is_some() {
            let busy = self.board.working()
                || self.files.busy()
                || self.dm.working()
                || self.profiles.working()
                || self.feedback.incoming().is_some();
            let ms = if busy {
                90
            } else if let Some(call) = &self.call {
                self.game_mode.call_tick_ms(call)
            } else if self.outbox.needs_tick() || !self.connected {
                1000
            } else {
                10_000
            };
            ctx.request_repaint_after(std::time::Duration::from_millis(ms));
        }
        if self.connected {
            self.check_reminders(ctx);
            if !self.game_mode.active() {
                self.sync_extensions();
            }
            self.poll_files();
            self.send_due(ctx, std::time::Instant::now());
            self.pump_board(ctx);
            self.poll_audio(ctx);
        }
    }
    fn render(&mut self, root: &mut eg::Ui) {
        let ctx = &root.ctx().clone();
        let p = self.colors();
        self.apply_colors(ctx, p);
        if self.prefs.streamer {
            self.streamer_chat(root, p);
            return;
        }
        if self.connected {
            self.connection_bar(root, p);
            self.chat(root);
            if !self.connected {
                return;
            }
            self.session_windows(ctx, p);
        } else {
            self.signin(root);
            self.terms_dialog(ctx);
        }
    }
    fn session_windows(&mut self, ctx: &eg::Context, p: theme::Palette) -> Option<i64> {
        self.show_floating_dm(ctx, p);
        self.addons.show(ctx);
        self.show_board(ctx, p);
        self.encryption_dialog(ctx, p);
        let chosen = self.new_dm_dialog(ctx, p);
        self.profile_dialog(ctx, p);
        self.lightbox(ctx, p);
        self.show_picker(ctx, p);
        self.composer_dialog(ctx, p);
        self.screen_modal(ctx, p);
        self.listening_dialog(ctx, p);
        self.picture_dialog(ctx, p);
        self.note_dialog(ctx, p);
        self.clip_dialog(ctx, p);
        self.inbox_dialog(ctx, p);
        self.security_dialog(ctx, p);
        self.warning_dialog(ctx, p);
        chosen
    }
}
fn main() -> eframe::Result {
    #[cfg(feature = "preview-examples")]
    match std::env::args().nth(1).as_deref() {
        Some("--preview-examples") => return media::examples::capture(),
        Some("--check-preview-sources") => {
            media::examples::check_sources();
            return Ok(());
        }
        _ => {}
    }
    if std::env::args().nth(1).as_deref() == Some("--update-health-check") {
        if std::env::args().nth(2).as_deref() != Some(env!("CARGO_PKG_VERSION")) {
            std::process::exit(2)
        }
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--plugin-worker") {
        extensions::runtime::worker();
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        unsafe extern "C" {
            fn haven_notices_identity();
        }
        // Match the Start menu shortcut before creating any windows.
        unsafe { haven_notices_identity() };
    }
    let desktop = desktop::Desktop::prepare();
    eframe::run_native(
        "Haven Native",
        eframe::NativeOptions {
            viewport: eg::ViewportBuilder::default()
                // Glow picks one GL configuration for the main window and every
                // overlay. Ask for alpha before the first surface is created.
                // Windows uses layered, colour-keyed overlays instead of requiring
                // WGL_TRANSPARENT_ARB support from the display driver.
                .with_transparent(!cfg!(target_os = "windows"))
                .with_inner_size([1260., 810.])
                .with_min_inner_size([520., 480.])
                .with_fullsize_content_view(true)
                .with_title_shown(false)
                .with_titlebar_shown(false)
                .with_decorations(cfg!(target_os = "macos"))
                .with_drag_and_drop(true)
                .with_icon(
                    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                        .unwrap(),
                ),
            ..Default::default()
        },
        Box::new(move |cc| {
            theme::fonts(&cc.egui_ctx);
            emoji::preload(&cc.egui_ctx);
            theme::Palette::default().apply(&cc.egui_ctx);
            cc.egui_ctx.global_style_mut(|style| {
                style.spacing.item_spacing = eg::vec2(8., 7.);
                style.spacing.button_padding = eg::vec2(9., 6.);
                style.visuals.selection.bg_fill = C::from_rgb(32, 75, 78);
                style.visuals.extreme_bg_color = MAIN;
            });
            let badge = cc.egui_ctx.load_texture(
                "Haven",
                media::decode(include_bytes!("../assets/icon.png"), 128)
                    .unwrap()
                    .remove(0)
                    .0,
                Default::default(),
            );
            Ok(Box::new(desktop(badge)))
        }),
    )
}

#[cfg(test)]
mod loopback;

mod theme;
mod voice;
