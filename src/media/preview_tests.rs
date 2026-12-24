//! Drive the real message widgets without a network, login or display.
use super::*;
use crate::{
    theme::{self, Palette},
    App, C,
};
use links::{api, Game, Repository, Video};
use serde_json::json;
const WORKSHOP: &str = "https://steamcommunity.com/sharedfiles/filedetails/?id=42";
const SPOTIFY: &str = "https://open.spotify.com/album/2noRn2Aes5aoNVsU6iWThc";
const X_POST: &str = "https://x.com/author/status/1000123";
const REDDIT: &str = "https://www.reddit.com/r/rust/comments/abc345/post/";
const TWITCH: &str = "https://www.twitch.tv/example";
const STEAM: &str = "https://store.steampowered.com/app/9/Example/";
const STEAM_TAG: &str = "https://store.steampowered.com/tags/en/City%20Builder/";
const GITHUB: &str = "https://github.com/example/project";
const ISSUE: &str = "https://github.com/example/project/issues/27#issuecomment-300";
const PULL: &str = "https://github.com/example/project/pull/42";
const WEBSITE: &str = "https://example.org/page";
const MAPS:&str="https://www.google.com/maps/place/Tower+Bridge/@51.50546,-0.07536,16z/data=!3d51.50546!4d-0.07536";
const TIKTOK: &str = "https://www.tiktok.com/@example/video/123456789";
const YOUTUBE: &str = "https://youtu.be/aqz-KE-bpKQ?t=78";
const URBAN: &str = "https://www.urbandictionary.com/define.php?term=GG";

struct Example {
    app: App,
    ctx: eg::Context,
    width: f32,
    url: &'static str,
    msg: Value,
    p: Palette,
}
struct Shot {
    output: eg::FullOutput,
    y: f32,
}
impl Shot {
    fn find(&self, label: &str) -> Option<eg::Pos2> {
        self.output.shapes.iter().find_map(|s| match &s.shape {
            eg::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
            _ => None,
        })
    }
    fn at(&self, label: &str) -> eg::Pos2 {
        self.find(label)
            .unwrap_or_else(|| panic!("Missing {label}"))
    }
    fn opens(&self) -> Option<&str> {
        self.output
            .platform_output
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                eg::OutputCommand::OpenUrl(link) => Some(link.url.as_str()),
                _ => None,
            })
    }
    fn copies(&self, value: &str) -> bool {
        self.output
            .platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd,eg::OutputCommand::CopyText(v) if v==value))
    }
}

