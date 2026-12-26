//! Offline example for the documentation gallery. Only the input to the
//! renderer is synthetic. No socket, devices or call are opened.
use super::{eg, viewer::Rendered, Feed, Screens, Stage, Wire};
use std::sync::Arc;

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
            screens.toggle(feed, ctx);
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
