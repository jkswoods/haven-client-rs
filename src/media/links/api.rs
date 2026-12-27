//! Provider JSON is treated as untrusted text. All request origins here are
//! constants. Short links yield a new validated ID, never a followed redirect.
use super::{clean, external, param, tiktok_link, Query, Repo, Target};
use crate::{protocol, s};
use serde_json::{json, Value};
use std::time::Duration;
mod channels;
mod music;
mod steam_tags;
mod workshop;
pub(crate) use channels::{Broadcast, Social};
pub(crate) use music::{Album, Record};
pub(crate) use steam_tags::{SteamTag, TagGames};
pub(crate) use workshop::Workshop;

pub(in crate::media) const AGENT: &str = concat!(
    "HavenNative/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/jkswoods/haven-client-rs)"
);
const UNAVAILABLE: &str =
    "Details unavailable. The provider may have limited requests or removed this item.";
const LIMIT: u64 = 1_572_864;

#[derive(Default, Debug)]
pub(crate) struct Game {
    pub title: String,
    pub blurb: String,
    pub price: String,
    pub currency: String,
    pub discount: u32,
    pub original: String,
    pub metacritic: Option<u32>,
    pub developer: String,
    pub gallery: Vec<String>,
    pub originals: std::collections::HashMap<String, String>,
}
#[derive(Debug)]
pub(crate) struct GameReviews {
    pub label: String,
    pub positive: Option<u32>,
    pub total: u64,
}
#[derive(Default, Debug)]
pub(crate) struct Repository {
    pub summary: String,
    pub stars: u64,
    pub forks: u64,
    pub language: String,
    pub license: String,
    pub branch: String,
    pub avatar: Option<String>,
    pub tags: Vec<String>,
}
#[derive(Debug)]
pub(crate) struct Thread {
    pub title: String,
    pub author: String,
    pub state: &'static str,
    pub body: String,
    pub comments: u64,
    pub labels: Vec<String>,
    pub changes: Option<(u64, u64, u64)>,
}
#[derive(Default, Debug)]
pub(crate) struct Video {
    pub title: String,
    pub poster: Option<String>,
    pub creator: String,
    pub sound: String,
    pub seconds: u64,
    pub likes: u64,
    pub views: u64,
    pub comments: u64,
}
#[derive(Debug)]
pub(crate) struct Definition {
    pub id: u64,
    pub author: String,
    pub text: String,
    pub example: String,
    pub related: Vec<String>,
    pub up: u64,
    pub down: u64,
}

#[derive(Debug)]
pub(crate) enum Data {
    Game(Game),
    GameReviews(GameReviews),
    SteamTag(TagGames),
    Workshop(Workshop),
    Twitch(Broadcast),
    Spotify(Record),
    Tracks(Album),
    Github(Repository),
    GithubThread(Thread),
    Readme(String),
    TikTok(Video),
    Word(Vec<Definition>),
    Resolved(Target),
}

fn get_response(url: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    protocol::http_for(Duration::from_secs(6))
        .get(url)
        .header("User-Agent", AGENT)
        .header("Accept", accept)
        .call()
        .map_err(|_| UNAVAILABLE.into())
}
fn request(url: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    let response = get_response(url, accept)?;
    match response.status().as_u16() {
        200..=399 => Ok(response),
        429 | 403 => Err("The provider declined this request. Try again later.".into()),
        _ => Err(UNAVAILABLE.into()),
    }
}
fn body(url: &str, accept: &str, limit: u64) -> Result<String, String> {
    let mut response = request(url, accept)?;
    if !response.status().is_success() {
        return Err(UNAVAILABLE.into());
    }
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_string()
        .map_err(|_| UNAVAILABLE.into())
}
fn json_body(url: &str) -> Result<Value, String> {
    let text = body(url, "application/json", LIMIT)?;
    serde_json::from_str(&text).map_err(|_| UNAVAILABLE.into())
}

fn image(text: &str, domains: &[&str]) -> Option<String> {
    let u = external(text)?;
    let host = u.host_str()?;
    (u.scheme() == "https"
        && u.port().is_none()
        && domains.iter().any(|&domain| {
            host == domain
                || host
                    .strip_suffix(domain)
                    .is_some_and(|base| base.ends_with('.'))
        }))
    .then(|| text.to_owned())
}
fn count(v: &Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_str()?.parse().ok())
        .unwrap_or_default()
}
fn plain(text: &str, n: usize) -> String {
    let text = text
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "’")
        .replace("&nbsp;", " ");
    clean(&text, n)
}