impl Example {
    fn new(url: &'static str) -> Self {
        let ctx = eg::Context::default();
        theme::fonts(&ctx);
        let p = Palette::default();
        p.apply(&ctx);
        let mut app = App {
            active: json!({"code":"example"}),
            ..Default::default()
        };
        app.prefs.provider_previews = true;
        Self {
            ctx,
            app,
            p,
            url,
            msg: json!({"content":url}),
            width: 620.,
        }
    }
    fn put(&self, key: Key, value: Cached) {
        let now = Instant::now();
        self.app.media.store.borrow_mut().insert(
            key,
            Entry {
                value,
                used: now,
                created: now,
            },
        );
    }
    fn info(&self) {
        let v = json!({"title":"Example title","description":"A description","image":"https://example.org/photo.jpg"});
        self.put(
            Key::Preview(self.url.into()),
            Cached::Info(Arc::new(Card::parse(self.url, &v).unwrap())),
        );
    }
    fn details(&self) {
        let Some(q) = Target::detect(self.url).and_then(|target| target.lookup()) else {
            return;
        };
        let data=match &q{
            Query::SteamTag(_) => {
                let html = (1..=5).map(|id| format!(r#"<a data-ds-appid="{id}" class="search_result_row"><span class="title">New town {id}</span><div class="discount_final_price">Free</div></a>"#)).collect::<String>();
                Data::SteamTag(api::TagGames::parse("City Builder".into(), &json!({"success":1,"results_html":html})).unwrap())
            }
            Query::Workshop(id)=>Data::Workshop(api::Workshop::parse(*id,&json!({"response":{"publishedfiledetails":[{"publishedfileid":"42","result":1,"visibility":0,"banned":0,"title":"Example mod","description":"A useful mod."}]}})).unwrap()),
            Query::Spotify(item)=>Data::Spotify(api::Record::parse(item,&json!({"provider_name":"Spotify","title":"An album"})).unwrap()),
            Query::Twitch(_)=>Data::Twitch(api::Broadcast{name:"Example".into(),fans:350,..Default::default()}),
            Query::Game(_)=>Data::Game(Game{title:"Example".into(),gallery:(0..6).map(|n|format!("https://cdn.steamstatic.com/s{n}.jpg")).collect(),price:"£9.50".into(),reviews:"Very Positive".into(),positive:Some(95),total:3456,..Default::default()}),
            Query::Repo(repo) if repo.thread.is_some()=>{
                let (pull,n)=repo.thread.unwrap();
                let v=json!({"number":n,"state":"open","draft":pull,"title":"Keep chat in place","body":"Preserve the anchor.","user":{"login":"riley"},"comments":3,
                    "base":{"repo":{"full_name":repo.slug,"private":false}},"repository_url":"https://api.github.com/repos/example/project","html_url":self.url.split('#').next(),
                    "changed_files":3,"additions":34,"deletions":8,"labels":[{"name":"bug"}]});
                Data::GithubThread(api::Thread::parse(repo,&v).unwrap())
            }
            Query::Repo(_)=>Data::Github(Repository{summary:"A useful library".into(),tags:vec!["compiler".into()],stars:90,forks:18,language:"Rust".into(),..Default::default()}),
            Query::Word(_)=>Data::Word(api::definitions("GG",&json!({"list":[{"word":"GG","definition":"Good [game]","example":"GG to both teams"},{"word":"GG","definition":"Second meaning"}]})).unwrap()),
            Query::TikTok(..)=>Data::TikTok(Video{title:"This is a caption.".into(),views:54,seconds:62,..Default::default()}),
            _=>unreachable!(),
        };
        self.put(Key::Lookup(q), Cached::Lookup(Arc::new(data)));
    }
    fn image(&self, src: &str, size: u32) {
        let tex = self.ctx.load_texture(
            "fixture",
            eg::ColorImage::filled([32, 16], C::WHITE),
            Default::default(),
        );
        self.put(
            Key::Artwork(src.into(), size),
            Cached::Movie(Movie {
                frames: vec![(tex, 0)],
                duration: 0,
                pixels: 512,
            }),
        );
    }
    fn frame(&self, events: Vec<eg::Event>) -> Shot {
        let mut y = 0.;
        let output = self.ctx.run_ui(
            eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(self.width, 790.),
                )),
                events,
                ..Default::default()
            },
            |root| {
                eg::CentralPanel::default().show_inside(root, |ui| {
                    self.app.message_content(ui, self.p, &self.msg, 15.);
                    y = ui.next_widget_position().y;
                });
            },
        );
        Shot { output, y }
    }
    fn show(&self) -> Shot {
        self.frame(vec![])
    }
    fn arrow(&self, key: eg::Key) {
        for pressed in [true, false] {
            let response = self.frame(vec![eg::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: eg::Modifiers::NONE,
            }]);
            assert!(response.opens().is_none());
        }
    }
    fn click(&self, label: &str) -> Shot {
        self.show();
        self.click_at(self.show().at(label))
    }
    fn click_at(&self, pos: eg::Pos2) -> Shot {
        let pointer = |pressed| {
            vec![
                eg::Event::PointerMoved(pos),
                eg::Event::PointerButton {
                    pos,
                    button: eg::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]
        };
        self.frame(pointer(true));
        self.frame(pointer(false))
    }
}

#[test]
fn previews_keep_row_height_on_load_retry_and_failure() {
    for link in [
        WEBSITE, ISSUE, PULL, GITHUB, STEAM, STEAM_TAG, TIKTOK, YOUTUBE, MAPS, URBAN, TWITCH,
        SPOTIFY, X_POST, REDDIT, WORKSHOP,
    ] {
        let mut item = Example::new(link);
        for width in [250., 335., 410., 475., 620.] {
            item.app.media.store.get_mut().clear();
            item.width = width;
            let y = item.show().y;
            assert!(y >= 200., "{link}");
            item.info();
            assert_eq!(item.show().y, y, "{link}");
            item.details();
            assert_eq!(item.show().y, y, "{link}");
            item.image("https://example.org/photo.jpg", 768);
            assert_eq!(item.show().y, y, "{link}");
            item.put(Key::Preview(link.into()), Cached::Error("Offline".into()));
            assert_eq!(item.show().y, y, "{link}");
            item.app.media.retry(link);
            assert_eq!(item.show().y, y, "{link}");
        }
    }
}

