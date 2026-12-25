//! Screen sound follows Watch, independent of the sharer's microphone. Only
//! a server-announced MediaStream ID can route a track here. Never infer
//! "game" from the order of arrival of two audio tracks.
use super::{Controls, Level, Mixer, Relaxed, VecDeque, FRAME};
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::voice) struct Streams {
    announced: BTreeMap<i64, String>,
    paired: BTreeMap<i64, Vec<String>>,
    selected: Option<(i64, String)>,
    level: Level,
    trim: Level,
    samples: VecDeque<f32>,
    ready: bool,
}

impl Streams {
    pub(in crate::voice) fn roster(&mut self, ids: BTreeMap<i64, String>) {
        self.announced = ids;
        if self
            .selected
            .as_ref()
            .is_some_and(|(id, name)| self.announced.get(id) != Some(name))
        {
            self.stop();
        }
    }

    pub(in crate::voice) fn announced(&self, id: i64, stream: &str) -> bool {
        !stream.is_empty() && self.announced.get(&id).is_some_and(|s| s == stream)
    }

    // A second audio track paired with video may arrive before Haven's
    // roster. Keep it out of the microphone path. Playback still requires
    // the exact server-provided stream ID and an explicit Watch selection.
    pub(in crate::voice) fn pair(&mut self, id: i64, streams: Vec<String>) {
        if streams.is_empty() {
            self.paired.remove(&id);
        } else {
            self.paired.insert(id, streams);
        }
    }

    pub(in crate::voice) fn separate(&self, id: i64, stream: &str) -> bool {
        self.announced(id, stream)
            || self
                .paired
                .get(&id)
                .is_some_and(|ids| ids.iter().any(|s| s == stream))
    }

    pub(in crate::voice) fn stop(&mut self) {
        self.selected = None;
        self.flush();
    }

    pub(super) fn remove(&mut self, id: i64) {
        self.announced.remove(&id);
        self.paired.remove(&id);
        if self.selected.as_ref().is_some_and(|s| s.0 == id) {
            self.stop();
        }
    }

    pub(super) fn set_level(&mut self, id: i64, level: Level) {
        if self.selected.as_ref().is_some_and(|s| s.0 == id) {
            self.level = level;
            if level.silent() {
                self.flush();
            }
        }
    }

    pub(in crate::voice) fn adjust(&mut self, trim: Level) {
        self.trim = trim;
        if trim.silent() {
            self.flush();
        }
    }

    pub(super) fn flush(&mut self) {
        self.samples.clear();
        self.ready = false;
    }

    fn accepts(&self, id: i64, stream: &str) -> bool {
        !self.level.silent()
            && !self.trim.silent()
            && self
                .selected
                .as_ref()
                .is_some_and(|(who, name)| *who == id && name == stream)
    }

    fn buffer(&mut self, input: &[f32]) {
        self.samples.extend(input);
        if self.samples.len() > FRAME * 10 {
            self.samples.drain(..self.samples.len() - FRAME * 4);
        }
        self.ready |= self.samples.len() >= FRAME * 2;
    }

    pub(super) fn mix(&mut self, output: &mut [f32]) {
        if !self.ready {
            return;
        }
        let gain = self.level.gain() * self.trim.gain().min(1.);
        let n = output.len().min(self.samples.len());
        for (out, sample) in output.iter_mut().zip(self.samples.drain(..n)) {
            *out += gain * sample;
        }
        self.ready = n == output.len();
    }

    #[cfg(test)]
    pub(in crate::voice) fn buffered(&self) -> &VecDeque<f32> {
        &self.samples
    }
}

impl Mixer {
    pub(in crate::voice) fn watch_audio(&mut self, id: i64, stream: &str) {
        if self
            .shared
            .selected
            .as_ref()
            .is_some_and(|(who, name)| *who == id && name == stream)
        {
            return;
        }
        self.shared.stop();
        self.shared.trim = Level::default();
        if self.shared.announced(id, stream) {
            self.shared.level = self.level(id);
            self.shared.selected = Some((id, stream.into()));
        }
    }
}

