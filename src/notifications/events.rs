mod controls;
use super::Cue;
use crate::{chat::preview, dm, flag, protocol::get_json, s, App, Value};
use std::{
    collections::{HashSet, VecDeque},
    sync::{
        atomic::Ordering::Relaxed,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
struct Mutes {
    channels: HashSet<String>,
    unmuted: HashSet<String>,
    users: HashSet<i64>,
    server: String,
    loading: Option<Receiver<Value>>,
    saving: Option<controls::Change>,
}
impl Mutes {
    fn fetch(&mut self, host: String, token: String, wake: crate::connection::Wake) {
        if token.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.loading = Some(rx);
        std::thread::spawn(move || {
            let result =
                get_json(&host, "/api/user/channel-prefs", Some(&token)).unwrap_or_default();
            let _ = tx.send(result);
            wake.request();
        });
    }
    fn poll(&mut self) {
        if let Some(rx) = &self.loading {
            let data = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                v => v.unwrap_or_default(),
            };
            self.loading = None;
            if !data["muted"].is_array() || !data["all"].is_array() {
                return;
            }
            let codes = |k: &str| {
                data[k]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            };
            self.channels = codes("muted");
            self.unmuted = codes("all");
        }
    }
    fn preferences(&mut self, data: &Value) {
        for key in ["server_mute", "muted_users"] {
            self.update(key, s(data, key));
        }
    }
    fn quiet(&self, ch: &Value, id: i64, mention: bool, reply: bool) -> bool {
        let code = s(ch, "code");
        if self.loading.is_some() || self.users.contains(&id) || self.muted(ch) {
            return true;
        }
        if flag(ch, "is_dm") {
            return false;
        }
        self.server == "all"
            || self.server == "mentions" && !mention
            || !self.unmuted.contains(code)
                && (ch["default_notify"] == "muted"
                    || ch["default_notify"] == "mentions" && !(mention || reply))
    }
}

pub(crate) fn mentions(body: &str, user: &Value) -> bool {
    if !body.contains('@') {
        return false;
    }
    let body = body.to_lowercase();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let has = |key: &str| {
        if key.is_empty() {
            return false;
        }
        let key = key.to_lowercase();
        body.match_indices('@').any(|(idx, _)| {
            !body[..idx]
                .chars()
                .next_back()
                .is_some_and(|c| word(c) || c == '@')
                && body[idx + 1..]
                    .strip_prefix(&key)
                    .is_some_and(|rest| !rest.chars().next().is_some_and(word))
        })
    };
    [
        "everyone",
        "here",
        s(user, "username"),
        s(user, "displayName"),
    ]
    .into_iter()
    .any(has)
        || user["roles"]
            .as_array()
            .into_iter()
            .flatten()
            .chain([&user["role"]])
            .any(|r| r["mentionable"] != false && r["mentionable"] != 0 && has(s(r, "name")))
}

#[derive(Clone, Debug)]
pub struct Ring {
    pub code: String,
    pub caller: String,
    id: i64,
    deadline: Instant,
    played: bool,
}

#[derive(Default)]
pub struct Feedback {
    mutes: Mutes,
    recent: VecDeque<(String, i64)>,
    queue: VecDeque<Cue>,
    last_call: Option<Call>,
    rings: VecDeque<Ring>,
    pub focused: bool,
    pub(super) banner: Option<super::alerts::Signal>,
    pub(super) speech: Option<i64>,
    pub(crate) stop_speech: bool,
}

#[derive(Clone, Copy)]
struct Call {
    start: Instant,
    muted: bool,
    deaf: bool,
    sharing: bool,
    watching: Option<i64>,
}
impl Call {
    fn change(before: Option<Self>, now: Option<Self>) -> Option<Cue> {
        use Cue::*;
        match (before, now) {
            (Some(_), None) => Some(Leave),
            (None, Some(_)) => Some(Join),
            (Some(a), Some(b)) if a.start != b.start => Some(Join),
            (Some(a), Some(b)) if a.deaf != b.deaf => Some(if b.deaf { Deafen } else { Undeafen }),
            (Some(a), Some(b)) if a.muted != b.muted => Some(if b.muted { Mute } else { Unmute }),
            (Some(a), Some(b)) if a.sharing != b.sharing => {
                Some(if b.sharing { Share } else { StopShare })
            }
            (Some(a), Some(b)) if a.watching != b.watching => {
                Some(if b.watching.is_some() { Watch } else { Close })
            }
            _ => None,
        }
    }
}

impl Feedback {
    fn call_changed(&mut self, call: Option<Call>, opening_audio: bool) {
        // The join cue owns a separate output stream. Don't let it open
        // stereo playback while the headset is switching into call mode.
        if opening_audio {
            return;
        }
        if let Some(cue) = Call::change(self.last_call, call) {
            self.queue(cue);
        }
        self.last_call = call;
    }
    pub(crate) fn silence(&mut self) {
        self.queue.clear();
        self.banner = None;
        self.rings.clear();
        self.speech = None;
        self.stop_speech = true;
    }
    pub(super) fn quiet_for(&self, ch: &Value, sender: i64, cue: Cue) -> bool {
        self.mutes
            .quiet(ch, sender, cue == Cue::Mention, cue == Cue::Reply)
    }
    pub fn queue(&mut self, cue: Cue) {
        if !self.queue.contains(&cue) {
            self.queue.push_back(cue)
        }
    }
    pub fn drain(&mut self) -> impl Iterator<Item = Cue> + '_ {
        self.queue.drain(..)
    }
    pub fn finish(&mut self, code: &str) {
        self.rings.retain(|r| r.code != code);
        self.queue.retain(|c| *c != Cue::Incoming);
    }
    pub fn incoming(&self) -> Option<&Ring> {
        self.rings.front()
    }
    fn ring(&mut self, data: &Value, own: i64) {
        let code = s(data, "code");
        let Some(id) = data["callerId"].as_i64() else {
            return;
        };
        if code.is_empty()
            || id == own
            || self.rings.iter().any(|r| r.code == code)
            || self.rings.len() >= 4
        {
            return;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let ttl = data["expiresAt"]
            .as_u64()
            .map_or(45_000, |end| end.saturating_sub(now).min(45_000));
        if ttl == 0 {
            return;
        }
        self.rings.push_back(Ring {
            code: code.into(),
            caller: preview(s(data, "callerName"), 52),
            id,
            deadline: Instant::now() + Duration::from_millis(ttl),
            played: false,
        });
    }

    fn message(&mut self, data: &Value, own: i64) -> bool {
        let msg = &data["message"];
        let code = s(data, "channelCode");
        let (Some(id), Some(sender)) = (msg["id"].as_i64(), msg["user_id"].as_i64()) else {
            return false;
        };
        if code.is_empty()
            || id <= 0
            || self.recent.iter().any(|(room, n)| room == code && *n == id)
        {
            return false;
        }
        if self.recent.len() >= 128 {
            self.recent.pop_front();
        }
        self.recent.push_back((code.into(), id));
        if sender == own {
            return false;
        }
        sender > 0
            && !flag(msg, "silent")
            && !flag(msg, "system")
            && s(msg, "type") != "system"
            && !flag(msg, "is_system")
    }
}

impl App {
    pub fn refresh_mutes(&mut self) {
        self.feedback
            .mutes
            .fetch(self.host.clone(), self.token.clone(), self.wake.clone());
        self.emit("get-preferences", serde_json::json!({}));
    }
    pub fn notify_packet(&mut self, event: &str, data: &Value, here: bool) {
        let Some(own) = self.identity["id"].as_i64() else {
            return;
        };
        if let Some(call) = self.call.as_mut() {
            call.overlay_chat.invalidate(event, data);
        }
        let quiet = self.identity["status"] == "dnd";
        let feed = &mut self.feedback;
        match event {
            "channels-list" if !self.connected => {
                self.refresh_mutes();
            }
            "preferences" => feed.mutes.preferences(data),
            "preference-saved" => feed.mutes.update(s(data, "key"), s(data, "value")),
            "preference-deleted" => feed.mutes.update(s(data, "key"), ""),
            "dm-call-state" => {
                for call in data["calls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| flag(c, "ringing"))
                {
                    feed.ring(call, own);
                }
            }
            "dm-call-ring" => feed.ring(data, own),
            "dm-call-ring-stop" | "dm-call-ended" => feed.finish(s(data, "code")),
            "dm-call-unanswered" if self.call.as_ref().is_some_and(|c| c.code == data["code"]) => {
                self.status = if s(data, "reason") == "declined" {
                    "Call declined."
                } else {
                    "No answer."
                }
                .into();
                feed.queue(Cue::Error);
            }
            "new-message" if feed.message(data, own) => {
                let viewed = here && feed.focused && !self.nav.current_slice;
                if quiet || viewed && !flag(&data["message"], "tts") {
                    return;
                }
                let Some(ch) = self
                    .channels
                    .iter()
                    .find(|c| c["code"] == data["channelCode"])
                else {
                    return;
                };
                let msg = &data["message"];
                let direct = flag(ch, "is_dm");
                let mention =
                    !direct && !dm::protected(msg) && mentions(s(msg, "content"), &self.identity);
                let reply = msg["replyContext"]["user_id"] == own;
                feed.mutes.poll();
                if feed.mutes.quiet(
                    ch,
                    msg["user_id"].as_i64().unwrap_or_default(),
                    mention,
                    reply,
                ) {
                    return;
                }
                if viewed {
                    if !direct {
                        feed.speech = msg["id"].as_i64();
                    }
                    return;
                }
                if !direct && !self.prefs.streamer {
                    if let Some(call) = self.call.as_mut().filter(|v| {
                        v.code == ch["code"]
                            && v.joined()
                            && !v.screen.live()
                            && !v.screen.choosing()
                            && !v.screen.requesting()
                    }) {
                        call.overlay_chat
                            .push(ch, &self.channels, msg, Instant::now());
                    }
                }
                let cue = if mention {
                    Cue::Mention
                } else if reply {
                    Cue::Reply
                } else if direct {
                    Cue::Direct
                } else {
                    Cue::Message
                };
                if !crate::messages::temporary(msg)
                    && !crate::messages::sensitive(msg)
                    && !flag(ch, "is_nsfw")
                {
                    super::alerts::Signal::offer(
                        &mut feed.banner,
                        cue,
                        s(ch, "code"),
                        msg["user_id"].as_i64().unwrap_or_default(),
                    );
                }
                feed.queue(cue);
            }
            "voice-user-joined"
            | "voice-user-left"
            | "screen-share-started"
            | "screen-share-stopped"
                if !quiet =>
            {
                let Some(c) = self
                    .call
                    .as_ref()
                    .filter(|c| c.code == data["channelCode"] && c.joined())
                else {
                    return;
                };
                let Some(id) = data["user"]["id"]
                    .as_i64()
                    .or_else(|| data["userId"].as_i64())
                else {
                    return;
                };
                if id == own || feed.mutes.users.contains(&id) || c.audio.deaf.load(Relaxed) {
                    return;
                }
                feed.queue(match event {
                    "voice-user-joined" => Cue::Arrive,
                    "voice-user-left" => Cue::Depart,
                    "screen-share-started" => Cue::Stream,
                    _ => Cue::EndStream,
                });
            }
            "error-msg" if self.connected => feed.queue(Cue::Error),
            _ => {}
        }
    }
    pub fn notice_changes(&mut self) {
        let call = self.call.as_ref().filter(|c| c.joined()).map(|c| Call {
            start: c.start,
            muted: c.audio.mute.load(Relaxed),
            deaf: c.audio.deaf.load(Relaxed),
            sharing: c.screen.live(),
            watching: c.screen.watching(),
        });
        let feed = &mut self.feedback;
        feed.call_changed(
            call,
            self.call.as_ref().is_some_and(|c| c.audio.opening_audio()),
        );
        feed.mutes.poll();
        if feed.mutes.saved() == Some(false) {
            self.status = "Couldn’t save the notification change. Try again.".into();
        }
        feed.rings.retain(|r| {
            r.deadline > Instant::now()
                && !self.call.as_ref().is_some_and(|c| c.code == r.code)
                && (!self.connected
                    || self
                        .channels
                        .iter()
                        .any(|ch| ch["code"] == r.code && flag(ch, "is_dm")))
        });
        if let Some(ring) = feed
            .rings
            .front_mut()
            .filter(|r| !r.played && self.connected && feed.mutes.loading.is_none())
        {
            ring.played = true;
            if self.identity["status"] != "dnd"
                && self.call.is_none()
                && !self.nav.other_voice
                && self
                    .channels
                    .iter()
                    .find(|c| c["code"] == ring.code)
                    .is_some_and(|ch| !feed.mutes.quiet(ch, ring.id, false, false))
            {
                super::alerts::Signal::offer(&mut feed.banner, Cue::Incoming, &ring.code, ring.id);
                feed.queue(Cue::Incoming);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session() -> App {
        App {
            connected: true,
            identity: json!({"id":1,"username":"avery","displayName":"Avery Shore","roles":[{"name":"Community Team","mentionable":true}]}),
            channels: vec![json!({"code":"main"}), json!({"code":"direct","is_dm":1})],
            active: json!({"code":"main"}),
            ..Default::default()
        }
    }
    fn event(app: &mut App, data: Value) -> Option<Cue> {
        app.packet("new-message", &data);
        app.feedback.drain().next()
    }
    #[test]
    fn own_echo_needs_an_actual_send_and_upload_receipts_are_different() {
        let mut app = session();
        let own = |id| json!({"channelCode":"main","message":{"id":id,"user_id":1,"content":"ok"}});
        assert_eq!(event(&mut app, own(7)), None);
        app.dispatch_post(
            json!({"code":"main","content":"ok"}),
            "".into(),
            Some(std::sync::Arc::new(crate::files::Pending::Pasted(
                std::sync::Arc::from([1]),
            ))),
        );
        assert_eq!(event(&mut app, own(8)), Some(Cue::Upload));
        assert_eq!(event(&mut app, own(8)), None);
        app.dispatch_post(json!({"code":"main","content":"ok"}), "ok".into(), None);
        assert_eq!(event(&mut app, own(9)), Some(Cue::Sent));
    }
    #[test]
    fn only_live_focused_tts_from_another_unmuted_member_requests_speech() {
        let mut app = session();
        app.feedback.focused = true;
        let spoken = |id| json!({"channelCode":"main","message":{"id":id,"user_id":3,"content":"Hi there","tts":true}});
        assert_eq!(event(&mut app, spoken(1)), None);
        assert_eq!(app.feedback.speech.take(), Some(1));
        assert_eq!(event(&mut app, spoken(1)), None);
        let mut silent = spoken(2);
        silent["message"]["silent"] = json!(true);
        assert_eq!(event(&mut app, silent), None);
        let mut own = spoken(3);
        own["message"]["user_id"] = json!(1);
        assert_eq!(event(&mut app, own), None);
        app.packet("preferences", &json!({"muted_users":"[\"3\"]"}));
        assert_eq!(event(&mut app, spoken(4)), None);
        assert_eq!(app.feedback.speech.take(), None);
    }
    #[test]
    fn focused_history_silent_muted_and_duplicate_posts_stay_quiet() {
        let mut app = session();
        let mention = |id| json!({"channelCode":"main","message":{"id":id,"user_id":3,"content":"Hi @Avery!"}});
        app.feedback.focused = true;
        assert_eq!(event(&mut app, mention(1)), None);
        app.feedback.focused = false;
        assert_eq!(event(&mut app, mention(1)), None);
        let mut silent = mention(2);
        silent["message"]["silent"] = json!(1);
        assert_eq!(event(&mut app, silent), None);
        app.packet(
            "message-history",
            &json!({"channelCode":"main","messages":[mention(3)["message"]]}),
        );
        assert_eq!(app.feedback.drain().next(), None);
        app.channels[0]["default_notify"] = json!("muted");
        assert_eq!(event(&mut app, mention(4)), None);
        app.feedback.mutes.unmuted.insert("main".to_string());
        assert_eq!(event(&mut app, mention(5)), Some(Cue::Mention));
        app.packet("preferences", &json!({"muted_users":"[\"3\"]"}));
        assert_eq!(event(&mut app, mention(6)), None);
        app.packet("preferences", &json!({"server_mute":"all"}));
        assert_eq!(event(&mut app, mention(7)), None);
        let direct = |id| json!({"channelCode":"direct","message":{"id":id,"user_id":3,"content":"e2e:@avery"}});
        assert_eq!(event(&mut app, direct(8)), Some(Cue::Direct));
        app.identity["status"] = json!("dnd");
        assert_eq!(event(&mut app, direct(9)), None);
        app.identity["status"] = json!("online");
        app.feedback.mutes.channels.insert("direct".into());
        assert_eq!(event(&mut app, direct(10)), None);
    }

    #[test]
    fn matches_name_display_role_and_whole_mentions_only() {
        let mut app = session();
        for text in [
            "@avery.",
            "Hi @Avery Shore",
            "@here",
            "@EVERYONE!",
            "@Community Team",
        ] {
            assert!(mentions(text, &app.identity), "{text}");
        }
        for text in [
            "email@avery.test",
            "@avery2",
            "@@here",
            "@hereford",
            "@avery_",
            "@everyone2",
        ] {
            assert!(!mentions(text, &app.identity), "{text}");
        }
        let data =
            |id| json!({"channelCode":"main","message":{"id":id,"user_id":4,"content":"ok"}});
        assert_eq!(event(&mut app, data(1)), Some(Cue::Message));
        app.channels[0]["default_notify"] = json!("mentions");
        assert_eq!(event(&mut app, data(2)), None);
        let mut reply = data(3);
        reply["message"]["replyContext"] = json!({"user_id":1});
        assert_eq!(event(&mut app, reply), Some(Cue::Reply));
    }

    #[test]
    fn ring_requires_a_live_conversation_and_never_joins_a_call() {
        let mut app = session();
        let mut ring = json!({"code":"direct","callerName":"Alex","callerId":4,"expiresAt":12});
        app.packet("dm-call-ring", &ring);
        assert!(app.feedback.incoming().is_none());
        ring["expiresAt"] = Value::Null;
        app.packet("dm-call-ring", &ring);
        app.packet("dm-call-ring", &ring);
        app.notice_changes();
        assert!(app.call.is_none());
        assert_eq!(
            app.feedback.drain().collect::<Vec<_>>(),
            vec![Cue::Incoming]
        );
        app.notice_changes();
        assert!(app.feedback.drain().next().is_none());
        app.packet("dm-call-ring-stop", &ring);
        assert!(app.feedback.incoming().is_none());
        ring["code"] = json!("main");
        app.packet("dm-call-ring", &ring);
        app.notice_changes();
        assert!(app.feedback.incoming().is_none());
        ring["code"] = json!("direct");
        app.identity["status"] = json!("dnd");
        app.packet("dm-call-ring", &ring);
        app.notice_changes();
        assert!(app.feedback.incoming().is_some() && app.feedback.drain().next().is_none());
    }

    #[test]
    fn join_tone_waits_for_playback_and_is_cancelled_if_the_call_ends() {
        let call = Some(Call {
            start: Instant::now(),
            muted: false,
            deaf: false,
            sharing: false,
            watching: None,
        });
        let mut feed = Feedback::default();
        feed.call_changed(call, true);
        feed.call_changed(None, false);
        assert!(feed.drain().next().is_none());
        feed.call_changed(call, true);
        assert!(feed.drain().next().is_none());
        feed.call_changed(call, false);
        feed.call_changed(call, false);
        assert_eq!(feed.drain().collect::<Vec<_>>(), [Cue::Join]);
    }

    #[test]
    fn speaker_changes_do_not_also_fire_mute() {
        let call = Call {
            start: Instant::now(),
            muted: false,
            deaf: false,
            sharing: false,
            watching: None,
        };
        let quiet = Call {
            muted: true,
            deaf: true,
            ..call
        };
        let sharing = Call {
            sharing: true,
            ..call
        };
        let watching = Call {
            watching: Some(4),
            ..call
        };
        for (a, b, expected) in [
            (call, quiet, Cue::Deafen),
            (quiet, call, Cue::Undeafen),
            (call, sharing, Cue::Share),
            (sharing, call, Cue::StopShare),
            (call, watching, Cue::Watch),
            (watching, call, Cue::Close),
        ] {
            assert_eq!(Call::change(Some(a), Some(b)), Some(expected));
        }
        assert_eq!(Call::change(Some(quiet), Some(quiet)), None);
    }
}