#[test]
fn steam_tag_requests_are_opt_in_and_paging_is_local() {
    let mut item = Example::new(STEAM_TAG);
    let (tx, rx) = mpsc::sync_channel(10);
    item.app.media.queued = Some(tx);
    item.app.prefs.provider_previews = false;
    item.info();
    let height = item.show().y;
    item.show().at("City Builder");
    assert!(rx.try_iter().all(|j| !matches!(j.key, Key::Lookup(_))));
    item.click("Load games");
    item.show();
    let request = rx.try_recv().unwrap();
    assert!(matches!(request.key, Key::Lookup(Query::SteamTag(_))));
    item.details();
    for width in [620., 258.] {
        item.width = width;
        let first = item.show();
        if width == 620. {
            assert_eq!(first.y, height);
        }
        first.at("New town 1");
        assert!(first.find("New town 4").is_none());
        assert!(item
            .click(&crate::icons::CHEVRON_RIGHT.to_string())
            .opens()
            .is_none());
        let next = item.show();
        assert_eq!(first.y, next.y);
        assert!(next.find("New town 1").is_none());
        item.arrow(eg::Key::ArrowLeft);
        item.show().at("New town 1");
        item.arrow(eg::Key::ArrowRight);
        item.show().at("New town 4");
        assert_eq!(
            item.click("New town 4").opens(),
            Some("https://store.steampowered.com/app/4/")
        );
        item.click(&crate::icons::CHEVRON_LEFT.to_string());
    }
    assert!(rx.try_recv().is_err());
    item.app.prefs.streamer = true;
    assert!(item.show().find("New town 1").is_none());
    assert!(rx.try_recv().is_err());
}

#[test]
fn github_discussion_actions_keep_their_thread_and_change_views_locally() {
    for (url, label, status) in [(ISSUE, "Open issue", "Open"), (PULL, "Open PR", "Draft")] {
        let item = Example::new(url);
        item.info();
        let y = item.show().y;
        item.details();
        item.show().at(status);
        item.show().at("Keep chat in place");
        assert_eq!(item.click(label).opens(), Some(url));
        assert!(item.click("Details").opens().is_none());
        item.show().at("Preserve the anchor.");
        assert_eq!(item.show().y, y);
        item.click("Overview");
        if url == PULL {
            assert_eq!(
                item.click("Files changed").opens(),
                Some("https://github.com/example/project/pull/42/files")
            );
        } else {
            assert!(item.show().find("Files changed").is_none());
        }
        assert!(item.show().find("README").is_none());
    }
}

#[test]
fn ordinary_websites_share_the_provider_controls_and_do_not_contact_a_provider() {
    let mut item = Example::new(WEBSITE);
    let (tx, rx) = mpsc::sync_channel(10);
    item.app.media.queued = Some(tx);
    item.info();
    let first = item.show();
    assert!(matches!(rx.try_recv().unwrap().key, Key::Artwork(_, 768)));
    assert_eq!(item.click("Example title").opens(), Some(WEBSITE));
    assert!(item.click(&crate::icons::COPY.to_string()).copies(WEBSITE));
    item.click(&crate::icons::CHEVRON_UP.to_string());
    assert!(item.show().y < first.y);
    item.click(&crate::icons::CHEVRON_DOWN.to_string());
    assert_eq!(item.show().y, first.y);
    assert!(rx.try_recv().is_err());
}

