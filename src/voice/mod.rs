//! A call owns its audio devices, encoder and WebRTC peers. All signalling
//! travels on the authenticated Haven connection, outside the plugin runtime.
/// Shared cap for remote members in a relay call. Direct peer connections
/// have a separate, lower limit. A roster snapshot can also contain us.
pub(crate) const MAX_REMOTE_CALLERS: usize = 192;
mod attenuation;
pub mod audio;
#[cfg(test)]
mod bench;
mod devices;
mod echo;
pub mod effects;
mod levels;
mod mix;
mod muted;
pub(crate) mod push_mute;
pub use mix::{ClipAudio, Playback};
mod replay;
pub use levels::Level;
mod peer;
pub(crate) use peer::latency::{Measurement, Reading};
pub(crate) use reception::Quality;
pub mod process;
mod reception;
pub mod recording;
pub mod screen;
pub mod soundcheck;
pub mod test_audio;
pub mod words;
use crate::{
    protocol::{get_json, CommandSender},
    s,
};
use audio::{Block, Controls, FRAME, RATE};
use rtc::media::Sample;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

fn call_encoder() -> opus::Result<opus::Encoder> {
    let mut encoder = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip)?;
    let _ = encoder.set_inband_fec(true);
    let _ = encoder.set_packet_loss_perc(8);
    Ok(encoder)
}

struct OutgoingVoice {
    encoder: opus::Encoder,
    sending: bool,
}

impl OutgoingVoice {
    fn new() -> opus::Result<Self> {
        Ok(Self {
            encoder: call_encoder()?,
            sending: false,
        })
    }
    fn send(&mut self, track: &peer::Samples, frame: &Block, audio: &Controls) -> opus::Result<()> {
        // Keep the input meter, soundboard and trigger processing running
        // when alone. Discard codec history before a new listener can join.
        if track.receiver_count() == 0 || audio.stop.load(Relaxed) {
            if self.sending {
                self.encoder.reset_state()?;
                self.sending = false;
            }
            return Ok(());
        }
        self.sending = true;
        let mut packet = [0; 1500];
        let n = self.encoder.encode_float(frame, &mut packet)?;
        let sample = Sample {
            data: bytes::Bytes::copy_from_slice(&packet[..n]),
            duration: Duration::from_millis(20),
            ..Sample::new(Instant::now())
        };
        if !audio.stop.load(Relaxed) {
            let _ = track.send(Arc::new(sample));
        }
        Ok(())
    }
}

#[test]
fn voice_only_encodes_for_subscribers_and_restarts_with_clean_history() {
    let audio = Controls::default();
    let track = peer::track();
    let mut voice = OutgoingVoice::new().unwrap();
    let bitrate = opus::Bitrate::Bits(48_000);
    voice.encoder.set_bitrate(bitrate).unwrap();
    let tone = std::array::from_fn(|i| 0.1 * (i as f32 * 0.17).sin());
    voice.send(&track, &tone, &audio).unwrap();
    assert!(!voice.sending);
    let mut one = track.subscribe();
    let mut two = track.subscribe();
    voice.send(&track, &tone, &audio).unwrap();
    assert!(voice.sending);
    let packet = one.try_recv().unwrap();
    let mut reference = call_encoder().unwrap();
    reference.set_bitrate(bitrate).unwrap();
    assert_eq!(
        packet.data,
        reference.encode_vec_float(&tone, 1500).unwrap()
    );
    assert_eq!(packet.duration, Duration::from_millis(20));
    assert!(Arc::ptr_eq(&packet, &two.try_recv().unwrap()));
    drop((one, two));
    voice.send(&track, &tone, &audio).unwrap();
    assert!(!voice.sending);
    let mut next = track.subscribe();
    voice.send(&track, &tone, &audio).unwrap();
    assert_eq!(next.try_recv().unwrap().data, packet.data);
    audio.stop.store(true, Relaxed);
    voice.send(&track, &tone, &audio).unwrap();
    assert!(next.try_recv().is_err());
}

