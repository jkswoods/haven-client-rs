use super::{clean, count, image, json_body, param, s, Value};
use crate::media::links::{string, Music};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Debug)]
pub(crate) struct Record {
    pub title: String,
    pub art: Option<String>,
}
impl Record {
    pub(super) fn get(item: &Music) -> Option<Self> {
        let url = format!("https://open.spotify.com/oembed?url={}", param(&item.url()));
        Self::parse(item, &json_body(&url).ok()?)
    }
    pub(in crate::media) fn parse(item: &Music, json: &Value) -> Option<Self> {
        if json["provider_name"] != "Spotify" {
            return None;
        }
        if let Some(url) = json["iframe_url"].as_str() {
            if crate::media::links::Target::detect(url)
                != Some(crate::media::links::Target::Spotify(item.clone()))
            {
                return None;
            }
        }
        let title = clean(s(json, "title"), 124);
        let art = image(
            s(json, "thumbnail_url"),
            &[
                "i.scdn.co",
                "image-cdn-ak.spotifycdn.com",
                "image-cdn-fa.spotifycdn.com",
                "mosaic.scdn.co",
            ],
        );
        (!title.is_empty()).then_some(Self { title, art })
    }
}

#[derive(Debug)]
pub(crate) struct Track {
    pub title: String,
    pub artist: String,
    pub seconds: u32,
}
#[derive(Debug)]
pub(crate) struct Album {
    pub artist: String,
    pub title: String,
    pub tracks: Vec<Track>,
    pub id: String,
}

fn musicbrainz(path: &str) -> Option<Value> {
    // Space all album requests, across the app's worker pool and servers.
    // This only runs on the media worker, after an explicit track list click.
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().ok()?;
    if let Some(then) = *last {
        let wait = Duration::from_millis(1100).saturating_sub(then.elapsed());
        if !wait.is_zero() {
            std::thread::sleep(wait)
        }
    }
    *last = Some(Instant::now());
    drop(last);
    json_body(&format!("https://musicbrainz.org/ws/2/{path}")).ok()
}
fn release_id(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
fn artist(v: &Value) -> String {
    let mut name = String::new();
    for a in v["artist-credit"].as_array().into_iter().flatten().take(5) {
        name.push_str(s(a, "name"));
        name.push_str(s(a, "joinphrase"));
    }
    clean(&name, 86)
}
impl Album {
    pub(super) fn get(id: &str) -> Option<Self> {
        if id.len() != 22 || !string(id, 22, "") {
            return None;
        }
        let record = Music {
            kind: "album",
            id: id.into(),
        };
        let url = record.url();
        let lookup = musicbrainz(&format!(
            "url?resource={}&inc=release-rels&fmt=json",
            param(&url)
        ))?;
        let id = Self::resolve(&url, &lookup)?;
        let tracks = musicbrainz(&format!(
            "release/{id}?fmt=json&inc=recordings+artist-credits"
        ))?;
        Self::parse(id, &tracks)
    }
    pub(in crate::media) fn resolve<'a>(expected: &str, v: &'a Value) -> Option<&'a str> {
        if s(v, "resource") != expected {
            return None;
        }
        v["relations"]
            .as_array()?
            .iter()
            .take(48)
            .filter(|r| r["ended"] != true && r["target-type"] == "release")
            .map(|r| s(&r["release"], "id"))
            .find(|v| release_id(v))
    }
    pub(in crate::media) fn parse(id: &str, v: &Value) -> Option<Self> {
        if !release_id(id) || s(v, "id") != id {
            return None;
        }
        let tracks = v["media"]
            .as_array()?
            .iter()
            .take(20)
            .flat_map(|m| m["tracks"].as_array().into_iter().flatten())
            .take(200)
            .filter_map(|t| {
                let title = clean(s(t, "title"), 140);
                (!title.is_empty()).then(|| Track {
                    title,
                    artist: artist(t),
                    seconds: ((count(&t["length"]).min(86_399_000) + 500) / 1000) as u32,
                })
            })
            .collect::<Vec<_>>();
        (!tracks.is_empty()).then(|| Self {
            id: id.into(),
            artist: artist(v),
            title: clean(s(v, "title"), 124),
            tracks,
        })
    }
}