#[test]
fn old_cards_stay_local_until_refresh_rechecks_this_link() {
    let mut item = Example::new(STEAM_TAG);
    item.info();
    item.details();
    item.put(
        Key::Preview(GITHUB.into()),
        Cached::Error("Unavailable".into()),
    );
    let media = &mut item.app.media;
    let (tx, rx) = mpsc::sync_channel(10);
    media.queued = Some(tx);
    for v in media.store.get_mut().values_mut() {
        v.created -= Duration::from_secs(3650);
    }
    for _ in 0..4 {
        item.show().at("New town 1");
        assert!(matches!(
            item.app.media.preview(GITHUB, true),
            Load::Failed(_)
        ));
    }
    assert!(rx.try_recv().is_err());
    let y = item.show().y;
    item.click(&crate::icons::REFRESH_CW.to_string());
    assert_eq!(item.show().y, y);
    assert!(matches!(rx.try_recv().unwrap().key,Key::Preview(url) if url == STEAM_TAG));
    // Repeated redraws or a second click cannot skip the permission check.
    item.app.media.refresh_preview(STEAM_TAG);
    item.show();
    assert!(matches!(
        item.app.media.preview(GITHUB, true),
        Load::Failed(_)
    ));
    assert!(rx.try_recv().is_err());
    item.info();
    item.show();
    assert!(matches!(
        rx.try_recv().unwrap().key,
        Key::Lookup(Query::SteamTag(_))
    ));
    item.show();
    assert!(rx.try_recv().is_err());
}

#[test]
fn switching_away_and_reconnecting_preserve_results_but_not_failed_jobs() {
    let mut item = Example::new(STEAM_TAG);
    item.info();
    item.details();
    let media = &mut item.app.media;
    media.background(true);
    media.budget(Instant::now() + PARK_AFTER);
    media.suspend();
    media.background(false);
    let (tx, rx) = mpsc::sync_channel(10);
    media.queued = Some(tx);
    item.show().at("New town 1");
    assert!(rx.try_recv().is_err());
    item.app.disconnect();
    assert!(item.app.media.store.borrow().is_empty());
}

#[test]
fn texture_pressure_cannot_evict_metadata_and_metadata_has_its_own_lru_limit() {
    let mut item = Example::new(STEAM_TAG);
    item.info();
    item.details();
    let store = item.app.media.store.get_mut();
    let now = Instant::now();
    for i in 0..MAX_MEDIA + 8 {
        store.insert(
            Key::Artwork(format!("cover{i}"), 320),
            Entry {
                value: Cached::Error("offline".into()),
                used: now,
                created: now,
            },
        );
    }
    trim(store, ACTIVE_PIXELS, None);
    assert_eq!(store.len(), MAX_MEDIA + 2);
    assert!(store.contains_key(&Key::Preview(STEAM_TAG.into())));
    for i in 0..MAX_DETAILS {
        store.insert(
            Key::Preview(format!("link{i}")),
            Entry {
                value: Cached::Error("offline".into()),
                used: now,
                created: now,
            },
        );
    }
    trim(store, ACTIVE_PIXELS, None);
    assert_eq!(store.len(), MAX_MEDIA + MAX_DETAILS);
    assert!(!store.contains_key(&Key::Preview(STEAM_TAG.into())));
}

#[test]
fn provider_traffic_requires_a_public_allowed_visible_card_and_consent() {
    let mut item = Example::new(STEAM);
    let (tx, rx) = mpsc::sync_channel(20);
    item.app.media.queued = Some(tx);
    item.app.prefs.provider_previews = false;
    item.show();
    assert!(matches!(rx.try_recv().unwrap().key, Key::Preview(_)));
    assert!(rx.try_recv().is_err());
    item.put(Key::Preview(STEAM.into()), Cached::Error("HTTP 403".into()));
    item.app.prefs.provider_previews = true;
    item.show();
    assert!(rx.try_recv().is_err());
    item.info();
    item.app.active = json!({"code":"private","is_dm":true});
    item.show();
    item.app.active = json!({"code":"restricted","code_visibility":"private"});
    item.show();
    item.app.active = json!({"code":"example"});
    item.msg["_opened"] = true.into();
    item.show();
    item.msg["_opened"] = false.into();
    item.msg["encrypted"] = true.into();
    item.show();
    item.msg["encrypted"] = false.into();
    assert!(rx.try_recv().is_err());
    item.app.prefs.streamer = true;
    item.show();
    assert!(!rx.try_iter().any(|job| matches!(job.key, Key::Lookup(_))));
    item.app.prefs.streamer = false;
    item.app.prefs.provider_previews = false;
    item.show();
    assert!(rx.try_recv().is_err());
    item.click("Load price, reviews & photos");
    item.show();
    assert!(matches!(
        rx.try_recv().unwrap().key,
        Key::Lookup(Query::Game(9))
    ));
    item.show();
    assert!(rx.try_recv().is_err());
    for v in [
        json!({"blocked":true,"title":"not allowed"}),
        json!({"error":"forbidden"}),
        json!({}),
        json!({"enabled":false,"title":null}),
    ] {
        assert!(Card::parse(STEAM, &v).is_none());
    }
}

