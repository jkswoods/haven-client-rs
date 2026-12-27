//! Parse known public resources, not arbitrary embed HTML. IDs form the only
//! inputs to opt-in lookups. Never forward credentials, query strings or
//! provider-supplied links to the HTTP client.
use super::{clean, external, param};
use url::Url;

pub(super) mod api;
pub(crate) mod maps;
mod services;
pub(crate) use api::{
    Album, Data, Definition, Game, GameReviews, Repository, Social, SteamTag, Video, Workshop,
};
pub(crate) use services::{workshop_url, Music, Post, ThreadLink, Twitch};

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) struct Repo {
    pub slug: String,
    pub thread: Option<(bool, u32)>,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Share {
    Maps(String),
    OldMap(String),
    Spotify(String),
    Reddit(String, String),
    TikTok(String),
    Mobile(String),
    Short(String),
}

impl Share {
    pub fn is_map(&self) -> bool {
        matches!(self, Self::Maps(_) | Self::OldMap(_))
    }
    fn address(&self) -> String {
        match self {
            Self::Maps(code) => format!("https://maps.app.goo.gl/{code}"),
            Self::Spotify(code) => format!("https://spotify.link/{code}"),
            Self::Reddit(sub, code) => format!("https://www.reddit.com/r/{sub}/s/{code}/"),
            Self::OldMap(code) => format!("https://goo.gl/maps/{code}"),
            Self::TikTok(code) => format!("https://www.tiktok.com/t/{code}/"),
            Self::Mobile(code) => format!("https://vm.tiktok.com/{code}/"),
            Self::Short(code) => format!("https://vt.tiktok.com/{code}/"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    Steam(u32),
    SteamTag(SteamTag),
    Workshop(u64),
    Twitch(Twitch),
    Spotify(Music),
    X(Post),
    Reddit(ThreadLink),
    Github(Repo),
    Map(maps::Place),
    Youtube {
        id: String,
        seconds: u32,
    },
    TikTok {
        author: String,
        id: String,
    },
    Dictionary {
        term: String,
        definition: Option<u64>,
    },
    Share(Share),
}
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Query {
    Game(u32),
    GameReviews(u32),
    SteamTag(SteamTag),
    Workshop(u64),
    Twitch(Twitch),
    Spotify(Music),
    Tracks(String),
    Repo(Repo),
    Readme(String),
    TikTok(String, String),
    Word(String),
    Share(Share),
}
fn string(value: &str, max: usize, extra: &str) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || extra.as_bytes().contains(&c))
}
fn positive(text: &str) -> Option<u32> {
    text.bytes()
        .all(|c| c.is_ascii_digit())
        .then(|| text.parse().ok())
        .flatten()
        .filter(|n| *n > 0)
}
fn field(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}
pub(crate) const MAX_SECONDS: u32 = 86_399;
fn timecode(text: &str) -> Option<u32> {
    let mut secs = 0u32;
    let mut number = 0u32;
    for c in text.chars() {
        if let Some(value) = c.to_digit(10) {
            number = number.checked_mul(10)?.checked_add(value)?;
        } else {
            let factor = match c {
                'h' => 3600,
                'm' => 60,
                's' => 1,
                _ => return None,
            };
            secs = secs.checked_add(number.checked_mul(factor)?)?;
            number = 0;
        }
    }
    secs.checked_add(number).filter(|n| *n <= MAX_SECONDS)
}
pub(crate) fn word_link(word: &str) -> String {
    format!(
        "https://www.urbandictionary.com/define.php?term={}",
        param(word)
    )
}

pub(crate) fn youtube_link(id: &str, secs: u32) -> String {
    if secs == 0 {
        format!("https://youtu.be/{id}")
    } else {
        format!("https://youtu.be/{id}?t={secs}")
    }
}
pub(crate) fn tiktok_link(author: &str, id: &str) -> String {
    format!("https://www.tiktok.com/@{author}/video/{id}")
}
impl Target {
    pub fn detect(src: &str) -> Option<Self> {
        let url = external(src)?;
        if url.port().is_some() {
            return None;
        }
        let host = url
            .host_str()?
            .strip_prefix("www.")
            .unwrap_or(url.host_str()?);
        let path = url.path().trim_matches('/');
        let parts = path.split('/').collect::<Vec<_>>();
        let segments = parts.as_slice();
        let share = |s: &str| string(s, 80, "_-").then(|| s.to_owned());
        Some(match (host, segments) {
            ("store.steampowered.com", ["app", id, ..]) => Self::Steam(positive(id)?),
            ("store.steampowered.com", ["tags", lang, name]) => {
                Self::SteamTag(SteamTag::named(lang, name)?)
            }
            ("store.steampowered.com", ["search"]) => Self::SteamTag(SteamTag::search(&url)?),
            ("github.com", [owner, repo, rest @ ..]) => {
                let repo = repo.strip_suffix(".git").unwrap_or(repo);
                if !string(owner, 39, "-")
                    || !string(repo, 100, "._-")
                    || repo == "."
                    || repo == ".."
                    || matches!(
                        *owner,
                        "orgs"
                            | "users"
                            | "settings"
                            | "features"
                            | "marketplace"
                            | "topics"
                            | "search"
                            | "collections"
                            | "sponsors"
                            | "notifications"
                            | "login"
                            | "apps"
                    )
                {
                    return None;
                }
                let thread = match rest {
                    ["issues", n, ..] => Some((false, positive(n)?)),
                    ["pull", n, ..] => Some((true, positive(n)?)),
                    _ => None,
                };
                Self::Github(Repo {
                    slug: format!("{owner}/{repo}"),
                    thread,
                })
            }
            (
                "youtube.com"
                | "m.youtube.com"
                | "music.youtube.com"
                | "youtube-nocookie.com"
                | "youtu.be",
                _,
            ) => {
                let id = match (host, segments) {
                    ("youtu.be", [id]) => id.to_string(),
                    (_, ["watch"]) => field(&url, "v")?,
                    (_, ["shorts" | "live" | "embed", id, ..]) => id.to_string(),
                    _ => return None,
                };
                if !string(&id, 11, "_-") || id.len() != 11 {
                    return None;
                }
                let time = field(&url, "t")
                    .or_else(|| field(&url, "start"))
                    .or_else(|| url.fragment()?.strip_prefix("t=").map(str::to_owned));
                Self::Youtube {
                    id,
                    seconds: time.as_deref().and_then(timecode).unwrap_or(0),
                }
            }
            ("tiktok.com" | "m.tiktok.com", [who, "video", id]) => {
                let author = who.strip_prefix('@')?;
                if !string(author, 30, "._")
                    || !(8..=22).contains(&id.len())
                    || !id.bytes().all(|b| b.is_ascii_digit())
                {
                    return None;
                }
                Self::TikTok {
                    author: author.into(),
                    id: id.to_string(),
                }
            }
            ("tiktok.com", ["t", code]) => Self::Share(Share::TikTok(share(code)?)),
            ("vm.tiktok.com", [code]) => Self::Share(Share::Mobile(share(code)?)),
            ("vt.tiktok.com", [code]) => Self::Share(Share::Short(share(code)?)),
            ("urbandictionary.com", ["define.php"]) => {
                let term = field(&url, "term")?;
                let term = term.trim();
                if term.is_empty() || term.chars().count() > 96 || clean(term, 96) != term {
                    return None;
                }
                Self::Dictionary {
                    term: term.into(),
                    definition: field(&url, "defid").and_then(|s| s.parse().ok()),
                }
            }
            ("spotify.link", [code]) => Self::Share(Share::Spotify(share(code)?)),
            ("reddit.com" | "old.reddit.com" | "m.reddit.com", ["r", sub, "s", code])
                if string(sub, 40, "_") =>
            {
                Self::Share(Share::Reddit(sub.to_string(), share(code)?))
            }
            ("maps.app.goo.gl", [code]) => Self::Share(Share::Maps(share(code)?)),
            ("goo.gl", ["maps", code]) => Self::Share(Share::OldMap(share(code)?)),
            _ if maps::is_maps(host, segments) => Self::Map(maps::Place::parse(&url, segments)?),
            _ => return services::detect(host, segments, &url),
        })
    }

    pub fn lookup(&self) -> Option<Query> {
        Some(match self {
            Self::Steam(id) => Query::Game(*id),
            Self::SteamTag(tag) => Query::SteamTag(tag.clone()),
            Self::Workshop(id) => Query::Workshop(*id),
            Self::Twitch(stream) => Query::Twitch(stream.clone()),
            Self::Spotify(music) => Query::Spotify(music.clone()),
            Self::Github(repo) => Query::Repo(repo.clone()),
            Self::TikTok { author, id } => Query::TikTok(author.clone(), id.clone()),
            Self::Dictionary { term, .. } => Query::Word(term.clone()),
            Self::Share(Share::Reddit(..)) => return None,
            Self::Share(link) => Query::Share(link.clone()),
            _ => return None,
        })
    }

    pub fn resolved(&self, candidate: &str) -> Option<Self> {
        let Self::Share(link) = self else { return None };
        let item = Self::detect(candidate)?;
        match (&item, link) {
            (Self::Map(_), Share::Maps(_) | Share::OldMap(_))
            | (Self::TikTok { .. }, Share::Mobile(_) | Share::Short(_) | Share::TikTok(_))
            | (Self::Spotify(_), Share::Spotify(_)) => Some(item),
            (Self::Reddit(post), Share::Reddit(sub, _))
                if post
                    .community
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(sub)) =>
            {
                Some(item)
            }
            _ => None,
        }
    }
}
#[cfg(test)]
mod tests;
