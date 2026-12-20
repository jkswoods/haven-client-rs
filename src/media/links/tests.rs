use super::*;
use serde_json::json;

#[test]
fn parse_only_known_public_provider_paths() {
    for url in [
        "https://youtube.com.example.org/watch?v=ZzZzzZzZzZz",
        "https://store.steampowered.com:9090/app/12",
        "https://user@github.com/owner/repo",
        "https://github.com/users/owner",
        "https://example.org/?next=https://github.com/u/repo",
        "https://github.com/u/%2fhidden",
        "https://tiktok.com/@bad%20user/video/1234567890",
        "https://vt.tiktok.com/%2F%2Fa",
        "https://youtu.be/invalid",
        "https://urbandictionary.com/define.php?term=%E2%80%AEbad",
        "https://store.steampowered.com/app/-1",
        "https://maps.google.example.com/?q=London",
        "https://google.com/search?q=London",
        "data:text/plain,https://google.com/maps/",
    ] {
        assert_eq!(Target::detect(url), None, "{url}")
    }
    assert_eq!(
        Target::detect("https://store.steampowered.com/app/413150/Stardew_Valley/?tracking=secret"),
        Some(Target::Steam(413150))
    );
    assert_eq!(
        Target::detect("https://github.com/owner/repo/pull/7/files?token=ignored"),
        Some(Target::Github(Repo {
            slug: "owner/repo".into(),
            thread: Some((true, 7))
        }))
    );
    assert_eq!(
        Target::detect("https://www.urbandictionary.com/define.php?term=good+game&defid=99"),
        Some(Target::Dictionary {
            term: "good game".into(),
            definition: Some(99)
        })
    );
    for url in [
        "https://youtu.be/aqz-KE-bpKQ?t=1m18s",
        "https://www.youtube.com/watch?v=aqz-KE-bpKQ&t=78",
        "https://m.youtube.com/shorts/aqz-KE-bpKQ#t=78s",
        "https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ?start=78",
    ] {
        assert_eq!(
            Target::detect(url),
            Some(Target::Youtube {
                id: "aqz-KE-bpKQ".into(),
                seconds: 78
            })
        );
    }
    assert_eq!(timecode("1h2m3s"), Some(3723));
    assert!(timecode("4294967295h").is_none());
}
#[test]
fn maps_keep_the_real_pin_separate_from_the_camera_and_validate_shortcuts() {
    let url="https://www.google.co.uk/maps/place/Tower+Bridge/@51.507,-0.08,14z/data=!3d51.50546!4d-0.07536!16s";
    let Target::Map(place) = Target::detect(url).unwrap() else {
        panic!()
    };
    assert_eq!(place.point, Some((51.50546, -0.07536)));
    assert_eq!(place.name, "Tower Bridge");
    assert!(!place.is_centre);
    assert_eq!(place.zoom, 14);
    assert_eq!(
        place.directions(1),
        "https://www.google.com/maps/dir/?api=1&destination=51.505460%2C-0.075360&travelmode=walking"
    );
    let short = Target::detect("https://maps.app.goo.gl/AbCD3?g_st=test").unwrap();
    assert_eq!(short.resolved(url), Some(Target::Map(place)));
    assert!(short.resolved("https://vt.tiktok.com/abc/").is_none());
    assert!(short.resolved("https://maps.app.goo.gl/other").is_none());
    assert!(short.resolved("https://example.org/").is_none());
    let Target::Map(place) = Target::detect("https://maps.google.com/?q=51.5%2C-0.1").unwrap()
    else {
        panic!()
    };
    assert_eq!(place.point, Some((51.5, -0.1)));
    let Target::Map(place) = Target::detect(
        "https://www.google.com/maps/dir/?api=1&origin=A&destination=B%26C&travelmode=transit",
    )
    .unwrap() else {
        panic!()
    };
    assert_eq!(place.mode, 2);
    assert!(place
        .directions(1)
        .ends_with("destination=B%26C&origin=A&travelmode=walking"));
    assert!(Target::detect("https://google.com/maps/@NaN,0,3z").is_none());
    assert_eq!(
        maps::Tile::new(3, -1, 1).unwrap().url(),
        "https://tile.openstreetmap.org/3/7/1.png"
    );
    assert!(maps::Tile::new(4, 0, 45).is_none());
}
#[test]
fn game_metadata_matches_the_requested_app_and_keeps_only_provider_artwork() {
    let app = json!({"7":{"success":true,"data":{"steam_appid":7,"name":"Example","price_overview":{"currency":"GBP","discount_percent":25,"final_formatted":"£7.50","initial_formatted":"£10.00"},"screenshots":[{"path_thumbnail":"https://cdn.steamstatic.com/shot.jpg"},{"path_thumbnail":"https://notsteamstatic.com/shot.jpg"},{"path_thumbnail":"http://cdn.steamstatic.com/shot.jpg"}]}}});
    let rating = json!({"response":{"query_summary":{"total_positive":987,"total_reviews":1000,"review_score_desc":"Overwhelmingly Positive"}}});
    let game = Game::parse(7, &app, &rating).unwrap();
    assert_eq!(game.price, "£7.50");
    assert_eq!(game.positive, Some(99));
    assert_eq!(game.discount, 25);
    assert_eq!(game.gallery, ["https://cdn.steamstatic.com/shot.jpg"]);
    assert!(Game::parse(8, &app, &rating).is_none());
    assert!(Game::parse(7, &app, &json!({})).unwrap().positive.is_none());
    assert_eq!(
        Game::parse(
            3,
            &json!({"3":{"success":true,"data":{"name":"Free","is_free":true}}}),
            &json!(null)
        )
        .unwrap()
        .price,
        "Free to play"
    );
}