#[test]
fn youtube_adjustment_changes_copy_and_play_actions_only_for_this_row() {
    let item = Example::new(YOUTUBE);
    item.info();
    item.show().at("1:18");
    item.click(&crate::icons::PLUS.to_string());
    item.show().at("1:28");
    assert!(item
        .click("Copy timed link")
        .copies("https://youtu.be/aqz-KE-bpKQ?t=88"));
    assert_eq!(
        item.click("Play at 1:28").opens(),
        Some("https://youtu.be/aqz-KE-bpKQ?t=88")
    );
    item.click("1:28");
    item.show().at("0:00");
    item.click("0:00");
    item.show().at("1:18");
}

#[test]
fn gallery_pages_without_opening_a_browser() {
    let item = Example::new(STEAM);
    item.info();
    item.details();
    for n in 0..6 {
        item.image(&format!("https://cdn.steamstatic.com/s{n}.jpg"), 768);
    }
    let first = item.show();
    first.at("1 / 6");
    item.arrow(eg::Key::ArrowRight);
    item.show().at("1 / 6");
    let next = item.click(&crate::icons::CHEVRON_RIGHT.to_string());
    assert!(next.opens().is_none());
    item.show().at("2 / 6");
    item.arrow(eg::Key::ArrowRight);
    item.show().at("3 / 6");
    item.arrow(eg::Key::ArrowLeft);
    item.show().at("2 / 6");
    item.click(&crate::icons::CHEVRON_LEFT.to_string());
    item.click(&crate::icons::CHEVRON_LEFT.to_string());
    let last = item.show();
    last.at("6 / 6");
    assert_eq!(first.y, last.y);
    assert_eq!(item.click("View store").opens(), Some(STEAM));
}

#[test]
fn galleries_only_queue_visible_artwork_and_reuse_previously_opened_slides() {
    let mut item = Example::new(STEAM);
    let (tx, rx) = mpsc::sync_channel(20);
    item.app.media.queued = Some(tx);
    item.info();
    item.show();
    let first = rx.try_iter().collect::<Vec<_>>();
    assert_eq!(
        first.len(),
        1,
        "avoid a second poster while fetching game details"
    );
    assert!(matches!(first[0].key, Key::Lookup(Query::Game(_))));
    item.details();
    item.image("https://cdn.steamstatic.com/s2.jpg", GALLERY_PREVIEW);
    item.show();
    item.show();
    let images: Vec<_> = rx.try_iter().map(|j| j.key).collect();
    assert_eq!(images.len(), 3);
    assert!(images.contains(&Key::Artwork(
        "https://cdn.steamstatic.com/s0.jpg".into(),
        GALLERY_PREVIEW
    )));
    for n in [1, 3] {
        assert!(images.contains(&Key::Artwork(
            format!("https://cdn.steamstatic.com/s{n}.jpg"),
            GALLERY_THUMB
        )));
    }
    let _ = item.ctx.run_ui(Default::default(), |ui| {
        let offscreen = ui
            .clip_rect()
            .translate(eg::vec2(0., ui.clip_rect().height() + 20.));
        let _ = item
            .app
            .media
            .artwork(ui, offscreen, "https://example.org/unused.jpg", 640, true);
    });
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_map_switches_directions_and_copies_the_actual_pin() {
    let item = Example::new(MAPS);
    item.info();
    item.click("Walk");
    let result = item.click("Directions");
    assert!(result.opens().unwrap().ends_with("travelmode=walking"));
    let pos = item.show().at("Tower Bridge");
    let copy = item
        .show()
        .output
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            eg::Shape::Text(t) if t.galley.text() == crate::icons::COPY.to_string() => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        })
        .find(|v| (v.y - pos.y).abs() < 16.)
        .unwrap();
    assert!(item.click_at(copy).copies("51.505460, -0.075360"));
}