impl Controls {
    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    pub(crate) fn check_browser_audio(&self, scenario: &str, watching: bool) {
        let mix = self.mixer.lock().unwrap();
        let mic = mix.loopback_samples();
        let game: Vec<_> = mix.shared.buffered().iter().copied().collect();
        drop(mix);
        if !watching {
            assert!(
                game.is_empty(),
                "{scenario} buffered game sound with no viewer"
            );
        }
        // The page sends two continuous tones, one per Opus track.
        for (samples, hz, other) in [(mic, 740., 330.), (game, 330., 740.)]
            .into_iter()
            .take(1 + usize::from(watching))
        {
            let power = |f: f32| {
                let mut re = 0.;
                let mut im = 0.;
                for (i, &x) in samples.iter().rev().take(2 * FRAME).enumerate() {
                    let (s, c) =
                        (std::f32::consts::TAU * f * i as f32 / super::RATE as f32).sin_cos();
                    re += c * x;
                    im += s * x;
                }
                re * re + im * im
            };
            assert!(
                power(hz) > 10. && power(hz) > 4. * power(other),
                "{scenario} wrong audio track at {hz} Hz"
            );
        }
    }

    // Check before decoding, then again under the mixer lock before
    // enqueueing. Stop watching or deafen can happen between those steps.
    pub(in crate::voice) fn screen_audio(&self, id: i64, stream: &str, samples: &[f32]) -> bool {
        let mut mix = self.mixer.lock().unwrap();
        if self.deaf.load(Relaxed)
            || self.stop.load(Relaxed)
            || self.output_fault.load(Relaxed)
            || !mix.shared.accepts(id, stream)
        {
            return false;
        }
        if !samples.is_empty() {
            mix.shared.buffer(samples);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowering_game_sound_leaves_voice_intact_and_muting_discards_buffered_sound() {
        let audio = Controls::default();
        let mut out = [0.; FRAME * 3];
        {
            let mut mix = audio.mixer.lock().unwrap();
            mix.shared.roster([(3, "screen".into())].into());
            mix.watch_audio(3, "screen");
            mix.shared.adjust(Level {
                volume: 25,
                muted: false,
            });
            mix.push(3, &[0.2; FRAME * 4]);
        }
        assert!(audio.screen_audio(3, "screen", &[0.4; FRAME * 4]));
        let mut mix = audio.mixer.lock().unwrap();
        // Reselecting the same tile should not make an audible gap.
        mix.watch_audio(3, "screen");
        mix.mix_into(&mut out);
        assert!(out.iter().all(|sample| (*sample - 0.3).abs() < 0.0001));
        assert!(!mix.shared.samples.is_empty());
        mix.shared.adjust(Level {
            volume: 25,
            muted: true,
        });
        assert!(mix.shared.samples.is_empty());
        assert!(!mix.shared.accepts(3, "screen"));
        assert_eq!(mix.level(3), Level::default());
        mix.set_level(
            3,
            Level {
                volume: 75,
                muted: true,
            },
        );
        mix.shared.adjust(Level::default());
        assert!(!mix.shared.accepts(3, "screen"));
    }

    #[test]
    fn browser_sound_obeys_watch_mute_and_levels_and_never_enters_voice_clips() {
        let audio = Controls::default();
        audio.enable_clips(true);
        let game = [0.4; FRAME * 4];
        let level = |muted| Level { volume: 50, muted };
        let mut out = [0.; FRAME * 3];
        audio
            .mixer
            .lock()
            .unwrap()
            .shared
            .roster([(2, "game".into())].into());
        assert!(!audio.screen_audio(2, "game", &game));
        {
            let mut mix = audio.mixer.lock().unwrap();
            mix.set_level(2, level(false));
            mix.watch_audio(2, "game");
            mix.push(2, &[0.2; FRAME * 4]);
        }
        assert!(!audio.screen_audio(2, "mic", &game));
        assert!(!audio.screen_audio(3, "game", &game));
        assert!(audio.screen_audio(2, "game", &game));
        audio.mixer.lock().unwrap().mix_into(&mut out);
        assert!(out.iter().all(|x| (*x - 0.3).abs() < 0.0001));
        assert!(audio
            .recent_audio()
            .unwrap()
            .iter()
            .all(|x| (*x - 0.1).abs() < 0.0001));
        audio.mixer.lock().unwrap().set_level(2, level(true));
        assert!(!audio.screen_audio(2, "game", &game));
        {
            let mut mix = audio.mixer.lock().unwrap();
            mix.set_level(2, level(false));
            mix.mix_into(&mut out);
            assert!(out.iter().all(|x| *x == 0.));
        }
        for fault in [&audio.deaf, &audio.output_fault, &audio.stop] {
            fault.store(true, Relaxed);
            assert!(!audio.screen_audio(2, "game", &game));
            fault.store(false, Relaxed);
        }
        for _ in 0..16 {
            assert!(audio.screen_audio(2, "game", &game));
        }
        let mut mix = audio.mixer.lock().unwrap();
        assert!(mix.shared.samples.len() <= 10 * FRAME);
        mix.shared.stop();
        mix.mix_into(&mut out);
        assert!(out.iter().all(|x| *x == 0.));
    }
}
