mod effects;
mod health;
#[cfg(feature = "preview-examples")]
pub(crate) use health::example as example_health;
pub(crate) mod listen;
mod more;
mod push_mute;
mod soundcheck;
use crate::{
    configuration, eg, flag, icons as i, s,
    theme::{bold, Palette},
    voice::{audio, effects::Preset, process::Suppression, test_audio, Devices, Level, Voice},
    widgets as w, App, R,
};
pub(crate) use more::{CallAction, CallMenu};
use serde::{Deserialize, Serialize};
#[cfg(feature = "preview-examples")]
pub(crate) use soundcheck::example_capture as example_soundcheck;
use std::{
    fs,
    sync::{atomic::Ordering::Relaxed, mpsc},
    time::Duration,
};

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(default)]
struct Saved {
    devices: Devices,
    #[serde(skip_serializing_if = "soundcheck::Profiles::empty")]
    profiles: soundcheck::Profiles,
    volume: u32,
    key: String,
    global_key: Option<u8>,
}
impl Default for Saved {
    fn default() -> Self {
        Self {
            devices: Devices::default(),
            profiles: Default::default(),
            volume: 100,
            key: "F8".into(),
            global_key: None,
        }
    }
}
impl Saved {
    fn load() -> Self {
        let mut value: Self = fs::read(configuration().join("voice.json"))
            .ok()
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default();
        value.volume = value.volume.min(200);
        value.devices.input.clamp();
        value.devices.mute_key = value
            .devices
            .mute_key
            .filter(|k| crate::voice::push_mute::valid(k));
        let mix = &mut value.devices.playback;
        mix.reduction_percent = mix.reduction_percent.clamp(10, 90);
        value.global_key = value.global_key.filter(|v| (1..=11).contains(v));
        if eg::Key::from_name(&value.key).is_none() {
            value.key = "F8".into()
        }
        value
    }
}
pub struct CallSettings {
    pub devices: Devices,
    profiles: soundcheck::Profiles,
    soundcheck: Option<soundcheck::Panel>,
    volume: u32,
    key: String,
    pub global_key: Option<u8>,
    pub talk_note: String,
    inputs: Vec<String>,
    outputs: Vec<String>,
    discovery: Option<mpsc::Receiver<(Vec<String>, Vec<String>)>>,
    pub open: bool,
    test: Option<test_audio::Test>,
    take: Option<test_audio::Take>,
    note: String,
    binding: bool,
    record_mute: bool,
    tab: u8,
    dirty: bool,
    meter: f32,
    health: health::Panel,
}
impl Default for CallSettings {
    fn default() -> Self {
        let mut v = Saved::load();
        v.profiles.restore(&mut v.devices);
        Self {
            devices: v.devices,
            profiles: v.profiles,
            soundcheck: None,
            volume: v.volume,
            key: v.key,
            global_key: v.global_key,
            talk_note: String::new(),
            inputs: vec![],
            outputs: vec![],
            discovery: None,
            open: false,
            test: None,
            take: None,
            note: String::new(),
            binding: false,
            record_mute: false,
            tab: 0,
            dirty: false,
            meter: -90.,
            health: Default::default(),
        }
    }
}
impl CallSettings {
    #[cfg(feature = "preview-examples")]
    pub(crate) fn example_voice(&mut self, effects: bool, scouser: bool) {
        // Never enumerate devices or include saved microphone preferences
        // when generating public documentation.
        self.devices = Devices::default();
        self.devices.warn_muted = true;
        self.devices.input.effect.preset = if scouser {
            Preset::NeuralScouser
        } else {
            Preset::Iris
        };
        self.tab = if effects { 2 } else { 1 };
    }

