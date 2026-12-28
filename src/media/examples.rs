//! Optional desktop gallery used to capture the real message rows for docs.
//! The capture runs entirely from local fixtures. No sign-in, server, saved
//! profiles or network worker. A separate opt-in command can check the public
//! sources of these examples independently of the offline rendering.
mod community;
use super::*;
use crate::{
    extensions::catalog::Layout,
    theme::{self, Palette},
    App,
};
use links::{api, Game, Repository, Video};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

// Never render personal settings or ask the OS about a login registration.
pub(crate) static STORAGE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

struct Gallery {
    app: App,
    settings: Option<crate::desktop::Desktop>,
    viewer: Option<crate::voice::screen::Screens>,
    news: crate::desktop::Guide,
    page: usize,
    frame: usize,
    started_at: std::time::Instant,
    capturing: bool,
    cases: Vec<Value>,
    input: PathBuf,
    output: PathBuf,
    bounds: eg::Vec2,
}

fn file(base: &Path, name: &str) -> PathBuf {
    assert!(
        name.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && !name.starts_with('.')
    );
    base.join(name)
}

impl Gallery {
    fn insert(&mut self, key: Key, value: Cached) {
        let now = Instant::now();
        self.app.media.store.get_mut().insert(
            key,
            Entry {
                value,
                used: now,
                created: now,
            },
        );
    }
    fn fixture(&mut self, ctx: &eg::Context, p: Palette) {
        self.app.media = Media::default();
        self.settings = None;
        self.viewer = None;
        let case = self.cases[self.page].clone();
        match s(&case, "screen") {
            "directs" => {
                self.settings = Some(crate::desktop::Desktop::example_directs(ctx, p));
                return;
            }
            "game-mode" => return,
            "restore" => {
                self.app.access = crate::access::Access::example_connecting();
                return;
            }
            "community" => {
                if s(&case, "name").starts_with("share")
                    || matches!(
                        s(&case, "name"),
                        "watch"
                            | "watching"
                            | "sharing"
                            | "paused"
                            | "picture-in-picture"
                            | "expanded"
                            | "zoomed"
                            | "together"
                    )
                {
                    self.video_chat(ctx, s(&case, "name"));
                    self.app.addons.palette = p;
                } else if case["name"] == "viewer" {
                    self.viewer = Some(crate::voice::screen::Screens::example_viewer(ctx));
                } else {
                    self.community(s(&case, "name"));
                }
                return;
            }
            "settings" => {
                self.settings = Some(crate::desktop::Desktop::example_settings(
                    ctx,
                    s(&case, "section"),
                    s(&case, "query"),
                    p,
                ));
                return;
            }
            "profile" => {
                self.app
                    .example_profile(case["edit"] == true, s(&case, "avatar"));
                self.artwork(ctx, &case);
                return;
            }
            "soundboard" => {
                self.app.identity = json!({"id":1,"isAdmin":case["manage"] == true});
                self.app
                    .board
                    .example_folder(s(&case, "path"), case["section"] == "wheel");
                self.app.board.example_panel(s(&case, "section"));
                return;
            }
            _ => {}
        }
        if let Some(folder) = case["folder"].as_str() {
            self.app.board.example_folder(folder, case["wheel"] == true);
            return;
        }
        match s(&case, "screen") {
            "whats-new" => {
                self.news = crate::desktop::Guide::example(
                    case["index"].as_u64().unwrap_or_default() as usize,
                    case["zoom"] == true,
                );
                return;
            }
            "health" | "startup" | "mic-capture" | "themes" => return,
            "soundcheck" | "soundcheck-results" => {
                self.app
                    .devices
                    .example_soundcheck(case["screen"] == "soundcheck-results");
                return;
            }
            "effects" | "input-mode" => {
                self.app
                    .devices
                    .example_voice(case["screen"] == "effects", case["scouser"] == true);
                return;
            }
            "photos" => {
                self.app.messages = case["messages"].as_array().unwrap().clone();
                self.artwork(ctx, &case);
                let selected = case["selected"].as_i64().map(|id| (id, s(&case, "path")));
                assert!(self.app.browse_shared_media(selected));
                return;
            }
            _ => {}
        }
        let url = s(&case, "url");
        let info = Card::parse(url, &case["card"]).expect("Card fixture");
        self.insert(Key::Preview(url.into()), Cached::Info(Arc::new(info)));
        self.app.prefs.provider_previews = case["simple"] != true;
        let Some(target) = Target::detect(url) else {
            self.artwork(ctx, &case);
            return;
        };
        let json = |name: &str| -> Value {
            serde_json::from_slice(&fs::read(file(&self.input, s(&case, name))).unwrap()).unwrap()
        };
        if let Some(query) = target.lookup().filter(|_| self.app.prefs.provider_previews) {
            let data = match &target {
                Target::Twitch(resource) => api::Broadcast::parse(
                    resource,
                    &fs::read_to_string(file(&self.input, s(&case, "details"))).unwrap(),
                )
                .map(Data::Twitch),
                Target::Spotify(item) => {
                    api::Record::parse(item, &json("details")).map(Data::Spotify)
                }
                Target::Workshop(id) => {
                    api::Workshop::parse(*id, &json("details")).map(|mut data| {
                        data.extras(
                            &fs::read_to_string(file(&self.input, s(&case, "page"))).unwrap(),
                        );
                        Data::Workshop(data)
                    })
                }
                Target::Steam(id) if case["details"].is_string() => {
                    Game::parse(*id, &json("details")).map(Data::Game)
                }
                Target::SteamTag(_) => {
                    api::TagGames::parse(s(&case, "tag").into(), &json("details"))
                        .map(Data::SteamTag)
                }
                Target::Github(repo) if repo.thread.is_some() => {
                    api::Thread::parse(repo, &case["issue"]).map(Data::GithubThread)
                }
                Target::Github(repo) => Repository::parse(repo, &json("details")).map(Data::Github),
                Target::Dictionary { term, .. } => {
                    api::definitions(term, &json("details")).map(Data::Word)
                }
                Target::TikTok { id, .. } => Video::parse(
                    id,
                    &fs::read_to_string(file(&self.input, s(&case, "details"))).unwrap(),
                )
                .map(Data::TikTok),
                _ => None,
            };
            if let Target::Steam(id) = &target {
                // Omit either fixture to render an in-flight store card.
                if case["ratings"].is_string() {
                    if let Some(rating) = api::GameReviews::parse(&json("ratings")) {
                        self.insert(
                            Key::Lookup(Query::GameReviews(*id)),
                            Cached::Lookup(Arc::new(Data::GameReviews(rating))),
                        );
                    }
                }
                if !case["details"].is_string() {
                    return self.artwork(ctx, &case);
                }
            } else if let Target::Spotify(item) = &target {
                if case["tracks"].is_string() {
                    let ids = json("lookup");
                    let id = api::Album::resolve(&item.url(), &ids).expect("Album ID");
                    let tracks = api::Album::parse(id, &json("tracks")).expect("Track data");
                    self.insert(
                        Key::Lookup(Query::Tracks(item.id.clone())),
                        Cached::Lookup(Arc::new(Data::Tracks(tracks))),
                    );
                }
            }
            if let Target::Github(repo) = &target {
                if case["readme"].is_string() {
                    let doc = fs::read_to_string(file(&self.input, s(&case, "readme"))).unwrap();
                    self.insert(
                        Key::Lookup(Query::Readme(repo.slug.clone())),
                        Cached::Lookup(Arc::new(Data::Readme(api::excerpt(&doc)))),
                    );
                }
            }
            self.insert(
                Key::Lookup(query),
                Cached::Lookup(Arc::new(data.expect("Provider fixture"))),
            );
        }
        self.artwork(ctx, &case);
    }
    fn artwork(&mut self, ctx: &eg::Context, case: &Value) {
        for image in case["images"].as_array().into_iter().flatten() {
            let size = image["size"].as_u64().unwrap_or(768) as u32;
            let key = if let Some(tile) = image["tile"].as_array() {
                Key::Tile(
                    Tile::new(
                        tile[0].as_u64().unwrap() as u8,
                        tile[1].as_i64().unwrap() as i32,
                        tile[2].as_i64().unwrap() as i32,
                    )
                    .unwrap(),
                )
            } else if case["screen"] == "photos" || files::valid(s(image, "src")) {
                Key::Image(s(image, "src").into(), None, size)
            } else {
                Key::Artwork(s(image, "src").into(), size)
            };
            let bytes = fs::read(file(&self.input, s(image, "file"))).unwrap();
            let (image, _) = decode(&bytes, size).unwrap().remove(0);
            let pixels = image.pixels.len();
            let tex = ctx.load_texture("Example artwork", image, eg::TextureOptions::LINEAR);
            self.insert(
                key,
                Cached::Movie(Movie {
                    frames: vec![(tex, 0)],
                    duration: 0,
                    pixels,
                }),
            );
        }
    }
    fn write_png(&self, image: &eg::ColorImage, scale: f32) {
        let [w, h] = image.size;
        let width = w.min((self.bounds.x * scale).ceil() as usize);
        let height = h.min((self.bounds.y * scale).ceil() as usize);
        let pixels = image
            .pixels
            .chunks_exact(w)
            .take(height)
            .flat_map(|row| row[..width].iter().flat_map(|pixel| pixel.to_array()))
            .collect::<Vec<_>>();
        let name = s(&self.cases[self.page], "name");
        image::save_buffer(
            file(&self.output, &format!("{name}.png")),
            &pixels,
            width as u32,
            height as u32,
            image::ColorType::Rgba8,
        )
        .unwrap();
        println!("{name} {width}x{height}");
    }
}

