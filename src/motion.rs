//! Short, paint-only feedback. Layout and application state always use the
//! final geometry. The clock belongs to the action, never to a row's index.
use crate::eg;
use std::time::Instant;

mod chat;
pub use chat::Chat;
mod photo;
pub use photo::{Photo, PhotoFrame};
mod voice;
pub use voice::speaking_wave;

// Seconds. Use the same timings in the main window and child viewports.
pub const HOVER: f32 = 0.085;
pub const TAP: f32 = 0.155;
pub const PANEL: f32 = 0.185;
pub const TRAVEL: f32 = 0.240;
pub const REACTION: f32 = 0.360;

#[derive(Clone, Copy, Default)]
struct Settings {
    local: bool,
    system: bool,
    focused: bool,
}

fn settings(ctx: &eg::Context) -> Settings {
    ctx.data(|d| {
        d.get_temp(eg::Id::new("motion-settings"))
            .unwrap_or_default()
    })
}

/// One device preference for all servers, including floating controls.
pub fn configure(ctx: &eg::Context, local: bool) {
    let focused = ctx.input(|i| i.focused);
    let key = eg::Id::new("motion-settings");
    let before = ctx.data(|d| d.get_temp::<Settings>(key));
    if before.is_some_and(|old| old.local == local && old.focused == focused) {
        return;
    }
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let system = system_preference();
    ctx.data_mut(|d| {
        let current = d.get_temp_mut_or_default::<Settings>(key);
        current.local = local;
        current.focused = focused;
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            current.system = system;
        }
    });
    if before.is_some_and(|s| s.local || s.system) != reduced(ctx) {
        ctx.clear_animations();
    }
}

#[cfg(target_os = "macos")]
fn system_preference() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(target_os = "windows")]
fn system_preference() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
    };
    let mut enabled = 1i32;
    // SPI_GETCLIENTAREAANIMATION writes one BOOL and changes no system setting.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        ) != 0
            && enabled == 0
    }
}

/// Read just the desktop's animation preference on the existing session bus.
/// Older portals may not implement it. The local setting works independently.
#[cfg(target_os = "linux")]
pub async fn watch_system(bus: zbus::Connection, ctx: eg::Context) -> zbus::Result<()> {
    use futures_util::StreamExt;
    const GROUP: &str = "org.freedesktop.appearance";
    const KEY: &str = "reduced-motion";
    let proxy = zbus::Proxy::new(
        &bus,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    )
    .await?;
    let notify = |value: zbus::OwnedVariant| {
        let on = u32::try_from(value).ok() == Some(1);
        ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<Settings>(eg::Id::new("motion-settings"))
                .system = on
        });
        ctx.clear_animations();
        ctx.request_repaint_of(eg::ViewportId::ROOT);
    };
    let mut changes = proxy
        .receive_signal_with_args("SettingChanged", &[(0, GROUP), (1, KEY)])
        .await?;
    notify(proxy.call("ReadOne", &(GROUP, KEY)).await?);
    while let Some(message) = changes.next().await {
        let (_, _, value): (String, String, zbus::OwnedVariant) = message.body().deserialize()?;
        notify(value);
    }
    Ok(())
}

pub fn system_reduced(ctx: &eg::Context) -> bool {
    settings(ctx).system
}

pub fn reduced(ctx: &eg::Context) -> bool {
    let p = settings(ctx);
    p.local || p.system
}

/// Direction changes continue from the current value. A control first seen
/// in its on state appears on, without a spurious toggle on window creation.
pub fn toggle(ctx: &eg::Context, id: eg::Id, on: bool, seconds: f32) -> f32 {
    if reduced(ctx) {
        return if on { 1. } else { 0. };
    }
    ctx.animate_bool_with_time(id.with(ctx.viewport_id()), on, seconds)
}

/// Sample only visible, live interactions. Once settled, no animation timer
/// or continuous repaint stays behind.
pub fn progress(ctx: &eg::Context, start: Instant, seconds: f32) -> f32 {
    let t = start.elapsed().as_secs_f32() / seconds;
    if t >= 1. || reduced(ctx) {
        return 1.;
    }
    ctx.request_repaint();
    t
}