#[test]
fn readmes_examples_and_captions_expand_in_place() {
    let gh = Example::new(GITHUB);
    gh.info();
    gh.details();
    gh.put(
        Key::Lookup(Query::Readme("example/project".into())),
        Cached::Lookup(Arc::new(Data::Readme("README text".into()))),
    );
    gh.click("README");
    gh.show().at("README text");
    gh.click("Overview");
    assert!(gh
        .click("Copy clone")
        .copies("https://github.com/example/project.git"));
    let word = Example::new(URBAN);
    word.info();
    word.details();
    word.show().at("Good game");
    word.click("Example");
    word.show().at("GG to both teams");
    word.click(&crate::icons::CHEVRON_RIGHT.to_string());
    word.show().at("Second meaning");
    let clip = Example::new(TIKTOK);
    clip.info();
    clip.details();
    clip.click("Caption");
    clip.show().at("Back");
    assert_eq!(clip.click("Watch").opens(), Some(TIKTOK));
}

#[test]
fn rapid_map_motion_cannot_occupy_every_media_worker() {
    let mut media = Media::default();
    let (tx, rx) = mpsc::sync_channel(10);
    media.queued = Some(tx);
    let ctx = eg::Context::default();
    for x in 0..8 {
        let _ = media.tile(&ctx, Tile::new(9, x, 1).unwrap(), true);
    }
    let _ = media.lookup(&Query::Game(7), true);
    let _ = media.preview("https://example.org/", true);
    let jobs = rx.try_iter().collect::<Vec<_>>();
    assert_eq!(jobs.len(), 3);
    assert!(matches!(jobs[2].key, Key::Preview(_)));
}

#[test]
fn topic_and_dictionary_links_are_explicit_and_keep_the_original_card() {
    for (url, name, destination) in [
        (GITHUB, "compiler", "https://github.com/topics/compiler"),
        (
            URBAN,
            "game",
            "https://www.urbandictionary.com/define.php?term=game",
        ),
    ] {
        let item = Example::new(url);
        item.info();
        item.details();
        let original = item.show().y;
        assert_eq!(item.click(name).opens(), Some(destination));
        assert_eq!(item.show().y, original);
    }
}

#[test]
fn provider_text_keeps_unicode_and_does_not_parse_remote_chat_markup() {
    let ctx = eg::Context::default();
    let media = Media::default();
    let _ = ctx.run_ui(Default::default(), |ui| {
        let body =
            "Look 😍❤️ https://example.org/ @everyone <:other:123456789123456789> ||hidden||";
        let (job, decor) = crate::rich::preview_job(
            ui,
            &media,
            body,
            eg::FontId::proportional(14.),
            C::WHITE,
            210.,
        );
        assert_eq!(job.text, body);
        assert!(decor.links.is_empty());
        assert_eq!(
            job.sections
                .iter()
                .filter(|s| s.format.color == C::TRANSPARENT && s.format.font_id.size > 1.)
                .count(),
            2
        );
    });
}

#[test]
fn social_cards_open_only_the_selected_destination_and_preserve_the_body() {
    let post = Example::new(X_POST);
    let v = json!({"kind":"twitter","title":"Author on X","text":"A photo in chat","author":"Author","handle":"@author","stats":{"replies":11,"likes":500,"views":null},"image":"https://pbs.twimg.com/media/photo.jpg"});
    post.put(
        Key::Preview(X_POST.into()),
        Cached::Info(Arc::new(Card::parse(X_POST, &v).unwrap())),
    );
    let y = post.show().y;
    post.click("Read post");
    post.show().at("A photo in chat");
    post.click("Media");
    assert_eq!(post.show().y, y);
    assert_eq!(post.click("View on X").opens(), Some(X_POST));

    let reddit = Example::new(REDDIT);
    reddit.info();
    for (label, value) in [("Top", "top"), ("New", "new"), ("Best", "best")] {
        assert!(reddit.click(label).opens().is_none());
        let result = reddit.click("Comments");
        assert_eq!(
            result.opens().unwrap(),
            format!("https://www.reddit.com/r/rust/comments/abc345/?sort={value}")
        );
    }
    assert_eq!(
        reddit.click("r/rust").opens(),
        Some("https://www.reddit.com/r/rust/")
    );
}

