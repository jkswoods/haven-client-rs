//! Steam's public tag catalogue maps human-readable links to IDs. Only a
//! known language and a verified numeric tag ever leave the client. One
//! search result supplies all the covers, prices and scores for the card.
use super::{clean, count, image, json_body, plain, s, Value};
use crate::media::links::positive;
use url::Url;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SteamTag {
    Name(&'static str, String),
    Id(u32),
}

#[derive(Debug)]
pub(crate) struct TagGames {
    pub name: String,
    pub games: Vec<Listing>,
}

#[derive(Debug)]
pub(crate) struct Listing {
    pub id: u32,
    pub title: String,
    pub cover: Option<String>,
    pub price: String,
    pub discount: u8,
    pub reviews: String,
    pub positive: Option<u8>,
}

impl SteamTag {
    pub(in crate::media::links) fn named(lang: &str, encoded: &str) -> Option<Self> {
        let language = match lang {
            "en" => "english",
            "de" => "german",
            "fr" => "french",
            "es" => "spanish",
            "it" => "italian",
            "pt" => "portuguese",
            "pt-br" => "brazilian",
            "nl" => "dutch",
            "pl" => "polish",
            "da" => "danish",
            "sv" => "swedish",
            "no" => "norwegian",
            "fi" => "finnish",
            "cs" => "czech",
            "tr" => "turkish",
            "ru" => "russian",
            "uk" => "ukrainian",
            "ja" => "japanese",
            "ko" => "koreana",
            "zh-cn" => "schinese",
            "zh-tw" => "tchinese",
            _ => return None,
        };
        // Steam generates both City+Builder and City%20Builder. A literal
        // ampersand belongs to the path, not to a second form field.
        let input = format!("v={}", encoded.replace('&', "%26"));
        let (_, value) = url::form_urlencoded::parse(input.as_bytes()).next()?;
        if value.chars().count() > 80
            || !value.chars().any(char::is_alphanumeric)
            || !value
                .chars()
                .all(|c| c.is_alphanumeric() || " -&'+.()".contains(c))
        {
            return None;
        }
        Some(Self::Name(language, clean(&value, 80)))
    }

    pub(in crate::media::links) fn search(url: &Url) -> Option<Self> {
        // A search with more filters is not equivalent to a tag page.
        let mut id = None;
        for (key, value) in url.query_pairs() {
            match &*key {
                "tags" if id.is_none() => id = Some(positive(&value)?),
                "snr" | "l" | "ndl" => {}
                "category1" if value == "998" => {}
                _ if key.starts_with("utm_") => {}
                _ => return None,
            }
        }
        id.map(Self::Id)
    }

    fn resolve(&self, catalogue: &Value) -> Option<(u32, String)> {
        let seek = match self {
            Self::Name(_, name) => name.to_lowercase(),
            Self::Id(_) => String::new(),
        };
        catalogue.as_array()?.iter().take(2048).find_map(|item| {
            let name = clean(s(item, "name"), 80);
            let id = u32::try_from(count(&item["tagid"])).ok()?;
            let matches = match self {
                Self::Name(..) => name.to_lowercase() == seek,
                Self::Id(wanted) => *wanted == id,
            };
            (matches && id > 0 && !name.is_empty()).then_some((id, name))
        })
    }

    pub(super) fn get(&self) -> Option<TagGames> {
        let language = match self {
            Self::Name(lang, _) => *lang,
            Self::Id(_) => "english",
        };
        let catalogue = json_body(&format!(
            "https://store.steampowered.com/tagdata/populartags/{language}"
        ))
        .ok()?;
        let (id, name) = self.resolve(&catalogue)?;
        let results = json_body(&format!(
            "https://store.steampowered.com/search/results/?tags={id}&category1=998&infinite=1&l=english&start=0&count=12"
        )).ok()?;
        TagGames::parse(name, &results)
    }
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    Some(text.split_once(start)?.1.split_once(end)?.0)
}

impl Listing {
    fn parse(row: &str) -> Option<Self> {
        let (anchor, body) = row.split_once('>')?;
        if !anchor.contains("search_result_row") {
            return None;
        }
        let id = positive(between(anchor, "data-ds-appid=\"", "\"")?)?;
        let title = plain(between(body, "class=\"title\">", "<")?, 112);
        if title.is_empty() {
            return None;
        }
        let cover = between(body, "<img src=\"", "\"")
            .and_then(|url| image(url, &["steamstatic.com"]))
            .filter(|url| {
                Url::parse(url).is_ok_and(|u| u.path().contains(&format!("/steam/apps/{id}/")))
            });
        let price = between(body, "class=\"discount_final_price", "</div>")
            .and_then(|v| v.split_once('>'))
            .filter(|(_, v)| !v.contains('<'))
            .map(|(_, v)| plain(v, 26))
            .unwrap_or_default();
        let discount = between(body, "data-discount=\"", "\"")
            .and_then(|v| v.parse().ok())
            .filter(|d| *d <= 100 && !price.is_empty())
            .unwrap_or(0);
        let summary = between(body, "data-tooltip-html=\"", "\"").unwrap_or_default();
        let (reviews, score) = summary.split_once("&lt;br&gt;").unwrap_or_default();
        let positive = score
            .split_once('%')
            .and_then(|(v, _)| v.trim().parse().ok())
            .filter(|n| *n <= 100);
        Some(Self {
            id,
            title,
            cover,
            price,
            discount,
            reviews: plain(reviews, 36),
            positive,
        })
    }
}

impl TagGames {
    pub(in crate::media) fn parse(name: String, results: &Value) -> Option<Self> {
        if results["success"] != 1 && results["success"] != true {
            return None;
        }
        let mut games = Vec::new();
        for row in s(results, "results_html").split("<a ").skip(1).take(40) {
            let Some((row, _)) = row.split_once("</a>") else {
                continue;
            };
            if let Some(game) = Listing::parse(row) {
                if !games.iter().any(|other: &Listing| other.id == game.id) {
                    games.push(game);
                    if games.len() == 12 {
                        break;
                    }
                }
            }
        }
        (!games.is_empty()).then_some(Self { name, games })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::links::{Query, Target};
    use serde_json::json;

    fn tag(path: &str) -> Option<SteamTag> {
        match Target::detect(&format!("https://store.steampowered.com/{path}"))?.lookup()? {
            Query::SteamTag(tag) => Some(tag),
            _ => None,
        }
    }

    #[test]
    fn only_public_tag_names_and_single_tag_searches_resolve() {
        let catalogue =
            json!([{"tagid":4328,"name":"City Builder"},{"tagid":1698,"name":"Point & Click"}]);
        for path in [
            "tags/en/City%20Builder/?snr=tracking",
            "tags/en/City+Builder#p=4",
            "tags/en/city%20builder/",
            "search/?tags=4328&category1=998",
        ] {
            assert_eq!(
                tag(path).unwrap().resolve(&catalogue),
                Some((4328, "City Builder".into()))
            );
        }
        assert_eq!(
            tag("tags/en/Point+%26+Click"),
            tag("tags/en/Point%20&%20Click")
        );
        assert_eq!(
            tag("tags/de/St%C3%A4dtebausimulation/"),
            Some(SteamTag::Name("german", "Städtebausimulation".into()))
        );
        assert!(tag("tags/en/Unknown")
            .unwrap()
            .resolve(&catalogue)
            .is_none());
        assert!(tag("search/?tags=44")
            .unwrap()
            .resolve(&catalogue)
            .is_none());
        for path in [
            "tags/en/",
            "tags/en/City/other",
            "tags/evil/City",
            "tags/en/City%2Fother",
            "tags/en/ex%3Fq",
            "tags/en/abc%E2%80%AEbad",
            "tags/en/City%00Builder",
            "search/?tags=12%2C34",
            "search/?tags=12&tags=11",
            "search/?tags=0",
            "search/?tags=+13",
            "search/?tags=4294967296",
            "search/?term=example&tags=4328",
        ] {
            assert!(tag(path).is_none(), "{path}");
        }
    }

    #[test]
    fn only_bounded_distinct_app_rows_can_supply_prices_scores_and_steam_art() {
        let row = r#"<a href="https://example.org/untrusted" data-ds-appid="123" class="search_result_row ds">
            <div><img src="https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/123/capsule_231x87.jpg"></div>
            <span class="title">Towns &amp; Trains</span>
            <span data-tooltip-html="Very Positive&lt;br&gt;94% of 2,000 reviews are positive"></span>
            <div data-discount="25"><div class="discount_final_price">£7.50</div></div></a>"#;
        let mut html = row.repeat(2);
        html += &row.replace("123", "1,2");
        html += &row
            .replace("123", "45")
            .replace("steamstatic.com", "steamstatic.com.example.com")
            .replace("94%", "555%")
            .replace("25\"", "125\"")
            .replace(
                "discount_final_price\">£7.50",
                "discount_final_price free\">Free",
            );
        html += &row.replace("appid=\"123\"", "appid=\"900\"");
        for i in 1..20 {
            html += &row.replace("123", &i.to_string());
        }
        let list = TagGames::parse(
            "City Builder".into(),
            &json!({"success":1,"results_html":html}),
        )
        .unwrap();
        assert_eq!(list.games.len(), 12);
        let first = &list.games[0];
        assert_eq!(first.id, 123);
        assert_eq!(first.title, "Towns & Trains");
        assert_eq!(first.price, "£7.50");
        assert_eq!(first.discount, 25);
        assert_eq!(first.reviews, "Very Positive");
        assert_eq!(first.positive, Some(94));
        assert!(first.cover.is_some());
        let second = &list.games[1];
        assert_eq!(second.id, 45);
        assert_eq!(second.price, "Free");
        assert_eq!(second.discount, 0);
        assert!(second.positive.is_none() && second.cover.is_none());
        assert!(list.games[2].cover.is_none());
        assert!(TagGames::parse(
            "Tag".into(),
            &json!({"success":1,"results_html":"unavailable"})
        )
        .is_none());
        assert!(
            TagGames::parse("Tag".into(), &json!({"success":false,"results_html":row})).is_none()
        );
    }
}
