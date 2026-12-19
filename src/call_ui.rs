use crate::{
    eg, flag, s,
    theme::{bold, Palette},
    voice::{audio, Devices, Voice},
    App,
};
use std::sync::atomic::Ordering::Relaxed;
#[derive(Default)]
pub struct CallSettings {
    pub devices: Devices,
    pub volume: Option<u32>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub open: bool,
}
impl App {
    pub fn process_voice(&mut self, event: &str, data: &serde_json::Value) {
        if let Some(call) = &mut self.call {
            let affected = s(data, "code") == call.code || s(data, "channelCode") == call.code;
            if (event == "voice-channel-gone" || event == "voice-kicked") && affected {
                self.call = None;
                self.status = "Voice connection ended by the server.".into();
            } else if event == "error-msg" && !call.snapshot().joined {
                self.call = None
            } else {
                call.receive(event, data)
            }
        }
    }
    fn audio_devices(&mut self, ctx: &eg::Context) {
        let prefs = &mut self.devices;
        if !prefs.open {
            return;
        }
        eg::Window::new("Voice settings").collapsible(false).resizable(false).open(&mut prefs.open).default_width(370.).show(ctx,|ui|{
            ui.add_enabled_ui(self.call.is_none(),|ui|{
                for (label,devices,current) in [("Microphone",&prefs.inputs,&mut prefs.devices.mic),("Output",&prefs.outputs,&mut prefs.devices.output)]{
                    ui.label(label);
                    eg::ComboBox::from_id_salt(label).width(330.).selected_text(if current.is_empty(){"System default"}else{current.as_str()}).show_ui(ui,|ui|{
                        ui.selectable_value(current,String::new(),"System default");
                        for item in devices{ui.selectable_value(current,item.clone(),item);}
                    });
                }
                ui.checkbox(&mut prefs.devices.listen_only,"Join with microphone muted");
            });
            if self.call.is_some(){ui.small("Leave voice to switch audio devices.");}
            ui.add_space(8.);
            let gain=prefs.volume.get_or_insert(100);
            if ui.add(eg::Slider::new(gain,0..=150).text("Output volume").suffix("%")).changed(){
                if let Some(call)=&self.call{call.audio.volume.store(*gain,Relaxed);}
            }
            ui.small("Use headphones to avoid echo. Voice calls may connect directly to other participants, depending on the server’s relay settings.");
        });
    }
    pub fn call_bar(&mut self, ctx: &eg::Context, p: Palette) {
        if let Some(call) = &self.call {
            let snap = call.snapshot();
            if !snap.error.is_empty() {
                self.status = snap.error;
                self.call = None;
            }
        }
        self.audio_devices(ctx);
        eg::TopBottomPanel::bottom("voice")
            .frame(
                eg::Frame::new()
                    .fill(p.rail)
                    .inner_margin(eg::Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(call) = &self.call {
                        let snap = call.snapshot();
                        let muted = call.audio.mute.load(Relaxed);
                        let deaf = call.audio.deaf.load(Relaxed);
                        let fault = call.audio.mic_fault.load(Relaxed);
                        let count = snap
                            .links
                            .values()
                            .filter(|s| s.as_str() == "connected")
                            .count();
                        let label = if !snap.joined {
                            "Joining…"
                        } else if snap.relay {
                            "Voice · Relay"
                        } else {
                            "Voice"
                        };
                        ui.label(bold(format!("{label}  /  {}", call.name), 14.).color(p.success));
                        ui.label(format!("{} linked", count)).on_hover_ui(|ui| {
                            for person in &call.roster {
                                let id = person["id"].as_i64().unwrap_or_default();
                                let speaking = snap
                                    .last_sound
                                    .get(&id)
                                    .is_some_and(|t| t.elapsed().as_millis() < 400);
                                let state = if flag(person, "isDeafened") {
                                    "deafened"
                                } else if flag(person, "isMuted") {
                                    "muted"
                                } else if speaking {
                                    "speaking"
                                } else {
                                    snap.links.get(&id).map_or("you", String::as_str)
                                };
                                ui.colored_label(
                                    if speaking { p.success } else { p.text },
                                    format!("{} · {}", s(person, "username"), state),
                                );
                            }
                        });
                        ui.add(
                            eg::ProgressBar::new(call.audio.level.load(Relaxed) as f32 / 100.)
                                .desired_width(55.)
                                .desired_height(6.)
                                .fill(p.success),
                        );
                        if ui
                            .add_enabled(
                                !fault && !deaf,
                                eg::Button::new(if muted || deaf || fault {
                                    "Unmute"
                                } else {
                                    "Mute"
                                }),
                            )
                            .clicked()
                        {
                            call.mute(!muted);
                        }
                        if ui
                            .button(if deaf { "Undeafen" } else { "Deafen" })
                            .clicked()
                        {
                            call.deafen(!deaf);
                        }
                        let seconds = call.start.elapsed().as_secs();
                        ui.colored_label(p.muted, format!("{}:{:02}", seconds / 60, seconds % 60));
                        if fault {
                            ui.colored_label(p.danger, "Mic unavailable · listening only");
                        }
                        if !snap.warning.is_empty() {
                            ui.colored_label(p.danger, snap.warning);
                        }
                        if ui
                            .button(bold("Leave voice", 13.).color(p.danger))
                            .clicked()
                        {
                            self.call = None;
                        }
                    } else {
                        let available = self.active["code"].is_string()
                            && self.active["voice_enabled"] != 0
                            && self.active["voice_enabled"] != false;
                        if ui
                            .add_enabled(
                                available,
                                eg::Button::new(bold("Join voice", 14.).color(p.on_accent))
                                    .fill(p.accent),
                            )
                            .on_hover_text("Connect to voice in this channel")
                            .clicked()
                        {
                            if let Some(tx) = self.tx.clone() {
                                self.status.clear();
                                self.call = Some(Voice::start(
                                    self.host.clone(),
                                    self.token.clone(),
                                    &self.active,
                                    tx,
                                    self.devices.devices.clone(),
                                    self.devices.volume.unwrap_or(100),
                                ));
                            }
                        }
                        ui.colored_label(
                            p.muted,
                            if available {
                                s(&self.active, "name")
                            } else {
                                "Voice unavailable for this channel"
                            },
                        );
                    }
                    if self.addons.wheel()
                        && ui
                            .button("Soundboard")
                            .on_hover_text("Alt + Shift + S")
                            .clicked()
                    {
                        self.board.open = true;
                    }
                    if ui.button("Voice settings").clicked() {
                        self.devices.open = true;
                        self.devices.inputs = audio::names(true);
                        self.devices.outputs = audio::names(false);
                    }
                });
            });
    }
}