#[test]
fn thread_order_explains_what_opens_without_a_network_request() {
    let mut item = Example::new(REDDIT);
    let (tx, rx) = mpsc::sync_channel(10);
    item.app.media.queued = Some(tx);
    let card = Card::parse(REDDIT, &json!({"title": "r/rust: New release"})).unwrap();
    item.put(Key::Preview(REDDIT.into()), Cached::Info(Arc::new(card)));
    for width in [275., 640.] {
        item.width = width;
        let y = item.show().y;
        for (label, text) in [
            ("Top", "Highest-rated comments first"),
            ("New", "Most recent comments first"),
            ("Best", "Reddit’s recommended comments first"),
        ] {
            assert!(item.click(label).opens().is_none());
            let shot = item.show();
            shot.at(text);
            assert_eq!(shot.y, y);
        }
    }
    assert!(rx.try_recv().is_err());
}

#[test]
fn album_track_selection_is_an_explicit_lookup() {
    let mut item = Example::new(SPOTIFY);
    item.info();
    item.details();
    let (tx, rx) = mpsc::sync_channel(10);
    item.app.media.queued = Some(tx);
    let y = item.show().y;
    let is_tracks = |job: &Job| matches!(job.key, Key::Lookup(Query::Tracks(_)));
    assert!(!rx.try_iter().any(|job| is_tracks(&job)));
    assert!(item
        .click("Copy Spotify URI")
        .copies("spotify:album:2noRn2Aes5aoNVsU6iWThc"));
    item.click("Browse tracks");
    item.show();
    assert_eq!(rx.try_iter().filter(is_tracks).count(), 1);
    let id = "00000000-1000-2000-3000-400000000000";
    let album=api::Album::parse(id,&json!({"id":id,"title":"Album","artist-credit":[{"name":"The Artists"}],"media":[{"tracks":[{"title":"First","length":121000},{"title":"Second","length":123000}]}]})).unwrap();
    item.put(
        Key::Lookup(Query::Tracks("2noRn2Aes5aoNVsU6iWThc".into())),
        Cached::Lookup(Arc::new(Data::Tracks(album))),
    );
    item.show().at("First");
    item.click(&crate::icons::CHEVRON_RIGHT.to_string());
    item.show().at("Second");
    assert_eq!(item.show().y, y);
    item.click("Album");
    assert_eq!(item.click("Open Spotify").opens(), Some(SPOTIFY));
}

#[test]
fn twitch_and_workshop_keep_navigation_separate_from_install_or_play() {
    let channel = Example::new(TWITCH);
    channel.info();
    channel.details();
    assert_eq!(
        channel.click("Schedule").opens(),
        Some("https://www.twitch.tv/example/schedule")
    );
    assert_eq!(
        channel.click("Open chat").opens(),
        Some("https://www.twitch.tv/popout/example/chat")
    );

    let item = Example::new(WORKSHOP);
    item.info();
    item.details();
    let y = item.show().y;
    assert!(item.click("Details").opens().is_none());
    item.show().at("A useful mod.");
    item.click("Gallery");
    assert_eq!(item.show().y, y);
    assert_eq!(item.click("View item").opens(), Some(WORKSHOP));
}

#[test]
fn full_size_gallery_requests_only_the_active_slide_and_uses_its_small_image_while_waiting() {
    let mut item = Example::new(STEAM);
    let (tx, rx) = mpsc::sync_channel(10);
    item.app.media.queued = Some(tx);
    let preview = "https://cdn.steamstatic.com/small.jpg";
    let original = "https://cdn.steamstatic.com/large.jpg";
    item.image(preview, 768);
    let slide = Slide::Gallery {
        preview: preview.into(),
        original: Some(original.into()),
    };
    assert!(matches!(
        slide.load(&item.app.media, &item.ctx),
        Load::Ready(_)
    ));
    assert!(matches!(rx.try_recv().unwrap().key,Key::Artwork(src,1920) if src==original));
    assert!(rx.try_recv().is_err());
}

