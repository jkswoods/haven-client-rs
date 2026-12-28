//! Haven broadcasts three different lists. Only the voice-room snapshot
//! carries stream IDs. Never replace an exact track selection with a name.
use super::{Feed, Remote, Screens};
use crate::{chat::preview, s, voice::MAX_REMOTE_CALLERS};
use serde_json::Value;
use std::collections::BTreeMap;

// The channel snapshots include our own screen and camera.
const SHARERS: usize = MAX_REMOTE_CALLERS + 1;

fn participant(v: &Value) -> Option<i64> {
    v["userId"]
        .as_i64()
        .or_else(|| v["id"].as_i64())
        .or_else(|| v["sharerId"].as_i64())
        .or_else(|| v["user"]["id"].as_i64())
        .filter(|id| *id > 0)
}

fn remote(v: &Value) -> Remote {
    let name = v["username"]
        .as_str()
        .or_else(|| v["sharerName"].as_str())
        .filter(|v| !v.trim().is_empty())
        .unwrap_or("Someone");
    Remote {
        name: preview(name, 48),
        has_audio: v["hasAudio"].as_bool(),
        stream: s(v, "streamId").chars().take(128).collect(),
    }
}

pub(crate) fn list(event: &str, data: &Value) -> Option<BTreeMap<i64, Remote>> {
    let entries = match event {
        "active-screen-sharers" => &data["sharers"],
        "stream-info" | "stream-viewers-update" => &data["streams"],
        _ => return None,
    }
    .as_array()?;
    Some(
        entries
            .iter()
            .take(SHARERS * 2)
            .filter(|v| match event {
                "stream-info" => v["type"] == "screen",
                "stream-viewers-update" => {
                    v["sharerId"].is_i64() && (v["type"].is_null() || v["type"] == "screen")
                }
                _ => true,
            })
            .filter_map(|v| Some((participant(v)?, remote(v))))
            .take(SHARERS)
            .collect(),
    )
}

impl Screens {
    pub(super) fn announcement(&mut self, event: &str, data: &Value) {
        let id = participant(data).filter(|id| *id != self.wire.local_id);
        // Each WebRTC connection can receive packets even if nobody opened
        // the tile. Only the room's explicit viewer list counts as watching.
        if event == "stream-viewers-update" && (self.live() || self.requesting()) {
            self.viewers = data["streams"].as_array().and_then(|streams| {
                let own = streams.iter().take(SHARERS).find(|v| {
                    v["sharerId"].as_i64() == Some(self.wire.local_id)
                        && (v["type"].is_null() || v["type"] == "screen")
                })?;
                let ids: std::collections::BTreeSet<_> = own["viewers"]
                    .as_array()?
                    .iter()
                    .take(SHARERS)
                    .filter_map(participant)
                    .filter(|&id| id != self.wire.local_id)
                    .collect();
                Some(ids.len())
            });
        }
        if let Some(mut next) = list(event, data) {
            if event == "stream-info" {
                self.cameras = data["streams"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(SHARERS * 2)
                    .filter(|v| v["type"] == "webcam")
                    .take(SHARERS)
                    .filter_map(|v| {
                        let id = participant(v).filter(|id| *id != self.wire.local_id)?;
                        let mut info = remote(v);
                        if let Some(known) =
                            self.cameras.get(&id).filter(|_| info.stream.is_empty())
                        {
                            info.stream.clone_from(&known.stream);
                        }
                        Some((id, info))
                    })
                    .take(MAX_REMOTE_CALLERS)
                    .collect();
            }
            next.remove(&self.wire.local_id);
            for (id, share) in &mut next {
                if let Some(old) = self.remote.get(id) {
                    if share.stream.is_empty() {
                        share.stream.clone_from(&old.stream);
                    }
                    if share.stream == old.stream {
                        share.has_audio = share.has_audio.or(old.has_audio);
                    }
                }
            }
            if next.len() > MAX_REMOTE_CALLERS {
                next.pop_last();
            }
            self.remote = next;
        } else {
            match event {
                "screen-share-started" => {
                    if let Some(id) = id {
                        if self.remote.len() < MAX_REMOTE_CALLERS || self.remote.contains_key(&id) {
                            self.remote.insert(id, remote(data));
                        }
                    }
                }
                "voice-user-left" | "screen-share-stopped" | "webcam-stopped" => {
                    if let Some(id) = id {
                        if event != "webcam-stopped" {
                            self.remote.remove(&id);
                        }
                        if event != "screen-share-stopped" {
                            self.cameras.remove(&id);
                        }
                    }
                }
                "active-webcam-users" => {
                    if let Some(users) = data["users"].as_array() {
                        self.cameras = users
                            .iter()
                            .take(SHARERS)
                            .filter_map(|v| {
                                Some((
                                    participant(v).filter(|id| *id != self.wire.local_id)?,
                                    remote(v),
                                ))
                            })
                            .take(MAX_REMOTE_CALLERS)
                            .collect();
                    }
                }
                "webcam-started" => {
                    if let Some(id) = id.filter(|key| {
                        self.cameras.len() < MAX_REMOTE_CALLERS || self.cameras.contains_key(key)
                    }) {
                        self.cameras.insert(id, remote(data));
                    }
                }
                _ => return,
            }
        }
        let streams = self
            .remote
            .iter()
            .filter(|(_, screen)| !screen.stream.is_empty())
            .map(|(&author, screen)| (author, screen.stream.clone()))
            .collect();
        self.audio.mixer.lock().unwrap().shared.roster(streams);
        if self.tiles.is_empty() {
            return;
        }
        for feed in self.tiles.keys().copied().collect::<Vec<_>>() {
            let r = &self.tiles[&feed];
            let Some(remote) = self.info(feed) else {
                self.forget(feed);
                continue;
            };
            if !r.stream.is_empty() && r.stream != remote.stream {
                // A replacement session always needs another explicit selection.
                self.forget(feed);
            } else if r.stream.is_empty()
                && (!remote.stream.is_empty()
                    || matches!(feed,Feed::Screen(id) if r.waiting_for_id!=self.cameras.contains_key(&id)))
            {
                self.reconnect(feed, false);
            }
        }
        // Availability can change for an existing stream. Refresh the mix
        // without flushing a currently playing tile or opening another one.
        if let Some(feed) = self.selected {
            self.focus(feed);
        }
    }
}
