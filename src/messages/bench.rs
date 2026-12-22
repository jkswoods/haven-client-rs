use crate::{eg, extensions::catalog::Layout, theme, App};
use serde_json::json;
use std::time::Instant;

// Compare the same build profile and theme on the same machine. Includes
// native UI layout and tessellation, excludes OS/GPU frame presentation.
#[test]
#[ignore = "manual layout benchmark, excludes GPU presentation"]
fn bench_feed() {
    for n in [50, 500, 1500] {
        let mut app = App {
            connected: true,
            active: json!({"code":"EXAMPLE1", "id":1,"name":"test", "type":"text"}),
            identity: json!({"id":1,"username":"reader"}),
            ..Default::default()
        };
        app.messages=(1..=n).map(|id| {
            let author=(id / 3)%6 + 2;
            let name=format!("user{author}");
            let msg=match id % 5 {
                0=>"What do you think of the typography? I can update the artwork and the documentation this afternoon if needed. I've also checked the colours for contrast and can do another pass before we start the call.".to_owned(),
                1=>"**Looks good!** Thanks for doing that 🙂".into(),
                2=>format!("Any preference for *version {id}* or the old one?"),
                3=>"I'll update the \u{0060}README.md\u{0060} section and we can compare.".into(),
                _=>"Yes, that works for me!".into(),
            };
            json!({"id":id,"channel_code":"EXAMPLE1","username":name,"user_id":author,"content":msg,"created_at":format!("2026-01-01 {:02}:{:02}:{:02}",(id/3600)%24,(id/60)%60,id%60)})
        }).collect();
        let ctx = eg::Context::default();
        theme::fonts(&ctx);
        let p = theme::Palette::default();
        p.apply(&ctx);
        let mut elapsed = vec![];
        for f in 0..16 {
            let mut input = eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(765., 720.),
                )),
                time: Some(2. + f as f64 / 30.),
                ..Default::default()
            };
            if f > 4 {
                input
                    .events
                    .push(eg::Event::PointerMoved(eg::pos2(430., 324.)));
                input.events.push(eg::Event::MouseWheel {
                    phase: eg::TouchPhase::Move,
                    unit: eg::MouseWheelUnit::Point,
                    delta: eg::vec2(0., 63.),
                    modifiers: eg::Modifiers::NONE,
                });
            }
            let start = Instant::now();
            let output = ctx.run_ui(input, |root| app.message_area(root, p, Layout::Standard));
            let _shapes =
                std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
            let ms = start.elapsed().as_secs_f64() * 1000.;
            if f == 0 {
                eprintln!("cold rows={n} ms={ms:.3}");
            }
            if f >= 5 {
                elapsed.push(ms)
            }
        }
        elapsed.sort_by(f64::total_cmp);
        eprintln!(
            "scroll rows={n} median_ms={:.3} min_ms={:.3} max_ms={:.3}",
            elapsed[elapsed.len() / 2],
            elapsed[0],
            elapsed[elapsed.len() - 1]
        );
    }
}

// Include the complete room view. Feed-only timings won't catch work done
// once per member, or a hidden panel keeping the app awake.
#[test]
#[ignore = "manual room layout and idle scheduling benchmark"]
fn bench_room() {
    for population in [30, 1500] {
        let mut app = App {
            connected:true, active:json!({"code":"EXAMPLE1","id":1,"name":"test","type":"text"}),
            identity:json!({"id":1,"username":"reader"}),
            people:(1..=population).map(|id|json!({"id":id,"username":format!("member{id}"),"status":"online","online":true})).collect(),
            ..Default::default()
        };
        app.channels.push(app.active.clone());
        app.messages=(1..=1500).map(|id|json!({"id":id,"channel_code":"EXAMPLE1","username":format!("member{population}"),"user_id":population,"content":format!("Message **{id}** with a bit of text and a smile 🙂"),"created_at":format!("2026-01-01 13:{:02}:{:02}",(id/60)%60,id%60)})).collect();
        let ctx = eg::Context::default();
        theme::fonts(&ctx);
        theme::Palette::default().apply(&ctx);
        let mut ms = vec![];
        for f in 0..46 {
            let input = eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(1260., 850.),
                )),
                time: Some(2. + f as f64 / 30.),
                ..Default::default()
            };
            let start = Instant::now();
            let out = ctx.run_ui(input, |root| {
                let ctx = &root.ctx().clone();
                app.pump(ctx);
                app.chat(root);
            });
            let _ = std::hint::black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
            if f >= 6 {
                ms.push(start.elapsed().as_secs_f64() * 1000.);
            }
            if f == 45 {
                eprintln!(
                    "idle members={population} next_request={:?}",
                    out.viewport_output[&eg::ViewportId::ROOT].repaint_delay
                );
            }
        }
        ms.sort_by(f64::total_cmp);
        eprintln!(
            "room members={population} median_ms={:.3} p95_ms={:.3}",
            ms[20], ms[37]
        );
    }
}