impl eframe::App for Gallery {
    fn raw_input_hook(&mut self, _: &eg::Context, input: &mut eg::RawInput) {
        // Do not let a stationary pointer bring up the hover toolbar.
        input
            .events
            .retain(|e| matches!(e, eg::Event::Screenshot { .. }));
        if let Some(point) = self
            .cases
            .get(self.page)
            .filter(|case| {
                !matches!(
                    s(case, "screen"),
                    "settings" | "soundboard" | "profile" | "themes" | "community"
                )
            })
            .and_then(|case| case["click"].as_array())
        {
            let pos = eg::pos2(
                point[0].as_f64().unwrap() as f32,
                point[1].as_f64().unwrap() as f32,
            );
            if (1..=3).contains(&self.frame) {
                input.events.push(eg::Event::PointerMoved(pos));
                if self.frame >= 2 {
                    input.events.push(eg::Event::PointerButton {
                        pos,
                        button: eg::PointerButton::Primary,
                        pressed: self.frame == 2,
                        modifiers: Default::default(),
                    })
                }
            } else {
                input.events.push(eg::Event::PointerGone);
            }
        }
    }
    fn ui(&mut self, root: &mut eg::Ui, _: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        if let Some(image) = ctx.input(|input| {
            input.events.iter().find_map(|e| match e {
                eg::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        }) {
            self.write_png(&image, ctx.pixels_per_point());
            self.page += 1;
            self.frame = 0;
            self.capturing = false;
        }
        if self.page >= self.cases.len() {
            ctx.send_viewport_cmd(eg::ViewportCommand::Close);
            return;
        }
        let case = &self.cases[self.page];
        let p = if case["screen"] == "themes" && self.frame > 0 {
            self.app.addons.palette
        } else if let Some(name) = case["theme"].as_str() {
            let css = theme::presets()
                .find(|(key, _)| name == *key)
                .expect("Example theme")
                .1;
            Palette::from_css(css).unwrap_or_default()
        } else if case["light"] == true {
            Palette::from_css(theme::BUILTINS[1].1).unwrap()
        } else {
            Palette::default()
        };
        if self.frame == 0 || case["screen"] == "themes" {
            p.apply(&ctx);
        }
        if self.frame == 0 {
            self.started_at = std::time::Instant::now();
            if case["screen"] == "themes" {
                self.app.addons.example_themes(p);
            }
            self.fixture(&ctx, p);
        }
        let case = &self.cases[self.page];
        let m = json!({"id":100+self.page,"user_id":12+self.page,"username":case["author"],"created_at":"2026-01-01 19:45:00",
            "content":format!("{}\n{}",s(case,"text"),s(case,"url"))});
        let width = case["width"].as_f64().unwrap_or(650.) as f32;
        let margin = if matches!(s(case, "screen"), "directs" | "game-mode" | "restore") {
            0
        } else {
            20
        };
        eg::CentralPanel::default()
            .frame(eg::Frame::new().fill(p.bg).inner_margin(margin))
            .show_inside(root, |ui| {
                if case["screen"] == "restore" {
                    self.app.signin(ui);
                    self.bounds = ctx.content_rect().size();
                    return;
                }
                if case["screen"] == "game-mode" {
                    crate::desktop::example_game_mode(ui, p);
                    self.bounds = ctx.content_rect().size();
                    return;
                }
                if case["screen"] == "community" {
                    match s(case, "name") {
                        "listen" => crate::call_ui::listen::example(&ctx, p, self.started_at),
                        name @ ("share" | "share-switch" | "share-private" | "share-audio"
                        | "share-quality" | "share-check" | "share-silent") => {
                            self.app.chat(ui);
                            crate::voice::screen::example_share(&ctx, p, name)
                        }
                        "viewer" => self.viewer.as_mut().unwrap().viewport_contents(ui, p),
                        "picture-in-picture" | "expanded" | "zoomed" | "together" => {
                            self.app.chat(ui);
                            self.app.screen_modal(&ctx, p);
                        }
                        _ => self.app.chat(ui),
                    }
                    self.bounds = ctx.content_rect().size();
                    return;
                }
                if let Some(settings) = self.settings.as_mut() {
                    if case["screen"] == "directs" {
                        settings.draw_example_directs(ui, p);
                    } else {
                        settings.show_options(&ctx, p);
                    }
                    self.bounds = ctx.content_rect().size();
                    return;
                }
                if case["screen"] == "profile" {
                    self.app.profile_dialog(&ctx, p);
                    self.bounds = ctx.content_rect().size();
                    return;
                }
                if case["screen"] == "themes" {
                    self.app.addons.show(&ctx);
                    self.bounds = ctx.content_rect().size();
                    return;
                }
                if case["screen"] == "whats-new" {
                    self.news.show(&ctx, p, |_| true);
                    self.bounds = ctx.content_rect().size();
                    return;
                }
                if case["screen"] == "photos" {
                    self.app.lightbox(&ctx, p);
                    self.bounds = ctx.content_rect().size();
                    return;
                }
                if case["folder"].is_string() || case["screen"] == "soundboard" {
                    self.app.show_board(&ctx, p);
                    self.bounds = ctx.content_rect().size();
                    return;
                }
                // A central panel always fills the viewport. Lay out a real
                // row inside a bounded child so a phone-width example reflows.
                let bounds = eg::Rect::from_min_size(
                    ui.next_widget_position(),
                    eg::vec2(width - 40., ui.available_height()),
                );
                let mut row = ui.new_child(
                    eg::UiBuilder::new()
                        .id_salt(self.page)
                        .max_rect(bounds)
                        .layout(eg::Layout::top_down(eg::Align::Min)),
                );
                match s(case, "screen") {
                    "health" => crate::call_ui::example_health(
                        &mut row,
                        p,
                        case["issue"] == true,
                        case["link"].as_str().unwrap_or("connected"),
                    ),
                    "effects" | "input-mode" | "soundcheck" | "soundcheck-results" => {
                        let refresh = !self.app.devices.in_soundcheck()
                            && row.horizontal(|ui| self.app.voice_tabs(ui, p)).inner;
                        self.app.voice_page(&mut row, p, refresh)
                    }
                    "mic-capture" => crate::call_ui::example_soundcheck(&mut row, p),
                    "startup" => crate::desktop::example_startup(&mut row, p),
                    _ => {
                        self.app.row(
                            &mut row,
                            p,
                            Layout::Standard,
                            &m,
                            false,
                            Some(s(case, "clock")),
                        );
                    }
                }
                self.bounds = eg::vec2(width, row.min_rect().bottom() + 20.);
                if self.frame == 5 {
                    let size = row.min_rect();
                    if size.right() > bounds.right() + 1.
                        || self.bounds.y > ctx.content_rect().height() + 1.
                    {
                        eprintln!("{} exceeds viewport {size:?} {bounds:?}", s(case, "name"));
                    }
                }
            });
        self.frame += 1;
        // Overlay settings share the asynchronously decoded sign-in illustration.
        // Take the screenshot only once it has actually been painted.
        let loading = self
            .settings
            .as_ref()
            .is_some_and(|s| s.active.art.loading());
        if self.frame >= 6 && !loading && !self.capturing {
            self.capturing = true;
            ctx.send_viewport_cmd(eg::ViewportCommand::Screenshot(Default::default()));
        }
        // A debug decoder can outlast hundreds of frames on a fast display.
        // The worker wakes us when the art is ready. Keep a wall-clock deadline
        // for a lost wakeup or a screenshot that never arrives.
        let remaining = std::time::Duration::from_secs(60)
            .checked_sub(self.started_at.elapsed())
            .unwrap_or_else(|| panic!("Screenshot timed out for {}", s(case, "name")));
        if loading {
            ctx.request_repaint_after(remaining);
        } else {
            ctx.request_repaint();
        }
    }
}

pub(crate) fn capture() -> eframe::Result {
    let input = PathBuf::from(std::env::args_os().nth(2).expect("Input directory"));
    let output = PathBuf::from(std::env::args_os().nth(3).expect("Output directory"));
    fs::create_dir_all(&output).unwrap();
    let cases: Vec<Value> =
        serde_json::from_slice(&fs::read(input.join("examples.json")).unwrap()).unwrap();
    let high_resolution = cases
        .first()
        .is_some_and(|v| v["screen"] == "mic-capture" && v["large"] == true);
    let compact = std::env::args_os().nth(4).is_some_and(|v| v == "--compact")
        || cases.first().is_some_and(|v| v["compact"] == true);
    let viewport = if compact {
        [520., 480.]
    } else if cases.first().is_some_and(|v| v["screen"] == "community") {
        [1040., 700.]
    } else if cases.first().is_some_and(|v| v["screen"] == "settings") {
        [990., 756.]
    } else if cases.first().is_some_and(|v| v["screen"] == "soundboard") {
        [864., 730.]
    } else if cases.first().is_some_and(|v| v["screen"] == "profile") {
        [504., 750.]
    } else if cases
        .first()
        .is_some_and(|v| v["screen"] == "themes" && v["compact"] != true)
    {
        [832., 746.]
    } else if high_resolution {
        [1120., 660.]
    } else if cases
        .first()
        .is_some_and(|v| v["screen"] == "whats-new" && v["compact"] != true)
    {
        [850., 626.]
    } else if cases.first().is_some_and(|v| {
        matches!(
            s(v, "screen"),
            "effects" | "input-mode" | "soundcheck" | "soundcheck-results" | "mic-capture"
        )
    }) {
        [672., 760.]
    } else {
        [672., 600.]
    };
    let root = std::env::temp_dir().join(format!(
        "haven-examples-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).expect("Empty example settings");
    STORAGE.set(root.clone()).unwrap();
    let app = App {
        connected: true,
        active: json!({"name":"Examples","code":"examples"}),
        identity: json!({"id":1}),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Haven · Link examples",
        eframe::NativeOptions {
            viewport: eg::ViewportBuilder::default()
                .with_inner_size(viewport)
                .with_resizable(false)
                .with_active(false)
                .with_decorations(false),
            ..Default::default()
        },
        Box::new(move |cc| {
            theme::fonts(&cc.egui_ctx);
            if high_resolution {
                cc.egui_ctx.set_zoom_factor(2.);
            }
            crate::emoji::preload(&cc.egui_ctx);
            Ok(Box::new(Gallery {
                app,
                settings: None,
                viewer: None,
                news: Default::default(),
                cases,
                input,
                output,
                page: 0,
                frame: 0,
                started_at: std::time::Instant::now(),
                capturing: false,
                bounds: eg::Vec2::ZERO,
            }))
        }),
    );
    let _ = fs::remove_dir(root);
    result
}

/// Invoked explicitly by a developer. Never run this in CI or on startup.
/// Use the same HTTP calls as the opt-in cards. Only counts and availability
/// are printed, never provider content or links from their responses.
pub(crate) fn check_sources() {
    let project = links::Repo {
        slug: "rust-lang/rust".into(),
        thread: None,
    };
    let album = links::Music {
        kind: "album",
        id: "2noRn2Aes5aoNVsU6iWThc".into(),
    };
    let cases = [
        ("Steam", Query::Game(413150)),
        ("Steam", Query::GameReviews(413150)),
        (
            "Steam Tags",
            Query::SteamTag(links::SteamTag::Name("english", "City Builder".into())),
        ),
        ("GitHub", Query::Repo(project.clone())),
        (
            "Issue",
            Query::Repo(links::Repo {
                slug: project.slug.clone(),
                thread: Some((false, 154391)),
            }),
        ),
        (
            "PR",
            Query::Repo(links::Repo {
                slug: project.slug.clone(),
                thread: Some((true, 123745)),
            }),
        ),
        ("README", Query::Readme(project.slug)),
        (
            "TikTok",
            Query::TikTok("scout2015".into(), "6718335390845095173".into()),
        ),
        ("Dictionary", Query::Word("GG".into())),
        (
            "Twitch",
            Query::Twitch(links::Twitch::Channel("gamesdonequick".into())),
        ),
        ("Spotify", Query::Spotify(album.clone())),
        ("MusicBrainz", Query::Tracks(album.id)),
        ("Workshop", Query::Workshop(1752701943)),
    ];
    let only = std::env::args().skip(2).collect::<Vec<_>>();
    for (name, query) in cases {
        if !only.is_empty() && !only.iter().any(|wanted| wanted.eq_ignore_ascii_case(name)) {
            continue;
        }
        let started = Instant::now();
        let summary = match query.fetch() {
            Ok(Data::Game(g)) => format!(
                "price={} images={} originals={}",
                !g.price.is_empty(),
                g.gallery.len(),
                g.originals.len()
            ),
            Ok(Data::GameReviews(rating)) => format!("score={}", rating.positive.is_some()),
            Ok(Data::SteamTag(tag)) => format!(
                "games={} covers={}",
                tag.games.len(),
                tag.games.iter().filter(|g| g.cover.is_some()).count()
            ),
            Ok(Data::Github(g)) => format!("topics={} stars={}", g.tags.len(), g.stars > 0),
            Ok(Data::GithubThread(t)) => format!("state={} comments={}", t.state, t.comments),
            Ok(Data::Readme(body)) => format!("characters={}", body.chars().count()),
            Ok(Data::TikTok(v)) => format!(
                "poster={} caption={}",
                v.poster.is_some(),
                !v.title.is_empty()
            ),
            Ok(Data::Word(defs)) => format!("entries={}", defs.len()),
            Ok(Data::Twitch(stream)) => format!(
                "channel={} videos={}",
                !stream.name.is_empty(),
                stream.videos.len()
            ),
            Ok(Data::Spotify(track)) => format!(
                "title={} artwork={}",
                !track.title.is_empty(),
                track.art.is_some()
            ),
            Ok(Data::Tracks(album)) => format!("tracks={}", album.tracks.len()),
            Ok(Data::Workshop(item)) => format!(
                "images={} requirements={}",
                item.gallery.len(),
                item.items.len()
            ),
            Ok(Data::Resolved(_)) => unreachable!(),
            Err(_) => "unavailable".into(),
        };
        println!(
            "{name} {summary} elapsed_ms={}",
            started.elapsed().as_millis()
        );
    }
}
