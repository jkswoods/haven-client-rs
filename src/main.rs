#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod call_ui;
mod protocol;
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
    fn select(&mut self, c: Value) {
        self.active = c;
        self.messages.clear();
        self.people.clear();
        self.draft.clear();
        self.filter.clear();
        let code = &self.active["code"];
        self.emit("enter-channel", json!({"code":code}));
        self.emit("get-messages", json!({"code":code,"limit":80}));
        self.emit("request-online-users", json!({"code":code}));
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
            Event::Packet(v) => {
                let data = &v[1];
                self.process_voice(v[0].as_str().unwrap_or_default(), data);
                match v[0].as_str().unwrap_or_default() {
                    "channels-list" => {
                        self.connected = true;
                        self.status.clear();
                        self.channels = data.as_array().cloned().unwrap_or_default();
                        if let Some(ch) = self
                            .channels
                            .iter()
                            .find(|c| c["code"] == self.active["code"])
                            .or_else(|| self.channels.iter().find(|c| !flag(c, "is_dm")))
                            .or(self.channels.first())
                            .cloned()
                        {
                            if self.active["code"] != ch["code"] {
                                self.select(ch)
                            } else {
                                self.active = ch
                            }
                        }
                    }
                    "error-msg" => {
                        self.status = data.as_str().unwrap_or("Server request failed.").into()
                    }
                    "message-history" if data["channelCode"] == self.active["code"] => {
                        self.messages = data["messages"].as_array().cloned().unwrap_or_default()
                    }
                    "new-message" if data["channelCode"] == self.active["code"] => {
                        if !self
                            .messages
                            .iter()
                            .any(|m| m["id"] == data["message"]["id"])
                        {
                            self.messages.push(data["message"].clone());
                        }
                    }
                    "message-deleted" => self.messages.retain(|m| m["id"] != data["messageId"]),
                    "message-edited" => {
                        if let Some(m) = self
                            .messages
                            .iter_mut()
                            .find(|m| m["id"] == data["messageId"])
                        {
                            m["content"] = data["content"].clone();
                        }
                    }
                    "online-users" if data["channelCode"] == self.active["code"] => {
                        self.people = data["users"].as_array().cloned().unwrap_or_default()
                    }
                    _ => {}
                }
            }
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
                ui.horizontal(|ui| {
                    let size = ui.available_size();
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
                            eg::Rect::from_center_size(eg::pos2(0.5, 0.5), uv),
                            C::WHITE,
                        );
                    }
                    ui.vertical(|ui| {
                        ui.set_width(420.);
                        ui.add_space(((size.y - 475.) / 2.).max(16.));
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
                                ui.label(R::new("Welcome back").strong().color(C::WHITE).size(32.));
                                ui.label("Sign in to your Haven server.");
                                ui.add_space(22.);
                                let busy = self.rx.is_some();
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
                                            "I’m 18 or older and accept Haven’s terms.",
                                        );
                                    }
                                    ui.add_space(14.);
                                    let ready = self.accepted
                                        && !self.password.is_empty()
                                        && !self.user.trim().is_empty();
                                    let click = ui
                                        .add_enabled(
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
                                        .clicked();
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
    fn chat(&mut self, ctx: &eg::Context) {
        eg::SidePanel::left("channels")
            .default_width(240.)
            .frame(eg::Frame::new().fill(NAV).inner_margin(16))
            .show(ctx, |ui| {
                ui.label(R::new("Haven").size(25.).strong().color(MINT));
                ui.label(self.host.trim_start_matches("https://"));
                ui.add_space(18.);
                ui.add(
                    eg::TextEdit::singleline(&mut self.search)
                        .hint_text("Find a channel")
                        .margin(8),
                );
                ui.add_space(15.);
                ui.horizontal(|ui| {
                    ui.label(R::new("CHANNELS").small().strong());
                    if ui.small_button("Refresh").clicked() {
                        self.emit("get-channels", json!({}));
                    }
                });
                let mut pick = None;
                eg::ScrollArea::vertical()
                    .max_height((ui.available_height() - 70.).max(50.))
                    .show(ui, |ui| {
                        for c in &self.channels {
                            let name = title(c);
                            if name.to_lowercase().contains(&self.search.to_lowercase())
                                && ui
                                    .selectable_label(
                                        c["code"] == self.active["code"],
                                        R::new(name).size(16.),
                                    )
                                    .clicked()
                            {
                                pick = Some(c.clone())
                            }
                        }
                    });
                if let Some(c) = pick {
                    self.select(c)
                }
                ui.with_layout(eg::Layout::bottom_up(eg::Align::LEFT), |ui| {
                    if ui.button("Sign out").clicked() {
                        self.disconnect()
                    }
                    ui.strong(&self.user);
                    ui.separator();
                });
            });
        if !self.connected {
            return;
        }
        eg::TopBottomPanel::top("head")
            .frame(eg::Frame::new().fill(MAIN).inner_margin(16))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        R::new(title(&self.active))
                            .size(21.)
                            .strong()
                            .color(C::WHITE),
                    );
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        ui.add(
                            eg::TextEdit::singleline(&mut self.filter)
                                .hint_text("Search messages")
                                .margin(6),
                        );
                        ui.label(format!("{} online", self.people.len()))
                            .on_hover_text(
                                self.people
                                    .iter()
                                    .map(|p| s(p, "username"))
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                            );
                    });
                });
                if !s(&self.active, "topic").is_empty() {
                    ui.label(s(&self.active, "topic"));
                }
            });
        eg::TopBottomPanel::bottom("composer")
            .frame(eg::Frame::new().fill(MAIN).inner_margin(18))
            .show(ctx, |ui| {
                if !self.status.is_empty() {
                    ui.colored_label(MINT, &self.status);
                }
                if flag(&self.active, "is_dm")
                    || flag(&self.active, "encrypted")
                    || flag(&self.active, "e2e_enabled")
                    || flag(&self.active, "read_only")
                    || self.active.is_null()
                {
                    ui.label("Read only in this preview");
                    return;
                }
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        eg::TextEdit::singleline(&mut self.draft)
                            .desired_width((ui.available_width() - 110.).max(50.))
                            .hint_text(format!("Message {}", title(&self.active)))
                            .margin(12),
                    );
                    if ui
                        .add(
                            eg::Button::new(R::new("Send").color(NAV).strong())
                                .fill(MINT)
                                .min_size(eg::vec2(75., 40.)),
                        )
                        .clicked()
                        || (edit.lost_focus() && ui.input(|i| i.key_pressed(eg::Key::Enter)))
                    {
                        if !self.draft.trim().is_empty() {
                            self.emit(
                                "send-message",
                                json!({"code":self.active["code"],"content":self.draft.trim()}),
                            );
                            self.draft.clear();
                            self.status.clear();
                        }
                        edit.request_focus();
                    }
                });
            });
        eg::CentralPanel::default()
            .frame(eg::Frame::new().fill(MAIN).inner_margin(20))
            .show(ctx, |ui| {
                eg::ScrollArea::vertical()
                    .id_salt(s(&self.active, "code"))
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if self.messages.is_empty() {
                            ui.label("No messages to show.");
                        }
                        for m in &self.messages {
                            let body = s(m, "content");
                            if !body.to_lowercase().contains(&self.filter.to_lowercase()) {
                                continue;
                            }
                            ui.horizontal(|ui| {
                                let name = s(m, "username");
                                let (rect, _) =
                                    ui.allocate_exact_size(eg::vec2(38., 38.), eg::Sense::hover());
                                ui.painter().circle_filled(
                                    rect.center(),
                                    18.,
                                    C::from_rgb(36, 71, 77),
                                );
                                ui.painter().text(
                                    rect.center(),
                                    eg::Align2::CENTER_CENTER,
                                    name.chars()
                                        .next()
                                        .unwrap_or('?')
                                        .to_uppercase()
                                        .to_string(),
                                    eg::FontId::proportional(18.),
                                    MINT,
                                );
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(R::new(name).strong().color(MINT));
                                        ui.small(s(m, "created_at"));
                                    });
                                    ui.add(
                                        eg::Label::new(
                                            R::new(if body.is_empty() {
                                                "[Attachment]"
                                            } else {
                                                body
                                            })
                                            .color(C::from_rgb(222, 230, 241))
                                            .size(16.),
                                        )
                                        .wrap()
                                        .selectable(true),
                                    );
                                });
                            });
                            ui.add_space(15.);
                        }
                    });
            });
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &eg::Context, _: &mut eframe::Frame) {
        while let Some(e) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) {
            self.receive(e)
        }
        if self.rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(90))
        }
        if self.connected {
            self.call_bar(ctx, theme::Palette::default());
            self.chat(ctx)
        } else {
            self.signin(ctx)
        }
    }
}
fn main() -> eframe::Result {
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