// Exercise invalidation and offscreen work. Keep the visible area and first
// category identical across small and large channel lists. Run serially.
#[test]
#[ignore = "manual busy-room benchmark, excludes GPU presentation"]
fn bench_busy_room() {
    const WARMUP: usize = 32;
    const FRAMES: usize = 240;
    for (scenario, channels) in [
        ("steady", 24),
        ("reactions", 24),
        ("scroll", 24),
        ("sidebar", 1200),
        ("filtered", 1200),
        ("rich", 24),
    ] {
        let mut app = App {
            connected: true,
            identity: json!({"id":1,"username":"reader"}),
            ..Default::default()
        };
        for n in 0..channels {
            let mut room = json!({
                "id":n+1, "code":format!("room{n}"), "name":format!("Room {n}"),
                "category":format!("Category {}",n/12), "type":"text", "voice_enabled":1
            });
            if n % 6 == 4 {
                room["voiceUsers"] = json!([{"id":2,"username":"Ash"},{"id":3,"username":"River"}]);
            }
            app.channels.push(room);
        }
        app.active = app.channels[0].clone();
        if scenario == "filtered" {
            app.search = "ROOM 1".into();
        }
        let paragraph = "Let’s check the **new** names with @Ash and try again. 👋  ".repeat(6);
        app.messages = (1..=1500)
            .map(|id| {
                let author = id / 4 % 2;
                let text = if scenario == "rich" {
                    format!("**Planning {id}** 🙂  @River  *Friday*  :fire:  {paragraph}")
                } else {
                    format!("Message **{id}** with a bit of text and a smile 🙂")
                };
                json!({
                    "id":id, "channel_code":"room0", "user_id":2+author,
                    "username": if author == 0 { "Ash" } else { "River" },
                    "content":text, "created_at":format!("2026-01-01 13:{:02}:{:02}",id/60%60,id%60),
                    "reactions":[{"user_id":2,"username":"Ash","emoji":"🔥"}]
                })
            })
            .collect();
        let ctx = eg::Context::default();
        theme::fonts(&ctx);
        theme::Palette::default().apply(&ctx);
        crate::emoji::preload(&ctx).join().unwrap();
        let mut samples = Vec::with_capacity(FRAMES);
        for f in 0..WARMUP + FRAMES {
            let mut input = eg::RawInput {
                screen_rect: Some(eg::Rect::from_min_size(
                    eg::Pos2::ZERO,
                    eg::vec2(1180., 820.),
                )),
                time: Some(2. + f as f64 / 60.),
                ..Default::default()
            };
            if scenario == "scroll" && f >= WARMUP {
                input
                    .events
                    .push(eg::Event::PointerMoved(eg::pos2(500., 320.)));
                input.events.push(eg::Event::MouseWheel {
                    phase: eg::TouchPhase::Move,
                    unit: eg::MouseWheelUnit::Point,
                    delta: eg::vec2(0., 74.),
                    modifiers: eg::Modifiers::NONE,
                });
            }
            let mut data = json!({
                "channelCode":"room0", "messageId":1500,
                "reactions":[{"user_id":2,"username":"Ash","emoji":"🔥"}]
            });
            if f % 2 == 0 {
                data["reactions"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"user_id":3,"username":"River","emoji":"🔥"}));
            }
            let start = Instant::now();
            if scenario == "reactions" {
                app.packet("reactions-updated", &data);
            }
            let output = ctx.run_ui(input, |root| {
                app.pump(root.ctx());
                app.chat(root);
            });
            if f == WARMUP - 1 {
                if scenario == "filtered" {
                    assert!(
                        output.shapes.iter().any(|s| matches!(
                            &s.shape, eg::Shape::Text(t) if t.galley.text() == "Room 1"
                        )),
                        "filtered channel missing"
                    );
                }
                let prefix = if scenario == "rich" {
                    "Planning "
                } else {
                    "Message "
                };
                assert!(
                    output.shapes.iter().any(|s| matches!(
                        &s.shape, eg::Shape::Text(t) if t.galley.text().starts_with(prefix)
                    )),
                    "missing message text in {scenario}"
                );
            }
            let _ = std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
            if f >= WARMUP {
                samples.push(start.elapsed().as_secs_f64() * 1000.);
            }
        }
        samples.sort_by(f64::total_cmp);
        eprintln!(
            "workload={scenario} channels={channels} median_ms={:.3} p95_ms={:.3}",
            (samples[FRAMES / 2 - 1] + samples[FRAMES / 2]) / 2.,
            samples[FRAMES * 95 / 100 - 1]
        );
    }
}