#[derive(Clone)]
struct Wire {
    local_id: i64,
    code: String,
    tx: CommandSender,
}
impl Wire {
    fn send(&self, event: &'static str, mut body: Value) {
        body["code"] = json!(self.code);
        let _ = self.tx.send((event, body));
    }
}
/// The last decoded voice packet above the existing activity threshold.
/// Keep only its timestamp and meter reading, never a copy of the samples.
#[derive(Clone, Copy)]
pub struct VoiceLevel {
    pub at: Instant,
    level: u8,
}

fn meter(level: f32) -> u8 {
    (level * 500.).min(100.) as u8
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub joined: bool,
    pub relay: bool,
    pub server_relay: bool,
    pub forwarded: std::collections::BTreeSet<i64>,
    pub error: String,
    pub warning: String,
    pub links: BTreeMap<i64, String>,
    pub last_sound: BTreeMap<i64, VoiceLevel>,
    pub quality: BTreeMap<i64, reception::Quality>,
    pub received: u64,
    pub audible: u64,
}
impl Snapshot {
    fn remote_level(&self, id: i64, hint: Option<Instant>, now: Instant) -> Option<u8> {
        let last = self.last_sound.get(&id);
        if let Some(sound) = last {
            let age = now.saturating_duration_since(sound.at).as_millis();
            if age < 390 {
                // Let the bars settle during the short hold between words.
                return Some((u128::from(sound.level) * (390 - age).min(300) / 300) as u8);
            }
        }
        // A server hint can bridge late first packets, but must not prolong
        // a finished phrase once we have actually decoded it.
        hint.filter(|&t| {
            last.is_none_or(|v| t > v.at)
                && now.saturating_duration_since(t) < Duration::from_millis(900)
        })
        .map(|_| 32)
    }
}
type Status = Arc<Mutex<Snapshot>>;
#[derive(Default, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Devices {
    pub input: process::Input,
    pub playback: Playback,
    pub mic: String,
    pub output: String,
    /// An initial state only. Keep the older on-disk name so returning
    /// to an earlier version cannot silently enable the microphone.
    #[serde(rename = "listen_only", alias = "join_muted")]
    pub join_muted: bool,
    #[serde(skip)]
    pub server_relay: bool,
    pub warn_muted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mute_key: Option<String>,
    #[cfg(test)]
    #[serde(skip)]
    pub test_tone: bool,
}
impl Devices {
    fn simulated(&self) -> bool {
        #[cfg(test)]
        {
            self.test_tone
        }
        #[cfg(not(test))]
        {
            false
        }
    }
}
type Clip = Arc<Mutex<Option<mix::Sound>>>;
pub struct Voice {
    owner_host: String,
    pub panel: crate::game::Pin,
    pub(crate) push_mute: push_mute::Controller,
    pub(crate) overlay_chat: crate::game::Chat,
    pub(crate) queue: crate::call_ui::listen::Queue,
    pub code: String,
    pub name: String,
    pub roster: Vec<Value>,
    speech: BTreeMap<i64, Instant>,
    pub screen: screen::Screens,
    pub audio: Arc<Controls>,
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    attenuation: attenuation::Controller,
    levels_dirty: AtomicBool,
    wire: Wire,
    state: Status,
    incoming: mpsc::Sender<(String, Value)>,
    replies: peer::relay::Replies,
    measurements: mpsc::Sender<peer::latency::Request>,
    clip: Clip,
    pub start: Instant,
}
impl Drop for Voice {
    fn drop(&mut self) {
        self.audio.enable_clips(false);
        self.screen.unwatch();
        self.screen.stop_camera();
        self.screen.stop();
        if !self.audio.stop.swap(true, Relaxed) {
            self.audio.recovery.wake();
            self.wire.send("voice-leave", json!({}));
        }
        let _ = self.save_levels();
    }
}
impl Voice {
    pub fn set_level(&self, id: i64, level: Level) {
        self.audio.mixer.lock().unwrap().set_level(id, level);
        self.levels_dirty.store(true, Relaxed);
    }
    pub fn save_levels(&self) -> std::io::Result<()> {
        if self.levels_dirty.swap(false, Relaxed) {
            let levels = self.audio.mixer.lock().unwrap().levels.clone();
            levels.save()?;
        }
        Ok(())
    }
    pub fn start(
        host: String,
        token: String,
        channel: &Value,
        local_id: i64,
        tx: CommandSender,
        devices: Devices,
        volume: u32,
    ) -> Self {
        let code = s(channel, "code").to_owned();
        let wire = Wire {
            local_id,
            code: code.clone(),
            tx,
        };
        let audio = Arc::new(Controls::default());
        let (screen, video) = screen::Screens::new(
            wire.clone(),
            channel["streams_enabled"] != 0 && channel["streams_enabled"] != false,
            audio.clone(),
        );
        if !devices.input.push && devices.mute_key.is_some() {
            audio.push_mute.prime();
        }
        audio.configure(devices.playback);
        audio.configure_reminder(devices.warn_muted && !devices.input.push);
        let levels = levels::Levels::load(&host, local_id);
        audio.mixer.lock().unwrap().levels = levels;
        audio.volume.store(volume.min(200), Relaxed);
        audio.mute.store(devices.join_muted, Relaxed);
        audio.push_mode.store(devices.input.push, Relaxed);
        audio.db.store(-90, Relaxed);
        audio.threshold.store(devices.input.threshold, Relaxed);
        audio.set_input(devices.input);
        let state = Status::default();
        let clip = Clip::default();
        let (incoming, rx) = mpsc::channel(512);
        let (measurements, probes) = mpsc::channel(1);
        let replies = peer::relay::Replies::default();
        let v = Self {
            replies: replies.clone(),
            owner_host: host.clone(),
            panel: Default::default(),
            push_mute: Default::default(),
            overlay_chat: Default::default(),
            queue: Default::default(),
            code,
            name: crate::title(channel),
            wire: wire.clone(),
            state: state.clone(),
            incoming,
            measurements,
            clip: clip.clone(),
            audio: audio.clone(),
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            attenuation: attenuation::Controller::default(),
            levels_dirty: AtomicBool::new(false),
            roster: vec![],
            speech: BTreeMap::new(),
            screen,
            start: Instant::now(),
        };
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        v.attenuation.update(&audio, &devices);
        std::thread::spawn(move || {
            let work = || -> Result<(), String> {
                let ice = get_json(&host, "/api/ice-servers", Some(&token))
                    .map_err(|_| "Couldn’t retrieve Haven’s voice configuration.")?;
                let cfg = peer::config(&ice)?;
                if audio.stop.load(Relaxed) {
                    return Ok(());
                }
                state.lock().unwrap().relay = ice["iceTransportPolicy"] == "relay";
                let rt = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .thread_stack_size(4 * 1024 * 1024)
                    .enable_all()
                    .build()
                    .map_err(|_| "Could not start the voice engine.")?;
                let result = rt.block_on(
                    Worker {
                        replies,
                        state: state.clone(),
                        wire: wire.clone(),
                        audio: audio.clone(),
                        devices,
                        video,
                        probes,
                        clip,
                        rx,
                    }
                    .run(cfg),
                );
                rt.shutdown_timeout(Duration::from_secs(1));
                result
            };
            if let Err(e) = work() {
                if !audio.stop.swap(true, Relaxed) {
                    wire.send("voice-leave", json!({}));
                }
                if let Ok(mut st) = state.lock() {
                    st.error = e;
                    st.joined = false;
                }
            }
        });
        v
    }
    pub fn apply(&self, devices: &Devices, volume: u32, reopen: bool) {
        if reopen || devices.input.push != self.audio.push_mode.load(Relaxed) {
            self.audio.words.reset();
        }
        self.audio.configure(devices.playback);
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        self.attenuation.update(&self.audio, devices);
        self.audio.volume.store(volume.min(200), Relaxed);
        self.audio.push_mode.store(devices.input.push, Relaxed);
        self.audio
            .configure_reminder(devices.warn_muted && !devices.input.push);
        self.audio.set_input(devices.input);
        if reopen {
            *self.audio.switch.lock().unwrap() = Some(devices.clone());
            self.audio.recovery.wake();
        }
    }
    pub fn joined(&self) -> bool {
        self.state.lock().unwrap().joined
    }
    pub fn owned_by(&self, host: &str, id: i64) -> bool {
        id > 0 && self.wire.local_id == id && !host.is_empty() && self.owner_host == host
    }
    pub fn error(&self) -> Option<String> {
        let state = self.state.lock().unwrap();
        (!state.error.is_empty()).then(|| state.error.clone())
    }
    pub fn connection_hint(&self) -> String {
        let state = self.state.lock().unwrap();
        if !state.warning.is_empty() {
            state.warning.clone()
        } else if state.server_relay {
            "Haven server relay".into()
        } else if state.relay {
            "Relayed audio".into()
        } else {
            "Peer audio".into()
        }
    }
    /// Get one local WebRTC report without blocking the UI or voice encoder.
    pub(crate) fn latency(&self, id: i64) -> Option<Reading> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.measurements.try_send((id, tx)).ok()?;
        Some(rx)
    }
    pub fn snapshot(&self) -> Snapshot {
        self.state.lock().unwrap().clone()
    }
    pub fn private_input(&self) -> audio::PrivateInput {
        let guard = self.audio.private_input();
        self.mute(true);
        guard
    }
    pub fn mute(&self, yes: bool) {
        if !yes && !self.audio.can_unmute() {
            return;
        }
        self.audio.dismiss_muted_speech();
        self.audio.mute.store(yes, Relaxed);
        if !yes && !self.audio.can_unmute() {
            self.audio.mute.store(true, Relaxed);
            return;
        }
        if yes {
            self.audio.hold(false);
            self.stop_sound()
        } else {
            self.audio.dismiss_device_notice();
        }
        self.audio.recovery.wake();
        self.wire
            .send("voice-mute-state", json!({"muted":self.audio.silent()}));
    }
    pub fn deafen(&self, yes: bool) {
        self.audio.dismiss_muted_speech();
        self.audio.deaf.store(yes, Relaxed);
        if yes {
            self.audio.hold(false);
            self.audio.speech.clear();
            self.stop_sound();
            self.audio.mixer.lock().unwrap().clear()
        }
        self.audio.recovery.wake();
        self.wire
            .send("voice-deafen-state", json!({"deafened":yes}));
        self.wire
            .send("voice-mute-state", json!({"muted":self.audio.silent()}));
    }
    pub fn stop_sound(&self) {
        self.audio.words.reset();
        self.clip.lock().unwrap().take();
        let mut mixer = self.audio.mixer.lock().unwrap();
        mixer.board = None;
        mixer.preview.clear()
    }
    pub fn play(&self, pcm: ClipAudio) -> bool {
        if self.audio.silent() || !self.joined() {
            return false;
        }
        let sound = self.audio.speech.sound(pcm);
        self.audio.mixer.lock().unwrap().board = Some(sound.clone());
        *self.clip.lock().unwrap() = Some(sound);
        true
    }
    pub fn speaker_level(&self, id: i64) -> Option<u8> {
        if id == self.wire.local_id {
            return (!self.audio.silent() && self.audio.speaking.load(Relaxed))
                .then(|| self.audio.level.load(Relaxed).min(100) as u8);
        }
        self.state
            .lock()
            .unwrap()
            .remote_level(id, self.speech.get(&id).copied(), Instant::now())
    }
    pub fn relay_reply(&self, id: u64, value: &Value) -> bool {
        self.replies.receive(id, value)
    }

    pub fn receive(&mut self, event: &str, data: &Value) {
        let can_speak = |user: &Value, id: i64| {
            user["id"] == id && !crate::flag(user, "isMuted") && !crate::flag(user, "isDeafened")
        };
        // Haven emits this to the joined voice room without a channel code.
        if event == "voice-speaking" {
            if data["channelCode"]
                .as_str()
                .is_some_and(|code| code != self.code)
                || data["code"].as_str().is_some_and(|code| code != self.code)
            {
                return;
            }
            if let Some(id) = data["userId"]
                .as_i64()
                .filter(|&id| id != self.wire.local_id)
            {
                if data["speaking"] == true && self.roster.iter().any(|v| can_speak(v, id)) {
                    self.speech.insert(id, Instant::now());
                } else {
                    self.speech.remove(&id);
                }
            }
            return;
        }
        if s(data, "channelCode") != self.code && s(data, "code") != self.code {
            return;
        }
        if event.starts_with("music-") {
            self.queue.receive(&self.code, event, data, &self.audio);
            return;
        }
        self.screen.receive(event, data);
        match event {
            "voice-users-update" | "voice-existing-users" => {
                if data["users"].as_array().is_none_or(|users| {
                    users.iter().any(|u| {
                        u["id"] != self.wire.local_id
                            && !self.roster.iter().any(|old| old["id"] == u["id"])
                    })
                }) {
                    self.audio.enable_clips(false);
                }
                self.roster = data["users"].as_array().cloned().unwrap_or_default();
                self.speech
                    .retain(|id, _| self.roster.iter().any(|user| can_speak(user, *id)));
            }
            "voice-user-joined" => {
                let user = &data["user"];
                if user["id"].is_i64() && !self.roster.iter().any(|v| v["id"] == user["id"]) {
                    self.audio.enable_clips(false);
                    self.roster.push(user.clone());
                }
            }
            "voice-user-left" => {
                if let Some(id) = data["user"]["id"].as_i64() {
                    self.roster.retain(|v| v["id"] != id);
                    self.speech.remove(&id);
                }
            }
            "voice-ice-candidate"
            | "voice-offer"
            | "voice-answer"
            | "renegotiate-screen"
            | "renegotiate-webcam"
            | "relay:lost"
            | "relay:new-producer"
            | "relay:producer-closed" => {}
            _ => return,
        }
        if event != "voice-users-update" {
            if let Err(mpsc::error::TrySendError::Full(_)) =
                self.incoming.try_send((event.into(), data.clone()))
            {
                if !self.audio.stop.swap(true, Relaxed) {
                    self.wire.send("voice-leave", json!({}));
                }
                self.state.lock().unwrap().error =
                    "Voice signalling overloaded. Please rejoin.".into();
            }
        }
    }
}

