//! Offline calls for tests and the documentation gallery. No socket or
//! device is opened.
#[cfg(feature = "preview-examples")]
use super::{eg, viewer::Rendered, Feed, Stage};
use super::{Screens, Wire};
#[cfg(feature = "preview-examples")]
use std::sync::Arc;

#[cfg(feature = "preview-examples")]
impl Screens {
    pub(crate) fn example_viewer(ctx: &eg::Context) -> Self {
        let (tx, _rx) = crate::protocol::commands();
        let (mut screens, _) = Self::new(
            Wire {
                local_id: 1,
                code: "deadcafe".into(),
                tx,
            },
            true,
            Default::default(),
        );
        let sample = |bytes: &[u8]| {
            let img = image::load_from_memory(bytes).unwrap().into_rgba8();
            eg::ColorImage::from_rgba_unmultiplied(
                [img.width() as usize, img.height() as usize],
                &img,
            )
        };
        let mut bars = eg::ColorImage::filled([480, 270], eg::Color32::BLACK);
        for (y, row) in bars.pixels.as_chunks_mut::<480>().0.iter_mut().enumerate() {
            let bands = [
                0xf4ece0, 0xf5bb61, 0xf47461, 0xdd5999, 0x8e79da, 0x5393ed, 0x48b7c5, 0x75e5c3,
            ];
            for (strip, rgb) in row.as_chunks_mut::<60>().0.iter_mut().zip(bands) {
                let c = eg::Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
                strip.fill(if y < 208 { c } else { c.gamma_multiply(0.4) });
            }
        }
        for (feed, who, image) in [
            (
                Feed::Screen(2),
                "Maya",
                sample(include_bytes!("../../../assets/harbor.webp")),
            ),
            (Feed::Screen(3), "Kai", bars),
            (
                Feed::Camera(2),
                "Maya",
                sample(include_bytes!("../../../assets/icon.png")),
            ),
        ] {
            let event = match feed {
                Feed::Screen(_) => "screen-share-started",
                Feed::Camera(_) => "webcam-started",
            };
            screens.announcement(event, &serde_json::json!({"userId":feed.author(),"username":who,
                "streamId":format!("sample-{}-{}",feed.author(),feed.source()), "hasAudio":feed==Feed::Screen(2)}));
            screens.open_tile(feed, ctx, true);
            screens.sink.set_sample(
                feed,
                Rendered {
                    frame: Some(Arc::new(image)),
                    count: 1,
                    error: None,
                },
            );
        }
        screens.stage = Stage::Window;
        screens.spotlight = true;
        screens.focus(Feed::Screen(2));
        screens
    }
}

impl crate::voice::Voice {
    #[cfg(test)]
    pub(crate) fn test_call() -> Self {
        let (tx, _rx) = crate::protocol::commands();
        let (screen, _) = Screens::new(
            Wire {
                local_id: 1,
                code: "00000001".into(),
                tx,
            },
            true,
            Default::default(),
        );
        Self::disconnected(screen)
    }

    #[cfg(test)]
    pub(crate) fn playing_clip(&self) -> (bool, bool) {
        let sending = self.clip.lock().unwrap().is_some();
        let monitoring = self.audio.mixer.lock().unwrap().board.is_some();
        (sending, monitoring)
    }

    /// A disconnected call for the native gallery. This bypasses Voice::start
    /// so it cannot open an input, a socket or a real session.
    #[cfg(feature = "preview-examples")]
    pub(crate) fn example_video(ctx: &eg::Context, view: &str) -> Self {
        let mut screen = Screens::example_viewer(ctx);
        screen.stage = Stage::Chat;
        screen.forget(Feed::Screen(3));
        screen.forget(Feed::Camera(2));
        match view {
            "watch" => {
                screen.unwatch();
                screen.remote.remove(&3);
                screen.cameras.clear();
            }
            "picture-in-picture" | "together" => screen.present(Stage::Picture),
            "expanded" => screen.present(Stage::Expanded),
            "zoomed" => {
                screen.present(Stage::Expanded);
                screen.zoom = super::ui::Zoom::example();
            }
            _ => {}
        }
        if view.starts_with("share") || matches!(view, "sharing" | "paused") {
            screen.unwatch();
            screen.remote.clear();
            screen.cameras.clear();
        }
        if matches!(view, "sharing" | "paused" | "share-switch" | "together") {
            let source = super::Source::new().unwrap();
            source.publish(screen.options.quality);
            source.sound.example_level();
            source.pause(matches!(view, "paused" | "share-switch"));
            screen.options.selected = Some(super::game_audio::example());
            screen.viewers = Some(2);
            screen.options.started =
                std::time::Instant::now().checked_sub(std::time::Duration::from_secs(184));
            screen.local = Some(source);
        }
        Self::disconnected(screen)
    }

    fn disconnected(screen: Screens) -> Self {
        let call = Self {
            replies: Default::default(),
            owner_host: String::new(),
            panel: Default::default(),
            push_mute: Default::default(),
            overlay_chat: Default::default(),
            queue: Default::default(),
            code: screen.wire.code.clone(),
            name: "Game night".into(),
            wire: screen.wire.clone(),
            state: Default::default(),
            incoming: tokio::sync::mpsc::channel(1).0,
            measurements: tokio::sync::mpsc::channel(1).0,
            clip: Default::default(),
            audio: screen.audio.clone(),
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            attenuation: Default::default(),
            levels_dirty: false.into(),
            roster: vec![],
            speech: Default::default(),
            screen,
            start: std::time::Instant::now(),
        };
        call.state.lock().unwrap().joined = true;
        call
    }
}
