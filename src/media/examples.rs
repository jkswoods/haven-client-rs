//! Optional desktop gallery used to capture the real message rows for docs.
//! The capture runs entirely from local fixtures. No sign-in, server, saved
//! profiles or network worker. A separate opt-in command can check the public
//! sources of these examples independently of the offline rendering.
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

struct Gallery {
    app: App,
    news: crate::desktop::Guide,
    page: usize,
    frame: usize,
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
    fn fixture(&mut self, ctx: &eg::Context) {
        self.app.media = Media::default();
        let case = self.cases[self.page].clone();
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
            "health" | "startup" | "mic-capture" => return,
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
        let target = Target::detect(url).expect("Example URL");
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
                Target::Steam(id) => {
                    Game::parse(*id, &json("details"), &json("ratings")).map(Data::Game)
                }
                Target::Github(repo) => {
                    Repository::parse(repo, &json("details"), &case["issue"]).map(Data::Github)
                }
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
            if let Target::Spotify(item) = &target {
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
            } else {
                Key::Image(s(image, "src").into(), None, size)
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
        }
        if self.page >= self.cases.len() {
            ctx.send_viewport_cmd(eg::ViewportCommand::Close);
            return;
        }
        let case = &self.cases[self.page];
        let p = if case["light"] == true {
            Palette::from_css(theme::BUILTINS[1].1).unwrap()
        } else {
            Palette::default()
        };
        if self.frame == 0 {
            p.apply(&ctx);
            self.fixture(&ctx);
        }
        let case = &self.cases[self.page];
        let m = json!({"id":100+self.page,"user_id":12+self.page,"username":case["author"],"created_at":"2026-01-01 19:45:00",
            "content":format!("{}\n{}",s(case,"text"),s(case,"url"))});
        let width = case["width"].as_f64().unwrap_or(650.) as f32;
        eg::CentralPanel::default()
            .frame(eg::Frame::new().fill(p.bg).inner_margin(20))
            .show_inside(root, |ui| {
                if case["screen"] == "whats-new" {
                    self.news.show(&ctx, p, true);
                    self.bounds = ctx.content_rect().size();
                    return;
                }
                if case["screen"] == "photos" {
                    self.app.lightbox(&ctx, p);
                    self.bounds = ctx.content_rect().size();
                    return;
                }
                if case["folder"].is_string() {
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
                        self.app.voice_page(&mut row, p)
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
        if self.frame == 6 {
            ctx.send_viewport_cmd(eg::ViewportCommand::Screenshot(Default::default()));
        }
        assert!(self.frame < 240, "Framebuffer capture timed out");
        ctx.request_repaint();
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
    let viewport = if high_resolution {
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
    } else if cases.first().is_some_and(|v| v["compact"] == true) {
        [520., 480.]
    } else {
        [672., 600.]
    };
    let app = App {
        connected: true,
        active: json!({"name":"Examples","code":"examples"}),
        identity: json!({"id":1}),
        ..Default::default()
    };
    eframe::run_native(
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
                news: Default::default(),
                cases,
                input,
                output,
                page: 0,
                frame: 0,
                bounds: eg::Vec2::ZERO,
            }))
        }),
    )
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
        ("GitHub", Query::Repo(project.clone())),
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
    for (name, query) in cases {
        let summary = match query.fetch() {
            Ok(Data::Game(g)) => format!(
                "price={} score={} images={} originals={}",
                !g.price.is_empty(),
                g.positive.is_some(),
                g.gallery.len(),
                g.originals.len()
            ),
            Ok(Data::Github(g)) => format!("topics={} stars={}", g.tags.len(), g.stars > 0),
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
        println!("{name} {summary}");
    }
}