impl GameReviews {
    pub(in crate::media) fn parse(ratings: &Value) -> Option<Self> {
        let score = &ratings["response"]["query_summary"];
        let total = count(&score["total_reviews"]);
        if total == 0 {
            return None;
        }
        let positive = score["total_positive"]
            .as_u64()
            .or_else(|| score["total_positive"].as_str()?.parse().ok())
            .filter(|n| *n <= total)
            .map(|n| (n as f64 * 100. / total as f64).round() as u32);
        Some(Self {
            label: clean(s(score, "review_score_desc"), 54),
            positive,
            total,
        })
    }
}

impl Game {
    pub(in crate::media) fn parse(id: u32, listing: &Value) -> Option<Self> {
        let result = &listing[id.to_string()];
        let game = &result["data"];
        if result["success"] != true
            || game["steam_appid"]
                .as_u64()
                .is_some_and(|other| other != u64::from(id))
        {
            return None;
        }
        let mut out = Game {
            title: plain(s(game, "name"), 112),
            blurb: plain(s(game, "short_description"), 340),
            developer: clean(game["developers"][0].as_str().unwrap_or_default(), 64),
            metacritic: u32::try_from(count(&game["metacritic"]["score"]))
                .ok()
                .filter(|n| (1..=100).contains(n)),
            ..Default::default()
        };
        let price = &game["price_overview"];
        if game["is_free"] == true {
            out.price = "Free to play".into()
        } else if !s(price, "final_formatted").is_empty() {
            out.price = clean(s(price, "final_formatted"), 24);
            out.currency = clean(s(price, "currency"), 6);
            out.original = clean(s(price, "initial_formatted"), 24);
            out.discount = count(&price["discount_percent"]).min(100) as u32;
        } else if game["release_date"]["coming_soon"] == true {
            out.price = clean(s(&game["release_date"], "date"), 28);
        }
        let pictures = game["screenshots"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|shot| s(shot, "path_thumbnail"))
            .chain([s(game, "header_image")]);
        for uri in pictures
            .filter_map(|u| image(u, &["steamstatic.com", "steamcontent.com"]))
            .take(20)
        {
            if !out.gallery.contains(&uri) {
                out.gallery.push(uri)
            }
        }
        for shot in game["screenshots"]
            .as_array()
            .into_iter()
            .flatten()
            .take(20)
        {
            let small = s(shot, "path_thumbnail");
            if let Some(full) = image(
                s(shot, "path_full"),
                &["steamstatic.com", "steamcontent.com"],
            ) {
                if out.gallery.iter().any(|item| item == small) && small != full {
                    out.originals.insert(small.into(), full);
                }
            }
        }
        (!out.title.is_empty()).then_some(out)
    }
}

impl Repository {
    pub(in crate::media) fn parse(repo: &Repo, v: &Value) -> Option<Self> {
        if !s(v, "full_name").eq_ignore_ascii_case(&repo.slug) || v["private"] != false {
            return None;
        }
        let mut data = Self {
            summary: clean(s(v, "description"), 360),
            stars: count(&v["stargazers_count"]),
            forks: count(&v["forks_count"]),
            language: clean(s(v, "language"), 36),
            license: clean(s(&v["license"], "spdx_id"), 36),
            branch: clean(s(v, "default_branch"), 52),
            avatar: image(
                s(&v["owner"], "avatar_url"),
                &["avatars.githubusercontent.com"],
            ),
            tags: v["topics"]
                .as_array()
                .into_iter()
                .flatten()
                .take(24)
                .filter_map(Value::as_str)
                .filter(|name| super::string(name, 50, "-"))
                .take(6)
                .map(str::to_owned)
                .collect(),
        };
        if data.license == "NOASSERTION" {
            data.license.clear()
        }
        Some(data)
    }
}

