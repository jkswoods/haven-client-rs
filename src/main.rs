#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod call_ui;
mod chat;
mod extensions;
mod files;
mod messages;
mod protocol;
mod sounds;
mod terms;
mod time_ui;
use eframe::egui::{self as eg, Color32 as C, RichText as R};
use protocol::{Command, Event};
use serde_json::{json, Value};
use std::sync::mpsc::{self, Receiver, Sender};
const MINT: C = C::from_rgb(111, 230, 192);
const NAV: C = C::from_rgb(14, 21, 32);
const MAIN: C = C::from_rgb(22, 31, 44);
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
        format!("@ {}", s(&c["dm_target"], "username"))
    } else {
        format!("#  {}", s(c, "name"))
    }
}
#[derive(Default)]
struct App {
    agreement: terms::Agreement,
    files: files::Files,
    nav: chat::State,
    board: sounds::Board,
    addons: extensions::Manager,
    applied: Option<theme::Palette>,
    token: String,
    call: Option<voice::Voice>,
    devices: call_ui::CallSettings,
    identity: Value,
    host: String,
    user: String,
    password: String,
    accepted: bool,
    challenge: String,
    status: String,
    connected: bool,
    tx: Option<Sender<Command>>,
    rx: Option<Receiver<Event>>,
    channels: Vec<Value>,
    active: Value,
    messages: Vec<Value>,
    draft: String,
    search: String,
    art: Option<eg::TextureHandle>,
    people: Vec<Value>,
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
        std::thread::spawn(move || {
            let action = || -> Result<(), String> {
                let v = protocol::login(&host, totp, body)?;
                let token = s(&v, "token").to_string();
                let _ = send.send(Event::Login(v));
                if !token.is_empty() {
                    protocol::session(&host, token, send.clone(), recv)?
                }
                Ok(())
            };
            if let Err(e) = action() {
                let _ = send.send(Event::Failure(e));
            }
        });
    }
    fn emit(&self, event: &'static str, body: Value) {
        if let Some(tx) = &self.tx {
            let _ = tx.send((event, body));
        }
    }
    fn receive(&mut self, e: Event) {
        match e {
            Event::Failure(reason) => {
                self.disconnect();
                self.status = reason
            }
            Event::Login(v) => {
                self.token = s(&v, "token").into();
                self.identity = v["user"].clone();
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
            Event::Packet(v) => self.packet(v[0].as_str().unwrap_or_default(), &v[1]),
        }
    }
    fn disconnect(&mut self) {
        *self = Self {
            host: self.host.clone(),
            user: self.user.clone(),
            art: self.art.take(),
            ..Default::default()
        };
    }
    fn signin(&mut self, ctx: &eg::Context) {
        eg::CentralPanel::default()
            .frame(eg::Frame::new().fill(NAV))
            .show(ctx, |ui| {
                let size = ui.available_size();
                ui.with_layout(eg::Layout::left_to_right(eg::Align::Min), |ui| {
                    let w = (size.x - 460.).max(0.);
                    if w > 50. {
                        let (rect, _) =
                            ui.allocate_exact_size(eg::vec2(w, size.y), eg::Sense::hover());
                        let tex = self.art.as_ref().unwrap();
                        let scale = (w / tex.size_vec2().x).max(size.y / tex.size_vec2().y);
                        let uv = eg::vec2(w, size.y) / tex.size_vec2() / scale;
                        ui.painter().image(
                            tex.id(),
                            rect,
                            eg::Rect::from_center_size(
                                eg::pos2(
                                    (0.84 - uv.x * 0.16).min(1. - uv.x / 2.).max(uv.x / 2.),
                                    0.5,
                                ),
                                uv,
                            ),
                            C::WHITE,
                        );
                    }
                    ui.vertical(|ui| {
                        ui.set_width(420.);
                        ui.add_space(((size.y - 500.) / 2.).max(16.));
                        ui.horizontal(|ui| {
                            ui.add_space(38.);
                            ui.vertical(|ui| {
                                ui.set_width(350.);
                                ui.label(
                                    R::new("H A V E N    /    N A T I V E")
                                        .strong()
                                        .color(MINT)
                                        .size(14.),
                                );
                                ui.add_space(27.);
                                ui.label(
                                    theme::bold(
                                        if self.challenge.is_empty() {
                                            "Welcome back"
                                        } else {
                                            "Verify your login"
                                        },
                                        32.,
                                    )
                                    .color(C::WHITE),
                                );
                                ui.label("Sign in to your Haven server.");
                                ui.add_space(22.);
                                let busy = self.rx.is_some();
                                let previous_host = self.host.clone();
                                let challenge = !self.challenge.is_empty();
                                ui.add_enabled_ui(!busy, |ui| {
                                    if !challenge {
                                        ui.label("Server address");
                                        ui.add(
                                            eg::TextEdit::singleline(&mut self.host)
                                                .desired_width(350.)
                                                .hint_text("https://")
                                                .margin(10),
                                        );
                                        ui.add_space(8.);
                                        ui.label("Username");
                                        ui.add(
                                            eg::TextEdit::singleline(&mut self.user)
                                                .desired_width(350.)
                                                .margin(10),
                                        );
                                        ui.add_space(8.);
                                    }
                                    ui.label(if challenge {
                                        "Authentication code"
                                    } else {
                                        "Password"
                                    });
                                    let field = ui.add(
                                        eg::TextEdit::singleline(&mut self.password)
                                            .password(!challenge)
                                            .desired_width(350.)
                                            .margin(10),
                                    );
                                    ui.add_space(10.);
                                    if !challenge {
                                        ui.checkbox(
                                            &mut self.accepted,
                                            "I’m 18 or older and accept the terms.",
                                        );
                                        self.terms_button(ui);
                                    }
                                    ui.add_space(14.);
                                    if self.host != previous_host {
                                        self.accepted = false;
                                    }
                                    let ready = self.accepted
                                        && !self.password.is_empty()
                                        && !self.user.trim().is_empty()
                                        && !self.host.trim().is_empty();
                                    let click = ui
                                        .vertical_centered(|ui| {
                                            ui.add_enabled(
                                                ready,
                                                eg::Button::new(
                                                    R::new(if challenge {
                                                        "Verify"
                                                    } else {
                                                        "Sign in"
                                                    })
                                                    .color(NAV)
                                                    .strong(),
                                                )
                                                .min_size(eg::vec2(350., 42.))
                                                .fill(MINT),
                                            )
                                            .clicked()
                                        })
                                        .inner;
                                    if ready
                                        && (click
                                            || (field.lost_focus()
                                                && ui.input(|i| i.key_pressed(eg::Key::Enter))))
                                    {
                                        self.login()
                                    }
                                });
                                if (challenge || busy) && ui.link("Cancel").clicked() {
                                    self.disconnect()
                                }
                                ui.add_space(8.);
                                ui.colored_label(MINT, &self.status);
                            });
                        });
                    });
                });
            });
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &eg::Context, _: &mut eframe::Frame) {
        for _ in 0..150 {
            let Some(e) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) else {
                break;
            };
            self.receive(e)
        }
        if self.rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(90))
        }
        if self.connected {
            self.sync_extensions();
            let p = self.addons.palette;
            if self.applied != Some(p) {
                p.apply(ctx);
                self.applied = Some(p)
            }
            self.poll_files(ctx);
            self.call_bar(ctx, p);
            self.chat(ctx);
            if !self.connected {
                return;
            }
            self.addons.show(ctx);
            self.show_board(ctx, p);
        } else {
            if self.applied.is_none() {
                theme::Palette::default().apply(ctx);
                self.applied = Some(theme::Palette::default())
            }
            self.signin(ctx);
            self.terms_dialog(ctx);
        }
    }
}
fn main() -> eframe::Result {
    if std::env::args().nth(1).as_deref() == Some("--plugin-worker") {
        extensions::runtime::worker();
        return Ok(());
    }
    eframe::run_native(
        "Haven Native",
        eframe::NativeOptions {
            viewport: eg::ViewportBuilder::default()
                .with_inner_size([1080., 720.])
                .with_min_inner_size([660., 550.])
                .with_icon(
                    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                        .unwrap(),
                ),
            ..Default::default()
        },
        Box::new(|cc| {
            theme::fonts(&cc.egui_ctx);
            theme::Palette::default().apply(&cc.egui_ctx);
            cc.egui_ctx.style_mut(|style| {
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
            Ok(Box::new(App {
                host: std::fs::read_to_string(configuration().join("server")).unwrap_or_default(),
                art: Some(art),
                ..Default::default()
            }))
        }),
    )
}

#[cfg(test)]
mod loopback;

mod theme;
mod voice;
