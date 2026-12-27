use super::*;
use serde_json::{json, Value};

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
    let game = Game::parse(7, &app).unwrap();
    assert_eq!(game.price, "£7.50");
    assert_eq!(GameReviews::parse(&rating).unwrap().positive, Some(99));
    assert_eq!(game.discount, 25);
    assert_eq!(game.gallery, ["https://cdn.steamstatic.com/shot.jpg"]);
    assert!(Game::parse(8, &app).is_none());
    assert!(GameReviews::parse(&json!({})).is_none());
    assert_eq!(
        Game::parse(
            3,
            &json!({"3":{"success":true,"data":{"name":"Free","is_free":true}}}),
        )
        .unwrap()
        .price,
        "Free to play"
    );
}

#[test]
fn empty_or_inconsistent_review_counts_do_not_invent_a_rating() {
    let summary = |total: Value, positive: Value| {
        GameReviews::parse(&json!({"response":{"query_summary":{
            "total_reviews":total, "total_positive":positive
        }}}))
    };
    assert!(summary(json!(0), json!(0)).is_none());
    for bad in [json!(null), json!("oops"), json!(11)] {
        assert_eq!(summary(json!(10), bad).unwrap().positive, None);
    }
    assert_eq!(summary(json!("10"), json!("0")).unwrap().positive, Some(0));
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
    let mut issue = json!({"number":4,"html_url":"https://github.com/a/b/pull/4","base":{"repo":value},"merged_at":"today","title":"Fix","state":"closed","comments":2,"review_comments":3});
    let data = Repository::parse(&repo, &value).unwrap();
    assert_eq!(data.stars, 555);
    let thread = api::Thread::parse(&repo, &issue).unwrap();
    assert_eq!(thread.state, "Merged");
    assert_eq!(thread.comments, 5);
    issue["base"]["repo"]["private"] = true.into();
    assert!(api::Thread::parse(&repo, &issue).is_none());
    assert!(data.avatar.is_none());
    assert!(Repository::parse(&repo, &json!({"full_name":"a/b","private":true})).is_none());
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

#[test]
fn shortened_music_and_thread_links_keep_provider_and_community() {
    let album = "https://open.spotify.com/embed/album/2noRn2Aes5aoNVsU6iWThc?utm_source=oembed";
    let post = "https://www.reddit.com/r/rust/comments/abc123/thread/";
    let music = Target::detect("https://spotify.link/ShortExample").unwrap();
    let reddit =
        Target::detect("https://www.reddit.com/r/rust/s/ShortExample?ref=ignored").unwrap();
    let video = Target::detect("https://vm.tiktok.com/ShortExample").unwrap();
    assert_eq!(music.resolved(album), Target::detect(album));
    assert_eq!(reddit.resolved(post), Target::detect(post));
    assert!(reddit.lookup().is_none());
    assert!(music.resolved(post).is_none());
    assert!(reddit.resolved(album).is_none());
    assert!(reddit
        .resolved("https://reddit.com/r/elsewhere/comments/abc123/thread/")
        .is_none());
    assert!(video.resolved(album).is_none());
    assert!(music
        .resolved("https://open.spotify.com.example.org/album/2noRn2Aes5aoNVsU6iWThc")
        .is_none());
    let search = Music::search("An artist / Track #4?");
    let url = external(&search).unwrap();
    assert_eq!(url.host_str(), Some("open.spotify.com"));
    assert!(!search.contains('+'));
    assert_eq!(url.path_segments().unwrap().count(), 2);
    assert!(url.query().is_none() && url.fragment().is_none());
}

#[test]
fn profiles_and_public_broadcasts_can_only_link_to_valid_twitch_videos() {
    let channel = Twitch::Channel("example".into());
    let data = json!({"@graph":[
        {"@type":"ProfilePage","mainEntity":{"alternateName":"Example","name":"Example","image":"https://notjtvnw.net/icon.png","interactionStatistic":{"interactionType":{"@type":"https://schema.org/FollowAction"},"userInteractionCount":123}}},
        {"@type":"ItemList","itemListElement":[
            {"@type":"VideoObject","name":"VOD","url":"https://www.twitch.tv/videos/13536?ignored=q","duration":"PT1H3M7S","thumbnailUrl":["https://static-cdn.jtvnw.net/poster.jpg","https://static-cdn.jtvnw.net.example.org/no.jpg"]},
            {"@type":"VideoObject","name":"Do not open","url":"https://example.org/no"}
        ]},
        {"@type":"VideoObject","description":"Live session","publication":{"isLiveBroadcast":true},"embedUrl":"https://example.org/wrong","thumbnailUrl":"https://static-cdn.jtvnw.net/live.jpg"}
    ]});
    let page = format!(r#"<script type="application/ld+json">{data}</script>"#);
    let f = api::Broadcast::parse(&channel, &page).unwrap();
    assert_eq!(f.fans, 123);
    assert!(f.avatar.is_none());
    assert_eq!(f.videos.len(), 2);
    assert!(f.videos[0].live);
    assert_eq!(f.videos[0].link, "https://www.twitch.tv/example");
    assert!(!f.videos[1].live);
    assert_eq!(f.videos[1].seconds, 3787);
    assert_eq!(f.videos[1].link, "https://www.twitch.tv/videos/13536");
    assert_eq!(
        f.videos[1].picture.as_deref(),
        Some("https://static-cdn.jtvnw.net/poster.jpg")
    );
    assert!(api::Broadcast::parse(&Twitch::Channel("other".into()), &page).is_none());
}

#[test]
fn workshop_filters_files_and_reads_only_declared_requirements() {
    let mut v = json!({"response":{"publishedfiledetails":[{"publishedfileid":"101","result":1,"banned":0,"visibility":0,"consumer_app_id":1234,"title":"Public map","file_size":"34567890","preview_url":"https://example.org/picture.png","description":"[b]Read this[/b]"}]}});
    let mut mod_data = Workshop::parse(101, &v).unwrap();
    assert!(Workshop::parse(111, &v).is_none());
    assert_eq!(mod_data.description, "Read this");
    assert_eq!(mod_data.size, 34567890);
    assert!(mod_data.gallery.is_empty());
    let html = r#"
    <div class="apphub_AppName ellipsis">Roads &amp; Rivers</div>
    { 'previewid' : '123', 'url': 'https://images.steamusercontent.com/ugc/111/AABB22/?other=value' }
    { 'previewid' : '456', 'url': 'https://images.steamusercontent.com.example.com/ugc/111/AABB22/?' }
    <a href="https://steamcommunity.com/workshop/filedetails/?id=77"><div class="requiredItem">Ignore</div></a>
    <div id="RequiredItems">
    <a href="https://steamcommunity.com/workshop/filedetails/?id=99" target="_blank"><div class="requiredItem"> Street asset </div></a>
    <a href="https://example.org/workshop/filedetails/?id=1"><div class="requiredItem">Outside</div></a></div>
    "#;
    mod_data.extras(html);
    assert_eq!(mod_data.app, "Roads & Rivers");
    assert_eq!(mod_data.items, [(99, "Street asset".to_owned())]);
    assert_eq!(
        mod_data.gallery,
        ["https://images.steamusercontent.com/ugc/111/AABB22/?imw=960&ima=fit"]
    );
    let cover = "https://images.steamusercontent.com/ugc/111/88EE/";
    v["response"]["publishedfiledetails"][0]["preview_url"] = cover.into();
    v["response"]["publishedfiledetails"][0]["description"] =
        "**Install first**\r\n\r\n- [i]Sub item[/i]".into();
    let mut with_cover = Workshop::parse(101, &v).unwrap();
    assert_eq!(with_cover.gallery, [cover]);
    assert_eq!(with_cover.description, "Install first\n\n- Sub item");
    with_cover.extras(html);
    assert_eq!(with_cover.gallery, [mod_data.gallery[0].as_str(), cover]);
    with_cover.extras(html);
    assert_eq!(with_cover.gallery.len(), 2);
    for field in ["banned", "visibility"] {
        v["response"]["publishedfiledetails"][0][field] = 1.into();
        assert!(Workshop::parse(101, &v).is_none());
        v["response"]["publishedfiledetails"][0][field] = 0.into();
    }
}

#[test]
fn artist_and_playlist_links_never_turn_into_album_or_foreign_resources() {
    let album = Music {
        kind: "album",
        id: "2noRn2Aes5aoNVsU6iWThc".into(),
    };
    let mut body = json!({"provider_name":"Spotify","title":"Album","thumbnail_url":"https://i.scdn.co/example","iframe_url":"https://open.spotify.com/embed/album/2noRn2Aes5aoNVsU6iWThc"});
    assert!(api::Record::parse(&album, &body).unwrap().art.is_some());
    body["iframe_url"] = "https://open.spotify.com/embed/track/2noRn2Aes5aoNVsU6iWThc".into();
    assert!(api::Record::parse(&album, &body).is_none());
    let mut v = json!({"resource":album.url(),"relations":[{"target-type":"release","release":{"id":"../../not-an-id"}}]});
    assert!(Album::resolve(&album.url(), &v).is_none());
    v["relations"][0]["release"]["id"] = "12345678-1234-1234-1234-123456789abc".into();
    assert!(Album::resolve(&album.url(), &v).is_some());
    assert!(Album::resolve("https://example.org/", &v).is_none());
    v["relations"][0]["ended"] = true.into();
    assert!(Album::resolve(&album.url(), &v).is_none());
}