    fn reset_tab(&mut self) {
        let v = Saved::default();
        match self.tab {
            0 => {
                self.devices.mic.clear();
                self.devices.output.clear();
                self.devices.join_muted = v.devices.join_muted;
                self.devices.input.gain = v.devices.input.gain;
                self.volume = v.volume;
            }
            1 => {
                // Reset the filters without opening a push-to-talk mic.
                let previous = self.devices.input;
                self.devices.input = v.devices.input;
                self.devices.warn_muted = false;
                self.devices.mute_key = None;
                self.devices.input.push = previous.push;
                self.devices.input.gain = previous.gain;
                self.devices.input.effect = previous.effect;
            }
            2 => {
                if !self.test.as_ref().is_some_and(|t| t.monitoring) {
                    self.test = None;
                }
                self.devices.input.effect = Default::default();
            }
            3 => self.devices.playback = v.devices.playback,
            _ => {}
        }
        self.binding = false;
        self.record_mute = false;
    }
    pub fn global_talk(&self) -> bool {
        self.devices.input.push && self.global_key.is_some()
    }
    pub(super) fn effect_menu(
        &mut self,
        mic: &eg::Response,
        p: Palette,
        call: Option<&Voice>,
    ) -> bool {
        let mut more = false;
        eg::Popup::context_menu(mic)
            .close_behavior(eg::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width((ui.ctx().content_rect().width() - 32.).clamp(200., 376.));
                ui.horizontal(|ui| {
                    ui.label(w::glyph(i::WAND_SPARKLES, 16., p.accent));
                    ui.label(bold("Voice changer", 14.));
                });
                let hint = match call {
                    Some(c) if c.audio.silent() => "Your mic stays muted",
                    Some(_) => "Applies to your microphone",
                    None => "For your next call or recording",
                };
                ui.label(R::new(hint).size(12.).color(p.muted));
                ui.separator();
                let variant_open = self.devices.input.effect.preset.scouser();
                if effects::picker(ui, p, &mut self.devices.input.effect.preset) {
                    if let Some(call) = call {
                        call.apply(&self.devices, self.volume, false);
                    }
                    if variant_open || !self.devices.input.effect.preset.scouser() {
                        ui.close();
                    }
                }
                ui.separator();
                if w::hand(ui.button("Adjust and test…")).clicked() {
                    more = true;
                    ui.close();
                }
            });
        more
    }
    fn talk_options(&mut self, ui: &mut eg::Ui, p: Palette) {
        let mut global = self.global_key.is_some();
        if w::dialog::switch(ui, p, &mut global, "Use push to talk in other apps").changed() {
            self.binding = false;
            self.global_key = global.then_some(8);
        }
        if let Some(number) = &mut self.global_key {
            ui.horizontal(|ui| {
                ui.label("Hold to talk");
                eg::ComboBox::from_id_salt("global-talk")
                    .selected_text(format!("F{number}"))
                    .show_ui(ui, |ui| {
                        for n in 1..=11 {
                            w::hand(ui.selectable_value(number, n, format!("F{n}")));
                        }
                    });
            });
            ui.label(R::new("Release to stop talking. After 60 seconds, release and press again. Only calls on the active server use this shortcut.").size(13.).color(p.muted));
            if !self.talk_note.is_empty() {
                ui.colored_label(p.danger, &self.talk_note);
            }
        } else if self.binding {
            ui.colored_label(p.accent, "Press a key to bind it. Escape cancels.");
            if let Some(key) = ui.input(|s| {
                s.events.iter().find_map(|v| match v {
                    eg::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        ..
                    } => Some(*key),
                    _ => None,
                })
            }) {
                if key != eg::Key::Escape {
                    self.key = key.name().into();
                }
                self.binding = false;
            }
        } else {
            if w::labeled(
                ui,
                p,
                i::KEYBOARD,
                &format!("Hold {} to talk  ·  Change key", self.key),
                false,
                ui.available_width(),
                39.,
            )
            .clicked()
            {
                self.binding = true
            }
            ui.label(R::new("Hold the key while Haven has focus. Opening a dialog or leaving the app stops transmission.").size(13.).color(p.muted));
        }
    }
    fn value(&self) -> Saved {
        Saved {
            devices: self.devices.clone(),
            profiles: self.profiles.clone(),
            volume: self.volume,
            key: self.key.clone(),
            global_key: self.global_key,
        }
    }
    fn poll_devices(&mut self) {
        let Some(rx) = &self.discovery else { return };
        match rx.try_recv() {
            Ok(lists) => (self.inputs, self.outputs) = lists,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.note = "Couldn’t refresh the device list.".into();
            }
        }
        self.discovery = None;
    }
    fn refresh(&mut self, wake: crate::connection::Wake) {
        // A disappearing headset can block enumeration. Keep the last
        // list usable, and never change a selection when the scan returns.
        self.poll_devices();
        if self.discovery.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.discovery = Some(rx);
        let _ = std::thread::Builder::new()
            .name("Haven device list".into())
            .spawn(move || {
                let list = |input| {
                    let mut names = audio::names(input);
                    names.sort();
                    names.dedup();
                    names
                };
                let _ = tx.send((list(true), list(false)));
                wake.request();
            });
    }
    pub fn save(&mut self) {
        self.dirty = false;
        self.profiles.update(self.devices.input);
        if fs::create_dir_all(configuration())
            .and_then(|_| {
                let file = configuration().join("voice.json");
                let temp = file.with_extension(format!("{}.tmp", std::process::id()));
                fs::write(&temp, serde_json::to_vec(&self.value())?)?;
                fs::rename(temp, file)
            })
            .is_err()
        {
            self.note = "Couldn’t save audio settings on this device.".into()
        }
    }
    fn clear_test(&mut self) {
        self.soundcheck = None;
        self.test = None;
        self.take = None;
    }
    fn audition(&mut self, call: Option<&Voice>, original: bool) {
        let mut devices = self.devices.clone();
        if original {
            devices.input.effect = Default::default();
        }
        self.note.clear();
        self.test = Some(test_audio::Test::audition(
            self.take.clone(),
            devices,
            self.volume,
            call,
        ));
    }
    pub fn close(&mut self) {
        self.open = false;
        self.record_mute = false;
        self.health = Default::default();
        self.clear_test();
        self.binding = false;
        if self.dirty {
            self.save()
        }
    }
    fn meter(&mut self, ui: &mut eg::Ui, p: Palette, call: Option<&Voice>) {
        let source = call.map(|v| v.audio.as_ref()).or_else(|| {
            self.test
                .as_ref()
                .filter(|t| t.microphone)
                .map(|t| t.controls.as_ref())
        });
        let level = source.map_or(-90, |c| c.db.load(Relaxed)) as f32;
        let gate = source.is_some_and(|c| c.gate_open.load(Relaxed));
        let config = self.devices.input;
        let mark = if config.automatic {
            source.map_or(-55, |c| c.threshold.load(Relaxed))
        } else {
            config.threshold
        };
        self.meter = level.max(self.meter - 3.).clamp(-90., 0.);
        let (rect, _) =
            ui.allocate_exact_size(eg::vec2(ui.available_width(), 13.), eg::Sense::hover());
        let count = 48;
        let step = rect.width() / count as f32;
        for n in 0..count {
            let fraction = (n + 1) as f32 / count as f32;
            let db = fraction * 80. - 80.;
            let color = if db > self.meter {
                p.input
            } else if db > -4. {
                p.danger
            } else if !gate {
                p.muted
            } else {
                p.success
            };
            let bar = eg::Rect::from_min_size(
                rect.min + eg::vec2(step * n as f32, 1.),
                eg::vec2(step - 2., 11.),
            );
            ui.painter().rect_filled(bar, 2, color);
        }
        if !config.push {
            ui.painter().vline(
                rect.left() + (mark + 80) as f32 / 80. * rect.width(),
                rect.expand(2.).y_range(),
                eg::Stroke::new(2_f32, p.text),
            );
        }
        ui.horizontal(|ui| {
            let db = if self.meter > -80. {
                format!("{:.0} dB", self.meter)
            } else {
                "Silent".to_owned()
            };
            ui.label(
                R::new(if source.is_none() {
                    "Test your mic or join a call to see its level".into()
                } else {
                    db
                })
                .size(12.)
                .color(p.muted),
            );
            if ui.available_width() < 102. {
                return;
            }
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                ui.label(
                    R::new(if config.push {
                        if gate {
                            "Talking"
                        } else {
                            "Push to talk"
                        }
                    } else if gate {
                        "Voice detected"
                    } else {
                        "Voice activity"
                    })
                    .size(12.)
                    .color(if gate { p.success } else { p.muted }),
                );
            });
        });
    }
    fn devices_tab(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        call: Option<&Voice>,
        another_call: bool,
    ) {
        w::dialog::group(ui, p, |ui| {
            title(ui, p, i::MIC, "Microphone");
            select(
                ui,
                "input-device",
                &self.inputs,
                &mut self.devices.mic,
                p,
                self.discovery.is_some(),
            );
            volume(ui, p, "Input volume", &mut self.devices.input.gain, 250);
            ui.add_space(3.);
            self.meter(ui, p, call);
            if let Some(test) = &self.test {
                let caption = if test.recording() {
                    "Recording locally…"
                } else {
                    "Playing locally…"
                };
                ui.horizontal(|ui| {
                    ui.label(bold(caption, 13.).color(p.accent));
                    if w::labeled(ui, p, i::SQUARE_STOP, "Stop", false, 96., 31.).clicked() {
                        self.test = None;
                    }
                });
                ui.ctx().request_repaint_after(Duration::from_millis(45));
            } else if !another_call {
                self.mic_tests(ui, p, call);
            }
            w::dialog::switch(
                ui,
                p,
                &mut self.devices.join_muted,
                "Join voice with my microphone muted",
            );
        });
        ui.add_space(4.);
        w::dialog::group(ui, p, |ui| {
            title(ui, p, i::HEADPHONES, "Speakers or headphones");
            select(
                ui,
                "output-device",
                &self.outputs,
                &mut self.devices.output,
                p,
                self.discovery.is_some(),
            );
            volume(ui, p, "Output volume", &mut self.volume, 200);
            if self.test.is_none()
                && w::labeled(
                    ui,
                    p,
                    i::PLAY,
                    "Play test sound",
                    false,
                    ui.available_width(),
                    35.,
                )
                .clicked()
            {
                self.note.clear();
                if let Some(c) = call {
                    if c.audio.output_fault.load(Relaxed) {
                        self.note = "Reconnect your output or choose another device.".into()
                    } else if c.audio.deaf.load(Relaxed) {
                        self.note = "Undeafen to test the output.".into()
                    } else {
                        c.audio.mixer.lock().unwrap().preview = test_audio::chime().into();
                    }
                } else {
                    self.test = Some(test_audio::Test::start(
                        false,
                        self.devices.clone(),
                        self.volume,
                        call,
                    ))
                }
            }
        });
        ui.add_space(3.);
        ui.label(
            R::new("Use headphones to avoid echo. Your server may allow direct peer connections.")
                .size(12.)
                .color(p.muted),
        );
    }
    fn mix_tab(&mut self, ui: &mut eg::Ui, p: Palette, call: Option<&Voice>) {
        let prefs = &mut self.devices.playback;
        let help = |ui: &mut eg::Ui, text: &str| {
            ui.label(R::new(text).color(p.secondary).size(13.));
        };
        w::dialog::group(ui, p, |ui| {
            title(ui, p, i::SLIDERS_HORIZONTAL, "Speech and soundboard");
            w::dialog::switch(
                ui,
                p,
                &mut prefs.duck_soundboard,
                "Lower soundboard volume during speech",
            );
            help(
                ui,
                concat!(
                    "When you or someone you can hear speaks, ",
                    "clips you play fade to 25% volume for everyone in the call."
                ),
            );
            ui.add_space(4.);
            w::dialog::switch(
                ui,
                p,
                &mut prefs.auto_balance,
                "Automatically balance voices",
            );
            help(
                ui,
                concat!(
                    "Soften loud voices and lift quiet ones for you. ",
                    "Individual volume settings still apply."
                ),
            );
        });
        ui.add_space(3.);
        w::dialog::group(ui, p, |ui| {
            title(ui, p, i::VOLUME_2, "Games and other apps");
            w::dialog::switch(
                ui,
                p,
                &mut prefs.lower_apps,
                "Lower other apps when people speak",
            );
            if prefs.lower_apps {
                #[cfg(not(target_os = "macos"))]
                ui.horizontal_wrapped(|ui| {
                    ui.label("Reduce by");
                    ui.add(eg::Slider::new(&mut prefs.reduction_percent, 10..=90).suffix("%"));
                });
                #[cfg(target_os = "macos")]
                ui.horizontal_wrapped(|ui| {
                    ui.label("Reduction");
                    for (amount, name) in [(20, "Light"), (50, "Medium"), (80, "Strong")] {
                        w::hand(ui.selectable_value(&mut prefs.reduction_percent, amount, name));
                    }
                });
                if call.is_some_and(|c| c.audio.attenuation_unavailable.load(Relaxed)) {
                    let reason = if cfg!(target_os = "linux") {
                        "Unavailable. Check PulseAudio or PipeWire and install pulseaudio-utils for pactl."
                    } else if cfg!(target_os = "macos") {
                        "Voice ducking is unavailable on this output. Try the default output on macOS 14 or later."
                    } else {
                        "Some app volumes are unavailable. Check your audio devices and Windows volume mixer."
                    };
                    ui.label(R::new(reason).color(p.danger).size(13.));
                } else if cfg!(target_os = "macos") {
                    help(ui, "Uses macOS 14 or later to detect speech in call audio and restore the volume in pauses.");
                } else {
                    help(ui, "Only while you can hear someone else in the call. Adjusting an app’s volume overrides the reduction.");
                }
            }
        });
        ui.add_space(3.);
        w::dialog::group(ui, p, |ui| {
            title(ui, p, i::HEADSET, "If an audio device disconnects");
            help(
                ui,
                concat!(
                    "Haven alerts you and mutes your mic. ",
                    "It stays muted after reconnecting until you unmute."
                ),
            );
            w::dialog::switch(
                ui,
                p,
                &mut prefs.deafen_on_disconnect,
                "Also deafen on disconnect",
            );
            help(ui, "Keep call audio silent until you choose Undeafen.");
        });
    }
    fn effects_tab(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        call: Option<&Voice>,
        another_call: bool,
    ) {
        let in_call = call.is_some_and(Voice::joined);
        let sending = call.is_some_and(|c| c.joined() && !c.audio.silent());
        let before = self.devices.input.effect;
        let options = &mut self.devices.input.effect;
        w::dim(p).inner_margin(11).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(w::glyph(i::WAND_SPARKLES, 18., p.accent));
                ui.label(bold("Voice changer", 16.));
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    ui.label(
                        R::new(if sending {
                            "Live in call"
                        } else if in_call && call.is_some_and(|c| c.audio.mute.load(Relaxed)) {
                            "Mic muted"
                        } else {
                            "On this device"
                        })
                        .color(if sending { p.success } else { p.muted })
                        .size(12.),
                    );
                });
            });
            if self.test.as_ref().is_some_and(test_audio::Test::recording) {
                ui.disable();
            }
            effects::picker(ui, p, &mut options.preset);
            effects::adjust(ui, p, options);
        });
        if *options != before {
            if !self.test.as_ref().is_some_and(|t| t.monitoring) {
                self.test = None;
            }
            self.note.clear();
        }
        ui.add_space(3.);
        if another_call {
            self.clear_test();
            ui.colored_label(
                p.secondary,
                "Return to your active server to test your microphone.",
            );
            return;
        }
        if call.is_some_and(|c| c.audio.deaf.load(Relaxed)) {
            self.test = None;
            ui.colored_label(p.secondary, "Undeafen to hear your private test.");
            return;
        }
        let monitoring = self.test.as_ref().is_some_and(|test| test.monitoring);
        if let Some(test) = &self.test {
            let duration = test.started.elapsed().as_secs_f32();
            let recording = test.recording();
            let preset = test.controls.input.lock().unwrap().effect.preset;
            ui.horizontal(|ui| {
                let text = if monitoring {
                    if duration < 2. {
                        format!("Speak now  ·  Playback in {:.1} s", 2. - duration)
                    } else {
                        "Listening privately  ·  2 s delay".into()
                    }
                } else if recording {
                    format!("Recording privately   {:.1} s", (4. - duration).max(0.))
                } else {
                    let name = if preset == Preset::Off {
                        "Original"
                    } else {
                        preset.label()
                    };
                    format!("Playing privately  ·  {name}")
                };
                ui.label(bold(text, 14.).color(p.accent));
                ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    if w::labeled(ui, p, i::SQUARE_STOP, "Stop", false, 90., 30.).clicked() {
                        self.test = None;
                    }
                });
            });
            if recording || monitoring {
                self.meter(ui, p, None);
            }
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        } else if self.take.is_some() {
            let preset = self.devices.input.effect.preset;
            let mut play = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                let name = match preset {
                    Preset::Off => "Original",
                    Preset::NeuralScouser => "Scouser",
                    _ => preset.label(),
                };
                if w::labeled(ui, p, i::PLAY, &format!("Play {name}"), true, 152., 33.).clicked() {
                    play = Some(false);
                }
                if preset != Preset::Off
                    && w::labeled(ui, p, i::HEADPHONES, "Original", false, 103., 33.)
                        .on_hover_text("Listen without the effect")
                        .clicked()
                {
                    play = Some(true);
                }
                if w::labeled(ui, p, i::MIC, "New take", false, 109., 33.).clicked() {
                    self.take = None;
                    play = Some(false);
                }
                if w::tool(ui, p, i::TRASH_2, "Discard private recording", false).clicked() {
                    self.take = None;
                }
            });
            if let Some(original) = play {
                self.audition(call, original);
            }
        } else {
            ui.add_enabled_ui(call.is_none() || in_call, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let width = ((ui.available_width() - ui.spacing().item_spacing.x) * 0.5).max(155.);
                    if w::labeled(ui, p, i::HEADPHONES, "Hear myself · 2 s", true, width, 34.)
                        .on_hover_text("Hear your mic two seconds later as you change effects. Use headphones.")
                        .clicked()
                    {
                        self.note.clear();
                        self.test = Some(test_audio::Test::monitor(self.devices.clone(), self.volume, call));
                    }
                    if w::labeled(ui, p, i::MIC, "Record 4 s", false, width, 34.)
                        .on_hover_text("Compare different effects on the same private recording.")
                        .clicked()
                    {
                        self.audition(call, false);
                    }
                });
            });
        }
        let text = if monitoring {
            "Change effects as you talk. Use headphones to avoid feedback."
        } else if self.take.is_some() {
            if in_call {
                "Compare effects privately. Your mic stays muted."
            } else if self.devices.input.effect.preset == Preset::NeuralScouser {
                "Switch pronunciation on or off and replay this take to compare."
            } else {
                "Compare effects on this take. Leaving this tab clears it."
            }
        } else if in_call {
            "Both tests mute your call mic. It stays muted until you unmute."
        } else if self.devices.input.effect.preset == Preset::NeuralScouser {
            "Try “Turn back at the first bus stop.” Use headphones for the live test."
        } else {
            "Listen as you change effects or record a take to compare. Use headphones."
        };
        ui.label(R::new(text).size(12.).color(p.secondary));
    }
    fn mode_tab(&mut self, ui: &mut eg::Ui, p: Palette, call: Option<&Voice>) {
        w::dialog::group(ui, p, |ui| {
            title(ui, p, i::RADIO, "Input mode");
            ui.horizontal_wrapped(|ui| {
                w::hand(ui.selectable_value(&mut self.devices.input.push, false, "Voice activity"));
                w::hand(ui.selectable_value(&mut self.devices.input.push, true, "Push to talk"));
            });
            if self.devices.input.push {
                ui.add_space(6.);
                self.record_mute = false;
                self.talk_options(ui, p);
            } else {
                ui.add_space(4.);
                self.meter(ui, p, call);
                self.mute_options(ui, p, call);
                w::dialog::switch(
                    ui,
                    p,
                    &mut self.devices.input.automatic,
                    "Adjust sensitivity to background sound",
                );
                if !self.devices.input.automatic {
                    ui.label(R::new("Voice threshold").size(13.).color(p.secondary));
                    ui.spacing_mut().slider_width = (ui.available_width() - 110.).max(110.);
                    ui.add(
                        eg::Slider::new(&mut self.devices.input.threshold, -80..=-12).suffix(" dB"),
                    );
                    ui.label(
                        R::new("Lower the threshold to pick up quieter speech.")
                            .size(12.)
                            .color(p.muted),
                    );
                }
                ui.label(
                    R::new("Keep transmitting after speech")
                        .size(13.)
                        .color(p.secondary),
                );
                ui.spacing_mut().slider_width = (ui.available_width() - 110.).max(110.);
                ui.add(
                    eg::Slider::new(&mut self.devices.input.hold_ms, 0..=800)
                        .step_by(20.)
                        .suffix(" ms"),
                );
                ui.add_space(6.);
                w::dialog::switch(
                    ui,
                    p,
                    &mut self.devices.warn_muted,
                    "Warn me when I speak while muted",
                );
                ui.label(R::new("Keeps the mic on locally while muted. Haven checks for speech without saving or sending it. Deafening stops the check.").size(12.).color(p.muted));
            }
        });
        ui.add_space(5.);
        w::dialog::group(ui, p, |ui| {
            title(ui, p, i::SLIDERS_HORIZONTAL, "Noise suppression");
            ui.horizontal_wrapped(|ui| {
                for (mode, label) in [
                    (Suppression::Off, "Off"),
                    (Suppression::Balanced, "Balanced"),
                    (Suppression::Strong, "Strong"),
                ] {
                    w::hand(ui.selectable_value(&mut self.devices.input.suppression, mode, label));
                }
                let source = call.map(|c| &c.audio).or_else(|| {
                    self.test
                        .as_ref()
                        .filter(|t| t.microphone)
                        .map(|t| &t.controls)
                });
                if let Some(c) =
                    source.filter(|_| self.devices.input.suppression != Suppression::Off)
                {
                    let reduction = c.reduction.load(Relaxed);
                    if !c.silent() && (!self.devices.input.push || c.held() || self.test.is_some())
                    {
                        ui.label(
                            R::new(format!("{} dB", -reduction))
                                .size(13.)
                                .color(p.accent),
                        )
                        .on_hover_text("Estimated level reduction across the noise filter");
                    }
                }
            });
            let hint = match self.devices.input.suppression {
                Suppression::Off => "Keep the full microphone signal for music or a quiet room.",
                Suppression::Balanced => {
                    "Reduce room noise while keeping quiet speech. Runs on your device."
                }
                Suppression::Strong => {
                    "Focus on speech in a noisy room. Music and soft voices may fade."
                }
            };
            ui.label(R::new(hint).size(13.).color(p.muted));
            ui.add_space(4.);
            w::dialog::switch(
                ui,
                p,
                &mut self.devices.input.echo_cancel,
                "Cancel echo from call speakers",
            );
            if self.devices.input.echo_cancel {
                w::dialog::hint(ui,p,"Uses the call’s own playback to reduce echo picked up by your microphone. Headphones usually work best with this off.");
            }
            w::dialog::switch(
                ui,
                p,
                &mut self.devices.input.high_pass,
                "Reduce low-frequency rumble",
            );
            w::dialog::switch(
                ui,
                p,
                &mut self.devices.input.auto_level,
                "Automatically balance microphone volume",
            );
        });
        ui.add_space(7.);
        ui.horizontal_wrapped(|ui| {
            w::keycap(ui, p, &w::shortcut("Shift + M"));
            ui.label("Mute");
            w::keycap(ui, p, &w::shortcut("Shift + D"));
            ui.label("Deafen");
        });
    }
}
fn title(ui: &mut eg::Ui, p: Palette, g: char, label: &str) {
    ui.horizontal(|ui| {
        ui.label(w::glyph(g, 17., p.accent));
        ui.label(bold(label, 15.5));
    });
}
fn volume(ui: &mut eg::Ui, p: Palette, label: &str, value: &mut u32, max: u32) {
    ui.horizontal(|ui| {
        ui.label(R::new(label).size(13.).color(p.secondary));
        ui.spacing_mut().slider_width = (ui.available_width() - 96.).max(96.);
        ui.add(eg::Slider::new(value, 0..=max).suffix("%"));
    });
}
fn select(
    ui: &mut eg::Ui,
    id: &str,
    options: &[String],
    current: &mut String,
    p: Palette,
    loading: bool,
) {
    let width = ui.available_width();
    let name = if current.is_empty() {
        "System default"
    } else {
        current.as_str()
    }
    .to_owned();
    w::hand(
        eg::ComboBox::from_id_salt(id)
            .width(width)
            .truncate()
            .selected_text(name)
            .show_ui(ui, |ui| {
                ui.set_min_width(width - 16.);
                w::hand(ui.selectable_value(current, String::new(), "System default"));
                for item in options {
                    w::hand(ui.selectable_value(current, item.clone(), item));
                }
                if loading {
                    ui.colored_label(p.secondary, "Finding devices…");
                }
            })
            .response,
    );
    if !loading && !current.is_empty() && !options.contains(current) {
        ui.colored_label(
            p.danger,
            "Device unavailable. Select another device or refresh.",
        );
    }
}

