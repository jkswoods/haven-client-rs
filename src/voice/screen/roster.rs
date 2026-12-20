//! Haven broadcasts three different lists. Only the voice-room snapshot
//! carries stream IDs. Never replace an exact track selection with a name.
use super::{Remote, Screens};
use crate::{chat::preview, s};
use serde_json::Value;
use std::collections::BTreeMap;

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
            .take(96)
            .filter(|v| match event {
                "stream-info" => v["type"] == "screen",
                "stream-viewers-update" => {
                    v["sharerId"].is_i64() && (v["type"].is_null() || v["type"] == "screen")
                }
                _ => true,
            })
            .filter_map(|v| Some((participant(v)?, remote(v))))
            .take(48)
            .collect(),
    )
}

impl Screens {
    pub(super) fn announcement(&mut self, event: &str, data: &Value) {
        let id = participant(data).filter(|id| *id != self.wire.local_id);
        if let Some(mut next) = list(event, data) {
            if event == "stream-info" {
                self.cameras = data["streams"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(96)
                    .filter(|v| v["type"] == "webcam")
                    .filter_map(participant)
                    .collect();
            }
            next.remove(&self.wire.local_id);
            for (id, share) in &mut next {
                if share.stream.is_empty() {
                    if let Some(old) = self.remote.get(id) {
                        share.stream.clone_from(&old.stream);
                    }
                }
            }
            self.remote = next;
        } else {
            match event {
                "screen-share-started" => {
                    if let Some(id) = id {
                        if self.remote.len() < 48 || self.remote.contains_key(&id) {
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
                        self.cameras = users.iter().take(48).filter_map(participant).collect();
                    }
                }
                "webcam-started" if self.cameras.len() < 48 => {
                    if let Some(id) = id {
                        self.cameras.insert(id);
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
        let Some(r) = &self.recovery else { return };
        let Some(remote) = self.remote.get(&r.author) else {
            self.unwatch();
            return;
        };
        if !r.stream.is_empty() && r.stream != remote.stream {
            // A replacement session requires a new Watch click.
            self.unwatch();
        } else if r.stream.is_empty()
            && (!remote.stream.is_empty() || r.waiting_for_id != self.cameras.contains(&r.author))
        {
            // A partial roster may beat the screen ID to the viewer. Keep
            // the selection, but never reuse a decoder for a different track.
            self.reconnect(false);
        }
    }
}
