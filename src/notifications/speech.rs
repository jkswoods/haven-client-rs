//! Optional speech for live Haven /tts messages. No backlog or remote
//! service. A new request replaces the last utterance on this device.
use super::*;
use crate::{eg, flag, s, Value};

struct Playing {
    speaker: native::Speaker,
    at: Instant,
    session: u64,
    channel: String,
    message: i64,
    volume: u8,
}
#[derive(Default)]
pub(super) struct Speech {
    active: Option<Playing>,
    last: Option<Instant>,
    pub failed: bool,
}

fn readable(m: &Value) -> Option<String> {
    if !flag(m, "tts")
        || flag(m, "silent")
        || crate::dm::protected(m)
        || crate::messages::temporary(m)
        || crate::messages::sensitive(m)
    {
        return None;
    }
    let content = s(m, "content").trim();
    if content.is_empty() || content.contains("||") {
        return None;
    }
    let author = crate::people::display(m);
    let text = if author.is_empty() {
        content.to_string()
    } else {
        format!("{author} says {content}")
    };
    // Provide plain text even on speech engines with embedded markup support.
    Some(
        text.chars()
            .take(500)
            .map(|c| {
                if c.is_control() || matches!(c, '[' | ']' | '<' | '>' | '@') {
                    ' '
                } else {
                    c
                }
            })
            .collect(),
    )
}
fn can_read(app: &App, prefs: &Options) -> bool {
    !app.prefs.streamer
        && prefs.speech
        && prefs.enabled
        && prefs.volume > 0
        && app.connected
        && app.retry.is_none()
        && app.feedback.focused
        && !app.nav.current_slice
        && app.identity["status"] != "dnd"
        && app.active["code"].is_string()
        && !flag(&app.active, "is_dm")
        && (!flag(&app.active, "is_nsfw") || app.nav.nsfw)
        && app.note.is_none()
        && !app.board.open
        && !app.devices.open
        && app.call.as_ref().is_none_or(|v| {
            !v.audio.deaf.load(std::sync::atomic::Ordering::Relaxed)
                && !v.audio.private()
                && !v.audio.unavailable()
        })
}
impl Notifications {
    pub fn read_speech(&mut self, ctx: &eg::Context, app: &mut App) {
        let requested = app.feedback.speech.take();
        let stop = std::mem::take(&mut app.feedback.stop_speech);
        let state = &mut self.speech;
        if stop || !can_read(app, &self.prefs) {
            state.active = None;
            return;
        }
        if state.active.as_mut().is_some_and(|a| {
            a.session != app.session_id.0
                || app.active["code"] != a.channel
                || a.volume != self.prefs.volume
                || a.at.elapsed() > Duration::from_secs(75)
                || a.at.elapsed() > Duration::from_millis(400) && !a.speaker.speaking()
                || !app
                    .messages
                    .iter()
                    .rev()
                    .any(|m| m["id"] == a.message && !crate::messages::sensitive(m))
        }) {
            state.active = None;
        }
        if let Some((message, text)) = requested
            .filter(|_| {
                state
                    .last
                    .is_none_or(|v| v.elapsed() >= Duration::from_millis(750))
            })
            .and_then(|id| {
                Some((
                    id,
                    readable(app.messages.iter().rev().find(|m| m["id"] == id)?)?,
                ))
            })
        {
            state.active = None;
            state.last = Some(Instant::now());
            state.active = native::Speaker::start(text, self.prefs.volume).map(|speaker| Playing {
                speaker,
                at: Instant::now(),
                session: app.session_id.0,
                channel: s(&app.active, "code").to_owned(),
                message,
                volume: self.prefs.volume,
            });
            state.failed = state.active.is_none();
        }
        if state.active.is_some() {
            ctx.request_repaint_after(Duration::from_millis(350));
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use objc2::rc::Retained;
    use objc2_avf_audio::{AVSpeechBoundary, AVSpeechSynthesizer, AVSpeechUtterance};
    use objc2_foundation::NSString;
    pub struct Speaker(Retained<AVSpeechSynthesizer>);
    impl Speaker {
        pub fn start(text: String, volume: u8) -> Option<Self> {
            // SAFETY: Both objects are created and used on the UI thread.
            // The plain-string constructor does not interpret SSML.
            unsafe {
                let engine = AVSpeechSynthesizer::new();
                let speech =
                    AVSpeechUtterance::speechUtteranceWithString(&NSString::from_str(&text));
                speech.setVolume(f32::from(volume.min(100)) / 100.);
                engine.speakUtterance(&speech);
                Some(Self(engine))
            }
        }
        pub fn speaking(&mut self) -> bool {
            // SAFETY: The synthesizer is retained for this entire call.
            unsafe { self.0.isSpeaking() }
        }
    }
    impl Drop for Speaker {
        fn drop(&mut self) {
            // SAFETY: Stop our own retained synthesizer before releasing it.
            unsafe {
                self.0.stopSpeakingAtBoundary(AVSpeechBoundary::Immediate);
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod native {
    use windows::{
        core::PCWSTR,
        Win32::{
            Media::Speech::{
                ISpVoice, SpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK, SPRS_DONE,
                SPVOICESTATUS,
            },
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                COINIT_APARTMENTTHREADED,
            },
        },
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: Constructed only after a successful CoInitializeEx.
            unsafe {
                CoUninitialize();
            }
        }
    }
    pub struct Speaker {
        voice: ISpVoice,
        _apartment: Apartment,
    }
    impl Speaker {
        pub fn start(text: String, volume: u8) -> Option<Self> {
            let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
            // SAFETY: All calls stay on the UI thread, including Drop. SAPI
            // copies the terminated string for asynchronous playback.
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
                let apartment = Apartment;
                let voice: ISpVoice =
                    CoCreateInstance(&SpVoice, None, CLSCTX_INPROC_SERVER).ok()?;
                voice.SetVolume(u16::from(volume.min(100))).ok()?;
                voice
                    .Speak(
                        PCWSTR(wide.as_ptr()),
                        (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32,
                        None,
                    )
                    .ok()?;
                Some(Self {
                    voice,
                    _apartment: apartment,
                })
            }
        }
        pub fn speaking(&mut self) -> bool {
            let mut status = SPVOICESTATUS::default();
            // SAFETY: The status buffer is valid and no bookmark is requested.
            unsafe {
                self.voice
                    .GetStatus(&mut status, std::ptr::null_mut())
                    .is_ok()
                    && status.dwRunningState != SPRS_DONE.0 as u32
            }
        }
    }
    impl Drop for Speaker {
        fn drop(&mut self) {
            // SAFETY: A null utterance with PURGEBEFORESPEAK means stop.
            // The COM interface drops before the apartment guard.
            unsafe {
                let _ = self
                    .voice
                    .Speak(PCWSTR::null(), SPF_PURGEBEFORESPEAK.0 as u32, None);
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod native {
    use std::{
        io::Write,
        path::Path,
        process::{Child, Command, Stdio},
    };
    pub struct Speaker(Child);
    impl Speaker {
        pub fn start(text: String, volume: u8) -> Option<Self> {
            let binary = ["/usr/bin/espeak-ng", "/usr/bin/espeak"]
                .into_iter()
                .find(|s| Path::new(s).is_file())?;
            let mut output = Self(
                Command::new(binary)
                    .args(["--stdin", "-a", &volume.to_string()])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok()?,
            );
            output.0.stdin.take()?.write_all(text.as_bytes()).ok()?;
            Some(output)
        }
        pub fn speaking(&mut self) -> bool {
            matches!(self.0.try_wait(), Ok(None))
        }
    }
    impl Drop for Speaker {
        fn drop(&mut self) {
            if self.speaking() {
                let _ = self.0.kill();
            }
            let _ = self.0.wait();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn speech_is_opt_in_focused_and_only_reads_ordinary_channel_posts() {
        let mut app = App {
            connected: true,
            active: json!({"code":"a"}),
            ..Default::default()
        };
        app.feedback.focused = true;
        let mut prefs = Options::default();
        assert!(!can_read(&app, &prefs));
        prefs.speech = true;
        assert!(can_read(&app, &prefs));
        app.active["is_dm"] = json!(1);
        assert!(!can_read(&app, &prefs));
        app.active["is_dm"] = json!(0);
        app.feedback.focused = false;
        assert!(!can_read(&app, &prefs));
        let mut msg = json!({"username":"Fox","content":"Hi @everyone [[test]] <tag>","tts":true});
        assert_eq!(
            readable(&msg).unwrap(),
            "Fox says Hi  everyone   test    tag "
        );
        msg["content"] = json!("a".repeat(900));
        assert_eq!(readable(&msg).unwrap().len(), 500);
        msg["silent"] = json!(true);
        assert!(readable(&msg).is_none());
        msg["silent"] = json!(false);
        msg["destruct_at"] = json!("2027-01-02T12:00:00Z");
        assert!(readable(&msg).is_none());
        msg["destruct_at"] = Value::Null;
        msg["content"] = json!("||secret||");
        assert!(readable(&msg).is_none());
    }
}
