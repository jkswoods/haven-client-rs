use super::{body, clean, count, image, plain, protocol, s, Duration, Value, AGENT, LIMIT};
use crate::media::links::workshop_url;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug)]
pub(crate) struct Workshop {
    pub name: String,
    pub app_id: u32,
    pub app: String,
    pub tag: String,
    pub subscribers: u64,
    pub favourites: u64,
    pub size: u64,
    pub gallery: Vec<String>,
    pub items: Vec<(u64, String)>,
    pub description: String,
}

fn artwork(url: &str) -> Option<String> {
    image(url, &["steamusercontent.com", "steamstatic.com"])
}

impl Workshop {
    pub(super) fn get(id: u64) -> Option<Self> {
        // This is Steam's read-only details method. Never subscribe to a
        // file or follow a download, install, creator or profile URL.
        let data = format!("itemcount=1&publishedfileids%5B0%5D={id}");
        let mut response = protocol::http_for(Duration::from_secs(6))
            .post("https://api.steampowered.com/ISteamRemoteStorage/GetPublishedFileDetails/v1/")
            .header("User-Agent", AGENT)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .send(data.as_bytes())
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let v: Value = response
            .body_mut()
            .with_config()
            .limit(LIMIT)
            .read_json()
            .ok()?;
        let mut item = Self::parse(id, &v)?;
        if let Ok(page) = body(
            &format!("{}&l=english", workshop_url(id)),
            "text/html",
            LIMIT,
        ) {
            item.extras(&page)
        }
        Some(item)
    }
    pub(in crate::media) fn parse(id: u64, v: &Value) -> Option<Self> {
        let item = &v["response"]["publishedfiledetails"][0];
        if count(&item["publishedfileid"]) != id
            || count(&item["result"]) != 1
            || !(item["visibility"] == 0 || item["visibility"] == "0")
            || !(item["banned"] == 0 || item["banned"] == "0" || item["banned"] == false)
        {
            return None;
        }
        let name = plain(s(item, "title"), 110);
        if name.is_empty() {
            return None;
        }
        static BBCODE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\[/?(?:url|img|b|i|u|h[123]|list|quote|spoiler|\*)(?:=[^\]]*)?\]")
                .unwrap()
        });
        // Keep the author's paragraph breaks, but never interpret their markup or links.
        let raw = s(item, "description");
        let cleaned = BBCODE.replace_all(&raw[..raw.floor_char_boundary(12_000)], " ");
        let description = cleaned
            .lines()
            .map(|line| {
                let line = line.trim();
                let content = line
                    .strip_prefix("**")
                    .and_then(|s| s.strip_suffix("**"))
                    .unwrap_or(line);
                plain(content, 2400)
            })
            .filter(|line| !line.is_empty())
            .take(40)
            .collect::<Vec<_>>()
            .join("\n\n")
            .chars()
            .take(2400)
            .collect();
        Some(Self {
            name,
            app_id: u32::try_from(count(&item["consumer_app_id"])).unwrap_or(0),
            app: String::new(),
            tag: clean(s(&item["tags"][0], "tag"), 36),
            subscribers: count(&item["subscriptions"]),
            favourites: count(&item["favorited"]),
            size: count(&item["file_size"]),
            description,
            gallery: artwork(s(item, "preview_url")).into_iter().collect(),
            items: Vec::new(),
        })
    }
    pub(in crate::media) fn extras(&mut self, page: &str) {
        // Only read the static game name, required item IDs and gallery
        // entries. Ordinary links in the creator's description are ignored.
        static NAME: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"class="apphub_AppName[^"]*">\s*([^<]+)"#).unwrap());
        static REQUIRED: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"href="https://steamcommunity\.com/(?:workshop|sharedfiles)/filedetails/\?id=([0-9]{1,20})"[^>]*>\s*<div class="requiredItem">\s*([^<]+)"#).unwrap()
        });
        static SHOTS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"'previewid'\s*:\s*'[0-9]+'\s*,\s*'url'\s*:\s*'(https://images\.steamusercontent\.com/ugc/[0-9]+/[a-fA-F0-9]+/)"#).unwrap()
        });
        if let Some(name) = NAME.captures(page) {
            self.app = plain(&name[1], 72)
        }
        if let Some((_, tail)) = page.split_once("id=\"RequiredItems\"") {
            let section = &tail[..tail.floor_char_boundary(32 * 1024)];
            for item in REQUIRED.captures_iter(section).take(32) {
                if let Ok(id) = item[1].parse::<u64>() {
                    let title = plain(&item[2], 90);
                    if id > 0 && !title.is_empty() && !self.items.iter().any(|v| v.0 == id) {
                        self.items.push((id, title))
                    }
                }
            }
        }
        // Workshop cover art is often square. Start with a screenshot when the
        // creator provided one, keeping the original artwork in the gallery.
        let covers = self.gallery.len();
        for shot in SHOTS.captures_iter(page).take(14) {
            let url = format!("{}?imw=960&ima=fit", &shot[1]);
            if !self.gallery.contains(&url) {
                self.gallery.push(url)
            }
        }
        if self.gallery.len() > covers {
            self.gallery.rotate_left(covers);
        }
    }
}