#[test]
fn real_rows_fit_with_author_gutter_and_wrapped_links_at_every_stage() {
    use crate::extensions::catalog::Layout;
    for url in [
        WEBSITE, ISSUE, PULL, STEAM, STEAM_TAG, GITHUB, MAPS, YOUTUBE, TIKTOK, URBAN, TWITCH,
        SPOTIFY, WORKSHOP, X_POST, REDDIT,
    ] {
        let mut item = Example::new(url);
        let msg = json!({"id":101,"user_id":42,"username":"Example","content":format!("Have a look at this one.\n{url}")});
        for width in [320., 375., 544., 650.] {
            item.app.media.store.get_mut().clear();
            let frame = || {
                let mut bounds = eg::Rect::NOTHING;
                let _ = item.ctx.run_ui(
                    eg::RawInput {
                        screen_rect: Some(eg::Rect::from_min_size(
                            eg::Pos2::ZERO,
                            eg::vec2(750., 750.),
                        )),
                        ..Default::default()
                    },
                    |root| {
                        let area = eg::Rect::from_min_size(
                            eg::pos2(20., 20.),
                            eg::vec2(width - 40., 710.),
                        );
                        let mut row = root.new_child(
                            eg::UiBuilder::new()
                                .max_rect(area)
                                .layout(eg::Layout::top_down(eg::Align::Min)),
                        );
                        item.app.row(
                            &mut row,
                            item.p,
                            Layout::Standard,
                            &msg,
                            false,
                            Some("10:34"),
                        );
                        bounds = row.min_rect();
                    },
                );
                assert!(
                    bounds.right() <= width - 19.,
                    "{url} at {width}: {bounds:?}"
                );
                assert!(
                    bounds.height() > 170. && bounds.height() < 710.,
                    "{url} at {width}: {bounds:?}"
                );
                bounds.height()
            };
            let start = frame();
            item.info();
            assert_eq!(start, frame(), "{url}");
            item.details();
            assert_eq!(start, frame(), "{url}");
            item.image("https://example.org/photo.jpg", 768);
            assert_eq!(start, frame(), "{url}");
        }
    }
}

#[test]
fn closing_a_card_suspends_lookups_and_the_button_restores_the_same_view() {
    let mut item = Example::new(YOUTUBE);
    item.info();
    let expanded = item.show().y;
    item.click(&crate::icons::PLUS.to_string());
    item.show().at("1:28");
    item.click(&crate::icons::CHEVRON_UP.to_string());
    item.app.media.store.get_mut().clear();
    let (tx, rx) = mpsc::sync_channel(10);
    item.app.media.queued = Some(tx);
    assert!(item.show().y + 120. < expanded);
    assert!(rx.try_recv().is_err());
    item.info();
    item.click(&crate::icons::CHEVRON_DOWN.to_string());
    let restored = item.show();
    assert_eq!(restored.y, expanded);
    restored.at("1:28");
}

#[test]
fn throttled_previews_wait_for_haven_without_blocking_images_or_offscreen_retries() {
    let (tx, jobs) = mpsc::sync_channel(8);
    let (results, rx) = mpsc::sync_channel(8);
    let mut media = Media {
        queued: Some(tx),
        rx: Some(rx),
        ..Default::default()
    };
    let ctx = eg::Context::default();
    for n in 0..=4 {
        assert!(matches!(media.preview(STEAM, true), Load::Waiting));
        let job = jobs.try_recv().unwrap();
        assert!(matches!(&job.key, Key::Preview(url) if url == STEAM));
        let before = Instant::now();
        results
            .send((job.key, Ok(Outcome::PreviewLimited(Duration::from_secs(3)))))
            .unwrap();
        media.poll(&ctx);
        assert!(media.preview_after.unwrap() >= before + Duration::from_secs(3_u64.max(1 << n)));
        assert!(matches!(media.preview(GITHUB, true), Load::Waiting));
        let status = media.preview(STEAM, true);
        if n < 4 {
            assert!(matches!(status, Load::Waiting));
        } else {
            assert!(matches!(status, Load::Failed(_)));
        }
        assert!(jobs.try_recv().is_err());
        if n == 0 {
            let _ = media.image(&ctx, "https://example.org/icon.png", None, 96, true);
            assert!(matches!(jobs.try_recv().unwrap().key, Key::Image(..)));
        }
        media.preview_after = Some(Instant::now());
        media.poll(&ctx);
        let _ = media.preview(STEAM, false);
        assert!(jobs.try_recv().is_err());
    }
    assert!(matches!(media.preview(STEAM, true), Load::Failed(_)));
    media.retry(STEAM);
    assert!(matches!(media.preview(STEAM, true), Load::Waiting));
    for url in [GITHUB, REDDIT, X_POST] {
        let _ = media.preview(url, true);
    }
    assert_eq!(jobs.try_iter().count(), 2);
    media.suspend();
    assert!(media.preview_after.is_none());
}