impl Thread {
    // One anonymous request per discussion. Verify the repository, number
    // and resource type before displaying any returned text or statistics.
    pub(in crate::media) fn parse(repo: &Repo, v: &Value) -> Option<Self> {
        let (pull, number) = repo.thread?;
        let kind = if pull { "pull" } else { "issues" };
        if count(&v["number"]) != u64::from(number)
            || !s(v, "html_url")
                .eq_ignore_ascii_case(&format!("https://github.com/{}/{kind}/{number}", repo.slug))
            || v["private"] == true
            || v["repository"]["private"] == true
        {
            return None;
        }
        if pull {
            let base = &v["base"]["repo"];
            if base["private"] != false || !s(base, "full_name").eq_ignore_ascii_case(&repo.slug) {
                return None;
            }
        } else if v["pull_request"].is_object()
            || !s(v, "repository_url")
                .eq_ignore_ascii_case(&format!("https://api.github.com/repos/{}", repo.slug))
        {
            return None;
        }
        let state = match s(v, "state") {
            "closed" if pull && (v["merged"] == true || v["merged_at"].is_string()) => "Merged",
            "closed" => "Closed",
            "open" if pull && v["draft"] == true => "Draft",
            "open" => "Open",
            _ => return None,
        };
        let title = clean(s(v, "title"), 180);
        let labels = v["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .take(4)
            .map(|v| clean(s(v, "name"), 36))
            .filter(|s| !s.is_empty())
            .collect();
        let changes = if pull {
            v["changed_files"]
                .as_u64()
                .map(|files| (files, count(&v["additions"]), count(&v["deletions"])))
        } else {
            None
        };
        (!title.is_empty()).then(|| Self {
            title,
            state,
            labels,
            changes,
            author: clean(s(&v["user"], "login"), 39),
            body: excerpt(s(v, "body")),
            comments: count(&v["comments"]).saturating_add(if pull {
                count(&v["review_comments"])
            } else {
                0
            }),
        })
    }
}

/// GitHub can mix multiline HTML, badges and Markdown, especially at the
/// top of a README. Keep a bounded plain-text excerpt and fetch no links.
pub(in crate::media) fn excerpt(md: &str) -> String {
    use regex::Regex;
    use std::sync::LazyLock;
    static MARKUP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<!--.*?-->|<script\b[^>]*>.*?</script>|<style\b[^>]*>.*?</style>|</?[a-z][^<>]*>|!\[[^\]]*\]\([^\)]*\)").unwrap()
    });
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[([^\[\]\n]+)\](?:\([^\)\n]*\)|\[[^\]\n]*\])?").unwrap());
    let text = MARKUP.replace_all(md, " ");
    let mut out = String::new();
    let mut separate = false;
    let mut code = false;
    for line in text.lines().take(512) {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            code = !code;
            separate = true;
            continue;
        }
        if line.is_empty() {
            separate = true;
            continue;
        }
        if line.starts_with('[') && line.contains("]:") || line == "---" || line == "===" {
            continue;
        }
        let heading = line.starts_with('#');
        let bullet = line.starts_with("- ") || line.starts_with("* ");
        let words = if code {
            clean(line, 420)
        } else {
            let visible = LINK
                .replace_all(line, "$1")
                .replace("**", "")
                .replace("__", "")
                .replace('`', "");
            let content = if bullet {
                visible.get(2..).unwrap_or_default()
            } else {
                visible.trim_start_matches(['#', '>'])
            };
            plain(content, 420)
        };
        if words.is_empty() || words.starts_with("https://") {
            continue;
        }
        if !out.is_empty() {
            out.push_str(if separate || heading {
                "\n\n"
            } else if bullet || code {
                "\n"
            } else {
                " "
            });
        }
        if bullet {
            out.push_str("• ")
        }
        out.push_str(&words);
        separate = heading;
        if out.len() >= 9000 {
            break;
        }
    }
    out
}

impl Video {
    pub(in crate::media) fn parse(id: &str, page: &str) -> Option<Self> {
        // Public TikTok pages can include a JSON record even when oEmbed
        // only supplies a player. Ignore scripts, HTML and all stream URLs.
        let (_, start) = page.split_once("id=\"__UNIVERSAL_DATA_FOR_REHYDRATION__\"")?;
        let (_, json) = start.split_once('>')?;
        let (json, _) = json.split_once("</script>")?;
        let data: Value = serde_json::from_str(json).ok()?;
        let clip = &data["__DEFAULT_SCOPE__"]["webapp.video-detail"]["itemInfo"]["itemStruct"];
        if s(clip, "id") != id {
            return None;
        }
        let stats = &clip["stats"];
        Some(Self {
            title: clean(s(clip, "desc"), 600),
            creator: clean(s(&clip["author"], "nickname"), 60),
            sound: clean(s(&clip["music"], "title"), 86),
            seconds: count(&clip["video"]["duration"]),
            poster: image(
                s(&clip["video"], "cover"),
                &[
                    "tiktokcdn.com",
                    "tiktokcdn-us.com",
                    "tiktokcdn-eu.com",
                    "tiktokv.com",
                ],
            ),
            likes: count(&stats["diggCount"]),
            views: count(&stats["playCount"]),
            comments: count(&stats["commentCount"]),
        })
    }
    fn oembed(id: &str, v: &Value) -> Option<Self> {
        if v["embed_product_id"].as_str().is_some_and(|n| n != id) {
            return None;
        }
        let data = Self {
            title: clean(s(v, "title"), 600),
            creator: clean(s(v, "author_name"), 60),
            poster: image(
                s(v, "thumbnail_url"),
                &[
                    "tiktokcdn.com",
                    "tiktokcdn-us.com",
                    "tiktokcdn-eu.com",
                    "tiktokv.com",
                ],
            ),
            ..Default::default()
        };
        (!data.title.is_empty() || data.poster.is_some()).then_some(data)
    }
}

