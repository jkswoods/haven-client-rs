use super::{body, clean, count, image, s, Value, LIMIT};
use crate::media::links::{string, Target, Twitch};

/// Native X fields already supplied by Haven's authenticated preview route.
/// In particular, do not make separate requests to a third-party mirror.
#[derive(Clone, Debug)]
pub(crate) struct Social {
    pub name: String,
    pub handle: String,
    pub photo: Option<String>,
    pub text: String,
    pub counts: [Option<u64>; 4],
}
impl Social {
    pub(in crate::media) fn parse(v: &Value) -> Self {
        let handle = s(v, "handle").trim_start_matches('@');
        let counts = ["replies", "reposts", "likes", "views"].map(|field| {
            let value = &v["stats"][field];
            value.as_u64().or_else(|| value.as_str()?.parse().ok())
        });
        Self {
            name: clean(s(v, "author"), 64),
            handle: if string(handle, 20, "_") {
                handle.into()
            } else {
                String::new()
            },
            photo: image(s(v, "avatar"), &["pbs.twimg.com"]),
            text: clean(s(v, "text"), 1600),
            counts,
        }
    }
}

#[derive(Default, Debug)]
pub(crate) struct Broadcast {
    pub name: String,
    pub fans: u64,
    pub avatar: Option<String>,
    pub videos: Vec<Stream>,
}
#[derive(Debug)]
pub(crate) struct Stream {
    pub title: String,
    pub link: String,
    pub picture: Option<String>,
    pub live: bool,
    pub seconds: u32,
    pub views: u64,
}

fn counter(v: &Value, action: &str) -> u64 {
    let count_data = &v["interactionStatistic"];
    let interaction = &count_data["interactionType"];
    if s(interaction, "@type").ends_with(action)
        || interaction.as_str().is_some_and(|t| t.ends_with(action))
    {
        count(&count_data["userInteractionCount"])
    } else {
        0
    }
}
fn video(v: &Value, link: String, live: bool) -> Option<Stream> {
    if v["@type"] != "VideoObject" {
        return None;
    }
    let name = if live && !s(v, "description").is_empty() {
        s(v, "description")
    } else {
        s(v, "name")
    };
    let title = clean(name, 188);
    if title.is_empty() {
        return None;
    }
    let thumbs = &v["thumbnailUrl"];
    let picture = thumbs
        .as_array()
        .map_or_else(|| std::slice::from_ref(thumbs), Vec::as_slice)
        .iter()
        .take(8)
        .filter_map(Value::as_str)
        .filter(|src| !src.contains("/_404/"))
        .filter_map(|src| {
            image(
                src,
                &[
                    "static-cdn.jtvnw.net",
                    "clips-media-assets2.twitch.tv",
                    "vod-secure.twitch.tv",
                ],
            )
        })
        .next_back();
    let seconds = s(v, "duration")
        .strip_prefix("PT")
        .and_then(|time| crate::media::links::timecode(&time.to_ascii_lowercase()))
        .unwrap_or_default();
    Some(Stream {
        title,
        picture,
        link,
        seconds,
        live,
        views: counter(v, "WatchAction"),
    })
}

impl Broadcast {
    pub(super) fn get(resource: &Twitch) -> Option<Self> {
        let page = body(&resource.url(), "text/html", LIMIT).ok()?;
        Self::parse(resource, &page)
    }
    pub(in crate::media) fn parse(resource: &Twitch, page: &str) -> Option<Self> {
        // Parse only schema.org publisher data. No player, script execution,
        // undocumented GraphQL endpoints or playback tokens.
        let mut result = Self::default();
        let mut archive = vec![];
        for part in page.split("<script").skip(1).take(80) {
            let Some((tag, content)) = part.split_once('>') else {
                continue;
            };
            if !tag.contains("application/ld+json") {
                continue;
            }
            let Some((text, _)) = content.split_once("</script>") else {
                continue;
            };
            let Ok(json) = serde_json::from_str::<Value>(text) else {
                continue;
            };
            for item in json["@graph"]
                .as_array()
                .map_or_else(|| std::slice::from_ref(&json), Vec::as_slice)
                .iter()
                .take(16)
            {
                match s(item, "@type") {
                    "ProfilePage" => {
                        let profile = &item["mainEntity"];
                        if !resource.channel().is_some_and(|name| {
                            s(profile, "alternateName").eq_ignore_ascii_case(name)
                        }) {
                            return None;
                        }
                        result.name = clean(s(profile, "name"), 45);
                        result.fans = counter(profile, "FollowAction");
                        result.avatar = image(s(profile, "image"), &["static-cdn.jtvnw.net"]);
                    }
                    "VideoObject" => {
                        let channel = matches!(resource, Twitch::Channel(_));
                        let live = item["publication"]["isLiveBroadcast"] == true;
                        if channel && !live {
                            continue;
                        }
                        let link = if let Twitch::Video(_, at) = resource {
                            resource.at(*at)
                        } else {
                            resource.url()
                        };
                        if let Some(info) = video(item, link, live) {
                            result.videos.push(info);
                        }
                    }
                    "ItemList" if matches!(resource, Twitch::Channel(_)) => {
                        for entry in item["itemListElement"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .take(10)
                        {
                            let Some(Target::Twitch(link @ (Twitch::Video(..) | Twitch::Clip(..)))) =
                                Target::detect(s(entry, "url"))
                            else {
                                continue;
                            };
                            if let Some(info) = video(entry, link.url(), false) {
                                archive.push(info)
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        result.videos.extend(archive);
        if matches!(resource, Twitch::Channel(_)) && result.name.is_empty() {
            return None;
        }
        (!result.name.is_empty() || !result.videos.is_empty()).then_some(result)
    }
}
