use super::*;
use crate::{protocol::ScreenAck, voice::screen::tests::viewer, widgets::dialog::harness::Dialog};

fn until(mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "Timed out waiting for the simulated process"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn setup(s: &mut Screens, ctx: &eg::Context, p: Palette) {
    if s.choosing() || s.replacement.is_some() {
        s.confirmation(ctx, p, "Game night");
    } else if s.live() {
        eg::Area::new("live-strip".into())
            .fixed_pos(eg::pos2(32., 5.))
            .show(ctx, |ui| {
                ui.set_width(ctx.content_rect().width() - 64.);
                s.on_air(ui, p, "Game night");
            });
        if s.options.editing() {
            s.sound_editor(ctx, p);
        }
    }
}

#[test]
fn choosing_checking_and_cancelling_audio_never_announce_a_stream() {
    for size in [eg::vec2(520., 480.), eg::vec2(1240., 820.)] {
        let (mut s, mut rx) = viewer();
        s.synthetic();
        until(|| s.preview().is_some());
        let source = s.local.clone().unwrap();
        let mut d = Dialog::new(s, size, setup);
        assert!(d.visible("Add app audio"));
        assert!(d.visible("Change source"));
        d.item.options.picker = Some(Picker {
            apps: vec![game_audio::example()],
            focus: true,
            ..Default::default()
        });
        d.click("Use app");
        assert!(d.item.options.editing() && d.item.options.selected.is_none());
        d.click("Skyline Racers");
        d.click("Use app");
        assert!(d.item.options.selected.is_some());
        assert!(!d.item.options.editing() && d.item.options.check.is_none());
        d.click("Check sound");
        until(|| {
            matches!(
                d.item.options.check.as_ref().unwrap().signal(),
                Signal::Active(_)
            )
        });
        assert!(d.visible("Sound detected"));
        assert!(d.visible("Start sharing"));
        assert!(!source.live() && source.sound.samples().is_none());
        d.click("Cancel");
        assert!(source.closed());
        assert!(d.item.options.check.is_none() && d.item.options.selected.is_none());
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn live_recovery_preserves_video_channel_and_mic_and_checks_permissions() {
    use std::sync::atomic::Ordering::Acquire;
    for size in [eg::vec2(520., 480.), eg::vec2(1140., 810.)] {
        let (mut s, mut rx) = viewer();
        s.synthetic();
        s.options.selected = Some(game_audio::example());
        until(|| s.preview().is_some());
        let src = s.local.clone().unwrap();
        let mut d = Dialog::new(s, size, setup);
        d.click("Start sharing");
        assert!(d.item.requesting() && src.sound.samples().is_none());
        let (event, body) = rx.try_recv().unwrap();
        assert_eq!(event, "screen-share-started");
        assert_eq!(body["hasAudio"], true);
        assert!(!body.to_string().contains("Skyline"));
        d.item.acknowledge(ScreenAck {
            code: "EXAMPLE1".into(),
            stream: src.id.clone(),
            decision: Ok(()),
        });
        until(|| matches!(src.sound.signal(), Signal::Active(_)));
        let track = src.sound.samples().unwrap().clone();
        d.item.receive(
            "stream-viewers-update",
            &serde_json::json!({"streams":[
                {"sharerId":1, "viewers":[{"id":1},{"id":2},{"id":2},{"id":3},{"id":-7}]},
                {"sharerId":4, "viewers":[{"id":5}]}
            ]}),
        );
        assert_eq!(d.item.viewers, Some(2));
        let mic = d.item.audio.mute.load(Acquire);
        d.click(&i::VOLUME_2.to_string());
        assert!(src.sound.muted() && d.visible("Muted"));
        assert_eq!(d.item.audio.mute.load(Acquire), mic);
        let mut lost = game_audio::example();
        lost.label = "Closed app".into();
        assert!(src.sound.replace(lost));
        until(|| src.sound.failed());
        d.item.poll(&eg::Context::default(), true);
        assert!(d.item.live() && d.visible("Audio lost"));
        d.item.options.picker = Some(Picker {
            apps: vec![game_audio::example()],
            ..Default::default()
        });
        d.click("Skyline Racers");
        d.click("Switch audio");
        until(|| !src.sound.failed());
        assert!(src.sound.muted());
        d.click(&i::VOLUME_X.to_string());
        until(|| matches!(src.sound.signal(), Signal::Active(_)));
        assert!(src.sound.samples().unwrap().same_channel(&track));
        assert!(rx.try_recv().is_err());
        assert_eq!(d.item.audio.mute.load(Acquire), mic);
        d.click("Stop sharing");
        assert!(src.closed() && d.item.viewers.is_none() && !d.item.live());
        assert_eq!(rx.try_recv().unwrap().0, "screen-share-stopped");
    }
}

#[test]
fn a_filtered_out_app_cannot_be_sent_with_enter_or_use_app() {
    let (mut s, mut rx) = viewer();
    s.synthetic();
    until(|| s.preview().is_some());
    let app = game_audio::example();
    s.options.picker = Some(Picker {
        apps: vec![app.clone()],
        selected: Some(app),
        focus: true,
        ..Default::default()
    });
    let mut d = Dialog::new(s, eg::vec2(520., 480.), setup);
    assert!(d.visible("Skyline Racers"));
    d.type_text("missing game");
    assert!(!d.visible("Skyline Racers"));
    d.key(eg::Key::Enter, eg::Modifiers::NONE);
    d.click("Use app");
    assert!(d.item.options.picker.as_ref().unwrap().selected.is_none());
    assert!(d.item.options.selected.is_none());
    assert!(rx.try_recv().is_err());
}

#[test]
fn quality_presets_edit_only_the_private_preview_and_60_requires_another_grant() {
    for size in [eg::vec2(520., 480.), eg::vec2(1240., 780.)] {
        let (mut s, mut rx) = viewer();
        s.synthetic();
        until(|| s.preview().is_some());
        let mut d = Dialog::new(s, size, setup);
        d.click("Stream quality");
        d.click("Save data");
        assert_eq!(d.item.options.quality.fps, 15);
        d.click("Detail");
        assert_eq!(d.item.options.quality.size, Resolution::Full);
        d.click("60 fps");
        d.click("Done");
        assert!(d.visible("Choose at 60 fps…"));
        d.item.confirm();
        assert!(!d.item.requesting());
        d.click("Stream quality");
        d.click("Smooth");
        d.click("Done");
        assert_eq!(d.item.options.quality, Options::default().quality);
        d.click("Cancel");
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn cancel_switch_stays_paused_commit_keeps_the_stream_and_stop_closes_both() {
    use crate::voice::screen::Source;
    for size in [eg::vec2(520., 480.), eg::vec2(1240., 780.)] {
        let (mut s, mut rx) = viewer();
        s.synthetic();
        s.options.selected = Some(game_audio::example());
        until(|| s.preview().is_some());
        let src = s.local.clone().unwrap();
        let mut d = Dialog::new(s, size, setup);
        d.click("Start sharing");
        assert_eq!(rx.try_recv().unwrap().0, "screen-share-started");
        d.item.acknowledge(ScreenAck {
            code: "EXAMPLE1".into(),
            stream: src.id.clone(),
            decision: Ok(()),
        });
        // The server acknowledgement starts capture. The live bar only
        // says "App audio" once the worker delivers its first sound.
        until(|| matches!(src.sound.signal(), Signal::Active(_)));
        let track = src.sound.samples().unwrap().clone();
        d.item.viewers = Some(2);
        let count = d
            .matches("2")
            .into_iter()
            .next()
            .expect("visible viewer count");
        let label = d
            .matches("App audio")
            .into_iter()
            .next()
            .expect("visible app audio control");
        assert!(
            count.right() + 3. < label.left(),
            "The viewer count must remain readable"
        );
        d.click(&i::PAUSE.to_string());
        assert!(src.paused() && !src.sound.muted());
        assert!(d.visible("PAUSED"));
        let preview = Source::synthetic_replacement();
        d.item.replacement = Some(preview.clone());
        until(|| d.item.preview().is_some());
        d.click("Cancel");
        assert!(src.paused() && preview.closed() && d.item.replacement.is_none());
        d.click("Resume");
        assert!(!src.paused());
        d.click(&i::PAUSE.to_string());
        d.item.replacement = Some(Source::synthetic_replacement());
        until(|| d.item.preview().is_some());
        d.click("Switch and resume");
        assert!(!src.paused() && src.live() && d.item.replacement.is_none());
        assert!(src.sound.samples().unwrap().same_channel(&track));
        assert!(rx.try_recv().is_err());
        d.click(&i::PAUSE.to_string());
        let preview = Source::synthetic_replacement();
        d.item.replacement = Some(preview.clone());
        until(|| d.item.preview().is_some());
        d.click("Stop sharing");
        assert!(src.closed() && preview.closed() && !d.item.live());
        assert_eq!(rx.try_recv().unwrap().0, "screen-share-stopped");
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn failed_and_silent_checks_survive_navigation_but_a_new_app_starts_clean() {
    let (mut s, mut rx) = viewer();
    s.synthetic();
    until(|| s.preview().is_some());
    let mut closed = game_audio::example();
    closed.label = "Closed app".into();
    s.options.selected = Some(closed);
    let mut d = Dialog::new(s, eg::vec2(520., 480.), setup);
    d.click("Check sound");
    until(|| d.item.options.checked() == Some(Signal::Failed));
    d.click("Stream quality");
    d.click("Done");
    d.click("Start sharing");
    assert!(!d.item.requesting());
    d.item.confirm();
    assert!(rx.try_recv().is_err());
    d.item.options.picker = Some(Picker::default());
    d.click("Cancel");
    assert_eq!(d.item.options.checked(), Some(Signal::Failed));
    d.item.options.picker = Some(Picker {
        apps: vec![game_audio::example()],
        ..Default::default()
    });
    d.click("Skyline Racers");
    d.click("Use app");
    assert!(d.item.options.checked().is_none());
    d.item.options.check = Some(Check::silent_example());
    d.click("Stream quality");
    d.click("Done");
    assert!(d.visible("Share anyway"));
    assert!(rx.try_recv().is_err());
    d.click("Check sound");
    until(|| matches!(d.item.options.checked(), Some(Signal::Active(_))));
    assert!(d.visible("Start sharing"));
    d.click("Cancel");
    assert!(rx.try_recv().is_err());
}