pub(super) fn participant_controls(ui: &mut eg::Ui, p: Palette, call: &Voice, id: i64) {
    let initial = call.audio.mixer.lock().unwrap().level(id);
    let mut level = initial;
    ui.horizontal(|ui| {
        let silent = level.silent();
        let (icon, tip) = if silent {
            (i::VOLUME_X, "Unmute for me")
        } else {
            (i::VOLUME_2, "Mute for me")
        };
        if w::tool(ui, p, icon, tip, silent).clicked() {
            level.toggle();
        }
        ui.spacing_mut().slider_width = (ui.available_width() - 117.).max(85.);
        if ui
            .add(eg::Slider::new(&mut level.volume, 0..=200).suffix("%"))
            .changed()
        {
            level.muted = false;
        }
        if w::tool(ui, p, i::ROTATE_CCW, "Reset volume and unmute", false).clicked() {
            level = Level::default();
        }
    });
    if level != initial {
        call.set_level(id, level);
    }
}

fn participants(
    ui: &mut eg::Ui,
    p: Palette,
    call: &Voice,
    own: &serde_json::Value,
    health: &mut health::Panel,
) {
    let snap = call.snapshot();
    title(ui, p, i::HEADSET, &call.name);
    ui.colored_label(
        p.muted,
        format!(
            "{} connected  ·  {}",
            snap.links
                .values()
                .filter(|s| s.as_str() == "connected")
                .count(),
            if snap.server_relay {
                "Haven server relay"
            } else if snap.relay {
                "Relay required"
            } else {
                "Direct connections allowed"
            }
        ),
    );
    if !snap.warning.is_empty() {
        ui.colored_label(p.danger, &snap.warning);
    }
    ui.add_space(7.);
    health.show(ui, p, call, own, &snap);
    ui.add_space(7.);
    w::caption(ui, p, "Participant volume");
    let mut empty = true;
    for u in &call.roster {
        let Some(id) = u["id"].as_i64().filter(|id| own["id"] != *id) else {
            continue;
        };
        empty = false;
        w::dim(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let muted = call.audio.mixer.lock().unwrap().level(id).silent();
            let talking = !muted
                && !flag(u, "isMuted")
                && !flag(u, "isDeafened")
                && call.speaker_level(id).is_some();
            let state = if muted {
                "Muted for you"
            } else if flag(u, "isDeafened") {
                "Deafened"
            } else if flag(u, "isMuted") {
                "Muted"
            } else if talking {
                "Speaking"
            } else {
                snap.links.get(&id).map_or("Connecting", String::as_str)
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(bold(s(u, "username"), 14.));
                ui.colored_label(if talking { p.success } else { p.muted }, state);
                if let Some(q) = snap.quality.get(&id).filter(|q| q.recent()) {
                    let loss = q.loss();
                    let (label, colour) = health::quality_label(q, p);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        ui.label(w::glyph(i::ACTIVITY, 14., colour));
                        ui.label(R::new(label).color(colour).size(12.));
                    }).response.on_hover_text(format!(
                        "Incoming voice · Last {} packets\n{} missing ({loss:.1}%) · {} reordered\n{} ms jitter · Before Opus repair",
                        q.packets + q.missing, q.missing, q.reordered, q.jitter_ms
                    ));
                }
            });
            participant_controls(ui,p,call,id);
        });
    }
    if empty {
        ui.label("You’re the only person here.");
    }
    ui.label(
        R::new("Volume and mute are saved on this device for your account on this server.")
            .size(12.)
            .color(p.muted),
    );
}
// Haven's error-msg is shared by every request and carries no request ID.
// Only the known voice-join rejections should cancel this pending call.
// Other errors remain visible in chat. The join has its own timeout.
fn join_denied(data: &serde_json::Value) -> bool {
    data.as_str().is_some_and(|reason| {
        matches!(
            reason,
            "Not a member of this channel"
                | "This channel needs a role you do not hold"
                | "Voice is disabled in this channel"
                | "You don't have permission to use voice chat"
                | "Guests cannot join voice on this server"
        ) || reason.starts_with("Voice is full (")
    })
}