#[test]
fn public_fields_are_bounded_and_html_is_never_executed() {
    let terms=api::definitions("gg",&json!({"list":[{"word":"GG","definition":"[Good] game","example":"GG!"},{"word":"other","definition":"Other"}]})).unwrap();
    assert_eq!(terms.len(), 1);
    assert_eq!(terms[0].text, "Good game");
    let page = r#"<script id="__UNIVERSAL_DATA_FOR_REHYDRATION__" type="application/json">{"__DEFAULT_SCOPE__":{"webapp.video-detail":{"itemInfo":{"itemStruct":{"id":"123456789","desc":"hello","stats":{"playCount":444},"video":{"cover":"https://cdn.tiktokcdn.com/cover.jpg","playAddr":"file:///etc"}}}}}}</script><script>ignore()</script>"#;
    let video = Video::parse("123456789", page).unwrap();
    assert_eq!(video.views, 444);
    assert_eq!(
        video.poster.as_deref(),
        Some("https://cdn.tiktokcdn.com/cover.jpg")
    );
    assert!(Video::parse("123456780", page).is_none());
    let repo = Repo {
        slug: "a/b".into(),
        thread: Some((true, 4)),
    };
    let value = json!({"full_name":"a/b","private":false,"stargazers_count":555,"owner":{"avatar_url":"https://example.org/avatar"}});
    let issue =
        json!({"number":4,"pull_request":{"merged_at":"today"},"title":"Fix","state":"closed"});
    let data = Repository::parse(&repo, &value, &issue).unwrap();
    assert_eq!(data.stars, 555);
    assert_eq!(data.topic.unwrap().state, "merged");
    assert!(data.avatar.is_none());
    assert!(Repository::parse(&repo, &json!({"full_name":"a/b","private":true}), &issue).is_none());
}

#[test]
fn readme_excerpts_drop_multiline_badges_and_keep_the_actual_heading_and_prose() {
    let input = r#"<div align="center">
    <img
        src="https://example.org/image.jpg"
        width="40%">
    </div>
    [![Tests](https://example.org/badge)](https://example.org/test)
    <!-- this never belongs in the preview -->
    # Read me
    This is [the project](https://example.org/project) and
    its **guide**.
    - Step one
    - Step two
    [the project]: https://example.org/
    "#;
    let text = api::excerpt(input);
    assert_eq!(
        text,
        "Read me\n\nThis is the project and its guide.\n• Step one\n• Step two"
    );
    assert!(!text.contains("https://"));
}

#[test]
fn extra_services_accept_resources_and_exclude_reserved_routes() {
    let stream = Target::detect("https://m.twitch.tv/Videos/6");
    assert!(stream.is_none());
    for user in [
        "login",
        "search",
        "directory",
        "settings",
        "videos",
        "wallet",
    ] {
        assert!(Target::detect(&format!("https://www.twitch.tv/{user}")).is_none())
    }
    for bad in [
        "https://twitch.tv.evil.example/foo",
        "https://clips.twitch.tv/%2f",
        "https://www.reddit.com/r/here/comments/12%2f3",
        "https://open.spotify.com/track/anything",
        "https://spotify.com/account/1",
        "https://x.com/name/status/12/photo/8",
        "https://twitter.com/@x/status/34",
        "https://steamcommunity.com/sharedfiles/filedetails/?id=0",
        "https://steamcommunity.com/sharedfiles/filedetails/?id=%2f23",
        "https://www.reddit.com/user/someone",
    ] {
        assert!(Target::detect(bad).is_none(), "{bad}");
    }
    for link in [
        "https://twitter.com/example/status/12345",
        "https://x.com/example/status/12345/photo/2",
        "https://www.twitch.tv/example/clip/Something",
        "https://clips.twitch.tv/AwkwardHelplessSalamanderSwiftRage",
        "https://www.twitch.tv/videos/9876?t=5m15s",
        "https://www.reddit.com/r/rust/comments/abc123/post/",
        "https://redd.it/abc123",
        "https://steamcommunity.com/workshop/filedetails/?id=54",
        "https://open.spotify.com/intl-gb/album/2noRn2Aes5aoNVsU6iWThc",
        "https://open.spotify.com/embed/album/2noRn2Aes5aoNVsU6iWThc",
    ] {
        assert!(Target::detect(link).is_some(), "{link}");
    }
    assert_eq!(
        Target::detect("https://www.twitch.tv/videos/9876?t=5m15s"),
        Some(Target::Twitch(Twitch::Video("9876".into(), 315)))
    );
    let Some(Target::Reddit(thread)) =
        Target::detect("https://old.reddit.com/r/rust/comments/abc123/foo/cd90/?ref=ignored")
    else {
        panic!()
    };
    assert_eq!(
        thread.url("new"),
        "https://www.reddit.com/r/rust/comments/abc123/_/cd90/?sort=new"
    );
}
