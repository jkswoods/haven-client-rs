//! Local feedback for real state changes and acknowledged actions.
mod alerts;
mod cues;
mod events;
mod output;
mod speech;
mod ui;
use crate::{configuration, App};
pub use cues::Cue;
use cues::Group;
pub(crate) use events::mentions;
pub use events::Feedback;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    time::{Duration, Instant},
};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Options {
    enabled: bool,
    desktop: bool,
    channel_alerts: bool,
    speech: bool,
    volume: u8,
    disabled: BTreeSet<Group>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            enabled: true,
            desktop: false,
            channel_alerts: false,
            speech: false,
            volume: 55,
            disabled: BTreeSet::from([Group::Channels]),
        }
    }
}
impl Options {
    fn load() -> Self {
        let mut value: Self = fs::read(configuration().join("sounds.json"))
            .ok()
            .filter(|b| b.len() <= 16384)
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        value.volume = value.volume.min(100);
        value
    }
    fn save(&self) -> std::io::Result<()> {
        let root = configuration();
        fs::create_dir_all(&root)?;
        let tmp = root.join("sounds.json.tmp");
        fs::write(&tmp, serde_json::to_vec(self)?)?;
        fs::rename(tmp, root.join("sounds.json"))
    }
    fn permits(&self, cue: Cue) -> bool {
        self.enabled && self.volume > 0 && !self.disabled.contains(&cue.group())
    }
}

#[derive(Default)]
struct Timing {
    groups: HashMap<Group, Instant>,
    last: Option<(Cue, Instant)>,
}
impl Timing {
    fn allow(&mut self, cue: Cue, now: Instant) -> bool {
        if let Some((recent, at)) = self.last {
            // Do not let a busy chat interrupt a call control or ringtone.
            let guard = if recent == Cue::Incoming { 825 } else { 285 };
            if now.duration_since(at) < Duration::from_millis(guard)
                && recent.priority() > cue.priority()
                && cue.priority() < 5
            {
                return false;
            }
        }
        let interval = match cue.group() {
            Group::Channels => 3200,
            Group::Inbox => 1300,
            Group::Guests => 650,
            Group::Incoming => 3500,
            Group::Sending => 260,
            Group::Connection if cue == Cue::Error => 950,
            _ => 0,
        };
        if self
            .groups
            .get(&cue.group())
            .is_some_and(|t| now.duration_since(*t) < Duration::from_millis(interval))
        {
            return false;
        }
        self.groups.insert(cue.group(), now);
        self.last = Some((cue, now));
        true
    }
}
pub struct Notifications {
    banners: alerts::Banners,
    quiet: bool,
    prefs: Options,
    speech: speech::Speech,
    selected: HashMap<Group, Cue>,
    player: output::Player,
    timing: Timing,
    dirty: bool,
    failed: bool,
}
impl Default for Notifications {
    fn default() -> Self {
        Self {
            banners: Default::default(),
            quiet: false,
            prefs: Options::load(),
            speech: Default::default(),
            selected: Default::default(),
            player: Default::default(),
            timing: Default::default(),
            dirty: false,
            failed: false,
        }
    }
}
impl Notifications {
    pub fn update<'a>(&mut self, apps: impl Iterator<Item = &'a mut App>) {
        let mut best = None;
        let mut quiet = false;
        for app in apps {
            quiet |= app.prefs.streamer || app.call.as_ref().is_some_and(|c| c.audio.unavailable());
            app.notice_changes();
            if app.prefs.streamer {
                app.feedback.silence();
            }
            for cue in app.feedback.drain() {
                if self.prefs.permits(cue)
                    && best
                        .as_ref()
                        .is_none_or(|(other, _): &(Cue, String)| other.priority() < cue.priority())
                {
                    best = Some((cue, app.devices.devices.output.clone()));
                }
            }
        }
        if quiet && !self.quiet {
            self.player.stop();
        }
        self.quiet = quiet;
        if quiet {
            return;
        }
        if let Some((cue, device)) = best {
            if self.timing.allow(cue, Instant::now()) {
                self.player.play(&device, cue, self.prefs.volume);
            }
        }
    }
}

#[test]
fn preferences_and_throttling() {
    let mut options = Options::default();
    assert!(!options.permits(Cue::Message));
    assert!(options.permits(Cue::Mention));
    options.disabled.insert(Group::Microphone);
    let store = serde_json::to_vec(&options).unwrap();
    let mut read: Options = serde_json::from_slice(&store).unwrap();
    assert!(!read.permits(Cue::Unmute) && read.permits(Cue::Direct));
    read.enabled = false;
    assert!(Cue::ALL.iter().all(|c| !read.permits(*c)));
    let mut rate = Timing::default();
    let start = Instant::now();
    assert!(rate.allow(Cue::Message, start));
    assert!(rate.allow(Cue::Mention, start));
    assert!(!rate.allow(Cue::Direct, start + Duration::from_millis(850)));
    assert!(rate.allow(Cue::Incoming, start + Duration::from_secs(1)));
    assert!(!rate.allow(Cue::Direct, start + Duration::from_millis(1520)));
    assert!(rate.allow(Cue::Join, start + Duration::from_millis(1525)));
    assert!(rate.allow(Cue::Mute, start + Duration::from_millis(1526)));
    assert!(rate.allow(Cue::Unmute, start + Duration::from_millis(1710)));
}

#[test]
fn streamer_drops_pending_cues_on_all_servers() {
    let mut notifications = Notifications::default();
    let mut apps = [App::default(), App::default()];
    for app in &mut apps {
        app.prefs.streamer = true;
        app.feedback.queue(Cue::Mention);
        app.feedback.queue(Cue::Direct);
    }
    notifications.update(apps.iter_mut());
    assert!(notifications.quiet);
    for app in &mut apps {
        assert_eq!(app.feedback.drain().count(), 0);
        app.prefs.streamer = false;
    }
    notifications.update(apps.iter_mut());
    assert!(!notifications.quiet);
}
