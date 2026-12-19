//! A call owns its audio devices, encoder and WebRTC peers. All signalling
//! travels on the authenticated Haven connection, outside the plugin runtime.
pub mod audio;
pub mod effects;
mod levels;
mod replay;
pub use levels::Level;
mod peer;
pub mod process;
mod reception;
pub mod recording;
pub mod screen;
pub mod test_audio;
use crate::{
    protocol::{get_json, Command},
    s,
};
use audio::{Block, Controls, FRAME, RATE};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::Sender,
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use webrtc::media::Sample;

#[derive(Clone)]
struct Wire {
    local_id: i64,
    code: String,
    tx: Sender<Command>,
}
impl Wire {
    fn send(&self, event: &'static str, mut body: Value) {
        body["code"] = json!(self.code);
        let _ = self.tx.send((event, body));
    }
}
#[derive(Clone, Default)]
pub struct Snapshot {
    pub joined: bool,
    pub relay: bool,
    pub error: String,
    pub warning: String,
    pub links: BTreeMap<i64, String>,
    pub last_sound: BTreeMap<i64, Instant>,
    pub quality: BTreeMap<i64, reception::Quality>,
    pub received: u64,
    pub audible: u64,
}
type Status = Arc<Mutex<Snapshot>>;
#[derive(Default, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Devices {
    pub input: process::Input,
    pub mic: String,
    pub output: String,
    /// An initial state only. Keep the older on-disk name so returning
    /// to an earlier version cannot silently enable the microphone.
    #[serde(rename = "listen_only", alias = "join_muted")]
    pub join_muted: bool,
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
type Clip = Arc<Mutex<VecDeque<f32>>>;
pub struct Voice {
    pub panel: crate::game::Pin,
    pub code: String,
    pub name: String,
    pub roster: Vec<Value>,
    speech: BTreeMap<i64, Instant>,
    pub screen: screen::Screens,
    pub audio: Arc<Controls>,
    levels_dirty: AtomicBool,
    wire: Wire,
    state: Status,
    incoming: mpsc::Sender<(String, Value)>,
    clip: Clip,
    pub start: Instant,
}
impl Drop for Voice {
    fn drop(&mut self) {
        self.audio.enable_clips(false);
        self.screen.stop();
        if !self.audio.stop.swap(true, Relaxed) {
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
        tx: Sender<Command>,
        devices: Devices,
        volume: u32,
    ) -> Self {
        let code = s(channel, "code").to_owned();
        let wire = Wire {
            local_id,
            code: code.clone(),
            tx,
        };
        let (screen, video) = screen::Screens::new(
            wire.clone(),
            channel["streams_enabled"] != 0 && channel["streams_enabled"] != false,
        );
        let audio = Arc::new(Controls::default());
        let levels = levels::Levels::load(&host, local_id);
        audio.mixer.lock().unwrap().levels = levels;
        audio.volume.store(volume.min(200), Relaxed);
        audio.mute.store(devices.join_muted, Relaxed);
        audio.push_mode.store(devices.input.push, Relaxed);
        audio.db.store(-90, Relaxed);
        audio.threshold.store(devices.input.threshold, Relaxed);
        *audio.input.lock().unwrap() = devices.input;
        let state = Status::default();
        let clip = Clip::default();
        let (incoming, rx) = mpsc::channel(512);
        let v = Self {
            panel: Default::default(),
            code,
            name: crate::title(channel),
            wire: wire.clone(),
            state: state.clone(),
            incoming,
            clip: clip.clone(),
            audio: audio.clone(),
            levels_dirty: AtomicBool::new(false),
            roster: vec![],
            speech: BTreeMap::new(),
            screen,
            start: Instant::now(),
        };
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
                        state: state.clone(),
                        wire: wire.clone(),
                        audio: audio.clone(),
                        devices,
                        video,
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
        self.audio.volume.store(volume.min(200), Relaxed);
        self.audio.push_mode.store(devices.input.push, Relaxed);
        *self.audio.input.lock().unwrap() = devices.input;
        if reopen {
            *self.audio.switch.lock().unwrap() = Some(devices.clone())
        }
    }
    pub fn joined(&self) -> bool {
        self.state.lock().unwrap().joined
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
        if !yes && self.audio.private() {
            return;
        }
        self.audio.mute.store(yes, Relaxed);
        if yes {
            self.stop_sound()
        }
        self.wire
            .send("voice-mute-state", json!({"muted":self.audio.silent()}));
    }
    pub fn deafen(&self, yes: bool) {
        self.audio.deaf.store(yes, Relaxed);
        if yes {
            self.stop_sound();
            self.audio.mixer.lock().unwrap().clear()
        }
        self.wire
            .send("voice-deafen-state", json!({"deafened":yes}));
        self.wire
            .send("voice-mute-state", json!({"muted":self.audio.silent()}));
    }
    pub fn stop_sound(&self) {
        self.clip.lock().unwrap().clear();
        self.audio.mixer.lock().unwrap().preview.clear()
    }
    pub fn play(&self, pcm: Vec<f32>) -> bool {
        if self.audio.silent() || !self.joined() {
            return false;
        }
        self.audio.mixer.lock().unwrap().preview = pcm.clone().into();
        *self.clip.lock().unwrap() = pcm.into();
        true
    }
    pub fn speaking(&self, id: i64, snap: &Snapshot) -> bool {
        if id == self.wire.local_id {
            return !self.audio.silent() && self.audio.speaking.load(Relaxed);
        }
        // Real decoded audio sustains the ring. The short server hint covers
        // the start of a phrase, even if the first packets arrive late.
        snap.last_sound
            .get(&id)
            .is_some_and(|t| t.elapsed() < Duration::from_millis(390))
            || self
                .speech
                .get(&id)
                .is_some_and(|t| t.elapsed() < Duration::from_millis(900))
    }
    pub fn receive(&mut self, event: &str, data: &Value) {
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
                if data["speaking"] == true && self.roster.iter().any(|v| v["id"] == id) {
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
                    .retain(|id, _| self.roster.iter().any(|user| user["id"] == *id));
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
            "voice-ice-candidate" | "voice-offer" | "voice-answer" | "renegotiate-screen" => {}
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
    state: Status,
    wire: Wire,
    audio: Arc<Controls>,
    devices: Devices,
    clip: Clip,
    rx: mpsc::Receiver<(String, Value)>,
    video: screen::Media,
}
impl Worker {
    async fn run(
        mut self,
        cfg: webrtc::peer_connection::configuration::RTCConfiguration,
    ) -> Result<(), String> {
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
        )?;
        let mut encoder = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip)
            .map_err(|_| "Opus could not start.")?;
        let _ = encoder.set_inband_fec(true);
        let _ = encoder.set_packet_loss_perc(8);
        let mut joined = false;
        let (capture, mut frames) = mpsc::channel::<Block>(5);
        let mut processor = process::Processor::default();
        let mut was_silent = self.audio.silent();
        let mut mic = None;
        let mut speaker = None;
        let mut speaking = false;
        let mut last_voice = Instant::now() - Duration::from_secs(1);
        let mut activity = last_voice;
        let mut ticks = tokio::time::interval(Duration::from_millis(20));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let start = Instant::now();
        if self.audio.stop.load(Relaxed) {
            return Ok(());
        }
        self.wire.send("voice-join", json!({"relay":0}));
        while !self.audio.stop.load(Relaxed) {
            tokio::select! {
                change=self.video.source.changed()=>{
                    if change.is_err() {break}
                    let source=self.video.source.borrow_and_update().clone();
                    if let Err(e)=room.set_share(source).await{self.state.lock().unwrap().warning=e;}
                }
                evt=self.rx.recv()=>{
                    let Some((name,data))=evt else{break};
                    match name.as_str(){
                        "voice-existing-users"=>{
                            let rate=data["voiceBitrate"].as_i64().filter(|v|*v>0).unwrap_or(48).clamp(6,256);
                            let _=encoder.set_bitrate(opus::Bitrate::Bits(rate as i32*1000));
                            if !simulation&&speaker.is_none(){
                                speaker=audio::output(self.audio.clone(),&self.devices.output).ok();
                                self.audio.output_fault.store(speaker.is_none(),Relaxed);
                            }
                            joined=true;
                            self.state.lock().unwrap().joined=true;
                            self.wire.send("voice-mute-state",json!({"muted":self.audio.silent()}));
                            if let Some(users)=data["users"].as_array(){
                                for u in users.iter().filter(|u|u["isBot"]!=true).take(48){
                                    if let Some(id)=u["id"].as_i64(){
                                        if let Err(e)=room.offer(id).await{self.state.lock().unwrap().warning=e;}
                                    }
                                }
                            }
                        }
                        "voice-offer"|"voice-answer"|"voice-ice-candidate" if joined=>{
                            if let Err(e)=room.signal(&name,&data).await{self.state.lock().unwrap().warning=e;}
                        }
                        "renegotiate-screen" if joined=>if let Some(id)=data["targetUserId"].as_i64(){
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
                    let requested=self.audio.switch.lock().unwrap().take();
                    if let Some(devices)=requested{
                        if !simulation{
                            if self.devices.mic!=devices.mic||self.audio.mic_fault.load(Relaxed){
                                drop(mic.take());
                                while frames.try_recv().is_ok(){}
                                self.audio.mic_fault.store(false,Relaxed);
                                processor=process::Processor::default();
                            }
                            if self.devices.output!=devices.output||self.audio.output_fault.load(Relaxed){
                                drop(speaker.take());
                                self.audio.output_fault.store(false,Relaxed);
                                speaker=audio::output(self.audio.clone(),&devices.output).ok();
                                if speaker.is_none(){self.audio.output_fault.store(true,Relaxed)}
                            }
                        }
                        self.devices=devices;
                    }
                    let silent=self.audio.silent();
                    if silent!=was_silent{
                        self.wire.send("voice-mute-state",json!({"muted":silent}));
                        was_silent=silent;
                    }
                    if silent {
                        if mic.take().is_some(){while frames.try_recv().is_ok(){}}
                    } else if mic.is_none()&&!simulation{
                        match audio::input(self.audio.clone(),capture.clone(),&self.devices.mic){
                            Ok(stream)=>mic=Some(stream),
                            Err(_)=>{
                                self.audio.mic_fault.store(true,Relaxed);
                                self.wire.send("voice-mute-state",json!({"muted":true}));
                            }
                        }
                    }
                    let mut frame=frames.try_recv().unwrap_or([0.;FRAME]);
                    #[cfg(test)]
                    if simulation{for (i,x) in frame.iter_mut().enumerate(){*x=0.15*(std::f32::consts::TAU*500.*i as f32/RATE as f32).sin()}}
                    processor.render(&mut frame,&self.audio,false);
                    if self.audio.silent(){
                        frame.fill(0.);
                    }else if let Ok(mut sound)=self.clip.try_lock(){
                        for x in &mut frame{
                            let Some(extra)=sound.pop_front() else{break};
                            *x=(*x+extra).clamp(-1.,1.);
                        }
                    }
                    let level=(frame.iter().map(|x|x*x).sum::<f32>()/FRAME as f32).sqrt();
                    self.audio.level.store((level*500.).min(100.) as u32,Relaxed);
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
                    let encoded=encoder.encode_vec_float(&frame,1500).map_err(|_|"Opus could not encode audio.")?;
                    let sample=Sample{data:bytes::Bytes::from(encoded),duration:Duration::from_millis(20),..Default::default()};
                    if !self.audio.stop.load(Relaxed){let _=track.write_sample(&sample).await;}
                }
            }
        }
        drop(mic);
        drop(speaker);
        room.close().await;
        Ok(())
    }
}
