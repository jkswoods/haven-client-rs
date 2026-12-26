//! One replaceable, silent OS alert. Only fixed strings and a disposable
//! click token reach the platform. Opening Haven never selects a conversation,
//! marks anything read or answers a call.
use super::{Cue, Notifications};
use crate::{eg, flag, App};
use std::{
    sync::{
        atomic::{AtomicU64, AtomicU8, Ordering::Relaxed},
        Mutex,
    },
    time::{Duration, Instant},
};
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
use mac::Driver;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux::Driver;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows::Driver;
#[cfg(test)]
mod tests;

const READY: u8 = 1;
const DENIED: u8 = 2;
const UNAVAILABLE: u8 = 3;
const CLICK: u8 = 4;
const DISPLAY_ONLY: u8 = 5;
static STATUS: AtomicU8 = AtomicU8::new(0);
static CLICKED: AtomicU64 = AtomicU64::new(0);
static NEXT: AtomicU64 = AtomicU64::new(1);
static WINDOW: Mutex<Option<eg::Context>> = Mutex::new(None);

extern "C" fn feedback(event: u8, token: u64) {
    if event == CLICK {
        CLICKED.store(token, Relaxed);
    } else {
        STATUS.store(event, Relaxed);
    }
    if let Ok(window) = WINDOW.lock() {
        if let Some(ctx) = window.as_ref() {
            ctx.request_repaint_of(eg::ViewportId::ROOT);
        }
    }
}
pub(super) fn status() -> Option<&'static str> {
    match STATUS.load(Relaxed) {
        READY => None,
        DENIED => Some("Allow notifications for Haven Native in system settings."),
        UNAVAILABLE => Some(if cfg!(target_os = "macos") {
            "Open the installed Haven Native.app and check notification permissions."
        } else if cfg!(target_os = "windows") {
            "Use the Windows installer and check notification permissions."
        } else {
            "The desktop notification service is unavailable."
        }),
        DISPLAY_ONLY => Some("Your desktop can show alerts but does not support opening them."),
        _ => Some("Checking system permissions…"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Banner {
    token: u64,
    text: &'static str,
}
pub(super) struct Signal {
    room: String,
    sender: i64,
    cue: Cue,
}
impl Signal {
    pub(super) fn offer(slot: &mut Option<Self>, cue: Cue, code: &str, sender: i64) {
        if sender > 0
            && !code.is_empty()
            && slot
                .as_ref()
                .is_none_or(|s| s.cue.priority() <= cue.priority())
        {
            *slot = Some(Self {
                room: code.into(),
                sender,
                cue,
            });
        }
    }
    fn text(&self) -> &'static str {
        match self.cue {
            Cue::Incoming => "Incoming call",
            Cue::Direct => "New direct message",
            Cue::Reply => "Someone replied to you",
            Cue::Mention => "Someone mentioned you",
            _ => "New channel activity",
        }
    }
    fn live(&self, app: &App, all: bool) -> bool {
        if !app.connected
            || app.retry.is_some()
            || app.identity["status"] == "dnd"
            || app.prefs.streamer
            || !all && self.cue == Cue::Message
        {
            return false;
        }
        let Some(ch) = app.channels.iter().find(|c| c["code"] == self.room) else {
            return false;
        };
        if flag(ch, "is_nsfw") || app.feedback.quiet_for(ch, self.sender, self.cue) {
            return false;
        }
        if self.cue == Cue::Incoming {
            return app.call.is_none()
                && !app.nav.other_voice
                && app.feedback.incoming().is_some_and(|r| r.code == self.room);
        }
        ch["unreadCount"].as_u64().is_some_and(|n| n > 0)
    }
}
struct Current {
    session: u64,
    signal: Signal,
    banner: Banner,
    shown: Instant,
}
#[derive(Default)]
pub(super) struct Banners {
    current: Option<Current>,
    driver: Option<Driver>,
}

impl Banners {
    fn decide<'a>(
        &mut self,
        apps: impl Iterator<Item = &'a mut App>,
        background: bool,
        all: bool,
        now: Instant,
    ) {
        let mut candidate = None;
        let mut live = false;
        let mut private = false;
        for app in apps {
            let session = app.session_id.0;
            private |= app.prefs.streamer || app.sharing_display();
            if let Some(old) = &self.current {
                if session == old.session {
                    live = now.saturating_duration_since(old.shown) < Duration::from_secs(120)
                        && old.signal.live(app, all);
                }
            }
            let Some(s) = app.feedback.banner.take() else {
                continue;
            };
            if background
                && s.live(app, all)
                && candidate.as_ref().is_none_or(|(_, other): &(u64, Signal)| {
                    other.cue.priority() < s.cue.priority()
                })
            {
                candidate = Some((session, s));
            }
        }
        if private {
            self.current = None;
            return;
        }
        if !live {
            self.current = None;
        }
        let Some((session, signal)) = candidate else {
            return;
        };
        if self.current.as_ref().is_some_and(|old| {
            old.signal.cue == Cue::Incoming
                || (old.signal.cue.priority() >= signal.cue.priority()
                    && now.saturating_duration_since(old.shown) < Duration::from_secs(4))
        }) {
            return;
        }
        let banner = Banner {
            token: NEXT.fetch_add(1, Relaxed),
            text: signal.text(),
        };
        self.current = Some(Current {
            session,
            signal,
            banner,
            shown: now,
        });
    }
}

impl Notifications {
    pub(crate) fn desktop_alerts<'a>(
        &mut self,
        ctx: &eg::Context,
        apps: impl Iterator<Item = &'a mut App>,
    ) -> bool {
        let state = &mut self.banners;
        if !self.prefs.desktop || cfg!(test) {
            for app in apps {
                app.feedback.banner = None;
            }
            if state.driver.take().is_some() {
                state.current = None;
                if let Ok(mut window) = WINDOW.lock() {
                    *window = None;
                }
                CLICKED.store(0, Relaxed);
            }
            return false;
        }
        let driver = state.driver.get_or_insert_with(|| {
            if let Ok(mut window) = WINDOW.lock() {
                *window = Some(ctx.clone());
            }
            STATUS.store(0, Relaxed);
            Driver::start()
        });
        let ticket = CLICKED.swap(0, Relaxed);
        if state
            .current
            .as_ref()
            .is_some_and(|old| old.banner.token == ticket)
        {
            state.current = None;
            driver.change(None);
            for app in apps {
                app.feedback.banner = None;
            }
            return true;
        }
        let before = state.current.as_ref().map(|c| c.banner);
        state.decide(
            apps,
            !ctx.input(|i| i.focused),
            self.prefs.channel_alerts,
            Instant::now(),
        );
        let after = state.current.as_ref().map(|c| c.banner);
        if before != after {
            if let Some(driver) = state.driver.as_mut() {
                driver.change(after);
            }
            if after.is_some() {
                ctx.request_repaint_after(Duration::from_secs(120));
            }
        }
        false
    }
}
