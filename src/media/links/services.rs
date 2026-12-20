//! Parse public resource IDs before constructing any URI. Routes for actions,
//! profiles, private queues and authenticated playback are deliberately absent.
use super::{field, param, string, timecode, Target, Url};

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) enum Twitch {
    Channel(String),
    Video(String, u32),
    Clip(String, Option<String>),
}

fn number(s: &str) -> Option<u64> {
    (s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
        .filter(|n| *n > 0)
}
fn login(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    (string(s, 25, "_")
        && !matches!(
            lower.as_str(),
            "activate"
                | "bits"
                | "broadcast"
                | "browse"
                | "clips"
                | "creatorcamp"
                | "dashboard"
                | "directory"
                | "downloads"
                | "drops"
                | "embed"
                | "following"
                | "friends"
                | "inventory"
                | "jobs"
                | "login"
                | "logout"
                | "messages"
                | "moderator"
                | "payments"
                | "popout"
                | "prime"
                | "products"
                | "search"
                | "security"
                | "settings"
                | "signup"
                | "store"
                | "subscriptions"
                | "turbo"
                | "u"
                | "videos"
                | "wallet"
        ))
    .then_some(lower)
}
impl Twitch {
    fn parse(host: &str, path: &[&str], url: &Url) -> Option<Self> {
        let clip =
            |code: &str| (code.len() >= 4 && string(code, 112, "_-")).then(|| code.to_owned());
        Some(match (host, path) {
            ("clips.twitch.tv", [slug]) => Self::Clip(clip(slug)?, None),
            ("twitch.tv" | "m.twitch.tv", ["videos", id]) => Self::Video(
                number(id)?.to_string(),
                field(url, "t").as_deref().and_then(timecode).unwrap_or(0),
            ),
            ("twitch.tv" | "m.twitch.tv", [user, "clip", slug]) => {
                Self::Clip(clip(slug)?, Some(login(user)?))
            }
            (
                "twitch.tv" | "m.twitch.tv",
                [user] | [user, "about" | "schedule" | "videos" | "clips"],
            ) => Self::Channel(login(user)?),
            _ => return None,
        })
    }
    pub fn channel(&self) -> Option<&str> {
        match self {
            Self::Channel(user) | Self::Clip(_, Some(user)) => Some(user),
            _ => None,
        }
    }
    pub fn url(&self) -> String {
        match self {
            Self::Channel(user) => format!("https://www.twitch.tv/{user}"),
            Self::Video(id, _) => format!("https://www.twitch.tv/videos/{id}"),
            Self::Clip(slug, Some(user)) => format!("https://www.twitch.tv/{user}/clip/{slug}"),
            Self::Clip(slug, None) => format!("https://clips.twitch.tv/{slug}"),
        }
    }
    pub fn at(&self, seconds: u32) -> String {
        let mut url = self.url();
        if seconds > 0 && matches!(self, Self::Video(..)) {
            url.push_str(&format!("?t={}s", seconds.min(super::MAX_SECONDS)));
        }
        url
    }
}

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) struct Music {
    pub kind: &'static str,
    pub id: String,
}
impl Music {
    fn parse(path: &[&str]) -> Option<Self> {
        let path = match path {
            [locale, tail @ ..] if locale.starts_with("intl-") && string(locale, 16, "-") => tail,
            path => path,
        };
        let [kind, id] = path.strip_prefix(&["embed"]).unwrap_or(path) else {
            return None;
        };
        let kind = [
            "album",
            "track",
            "playlist",
            "artist",
            "show",
            "episode",
            "audiobook",
        ]
        .into_iter()
        .find(|s| s == kind)?;
        (id.len() == 22 && string(id, 22, "")).then(|| Self {
            kind,
            id: id.to_string(),
        })
    }
    pub fn url(&self) -> String {
        format!("https://open.spotify.com/{}/{}", self.kind, self.id)
    }
    pub fn uri(&self) -> String {
        format!("spotify:{}:{}", self.kind, self.id)
    }
    pub fn search(text: &str) -> String {
        format!(
            "https://open.spotify.com/search/{}",
            param(text).replace('+', "%20")
        )
    }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Post {
    pub author: String,
    pub id: u64,
    pub photo: usize,
}
impl Post {
    pub fn url(&self) -> String {
        format!("https://x.com/{}/status/{}", self.author, self.id)
    }
}
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct ThreadLink {
    pub community: Option<String>,
    pub id: String,
    pub comment: Option<String>,
}
impl ThreadLink {
    pub fn url(&self, order: &str) -> String {
        let community = self
            .community
            .as_ref()
            .map(|name| format!("/r/{name}"))
            .unwrap_or_default();
        let path = self
            .comment
            .as_ref()
            .map(|id| format!("_/{id}/"))
            .unwrap_or_default();
        let order = match order {
            "new" | "top" | "best" => order,
            _ => "best",
        };
        format!(
            "https://www.reddit.com{community}/comments/{}/{path}?sort={order}",
            self.id
        )
    }
}
fn reddit_id(id: &str) -> Option<String> {
    (id.len() >= 2 && string(id, 12, "")).then(|| id.to_lowercase())
}
pub(crate) fn workshop_url(id: u64) -> String {
    format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}")
}

pub(super) fn detect(host: &str, path: &[&str], url: &Url) -> Option<Target> {
    Some(match (host, path) {
        ("steamcommunity.com", ["sharedfiles" | "workshop", "filedetails"]) => {
            Target::Workshop(number(&field(url, "id")?)?)
        }
        ("twitch.tv" | "m.twitch.tv" | "clips.twitch.tv", _) => {
            Target::Twitch(Twitch::parse(host, path, url)?)
        }
        ("open.spotify.com", _) => Target::Spotify(Music::parse(path)?),
        (
            "x.com" | "mobile.x.com" | "twitter.com" | "mobile.twitter.com",
            [who, "status" | "statuses", id, tail @ ..],
        ) if string(who, 20, "_") => {
            let photo = match tail {
                [] | ["video", "1"] => 0,
                ["photo", n] => number(n)?.checked_sub(1).filter(|n| *n < 4)? as usize,
                _ => return None,
            };
            Target::X(Post {
                author: who.to_string(),
                id: number(id)?,
                photo,
            })
        }
        ("x.com" | "twitter.com", ["i", "web", "status", id]) => Target::X(Post {
            author: "i".into(),
            id: number(id)?,
            photo: 0,
        }),
        (
            "reddit.com" | "old.reddit.com" | "new.reddit.com" | "np.reddit.com" | "m.reddit.com",
            ["r", sub, "comments", id, tail @ ..],
        ) if string(sub, 40, "_") => {
            let comment = match tail {
                [_, comment] => Some(reddit_id(comment)?),
                [] | [_] => None,
                _ => return None,
            };
            Target::Reddit(ThreadLink {
                community: Some(sub.to_string()),
                id: reddit_id(id)?,
                comment,
            })
        }
        ("redd.it", [id]) | ("reddit.com", ["comments", id]) => Target::Reddit(ThreadLink {
            community: None,
            id: reddit_id(id)?,
            comment: None,
        }),
        _ => return None,
    })
}
