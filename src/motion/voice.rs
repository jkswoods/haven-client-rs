//! A five-bar activity mark. The level controls its height, never the row's
//! geometry. No audio, history or per-user timers live in the UI.
use super::{eg, reduced, smooth, TAP};
use std::time::Duration;

const STILL: [f32; 5] = [0.32, 0.63, 1., 0.49, 0.28];
const BEATS: [[f32; 5]; 8] = [
    STILL,
    [0.49, 0.96, 0.50, 0.30, 0.44],
    [0.26, 0.49, 0.72, 0.92, 0.40],
    [0.37, 0.31, 0.46, 0.62, 0.23],
    [0.56, 0.78, 0.96, 0.35, 0.41],
    [0.23, 0.55, 0.35, 0.84, 0.53],
    [0.42, 0.92, 0.67, 0.48, 0.25],
    [0.25, 0.40, 0.54, 0.66, 0.37],
];

fn heights(time: f64, speaker: i64, level: u8) -> [f32; 5] {
    // Adjacent speakers should not move in lockstep. Use the same phase in
    // the sidebar and the overlay, even if rows have been reordered.
    let beat = (time / f64::from(TAP) + speaker.rem_euclid(97) as f64 * 2.39)
        .rem_euclid(BEATS.len() as f64);
    let a = BEATS[beat as usize];
    let b = BEATS[(beat as usize + 1) % BEATS.len()];
    let blend = smooth(beat.fract() as f32);
    let amplitude = 0.45 + 0.55 * (f32::from(level.min(100)) / 100.).sqrt();
    std::array::from_fn(|i| (a[i] + blend * (b[i] - a[i])) * amplitude)
}

/// Only called for a current speaker. Paused previews and reduced motion
/// keep a legible waveform even during dips in microphone level.
pub fn speaking_wave(
    painter: &eg::Painter,
    rect: eg::Rect,
    color: eg::Color32,
    speaker: i64,
    level: u8,
    animate: bool,
) {
    if !painter.clip_rect().intersects(rect) || !painter.is_visible() {
        return;
    }
    let ctx = painter.ctx();
    let time = ctx.input(|i| (i.viewport().minimized != Some(true)).then_some(i.time));
    let bars = if let Some(time) = time.filter(|_| animate && !reduced(ctx)) {
        ctx.request_repaint_after(Duration::from_millis(40));
        heights(time, speaker, level)
    } else {
        STILL
    };
    let size = rect.width().min(rect.height());
    let width = size * 0.132;
    for (i, height) in bars.into_iter().enumerate() {
        let center = rect.center() + eg::vec2((i as f32 - 2.) * size * 0.203, 0.);
        let bar = eg::Rect::from_center_size(center, eg::vec2(width, width.max(height * size)));
        painter.rect_filled(bar, 4, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_envelope_tracks_volume_and_has_no_jump_at_the_loop_boundary() {
        let quiet = heights(0., 0, 0);
        let loud = heights(0., 0, 100);
        assert!(loud.iter().zip(quiet).all(|(a, b)| *a > b));
        assert_eq!(loud, heights(f64::from(TAP) * BEATS.len() as f64, 0, 100));
        assert_ne!(loud, heights(0., 1, 100));
        for speaker in [i64::MIN, 0, 1, i64::MAX] {
            for t in 0..100 {
                assert!(heights(1e8 + t as f64 * 0.04, speaker, u8::MAX)
                    .iter()
                    .all(|v| (0.1..=1.).contains(v)));
            }
        }
    }

    #[test]
    fn moving_bars_keep_their_slot_and_idle_views_stop_requesting_frames() {
        let ctx = eg::Context::default();
        let slot = eg::Rect::from_center_size(eg::pos2(70., 70.), eg::Vec2::splat(11.));
        let draw = |time, visible, animate, level| {
            let input = eg::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                let painter =
                    ui.painter()
                        .with_clip_rect(if visible { slot } else { eg::Rect::NOTHING });
                speaking_wave(&painter, slot, eg::Color32::GREEN, 4, level, animate);
            });
            let bars = output
                .shapes
                .iter()
                .filter_map(|item| match &item.shape {
                    eg::Shape::Rect(r) if r.fill == eg::Color32::GREEN => Some(r.rect),
                    _ => None,
                })
                .collect::<Vec<_>>();
            (
                bars,
                output.viewport_output[&eg::ViewportId::ROOT].repaint_delay,
            )
        };
        draw(0., true, true, 50);
        let (first, _) = draw(0.1, true, true, 50);
        let (next, delay) = draw(0.2, true, true, 50);
        assert_eq!(first.len(), 5);
        assert_ne!(first, next);
        assert!(delay <= Duration::from_millis(40));
        for (a, b) in first.iter().zip(&next) {
            assert!(slot.contains_rect(*a) && slot.contains_rect(*b));
            assert_eq!(a.x_range(), b.x_range());
        }
        let (hidden, delay) = draw(0.3, false, true, 100);
        assert!(hidden.is_empty() && delay > Duration::from_secs(1));
        let (sample, delay) = draw(0.4, true, false, 100);
        assert_eq!(sample.len(), 5);
        assert!(delay > Duration::from_secs(1));
        crate::motion::set_reduced(&ctx);
        for (time, level) in [(0.5, 0), (0.8, 76), (0.9, 100)] {
            let (still, delay) = draw(time, true, true, level);
            assert_eq!(still, sample);
            assert!(delay > Duration::from_secs(1));
        }
    }
}