pub(in crate::media) fn definitions(term: &str, v: &Value) -> Option<Vec<Definition>> {
    let text = |input: &str| clean(input, 2400).replace(['[', ']'], "");
    let entries = v["list"]
        .as_array()?
        .iter()
        .take(16)
        .filter(|entry| s(entry, "word").trim().to_lowercase() == term.to_lowercase())
        .filter_map(|entry| {
            let raw = s(entry, "definition");
            let def = text(raw);
            let mut related = Vec::new();
            for word in raw
                .split('[')
                .skip(1)
                .take(32)
                .filter_map(|s| s.split_once(']').map(|(term, _)| term.trim()))
            {
                if word.len() <= 42
                    && word.chars().any(char::is_alphabetic)
                    && clean(word, 32) == word
                    && !word.eq_ignore_ascii_case(term)
                    && !related
                        .iter()
                        .any(|s: &String| s.eq_ignore_ascii_case(word))
                {
                    related.push(word.to_owned());
                    if related.len() == 5 {
                        break;
                    }
                }
            }
            (!def.is_empty()).then(|| Definition {
                id: count(&entry["defid"]),
                author: clean(s(entry, "author"), 48),
                text: def,
                example: text(s(entry, "example")),
                related,
                up: count(&entry["thumbs_up"]),
                down: count(&entry["thumbs_down"]),
            })
        })
        .collect::<Vec<_>>();
    (!entries.is_empty()).then_some(entries)
}

impl Query {
    pub(in crate::media) fn fetch(&self) -> Result<Data, String> {
        let data = match self {
            Query::SteamTag(tag) => tag.get().map(Data::SteamTag),
            Query::Workshop(id) => Workshop::get(*id).map(Data::Workshop),
            Query::Twitch(source) => Broadcast::get(source).map(Data::Twitch),
            Query::Spotify(record) => Record::get(record).map(Data::Spotify),
            Query::Tracks(id) => return Album::get(id).map(Data::Tracks),
            Query::Game(id) => {
                let listing = json_body(&format!(
                    "https://store.steampowered.com/api/appdetails?appids={id}&l=english&filters=basic,price_overview,developers,metacritic,screenshots,release_date"
                ))?;
                Game::parse(*id, &listing).map(Data::Game)
            }
            Query::GameReviews(id) => {
                let input =
                    param(&json!({"appid":id,"languages":["all"],"num_per_page":1}).to_string());
                let ratings = json_body(&format!(
                    "https://api.steampowered.com/IUserReviewsService/GetAppReviews/v1/?input_json={input}"
                ))?;
                GameReviews::parse(&ratings).map(Data::GameReviews)
            }
            Query::Repo(repo) => {
                let base = format!("https://api.github.com/repos/{}", repo.slug);
                if let Some((pull, n)) = repo.thread {
                    let route = if pull { "pulls" } else { "issues" };
                    Thread::parse(repo, &json_body(&format!("{base}/{route}/{n}"))?)
                        .map(Data::GithubThread)
                } else {
                    Repository::parse(repo, &json_body(&base)?).map(Data::Github)
                }
            }
            Query::Readme(slug) => {
                let md = body(
                    &format!("https://api.github.com/repos/{slug}/readme"),
                    "application/vnd.github.raw+json",
                    384 * 1024,
                )?;
                let text = excerpt(&md);
                (!text.trim().is_empty()).then_some(Data::Readme(text))
            }
            Query::Word(word) => {
                let v = json_body(&format!(
                    "https://api.urbandictionary.com/v0/define?term={}",
                    param(word)
                ))?;
                definitions(word, &v).map(Data::Word)
            }
            Query::TikTok(author, id) => {
                let link = tiktok_link(author, id);
                let page = body(&link, "text/html", LIMIT).unwrap_or_default();
                Video::parse(id, &page)
                    .or_else(|| {
                        let data = json_body(&format!(
                            "https://www.tiktok.com/oembed?url={}",
                            param(&link)
                        ))
                        .ok()?;
                        Video::oembed(id, &data)
                    })
                    .map(Data::TikTok)
            }
            Query::Share(share @ super::Share::Spotify(_)) => {
                let v = json_body(&format!(
                    "https://open.spotify.com/oembed?url={}",
                    param(&share.address())
                ))?;
                Target::Share(share.clone())
                    .resolved(s(&v, "iframe_url"))
                    .map(Data::Resolved)
            }
            Query::Share(super::Share::Reddit(..)) => None,
            Query::Share(share) => {
                let response = request(&share.address(), "text/html")?;
                response
                    .headers()
                    .get("Location")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|url| Target::Share(share.clone()).resolved(url))
                    .map(Data::Resolved)
            }
        };
        data.ok_or_else(|| UNAVAILABLE.into())
    }
}