impl App {
    pub fn process_voice(&mut self, event: &str, data: &serde_json::Value) {
        if let Some(call) = &mut self.call {
            let affected = s(data, "code") == call.code || s(data, "channelCode") == call.code;
            if matches!(event, "voice-channel-gone" | "voice-kicked") && affected {
                self.call = None;
                self.status = "Voice connection ended by the server.".into();
            } else if event == "error-msg" && join_denied(data) && !call.joined() {
                self.call = None
            } else {
                let buffering = affected
                    && matches!(
                        event,
                        "voice-user-joined" | "voice-users-update" | "voice-existing-users"
                    )
                    && call.audio.clipping();
                call.receive(event, data);
                if buffering && !call.audio.clipping() {
                    self.status = "Call clips stopped because the audience changed.".into();
                }
            }
        }
    }
    pub fn voice_keys(&mut self, ctx: &eg::Context, foreground: bool) {
        let Some(c) = &mut self.call else { return };
        let mute_key = if self.devices.devices.input.push {
            None
        } else {
            self.devices.devices.mute_key.as_deref()
        };
        c.push_mute.sync(mute_key, &c.audio, ctx);
        if !ctx.input(|i| i.pointer.primary_down()) && c.save_levels().is_err() {
            self.status = "Couldn’t save your personal call volumes.".into();
        }
        c.screen.poll(ctx, foreground);
        c.audio
            .suspend_reminder(self.prefs.streamer || c.screen.live());
        if foreground
            && c.screen.live()
            && ctx.input(|i| i.focused)
            && ctx.input_mut(|s| {
                s.consume_key(eg::Modifiers::COMMAND | eg::Modifiers::SHIFT, eg::Key::S)
            })
        {
            c.screen.stop();
        }
        if let Some(error) = c.error() {
            self.status = error;
            self.call = None;
            return;
        }
        let focused = ctx.input(|s| s.focused) && ctx.memory(|m| m.top_modal_layer().is_none());
        if focused {
            if ctx.input_mut(|s| {
                s.consume_key(eg::Modifiers::COMMAND | eg::Modifiers::SHIFT, eg::Key::M)
            }) && !c.audio.deaf.load(Relaxed)
            {
                c.mute(!c.audio.mute.load(Relaxed));
            }
            if ctx.input_mut(|s| {
                s.consume_key(eg::Modifiers::COMMAND | eg::Modifiers::SHIFT, eg::Key::D)
            }) {
                c.deafen(!c.audio.deaf.load(Relaxed));
            }
        }
        if self.devices.global_talk() {
            if !foreground || c.audio.silent() {
                c.audio.hold(false);
            }
            return;
        }
        let push = self.devices.devices.input.push;
        let key = eg::Key::from_name(&self.devices.key);
        let typing = ctx.egui_wants_keyboard_input()
            && key.is_some_and(|k| !k.name().starts_with('F') || k.name().len() == 1);
        let held = push
            && foreground
            && focused
            && !typing
            && !self.devices.open
            && !self.addons.open
            && !self.board.open
            && !c.audio.silent()
            && key.is_some_and(|key| ctx.input(|s| s.key_down(key)));
        c.audio.hold(held);
        if held {
            ctx.request_repaint_after(Duration::from_millis(43));
        }
    }
    pub(crate) fn voice_section(&self) -> u8 {
        self.devices.tab
    }
    pub(crate) fn voice_tabs(&mut self, ui: &mut eg::Ui, p: Palette) -> bool {
        let prefs = &mut self.devices;
        if prefs.soundcheck.is_some() {
            return false;
        }
        let participants = self.call.is_some() && !self.prefs.streamer;
        if prefs.tab == 4 && !participants {
            prefs.tab = 0;
        }
        let narrow = ui.available_width() < 460. && participants;
        let labels = if narrow {
            ["Devices", "Input", "Effects", "Mix", "In call"]
        } else {
            ["Devices", "Input mode", "Effects", "Call mix", "In call"]
        };
        ui.spacing_mut().item_spacing.x = if narrow { 2. } else { 5. };
        for (idx, label) in labels
            .iter()
            .enumerate()
            .take(if participants { 5 } else { 4 })
        {
            if w::dialog::tab(
                ui,
                p,
                &mut prefs.tab,
                idx as u8,
                self.prefs.language.tr(label),
            ) {
                prefs.binding = false;
                prefs.record_mute = false;
                prefs.clear_test();
                prefs.note.clear();
            }
        }
        prefs.tab == 0
            && ui
                .with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                    let lang = self.prefs.language;
                    let hint = lang.tr("Refresh and retry audio devices");
                    if self.call.is_some() {
                        let label = lang.tr("Restart audio");
                        if ui.available_width() >= 166. {
                            return w::labeled(ui, p, i::REFRESH_CW, label, false, 166., 30.)
                                .on_hover_text(hint)
                                .clicked();
                        }
                        return w::tool(ui, p, i::REFRESH_CW, label, false).clicked();
                    }
                    w::tool(ui, p, i::REFRESH_CW, hint, false).clicked()
                })
                .inner
    }
    pub fn voice_page(&mut self, ui: &mut eg::Ui, p: Palette, mut refresh: bool) {
        let ctx = ui.ctx().clone();
        let prefs = &mut self.devices;
        prefs.poll_devices();
        let call = self.call.as_ref();
        if prefs.soundcheck.is_some() {
            let other_input = self.nav.other_voice || self.board.recording() || self.note.is_some();
            prefs.soundcheck_page(ui, p, call, other_input);
            return;
        }
        let mut before = prefs.value();
        if let Some(take) = prefs.test.as_ref().and_then(|t| t.take.try_recv().ok()) {
            prefs.take = Some(take);
        }
        if let Some(done) = prefs.test.as_ref().and_then(|t| t.done.try_recv().ok()) {
            prefs.note = match done {
                Ok(()) if prefs.tab == 2 => String::new(),
                Ok(()) => "Test complete.".into(),
                Err(e) => e,
            };
            prefs.test = None;
        }
        if let Some(call) = call {
            if let Some(reason) = call.audio.device_notice() {
                if call.audio.unavailable() {
                    ui.label(bold(reason, 13.).color(p.danger));
                    ui.label("Reconnect your device or choose a replacement. Retry accepts the current system default if selected.");
                    refresh |= w::hand(ui.button("Retry selected devices")).clicked();
                } else {
                    ui.label(
                        R::new("Device available. Unmute when you’re ready.").color(p.success),
                    );
                }
            }
        }
        if !prefs.note.is_empty() {
            ui.colored_label(p.secondary, &prefs.note);
        }
        if prefs.tab != 4 {
            prefs.health = Default::default();
        }
        match prefs.tab {
            0 => prefs.devices_tab(ui, p, call, self.nav.other_voice),
            1 => prefs.mode_tab(ui, p, call),
            2 => prefs.effects_tab(ui, p, call, self.nav.other_voice),
            3 => prefs.mix_tab(ui, p, call),
            _ => {
                if let Some(c) = call {
                    participants(ui, p, c, &self.identity, &mut prefs.health)
                }
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            let reset = match prefs.tab {
                0 => Some("Reset devices"),
                1 => Some("Reset filters"),
                2 => Some("Reset all effects"),
                3 => Some("Reset call mix"),
                _ => None, // Each participant has their own reset.
            };
            if reset.is_some_and(|label| {
                w::hand(ui.add_enabled(
                    !prefs.test.as_ref().is_some_and(test_audio::Test::recording),
                    eg::Button::new(label),
                ))
                .clicked()
            }) {
                prefs.reset_tab();
            }
        });
        if refresh {
            prefs.note.clear();
        }
        if before.devices.mic != prefs.devices.mic || refresh {
            prefs.profiles.restore(&mut prefs.devices);
        }
        let after = prefs.value();
        if before != after || refresh {
            // Voice effects live only in memory. Dragging the pitch or
            // strength slider should never rewrite the audio settings file.
            before.devices.input.effect = after.devices.input.effect;
            prefs.dirty |= before != after;
            let reopen = refresh
                || before.devices.mic != prefs.devices.mic
                || before.devices.output != prefs.devices.output;
            if reopen {
                prefs.clear_test();
            }
            if let Some(call) = call {
                if before.global_key != after.global_key
                    || before.devices.input.push != after.devices.input.push
                {
                    call.audio.hold(false);
                }
                call.apply(&prefs.devices, prefs.volume, reopen)
            }
            if let Some(test) = &prefs.test {
                test.controls.volume.store(prefs.volume, Relaxed);
                *test.controls.input.lock().unwrap() = prefs.devices.input;
            }
        }
        if refresh {
            prefs.refresh(self.wake.clone());
        }
        if prefs.dirty && !ctx.input(|s| s.pointer.primary_down()) {
            prefs.save()
        }
    }
    pub fn open_call_health(&mut self) {
        if self.prefs.streamer || !self.call.as_ref().is_some_and(Voice::joined) {
            return;
        }
        self.nav.narrow = false;
        self.open_voice();
        self.devices.clear_test();
        self.devices.tab = 4;
    }
    pub fn open_audio_devices(&mut self) {
        self.open_voice();
        self.devices.tab = 0;
        self.nav.narrow = false;
    }
    pub fn open_input_mode(&mut self) {
        self.open_voice();
        self.devices.tab = 1;
    }
    pub fn open_voice_effects(&mut self) {
        self.open_voice();
        self.devices.tab = 2;
    }
    pub fn open_call_mix(&mut self) {
        self.open_voice();
        self.devices.tab = 3;
    }
    pub fn open_voice(&mut self) {
        self.devices.soundcheck = None;
        self.devices.open = true;
        self.devices.profiles.restore(&mut self.devices.devices);
        self.devices.note.clear();
        self.devices.refresh(self.wake.clone());
    }
    pub fn open_soundcheck(&mut self) {
        self.open_audio_devices();
        self.devices.begin_soundcheck();
    }
    pub(crate) fn voice_enabled(&self) -> bool {
        self.retry.is_none()
            && crate::chat::voice_available(&self.active)
            && (!self.guest() || self.entry.guest_voice)
    }
    pub fn join_voice(&mut self) {
        self.join_call(false);
    }
    pub(crate) fn join_call(&mut self, server_relay: bool) {
        if self.call.is_some()
            || self.board.recording()
            || self.note.is_some()
            || self.nav.other_voice
            || !self.voice_enabled()
        {
            return;
        }
        if let Some(tx) = self.tx.clone() {
            self.status.clear();
            self.devices.close();
            self.devices.profiles.restore(&mut self.devices.devices);
            self.call = Some(Voice::start(
                self.host.clone(),
                self.token.clone(),
                &self.active,
                self.identity["id"].as_i64().unwrap_or_default(),
                tx,
                Devices {
                    server_relay,
                    ..self.devices.devices.clone()
                },
                self.devices.volume,
            ));
            if let Some(call) = &mut self.call {
                call.screen.has_streams |= crate::flag(&self.identity, "isAdmin")
                    || crate::flag(&self.identity, "is_admin");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "preview-examples")]
    #[test]
    fn restart_audio_targets_the_live_call_and_respects_mute_at_both_sizes() {
        use crate::{desktop::Desktop, widgets::dialog::harness::Dialog};
        for size in [eg::vec2(520., 480.), eg::vec2(990., 756.)] {
            let mut desktop = Desktop::example_settings(
                &eg::Context::default(),
                "call-devices",
                "",
                Palette::default(),
            );
            // Hold a synthetic scan open so this test never queries hardware.
            let (_tx, rx) = mpsc::sync_channel(1);
            desktop.active.devices.discovery = Some(rx);
            let audio = desktop.active.call.as_ref().unwrap().audio.clone();
            audio.mute.store(true, Relaxed);
            let mut ui = Dialog::new(desktop, size, Desktop::show_options);
            assert!(ui.visible("Microphone"));
            assert!(audio.switch.lock().unwrap().is_none());
            if size.x < 600. {
                ui.click(&i::REFRESH_CW.to_string());
            } else {
                ui.click("Restart audio");
            }
            assert!(audio.switch.lock().unwrap().take().is_some());
            assert!(audio.mute.load(Relaxed));
            ui.key(eg::Key::Escape, eg::Modifiers::NONE);
            assert!(audio.switch.lock().unwrap().is_none());
            assert!(audio.mute.load(Relaxed));
        }
    }

    #[test]
    fn a_late_device_scan_does_not_override_the_selected_headset() {
        let mut settings = CallSettings::default();
        let (tx, rx) = mpsc::sync_channel(1);
        settings.discovery = Some(rx);
        settings.inputs = vec!["Headset".to_owned()];
        settings.refresh(Default::default());
        assert_eq!(settings.inputs, ["Headset"]);
        settings.devices.mic = "Headset".into();
        settings.devices.output = "Headset".into();
        tx.send((vec!["Laptop".into()], vec!["Speakers".into()]))
            .unwrap();
        settings.poll_devices();
        assert_eq!(settings.outputs, ["Speakers"]);
        assert_eq!(settings.devices.output, "Headset");
        assert_eq!(settings.devices.mic, "Headset");
        assert!(settings.discovery.is_none());
    }
    #[test]
    fn a_saved_join_mute_keeps_its_value_in_earlier_builds() {
        let old: Devices = serde_json::from_str(r#"{"listen_only":true}"#).unwrap();
        assert!(old.join_muted);
        assert_eq!(serde_json::to_value(old).unwrap()["listen_only"], true);
    }
    #[test]
    fn resetting_effects_or_filters_never_enables_an_open_microphone() {
        let mut settings = CallSettings::default();
        settings.devices.input.push = true;
        settings.global_key = Some(6);
        settings.devices.input.effect.preset = Preset::Robot;
        settings.devices.input.gain = 73;
        settings.devices.input.suppression = Suppression::Off;
        settings.tab = 1;
        settings.reset_tab();
        assert_eq!(settings.devices.input.effect.preset, Preset::Robot);
        assert_eq!(settings.devices.input.suppression, Suppression::default());
        assert!(settings.global_talk());
        settings.tab = 2;
        settings.reset_tab();
        assert_eq!(settings.devices.input.effect.preset, Preset::Off);
        assert_eq!(settings.devices.input.gain, 73);
        assert!(settings.global_talk());
        assert_eq!(settings.global_key, Some(6));
        settings.devices.playback.deafen_on_disconnect = true;
        settings.devices.playback.auto_balance = true;
        settings.devices.playback.duck_soundboard = false;
        settings.tab = 0;
        settings.reset_tab();
        assert!(settings.devices.playback.deafen_on_disconnect);
        settings.tab = 3;
        settings.reset_tab();
        assert_eq!(settings.devices.playback, crate::voice::Playback::default());
        assert_eq!(settings.devices.input.gain, 100);
        assert!(settings.global_talk());
    }
}
