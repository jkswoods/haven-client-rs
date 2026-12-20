//! Read coordinates and place names from Google Maps URLs locally. Tiles are
//! obtained separately on demand. No API key and no device location access.
use super::{clean, field, param, Url};
use crate::protocol;
use std::{fs, time::Duration};

pub(super) fn is_maps(host: &str, segments: &[&str]) -> bool {
    let domain = host.strip_prefix("maps.").unwrap_or(host);
    (host.starts_with("maps.") || segments.first() == Some(&"maps"))
        && matches!(
            domain,
            "google.com"
                | "google.co.uk"
                | "google.ca"
                | "google.co.nz"
                | "google.com.au"
                | "google.ie"
                | "google.fr"
                | "google.de"
                | "google.es"
                | "google.it"
                | "google.co.in"
                | "google.co.jp"
                | "google.nl"
                | "google.be"
                | "google.com.br"
                | "google.com.mx"
                | "google.ch"
                | "google.at"
                | "google.se"
                | "google.pl"
                | "google.co.za"
                | "google.com.tr"
                | "google.dk"
                | "google.no"
                | "google.fi"
        )
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    pub name: String,
    pub point: Option<(f64, f64)>,
    pub zoom: u8,
    pub origin: Option<String>,
    pub mode: usize,
    pub is_centre: bool,
}
pub(crate) const MODES: [&str; 4] = ["driving", "walking", "transit", "bicycling"];
fn point(a: &str, b: &str) -> Option<(f64, f64)> {
    let lat: f64 = a.trim().parse().ok()?;
    let lon: f64 = b.trim().parse().ok()?;
    (lat.abs() <= 90. && lon.abs() <= 180.).then_some((lat, lon))
}
fn pair(text: &str) -> Option<(f64, f64)> {
    let mut parts = text.split(',');
    point(parts.next()?, parts.next()?)
}
fn segment(encoded: &str) -> String {
    // Only decode this path component, never interpret it as another URL.
    let input = format!("v={}", encoded.replace('&', "%26"));
    url::form_urlencoded::parse(input.as_bytes())
        .next()
        .map(|(_, s)| clean(&s, 140))
        .unwrap_or_default()
}
impl Place {
    pub(super) fn parse(url: &Url, segments: &[&str]) -> Option<Self> {
        let parts = segments.strip_prefix(&["maps"]).unwrap_or(segments);
        let location = |index: usize| {
            parts
                .get(index)
                .filter(|s| !s.is_empty() && !s.starts_with(['@', '!']) && !s.starts_with("data="))
                .map(|s| segment(s))
        };
        let directions = parts.first() == Some(&"dir");
        let query = |key| {
            field(url, key)
                .map(|s| clean(&s, 140))
                .filter(|s| !s.is_empty())
        };
        let destination = query("destination")
            .or_else(|| query("query"))
            .or_else(|| query("q"))
            .or_else(|| query("daddr"))
            .or_else(|| match parts.first().copied() {
                Some("place" | "search") => location(1),
                Some("dir") => (2..parts.len()).rev().find_map(location),
                _ => None,
            });
        let origin = query("origin").or_else(|| query("saddr")).or_else(|| {
            if directions {
                location(1)
            } else {
                None
            }
        });
        let camera = parts.iter().find_map(|s| s.strip_prefix('@'));
        let marker = url
            .path()
            .rsplit_once("!3d")
            .and_then(|(_, p)| {
                let (lat, tail) = p.split_once("!4d")?;
                point(lat, tail.split('!').next()?)
            })
            .or_else(|| destination.as_deref().and_then(pair));
        let point = marker
            .or_else(|| {
                query("center")
                    .or_else(|| query("ll"))
                    .as_deref()
                    .and_then(pair)
            })
            .or_else(|| camera.and_then(pair));
        let zoom = query("zoom")
            .or_else(|| query("z"))
            .or_else(|| {
                camera?
                    .split(',')
                    .nth(2)?
                    .strip_suffix('z')
                    .map(str::to_owned)
            })
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|z| z.is_finite())
            .map(|z| z.round().clamp(3., 18.) as u8)
            .unwrap_or(15);
        let mode = query("travelmode")
            .and_then(|m| MODES.iter().position(|name| *name == m))
            .unwrap_or(0);
        if destination.is_none() && point.is_none() {
            return None;
        }
        Some(Self {
            name: destination.unwrap_or_default(),
            point,
            zoom,
            origin,
            mode,
            is_centre: marker.is_none(),
        })
    }
    pub fn coordinates(&self) -> Option<String> {
        self.point.map(|(lat, lon)| format!("{lat:.6}, {lon:.6}"))
    }
    pub fn destination(&self) -> String {
        if let Some((lat, lon)) = self
            .point
            .filter(|_| !self.is_centre || self.name.is_empty())
        {
            format!("{lat:.6},{lon:.6}")
        } else {
            self.name.clone()
        }
    }
    pub fn directions(&self, mode: usize) -> String {
        let travel = MODES[mode.min(MODES.len() - 1)];
        let origin = self
            .origin
            .as_ref()
            .map(|s| format!("&origin={}", param(s)))
            .unwrap_or_default();
        format!(
            "https://www.google.com/maps/dir/?api=1&destination={}{}&travelmode={travel}",
            param(&self.destination()),
            origin
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Tile {
    z: u8,
    x: u32,
    y: u32,
}
impl Tile {
    pub fn new(z: u8, x: i32, y: i32) -> Option<Self> {
        if !(3..=18).contains(&z) {
            return None;
        }
        let size = 1i32 << z;
        (0..size).contains(&y).then(|| Self {
            z,
            x: x.rem_euclid(size) as u32,
            y: y as u32,
        })
    }
    pub fn url(self) -> String {
        format!(
            "https://tile.openstreetmap.org/{}/{}/{}.png",
            self.z, self.x, self.y
        )
    }
    pub(in crate::media) fn fetch(self) -> Result<Vec<u8>, String> {
        const ERROR: &str = "Map tile unavailable.";
        const MAX: usize = 384 * 1024;
        let url = self.url();
        let dir = crate::configuration().join("cache").join("map-tiles");
        let file = dir.join(crate::dm::digest(url.as_bytes()));
        if fs::metadata(&file).is_ok_and(|m| {
            m.len() <= MAX as u64
                && m.modified()
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|d| d < RETAIN)
        }) {
            if let Ok(bytes) = fs::read(&file) {
                if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                    return Ok(bytes);
                }
            }
        }
        let mut response = protocol::http_for(Duration::from_secs(6))
            .get(url)
            .header("User-Agent", super::api::AGENT)
            .header("Accept", "image/png")
            .call()
            .map_err(|_| ERROR)?;
        if !response.status().is_success() {
            return Err(ERROR.into());
        }
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX as u64)
            .read_to_vec()
            .map_err(|_| ERROR)?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(ERROR.into());
        }
        if fs::create_dir_all(&dir).is_ok() && fs::write(&file, &bytes).is_ok() {
            trim(&dir);
        }
        Ok(bytes)
    }
}

const RETAIN: Duration = Duration::from_secs(7 * 24 * 60 * 60);
fn trim(dir: &std::path::Path) {
    // Only raster tiles for the visible viewport are requested. Retain them
    // for a week between sessions, with a safety limit for very busy clients.
    let Ok(files) = fs::read_dir(dir) else { return };
    let mut tiles = Vec::new();
    let mut total = 0;
    for entry in files.flatten() {
        let name = entry.file_name();
        let Some(key) = name.to_str() else { continue };
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let Some(age) = meta.modified().ok().and_then(|t| t.elapsed().ok()) else {
            continue;
        };
        if age > RETAIN {
            let _ = fs::remove_file(entry.path());
        } else {
            total += meta.len();
            tiles.push((age, meta.len(), entry.path()));
        }
    }
    if total > 32 * 1024 * 1024 {
        tiles.sort_unstable_by_key(|tile| std::cmp::Reverse(tile.0));
        for (_, bytes, path) in tiles {
            let _ = fs::remove_file(path);
            total -= bytes;
            if total <= 28 * 1024 * 1024 {
                break;
            }
        }
    }
}