pub fn ease(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

/// Symmetric easing keeps a reversible control in the same place when the
/// user changes direction. The input is a normalised position in 0..=1.
pub fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

/// A dismissible surface can reverse before its first transition finishes.
/// Store only timing, leaving the surface and its lifetime with the caller.
pub struct Reveal {
    since: Instant,
    closing_from: Option<f32>,
}

impl Reveal {
    pub fn open() -> Self {
        Self {
            since: Instant::now(),
            closing_from: None,
        }
    }

    pub fn closing(&self) -> bool {
        self.closing_from.is_some()
    }

    pub fn amount(&self, ctx: &eg::Context, enter: f32, exit: f32) -> f32 {
        match self.closing_from {
            Some(from) => from * (1. - smooth(progress(ctx, self.since, exit))),
            None => ease(progress(ctx, self.since, enter)),
        }
    }

    /// A second dismissal, or reduced motion, closes the surface immediately.
    pub fn reverse(&mut self, ctx: &eg::Context, amount: f32) -> bool {
        if self.closing() || amount <= 0. || reduced(ctx) {
            return false;
        }
        self.since = Instant::now();
        self.closing_from = Some(amount);
        ctx.request_repaint();
        true
    }
}

/// Transform already painted shapes relative to a point in window coordinates.
pub fn around(pivot: eg::Pos2, scale: f32) -> eg::emath::TSTransform {
    eg::emath::TSTransform::new(pivot.to_vec2() * (1. - scale), scale)
}

#[cfg(test)]
pub fn set_reduced(ctx: &eg::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(
            eg::Id::new("motion-settings"),
            Settings {
                local: true,
                ..Default::default()
            },
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn microphone_draws_and_erases_the_same_stroke() {
        use crate::{icons as i, theme, widgets};
        let ctx = eg::Context::default();
        theme::fonts(&ctx);
        let stroke = |tick: u32, muted: bool| {
            let frame = ctx.run_ui(
                eg::RawInput {
                    time: Some(tick as f64 / 60.),
                    ..Default::default()
                },
                |ui| {
                    widgets::tool(
                        ui,
                        theme::Palette::default(),
                        if muted { i::MIC_OFF } else { i::MIC },
                        "Mic",
                        false,
                    );
                },
            );
            frame.shapes.iter().find_map(|shape| match &shape.shape {
                eg::Shape::Text(t)
                    if t.galley.text().starts_with(i::MIC_OFF) && shape.clip_rect.width() < 30. =>
                {
                    Some(shape.clip_rect.width())
                }
                _ => None,
            })
        };
        assert_eq!(stroke(0, false), None);
        stroke(1, false);
        let a = stroke(2, true).unwrap();
        let b = stroke(3, true).unwrap();
        let c = stroke(4, true).unwrap();
        assert!(a < b && b < c);
        let reversed = stroke(5, false).unwrap();
        assert!((reversed - b).abs() < 0.01);
        set_reduced(&ctx);
        assert_eq!(stroke(6, true), None);
    }

    #[test]
    fn rapid_toggles_reverse_without_a_jump_and_stop_scheduling_frames() {
        let ctx = eg::Context::default();
        let sample = |tick: u32, on: bool| {
            let mut value = 0.;
            let output = ctx.run_ui(
                eg::RawInput {
                    time: Some(tick as f64 / 60.),
                    ..Default::default()
                },
                |_| {
                    value = toggle(&ctx, eg::Id::new("mic"), on, TAP);
                },
            );
            (
                value,
                output.viewport_output[&eg::ViewportId::ROOT].repaint_delay,
            )
        };
        assert_eq!(sample(0, false).0, 0.);
        sample(1, true);
        let (going, delay) = sample(2, true);
        assert!(going > 0. && going < 1. && delay.is_zero());
        let back = sample(3, false).0;
        assert!(back >= 0. && back < going);
        for n in 4..22 {
            sample(n, false);
        }
        assert_eq!(sample(22, false), (0., Duration::MAX));
        set_reduced(&ctx);
        assert_eq!(sample(23, true).0, 1.);
        assert_eq!(progress(&ctx, Instant::now(), PANEL), 1.);
    }

    #[test]
    fn popup_scale_leaves_the_origin_fixed() {
        let point = eg::pos2(210., 347.);
        let at = around(point, 0.92);
        assert!((at * point).distance(point) < 0.001);
        assert!(
            at.mul_pos(point + eg::vec2(100., 0.))
                .distance(point + eg::vec2(92., 0.))
                < 0.001
        );
        assert_eq!(around(point, 1.), eg::emath::TSTransform::IDENTITY);
    }
}
