#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use crate::widgets::EditMenu as _;
mod access;
mod admin;
mod call_ui;
mod chat;
mod composer;
mod connection;
mod desktop;
mod dm;
mod emoji;
mod extensions;
mod files;
mod game;
pub mod icons;
mod inbox;
mod media;
mod media_ui;
mod messages;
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
use protocol::{Command, Event};
use serde_json::{json, Value};
use std::sync::mpsc::{self, Receiver, Sender};
const MAIN: C = C::from_rgb(22, 31, 44);
#[cfg(test)]
fn configuration() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("haven-native-test-{}", std::process::id()))
}
#[cfg(not(test))]
fn configuration() -> std::path::PathBuf {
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
    access_rights: admin::Access,
    admin: admin::State,
    media: media::Media,
    picker: emoji::Picker,
    complete: composer::Completion,
    options: composer::Options,
    session_id: SessionId,
    dm: dm::Identity,
    agreement: terms::Agreement,
    files: files::Files,
    nav: chat::State,
    feed: messages::Timeline,
    feedback: notifications::Feedback,
    outbox: outbox::Outbox,
    inbox: inbox::Inbox,
    player: notes::Player,
    note: Option<sounds::Note>,
    board: sounds::Board,
    addons: extensions::Manager,
    applied: Option<theme::Palette>,
    token: String,
    call: Option<voice::Voice>,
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
    tx: Option<Sender<Command>>,
    rx: Option<Receiver<Event>>,
    channels: Vec<Value>,
    active: Value,
    messages: Vec<Value>,
    draft: String,
    search: String,
    art: Option<eg::TextureHandle>,
    people: Vec<Value>,
    profiles: people::Profiles,
    filter: String,
}
impl App {
    fn login(&mut self) {
        let host = match protocol::origin(&self.host) {
            Ok(h) => h,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        self.host = host.clone();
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
        let (send, rx) = mpsc::channel();
        let (tx, recv) = mpsc::channel();
        self.rx = Some(rx);
        self.tx = Some(tx);
        self.status = "Connecting…".into();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let action = || -> Result<(), String> {
                let v = protocol::login(&host, totp, body)?;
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
        match e {
            Event::Failure(reason) => self.failed(reason),
            Event::Rejected => self.auth_ended(),
            Event::Reply(id, value) => {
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
            art: self.art.take(),
            ..Default::default()
        };
        self.refresh_saved();
    }
    fn signin(&mut self, root: &mut eg::Ui) {
        let p = theme::Palette::default();
        eg::CentralPanel::default()
            .frame(eg::Frame::new().fill(p.nav))
            .show_inside(root, |ui| {
                let size = ui.available_size();
                let art_width = if size.x > 720. { size.x - 458. } else { 0. };
                let mut form = ui.max_rect();
                if art_width > 0. {
                    let rect = eg::Rect::from_min_size(form.min, eg::vec2(art_width, size.y));
                    if let Some(tex) = &self.art {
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
                                ui.label(
                                    theme::bold(
                                        if challenge {
                                            "Verify your login"
                                        } else {
                                            "Welcome back"
                                        },
                                        30.,
                                    )
                                    .color(p.text),
                                );
                                ui.label(
                                    R::new(if challenge {
                                        "Use your authentication app."
                                    } else {
                                        "Sign in to your Haven server."
                                    })
                                    .size(14.)
                                    .color(p.muted),
                                );
                                ui.add_space(15.);
                                let busy = self.rx.is_some();
                                let prev = self.host.clone();
                                ui.add_enabled_ui(!busy, |ui| {
                                    if !challenge {
                                        ui.label(theme::bold("Server address", 13.));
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
                                        }
                                        ui.add_space(5.);
                                        ui.label(theme::bold("Username", 13.));
                                        ui.edit(
                                            eg::TextEdit::singleline(&mut self.user)
                                                .desired_width(width - 20.)
                                                .margin(10),
                                        );
                                        ui.add_space(5.);
                                    }
                                    ui.label(theme::bold(
                                        if challenge {
                                            "Authentication code"
                                        } else {
                                            "Password"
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
                                            "I’m 18 or older and accept the terms.",
                                        ));
                                        self.terms_button(ui);
                                        widgets::hand(ui.checkbox(
                                            &mut self.access.remember,
                                            "Keep me signed in on this device",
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
                                                if challenge { "Verify" } else { "Sign in" },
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
                                if (challenge || busy) && widgets::hand(ui.link("Cancel")).clicked()
                                {
                                    self.disconnect();
                                }
                                if self.access.saved && !challenge && !busy {
                                    ui.horizontal_wrapped(|ui|{
                                        if widgets::hand(ui.link("Reconnect")).clicked(){self.resume();}
                                        if widgets::hand(ui.link("Forget saved sign-in")).clicked(){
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
        self.poll_session(ctx);
        self.expire_messages(ctx);
        self.unlock_messages();
        self.media.poll(ctx);
        self.poll_avatar();
        // Sockets and media wake the UI. Keep fast polling for calls and
        // local background work only, with a slow safety tick when idle.
        if self.connected || self.rx.is_some() {
            let busy = self.call.is_some()
                || self.board.working()
                || self.files.busy()
                || self.dm.working()
                || self.profiles.working()
                || self.feedback.incoming().is_some();
            let ms = if busy {
                90
            } else if !self.nav.typing.is_empty() {
                500
            } else if self.outbox.needs_tick() || !self.connected {
                1000
            } else {
                10_000
            };
            ctx.request_repaint_after(std::time::Duration::from_millis(ms));
        }
        if self.connected {
            self.check_reminders(ctx);
            self.sync_extensions();
            self.poll_files();
            self.send_due(ctx, std::time::Instant::now());
            self.pump_board(ctx);
            self.poll_audio(ctx);
        }
    }
    fn render(&mut self, root: &mut eg::Ui) {
        let ctx = &root.ctx().clone();
        if self.prefs.streamer {
            let p = if self.connected {
                self.addons.palette
            } else {
                theme::Palette::default()
            };
            self.streamer_chat(root, p);
            return;
        }
        if self.connected {
            let p = self.addons.palette;
            if self.applied != Some(p) {
                p.apply(ctx);
                self.applied = Some(p)
            }
            self.connection_bar(root, p);
            self.chat(root);
            if !self.connected {
                return;
            }
            self.addons.show(ctx);
            self.show_board(ctx, p);
            self.encryption_dialog(ctx, p);
            self.profile_dialog(ctx, p);
            self.lightbox(ctx, p);
            self.show_picker(ctx, p);
            self.composer_dialog(ctx, p);
            self.screen_modal(ctx, p);
            self.picture_dialog(ctx, p);
            self.note_dialog(ctx, p);
            self.clip_dialog(ctx, p);
            self.inbox_dialog(ctx, p);
        } else {
            if self.applied.is_none() {
                theme::Palette::default().apply(ctx);
                self.applied = Some(theme::Palette::default())
            }
            self.signin(root);
            self.terms_dialog(ctx);
        }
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
    eframe::run_native(
        "Haven Native",
        eframe::NativeOptions {
            viewport: eg::ViewportBuilder::default()
                // Glow picks one GL configuration for the main window and every
                // overlay. Ask for alpha before the first surface is created.
                // Windows uses a layered, colour-keyed wheel instead of requiring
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
        Box::new(|cc| {
            theme::fonts(&cc.egui_ctx);
            emoji::preload(&cc.egui_ctx);
            theme::Palette::default().apply(&cc.egui_ctx);
            cc.egui_ctx.global_style_mut(|style| {
                style.spacing.item_spacing = eg::vec2(8., 7.);
                style.spacing.button_padding = eg::vec2(9., 6.);
                style.visuals.selection.bg_fill = C::from_rgb(32, 75, 78);
                style.visuals.extreme_bg_color = MAIN;
            });
            let img = image::load_from_memory(include_bytes!("../assets/harbor.webp"))
                .unwrap()
                .to_rgba8();
            let art = cc.egui_ctx.load_texture(
                "Harbor",
                eg::ColorImage::from_rgba_unmultiplied(
                    [img.width() as _, img.height() as _],
                    img.as_raw(),
                ),
                Default::default(),
            );
            let badge = cc.egui_ctx.load_texture(
                "Haven",
                media::decode(include_bytes!("../assets/icon.png"), 128)
                    .unwrap()
                    .remove(0)
                    .0,
                Default::default(),
            );
            Ok(Box::new(desktop::Desktop::new(art, badge)))
        }),
    )
}

#[cfg(test)]
mod loopback;

mod theme;
mod voice;
