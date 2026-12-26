//! Private audio output for chat attachments and drafts. The output worker
//! never owns a call, a microphone, a socket sender or a filesystem path.
use crate::{
    eg,
    voice::audio::{Controls, LocalFile, RATE},
};
use std::{
    cell::Cell,
    sync::{atomic::Ordering::Relaxed, mpsc, Arc, Mutex},
    time::Duration,
};

#[derive(Clone, PartialEq, Eq)]
pub enum Key {
    Message(i64, String),
    Draft,
    Preview,
}

#[derive(Clone, Copy)]
pub enum Button {
    Toggle,
    Seek(f32),
    Stop,
}

pub struct Overview {
    pub duration: f32,
    pub peaks: Vec<f32>,
}
impl Overview {
    fn new(pcm: &[f32]) -> Self {
        let peaks = pcm
            .chunks(pcm.len().div_ceil(512).max(1))
            .map(|chunk| {
                chunk
                    .iter()
                    .map(|v| v.abs())
                    .fold(0., f32::max)
                    .min(1.)
                    .sqrt()
            })
            .collect();
        Self {
            duration: pcm.len() as f32 / RATE as f32,
            peaks,
        }
    }
}

pub struct Active {
    pub key: Key,
    pub name: String,
    pub seen: Cell<u64>,
    pub overview: Option<Overview>,
    pub error: Option<String>,
    speaker: Arc<Controls>,
    responses: mpsc::Receiver<Result<Overview, String>>,
    thread: std::thread::Thread,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.speaker.stop.store(true, Relaxed);
        self.thread.unpark();
    }
}
impl Active {
    pub fn position(&self) -> (f32, bool) {
        let mixer = self.speaker.mixer.lock().unwrap();
        mixer
            .local
            .as_ref()
            .map(|f| (f.position as f32 / RATE as f32, f.playing))
            .unwrap_or_default()
    }
    fn adjust(&self, button: Button) {
        let mut mixer = self.speaker.mixer.lock().unwrap();
        if let Some(file) = mixer.local.as_mut() {
            match button {
                Button::Toggle => file.play_pause(),
                Button::Seek(value) => file.seek(value),
                Button::Stop => return,
            }
            self.thread.unpark();
        }
    }
}

#[derive(Default)]
pub struct Player {
    pub active: Option<Active>,
    serial: Arc<Mutex<()>>,
}

