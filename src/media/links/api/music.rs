use super::{clean, count, get_response, image, json_body, param, s, Value, LIMIT};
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

const NO_TRACKS: &str = "No matching album on MusicBrainz.";
const BUSY: &str = "MusicBrainz is busy. Try again later.";
const OFFLINE: &str = "Couldn’t load tracks from MusicBrainz.";

fn album_retry(status: u16, retry_after: Option<&str>) -> Option<Duration> {
    if !matches!(status, 429 | 502 | 503 | 504) {
        return None;
    }
    // Skip automatic retries for a long or unknown delay, including an HTTP date.
    let seconds = retry_after.unwrap_or("2").trim().parse::<u64>().ok()?;
    (seconds <= 3).then(|| Duration::from_secs(seconds.max(2)))
}

fn album_request(url: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    // Space all album requests, across the app's worker pool and servers.
    // This only runs on the media worker, after an explicit track list click.
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().map_err(|_| BUSY)?;
    if let Some(then) = *last {
        let wait = Duration::from_millis(1100).saturating_sub(then.elapsed());
        if !wait.is_zero() {
            std::thread::sleep(wait)
        }
    }
    *last = Some(Instant::now());
    drop(last);
    get_response(url, "application/json").map_err(|_| OFFLINE.into())
}

fn musicbrainz(path: &str) -> Result<Value, String> {
    let url = format!("https://musicbrainz.org/ws/2/{path}");
    let mut response = album_request(&url)?;
    let status = response.status().as_u16();
    let after = response
        .headers()
        .get("Retry-After")
        .map(|h| h.to_str().unwrap_or(""));
    if let Some(wait) = album_retry(status, after) {
        drop(response);
        std::thread::sleep(wait);
        response = album_request(&url)?;
    }
    match response.status().as_u16() {
        200 => response
            .body_mut()
            .with_config()
            .limit(LIMIT)
            .read_json()
            .map_err(|_| OFFLINE.into()),
        404 => Err(NO_TRACKS.into()),
        429 | 502 | 503 | 504 => Err(BUSY.into()),
        _ => Err(OFFLINE.into()),
    }
}
#[test]
fn album_retries_are_limited_to_brief_temporary_outages() {
    for status in [429, 502, 503, 504] {
        assert_eq!(album_retry(status, None), Some(Duration::from_secs(2)));
        assert_eq!(album_retry(status, Some("1")), Some(Duration::from_secs(2)));
        assert_eq!(album_retry(status, Some("3")), Some(Duration::from_secs(3)));
        for wait in ["", "120", "-1", "Sun, 20 Dec 2026 03:00:00 GMT"] {
            assert_eq!(album_retry(status, Some(wait)), None);
        }
    }
    for status in [200, 301, 400, 403, 404, 500] {
        assert_eq!(album_retry(status, None), None);
    }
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
    pub(super) fn get(id: &str) -> Result<Self, String> {
        if id.len() != 22 || !string(id, 22, "") {
            return Err(NO_TRACKS.into());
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
        let id = Self::resolve(&url, &lookup).ok_or(NO_TRACKS)?;
        let tracks = musicbrainz(&format!(
            "release/{id}?fmt=json&inc=recordings+artist-credits"
        ))?;
        Self::parse(id, &tracks).ok_or_else(|| NO_TRACKS.into())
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