struct Worker {
    replies: peer::relay::Replies,
    state: Status,
    wire: Wire,
    audio: Arc<Controls>,
    devices: Devices,
    clip: Clip,
    rx: mpsc::Receiver<(String, Value)>,
    video: screen::Media,
    probes: mpsc::Receiver<peer::latency::Request>,
}
impl Worker {
    async fn run(mut self, cfg: webrtc::peer_connection::RTCConfiguration) -> Result<(), String> {
        let track = peer::track();
        let simulation = self.devices.simulated();
        let mut room = peer::Room::new(
            cfg,
            self.wire.clone(),
            self.state.clone(),
            self.audio.clone(),
            track.clone(),
            simulation,
            self.video.sink,
        );
        let mut outgoing = OutgoingVoice::new().map_err(|_| "Opus could not start.")?;
        let mut joined = false;
        let mut muted = self.audio.reminder.detector();
        let (capture, mut frames) = mpsc::channel::<Block>(5);
        let mut processor = process::Processor::default();
        let mut was_silent = self.audio.silent();
        let mut speaking = false;
        let mut speech_hold = 0;
        let mut last_voice = Instant::now() - Duration::from_secs(1);
        let mut activity = last_voice;
        let mut ticks = tokio::time::interval(Duration::from_millis(20));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut recovery = tokio::time::interval(Duration::from_millis(500));
        recovery.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let start = Instant::now();
        if self.audio.stop.load(Relaxed) {
            return Ok(());
        }
        self.wire.send(
            "voice-join",
            json!({"relay":u8::from(self.devices.server_relay)}),
        );
        while !self.audio.stop.load(Relaxed) {
            tokio::select! {
                Some(request)=self.probes.recv()=>room.measure(request),
                _=recovery.tick(), if joined=>{
                    room.check_relay().await?;
                    if let Err(e)=room.recover(Instant::now()).await{self.state.lock().unwrap().warning=e;}
                }
                change=self.video.camera.changed()=>{
                    if change.is_err() {break}
                    let camera=self.video.camera.borrow_and_update().clone();
                    if let Err(e)=room.set_camera(camera).await{self.state.lock().unwrap().warning=e;}
                }
                change=self.video.source.changed()=>{
                    if change.is_err() {break}
                    let source=self.video.source.borrow_and_update().clone();
                    if let Err(e)=room.set_share(source).await{self.state.lock().unwrap().warning=e;}
                }
                evt=self.rx.recv()=>{
                    let Some((name,data))=evt else{break};
                    room.relay_event(&name,&data)?;
                    match name.as_str(){
                        "voice-existing-users"=>{
                            if !joined && self.devices.server_relay && data["transport"]=="relay" {
                                room.begin_relay(self.replies.clone(), &data["users"])?;
                            }
                            let rate=data["voiceBitrate"].as_i64().filter(|v|*v>0).unwrap_or(48).clamp(6,256);
                            let _=outgoing.encoder.set_bitrate(opus::Bitrate::Bits(rate as i32*1000));
                            if !simulation&&!joined{
                                devices::start(self.audio.clone(),&self.devices,capture.clone())?;
                            }
                            joined=true;
                            self.state.lock().unwrap().joined=true;
                            self.wire.send("voice-mute-state",json!({"muted":self.audio.silent()}));
                            if let Some(users)=data["users"].as_array(){
                                for u in users.iter().filter(|u|u["isBot"]!=true).take(MAX_REMOTE_CALLERS){
                                    if let Some(id)=u["id"].as_i64().filter(|&id|room.use_mesh(id)){
                                        if let Err(e)=room.offer(id).await{self.state.lock().unwrap().warning=e;}
                                    }
                                }
                            }
                        }
                        "voice-offer"|"voice-answer"|"voice-ice-candidate" if joined=>{
                            if let Err(e)=room.signal(&name,&data).await{self.state.lock().unwrap().warning=e;}
                        }
                        "renegotiate-screen"|"renegotiate-webcam" if joined=>if let Some(id)=data["targetUserId"].as_i64().filter(|&id|room.use_mesh(id)){
                            if let Err(e)=room.reoffer_share(id).await{self.state.lock().unwrap().warning=e;}
                        },
                        "voice-user-left"=>if let Some(id)=data["user"]["id"].as_i64(){room.remove(id).await;},
                        _=>{}
                    }
                }
                _=ticks.tick()=>{
                    if !joined{
                        if start.elapsed()>Duration::from_secs(12){return Err("Haven did not confirm the voice join.".into())}
                        continue
                    }
                    if self.audio.recovery.interrupted() {
                        self.audio.hold(false);
                        self.audio.speech.clear();
                        speech_hold=0;
                        last_voice=Instant::now()-Duration::from_secs(1);
                        self.clip.lock().unwrap().take();
                        self.audio.mixer.lock().unwrap().clear();
                        self.wire.send("voice-deafen-state",json!({"deafened":self.audio.deaf.load(Relaxed)}));
                    }
                    if self.audio.recovery.reset_capture(){
                        self.audio.words.reset();
                        while frames.try_recv().is_ok(){}
                        processor=process::Processor::default();
                    }
                    muted.tick(&self.audio);
                    let silent=self.audio.silent();
                    if silent!=was_silent{
                        self.wire.send("voice-mute-state",json!({"muted":silent}));
                        was_silent=silent;
                    }
                    if silent {
                        if speaking {last_voice=Instant::now()-Duration::from_secs(1);}
                        while frames.try_recv().is_ok(){}
                    }
                    let mut frame=frames.try_recv().unwrap_or([0.;FRAME]);
                    #[cfg(test)]
                    if simulation {
                        let mut test_input = self.audio.simulated_mic.lock().unwrap();
                        if let Some(blocks) = test_input.as_mut() {
                            frame = blocks.pop_front().unwrap_or([0.; FRAME]);
                        } else {
                            for (i,x) in frame.iter_mut().enumerate(){*x=0.15*(std::f32::consts::TAU*500.*i as f32/RATE as f32).sin()}
                        }
                        // The simulated mic bypasses the physical callback.
                        // Route muted input into the same private queue.
                        if self.audio.checking_mute() {
                            if let Some(tx) = self.audio.reminder.sender() {
                                let _ = tx.try_send(frame);
                            }
                            frame.fill(0.);
                        }
                    }
                    processor.render(&mut frame,&self.audio,false);
                    let mut level=mix::rms(&frame);
                    self.audio.speech.tick(level,&mut speech_hold);
                    if self.audio.silent(){
                        frame.fill(0.);
                        level=0.;
                    }else if let Ok(mut sound)=self.clip.try_lock(){
                        if mix::Sound::mix(&mut sound,&mut frame){level=mix::rms(&frame);}
                    }
                    self.audio.level.store(u32::from(meter(level)),Relaxed);
                    if level>0.012{
                        last_voice=Instant::now();
                        if activity.elapsed()>Duration::from_secs(10){self.wire.send("voice-activity",json!({}));activity=last_voice;}
                    }
                    let now=!self.audio.silent()&&last_voice.elapsed()<Duration::from_millis(320);
                    if now!=speaking{
                        speaking=now;
                        self.audio.speaking.store(now, Relaxed);
                        self.wire.send("voice-speaking",json!({"speaking":now}));
                    }
                    outgoing.send(&track, &frame, &self.audio).map_err(|_|"Opus could not encode audio.")?;
                }
            }
        }
        room.close().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrelated_errors_cannot_abort_a_pending_voice_join() {
        let pending = || {
            let call = Voice::test_call();
            call.state.lock().unwrap().joined = false;
            crate::App {
                call: Some(call),
                ..Default::default()
            }
        };
        let mut app = pending();
        app.packet("error-msg", &json!("Attachment too large"));
        assert_eq!(app.status, "Attachment too large");
        assert!(app.call.is_some());
        app.packet("voice-kicked", &json!({"channelCode":"00000002"}));
        assert!(app.call.is_some());
        app.packet("voice-channel-gone", &json!({"code":"00000001"}));
        assert!(app.call.is_none());
        for reason in [
            "Voice is full (4/4)",
            "You don't have permission to use voice chat",
            "This channel needs a role you do not hold",
        ] {
            let mut denied = pending();
            denied.packet("error-msg", &json!(reason));
            assert!(denied.call.is_none());
            assert_eq!(denied.status, reason);
        }
    }

    #[test]
    fn a_muted_caller_cannot_relight_from_a_stale_speaking_hint() {
        let mut call = Voice::test_call();
        let roster = |muted| json!({"channelCode":"00000001","users":[{"id":2,"username":"Robin","isMuted":muted}]});
        let hint = json!({"userId":2,"speaking":true});
        call.receive("voice-users-update", &roster(false));
        call.receive("voice-speaking", &hint);
        assert!(call.speaker_level(2).is_some());
        call.receive("voice-users-update", &roster(true));
        call.receive("voice-speaking", &hint);
        call.receive("voice-users-update", &roster(false));
        assert!(call.speaker_level(2).is_none());
        call.receive("voice-speaking", &hint);
        assert!(call.speaker_level(2).is_some());
        call.receive(
            "voice-user-left",
            &json!({"channelCode":call.code,"user":{"id":2}}),
        );
        assert!(call.speaker_level(2).is_none());
    }
}