impl Player {
    pub fn stop(&mut self) {
        self.active = None;
    }
    pub fn stop_key(&mut self, key: &Key) {
        if self.track(key).is_some() {
            self.stop()
        }
    }
    pub fn track(&self, key: &Key) -> Option<&Active> {
        self.active.as_ref().filter(|file| &file.key == key)
    }
    pub fn tick(&mut self, ctx: &eg::Context) {
        let Some(file) = self.active.as_mut() else {
            return;
        };
        for response in file.responses.try_iter() {
            match response {
                Ok(overview) => file.overview = Some(overview),
                Err(err) => {
                    file.error = Some(err);
                    file.overview = None;
                }
            }
        }
        if file.error.is_none() && (file.overview.is_none() || file.position().1) {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }
    pub fn act(&mut self, key: &Key, action: Button) -> bool {
        if matches!(action, Button::Stop) {
            self.stop_key(key);
            return true;
        }
        let Some(file) = self.track(key) else {
            return false;
        };
        if file.error.is_some() {
            return false;
        }
        file.adjust(action);
        true
    }
    pub fn play(
        &mut self,
        ctx: &eg::Context,
        key: Key,
        name: String,
        output: String,
        source: impl FnOnce() -> Result<Vec<f32>, String> + Send + 'static,
    ) {
        self.stop();
        let speaker = Arc::new(Controls::default());
        speaker.volume.store(85, Relaxed);
        let controls = speaker.clone();
        let serial = self.serial.clone();
        let (send, responses) = mpsc::channel();
        let wake = ctx.clone();
        let thread = std::thread::spawn(move || {
            let run = || -> Result<(), String> {
                // Even repeated clicks cannot start parallel downloads or
                // let a slow, cancelled decode unexpectedly begin playback.
                let guard = serial.lock().map_err(|_| "Audio worker unavailable.")?;
                if controls.stop.load(Relaxed) {
                    return Ok(());
                }
                let pcm = source()?;
                if controls.stop.load(Relaxed) {
                    return Ok(());
                }
                if pcm.is_empty() {
                    return Err("No audio found in this attachment.".into());
                }
                let overview = Overview::new(&pcm);
                controls.mixer.lock().unwrap().local = Some(LocalFile {
                    samples: pcm,
                    position: 0,
                    playing: true,
                });
                drop(guard);
                if send.send(Ok(overview)).is_err() {
                    return Ok(());
                }
                wake.request_repaint();
                #[cfg(test)]
                {
                    // Unit and loopback tests inspect the decoded buffer without
                    // opening the machine's physical speaker.
                    let _ = output;
                    Ok(())
                }
                #[cfg(not(test))]
                pump(&controls, &output)
            };
            if let Err(message) = run() {
                let _ = send.send(Err(message));
                wake.request_repaint();
            }
        });
        self.active = Some(Active {
            key,
            name,
            speaker,
            responses,
            overview: None,
            error: None,
            seen: Cell::new(ctx.cumulative_pass_nr()),
            thread: thread.thread().clone(),
        });
    }
}

#[cfg(not(test))]
pub(crate) fn pump(controls: &Arc<Controls>, output: &str) -> Result<(), String> {
    use std::time::Instant;
    let mut stream = None;
    let mut last = Instant::now();
    while !controls.stop.load(Relaxed) {
        if controls.output_fault.load(Relaxed) {
            return Err("Output device disconnected.".into());
        }
        let playing = controls
            .mixer
            .lock()
            .unwrap()
            .local
            .as_ref()
            .is_some_and(|f| f.playing);
        if playing {
            if stream.is_none() {
                stream = Some(crate::voice::audio::output(controls.clone(), output)?);
            }
            last = Instant::now();
        } else if last.elapsed() > Duration::from_millis(300) {
            // Keep decoded samples for replay without holding an idle device.
            stream = None;
        }
        if stream.is_none() {
            std::thread::park()
        } else {
            std::thread::park_timeout(Duration::from_millis(140));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    #[test]
    fn replacing_an_unfinished_download_never_starts_it_later() {
        let ctx = eg::Context::default();
        let mut player = Player::default();
        let (signal, ready) = mpsc::channel();
        let (finish, wait) = mpsc::channel();
        player.play(
            &ctx,
            Key::Preview,
            "first".into(),
            String::new(),
            move || {
                signal.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(2)).unwrap();
                Ok(vec![0.6; 4800])
            },
        );
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        let first = player.active.as_ref().unwrap().speaker.clone();
        player.play(&ctx, Key::Draft, "second".into(), String::new(), || {
            Ok(vec![0.3; 48000])
        });
        finish.send(()).unwrap();
        let started = Instant::now();
        loop {
            player.tick(&ctx);
            if player.active.as_ref().unwrap().overview.is_some() {
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(3));
            std::thread::yield_now();
        }
        assert!(first.stop.load(Relaxed));
        assert!(first.mixer.lock().unwrap().local.is_none());
        let file = player.track(&Key::Draft).unwrap();
        assert_eq!(file.overview.as_ref().unwrap().duration, 1.);
        assert!(file.overview.as_ref().unwrap().peaks.len() <= 512);
        assert_eq!(file.position(), (0., true));
        player.act(&Key::Draft, Button::Seek(0.5));
        player.act(&Key::Draft, Button::Toggle);
        assert_eq!(player.track(&Key::Draft).unwrap().position(), (0.5, false));
        player.act(&Key::Draft, Button::Stop);
        assert!(player.active.is_none());
    }
}
