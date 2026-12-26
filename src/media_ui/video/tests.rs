use super::*;
use crate::widgets::dialog::harness::Dialog;
use serde_json::json;

const POST: &str = "[file:Demo.mp4](/uploads/clip.mp4|4 KB)";
fn fixture() -> (Video, Job) {
    Video::prepare(
        &eg::Context::default(),
        "roomhere".into(),
        23,
        files::parse(POST).unwrap(),
        String::new(),
    )
}
fn ready() -> (Video, Job) {
    let (mut v, job) = fixture();
    let info = Info {
        size: [4, 4],
        duration: 12.,
    };
    assert!(job.send(Update::Ready(info, true)));
    assert!(job.send(Update::Image(
        0,
        Frame {
            at: 0.,
            pixels: info.pixels()
        }
    )));
    v.tick(&job.wake);
    assert!(v.frame.is_some());
    (v, job)
}
#[test]
fn pause_seek_drop_and_late_frames_preserve_the_chosen_time() {
    let (mut v, job) = ready();
    assert!(v.running.is_some());
    v.toggle();
    v.seek(6.);
    let change = job.seeks.try_recv().unwrap();
    assert_eq!(change.at, 6.);
    let frame = || Frame {
        at: 6.,
        pixels: vec![C::WHITE; 16],
    };
    job.send(Update::Image(0, frame()));
    v.tick(&job.wake);
    assert!(v.frame.is_none());
    job.send(Update::Image(change.id, frame()));
    v.tick(&job.wake);
    assert!(v.frame.is_some() && v.running.is_none());
    assert_eq!(v.time(), 6.);
    v.toggle();
    assert!(v.running.is_some());
    let output = v.output.clone();
    drop(v);
    assert!(output.stop.load(Relaxed));
    assert!(!job.send(Update::End(change.id)));
}
#[test]
fn revoking_or_editing_the_original_post_or_parking_the_server_stops_playback() {
    let (mut video, job) = ready();
    let mut app = App {
        connected: true,
        active: json!({"code":"roomhere","id":7}),
        channels: vec![json!({"code":"roomhere","id":7})],
        messages: vec![json!({"id":23,"content":POST})],
        ..Default::default()
    };
    let valid = |a: &App| a.video_current("roomhere", 23, &files::parse(POST).unwrap(), POST);
    assert!(valid(&app));
    app.prefs.streamer = true;
    assert!(!valid(&app));
    app.prefs.streamer = false;
    app.messages[0]["content"] = json!(format!("spoiler-img:{POST}"));
    assert!(!valid(&app));
    video.original = POST.into();
    app.media.video = Some(video);
    app.show_video(&job.wake, Palette::default());
    assert!(app.media.video.is_none());
    assert!(job.audio.stop.load(Relaxed));
    app.messages[0]["content"] = json!(POST);
    app.channels.clear();
    assert!(!valid(&app));
    let (video, job) = ready();
    app.media.video = Some(video);
    app.media.background(true);
    assert!(job.audio.stop.load(Relaxed));
}
#[test]
fn small_and_large_video_controls_leave_save_and_close_reachable() {
    for size in [eg::vec2(520., 480.), eg::vec2(1320., 860.)] {
        let (mut v, job) = fixture();
        v.info = Some(Info {
            size: [320, 180],
            duration: 11.,
        });
        v.has_audio = true;
        let mut screen = Dialog::new(
            (v, job, ui::Choice::Stay),
            size,
            |(v, _, choice), ctx, p| {
                if *choice == ui::Choice::Stay {
                    *choice = v.draw(ctx, p, false, false);
                }
            },
        );
        assert!(screen.visible("Save"));
        screen.click("+5 s");
        assert_eq!(screen.item.1.seeks.try_recv().unwrap().at, 5.);
        screen.click("Done");
        assert_eq!(screen.item.2, ui::Choice::Close);
    }
}
#[test]
fn failed_movies_offer_save_and_audio_only_webm_fallback() {
    let (mut v, job) = fixture();
    v.file = files::parse("/uploads/voice.webm").unwrap();
    job.send(Update::Failed(UNSUPPORTED));
    v.tick(&job.wake);
    assert!(v.output.stop.load(Relaxed));
    let mut screen = Dialog::new(
        (v, job, ui::Choice::Stay),
        eg::vec2(520., 480.),
        |(v, _, choice), ctx, p| {
            if *choice == ui::Choice::Stay {
                *choice = v.draw(ctx, p, false, false);
            }
        },
    );
    assert!(screen.visible("Retry") && screen.visible("Save"));
    screen.click("Play as audio");
    assert_eq!(screen.item.2, ui::Choice::Audio);
}
#[test]
#[ignore = "set HAVEN_TEST_MOVIE to a synthetic 1–5 second 320×180 solid red silent MP4 or WebM"]
fn system_decodes_and_seeks_uploaded_video() {
    let data = std::fs::read(std::env::var_os("HAVEN_TEST_MOVIE").unwrap()).unwrap();
    let mut decoder = Decoder::open(Arc::new(data)).unwrap();
    let info = decoder.info();
    assert_eq!(info.size, [320, 180]);
    assert!((1.0..5.0).contains(&info.duration));
    let check_picture = |frame: &Frame| {
        assert_eq!(frame.pixels.len(), 320 * 180);
        // The decoder may store 192 rows. Padding must never appear along
        // either edge, including for a bottom-up Windows RGB buffer.
        for index in [0, 25, 319, 179 * 320, 180 * 320 - 1] {
            let c = frame.pixels[index];
            assert!(c.r() > 240 && c.g() < 10 && c.b() < 10, "pixel {index}");
        }
    };
    let mut count = 0;
    let mut prev = -1.;
    while let Some(frame) = decoder.next().unwrap() {
        assert!(frame.at >= prev);
        check_picture(&frame);
        count += 1;
        assert!(count < 200);
        prev = frame.at;
    }
    assert!(count >= 20);
    // Seek after reaching EOF, then backwards and forwards again. A system
    // reader can announce its output format again at each of these points.
    for at in [0.5, 0.0, 0.75] {
        decoder.seek(at).unwrap();
        let frame = decoder.next().unwrap().unwrap();
        assert!((at - 0.05..at + 0.15).contains(&frame.at));
        check_picture(&frame);
    }
}
