//! In-call diagnostics. Keep one minute for the selected caller and only while
//! this panel is open. No audio, network addresses or raw reports are retained.
use super::*;
use crate::{
    voice::{Measurement, Quality, Reading, Snapshot},
    C,
};
use serde_json::Value;
use std::{collections::VecDeque, time::Instant};

const SECONDS: u64 = 60;

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Metric {
    #[default]
    Latency,
    Loss,
    Jitter,
}
impl Metric {
    const ALL: [Self; 3] = [Self::Latency, Self::Loss, Self::Jitter];

    fn label(self) -> &'static str {
        match self {
            Self::Latency => "Latency",
            Self::Loss => "Packet loss",
            Self::Jitter => "Jitter",
        }
    }
    fn help(self) -> &'static str {
        match self {
            Self::Latency => "Latest round trip to this caller over the active WebRTC connection. This doesn’t include audio processing.",
            Self::Loss => "Gaps in recent incoming voice packets, before audio repair. A gap may be inaudible.",
            Self::Jitter => "Variation in the arrival time of incoming voice packets. Larger swings can interrupt speech.",
        }
    }
    fn limits(self) -> (f32, f32) {
        match self {
            Self::Latency => (150., 300.),
            Self::Loss => (2., 8.),
            Self::Jitter => (20., 45.),
        }
    }
    fn grade(self, value: f32) -> u8 {
        let (warn, bad) = self.limits();
        u8::from(value >= warn) + u8::from(value >= bad)
    }
    fn format(self, value: f32) -> String {
        match self {
            Self::Loss => format!("{value:.1}%"),
            _ if value > 0. && value < 1. => "<1 ms".into(),
            _ => format!("{value:.0} ms"),
        }
    }
}

fn severity(q: &Quality) -> u8 {
    Metric::Loss
        .grade(q.loss())
        .max(Metric::Jitter.grade(q.jitter_ms as f32))
}

pub(super) fn quality_label(q: &Quality, p: Palette) -> (&'static str, C) {
    match severity(q) {
        2 => ("Poor audio link", p.danger),
        1 => ("Unsteady audio", p.secondary),
        _ => ("Good audio link", p.muted),
    }
}

#[derive(Default, Clone, Copy)]
struct Sample {
    second: u64,
    latency: Option<f32>,
    audio: Option<Quality>,
}

fn interrupted(link: &str) -> bool {
    matches!(
        link,
        "failed" | "disconnected" | "closed" | "retrying" | "unavailable"
    )
}

impl Sample {
    fn value(self, metric: Metric) -> Option<f32> {
        match metric {
            Metric::Latency => self.latency,
            Metric::Loss => self.audio.map(|q| q.loss()),
            Metric::Jitter => self.audio.map(|q| q.jitter_ms as f32),
        }
    }
    fn grade(self, metric: Metric) -> u8 {
        self.value(metric).map_or(0, |v| metric.grade(v))
    }
    fn advice(self, link: &str, muted: bool, p: Palette) -> (&'static str, C) {
        if link == "retrying" {
            return (
                "Reconnecting to this caller. You can stay in the call.",
                p.secondary,
            );
        }
        if link == "unavailable" {
            return (
                "Couldn’t reach this caller after three retries. Try rejoining voice.",
                p.danger,
            );
        }
        if interrupted(link) {
            return (
                "Connection interrupted. If it doesn’t return, try rejoining the call.",
                p.danger,
            );
        }
        if self.grade(Metric::Loss) >= 1 {
            return (
                "Missing audio can cause dropouts. If everyone cuts out, try pausing downloads.",
                p.danger,
            );
        }
        if self.grade(Metric::Jitter) >= 1 {
            return (
                "Voice packets are arriving unevenly. A steadier connection can reduce stuttering.",
                p.danger,
            );
        }
        if self.grade(Metric::Latency) >= 1 {
            return (
                "High round-trip delay can make you talk over each other. Try pausing uploads.",
                p.danger,
            );
        }
        if self.audio.is_some() {
            return (
                "Incoming audio is steady. These readings describe what you receive.",
                p.success,
            );
        }
        if muted {
            return (
                "This caller is muted. Audio readings resume when they speak.",
                p.secondary,
            );
        }
        if link != "connected" && self.latency.is_none() {
            return ("Connecting to this caller…", p.secondary);
        }
        (
            "Waiting for voice. Quiet periods leave gaps in the audio charts.",
            p.secondary,
        )
    }
}

#[derive(Default)]
pub(super) struct Panel {
    call: Option<Instant>,
    selected: Option<i64>,
    forwarded: bool,
    metric: Metric,
    history: VecDeque<Sample>,
    pending: Option<Reading>,
    latest: Option<(u64, Measurement)>,
}
impl Panel {
    fn select(&mut self, call: Instant, id: i64) {
        if self.call != Some(call) || self.selected != Some(id) {
            *self = Self {
                call: Some(call),
                selected: Some(id),
                metric: self.metric,
                ..Default::default()
            };
        }
    }

    fn record(&mut self, second: u64, value: Measurement) {
        // A repeat of the same STUN reply isn't a new reading.
        if self
            .latest
            .is_none_or(|(_, last)| (last.replies, last.route) != (value.replies, value.route))
        {
            self.latest = Some((second, value));
        }
    }

    fn sample(&mut self, mut point: Sample) {
        if let Some((at, value)) = self.latest {
            if point.second.saturating_sub(at) < 15 {
                point.latency = Some(value.ms);
            }
        }
        if self
            .history
            .back()
            .is_some_and(|v| v.second == point.second)
        {
            self.history.pop_back();
        }
        while self
            .history
            .front()
            .is_some_and(|v| point.second.saturating_sub(v.second) >= SECONDS)
        {
            self.history.pop_front();
        }
        self.history.push_back(point);
    }

    fn header(&self, ui: &mut eg::Ui, p: Palette, selected: &mut i64, peers: &[(i64, &Value)]) {
        let name = peers
            .iter()
            .find(|(key, _)| *key == *selected)
            .map_or("", |(_, user)| s(user, "username"));
        ui.horizontal(|ui| {
            ui.label(w::glyph(i::ACTIVITY, 17., p.accent));
            ui.label(bold("Call health", 15.));
            ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                let width = ui.available_width().min(260.);
                w::hand(
                    eg::ComboBox::from_id_salt("health-caller")
                        .width(width)
                        .truncate()
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            ui.set_width((width - 16.).max(80.));
                            for &(key, user) in peers {
                                w::hand(ui.selectable_value(selected, key, s(user, "username")));
                            }
                        })
                        .response,
                )
                .on_hover_text("Choose a caller");
            });
        });
    }

    pub(super) fn show(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        call: &Voice,
        own: &Value,
        snap: &Snapshot,
    ) {
        let peers: Vec<_> = call
            .roster
            .iter()
            .filter_map(|member| {
                let id = member["id"].as_i64()?;
                (own["id"] != id && member["isBot"] != true).then_some((id, member))
            })
            .take(crate::voice::MAX_REMOTE_CALLERS)
            .collect();
        if peers.is_empty() {
            *self = Self::default();
            ui.colored_label(p.muted, "Call health appears when another caller joins.");
            return;
        }
        let mut id = self
            .selected
            .filter(|id| self.call == Some(call.start) && peers.iter().any(|(key, _)| key == id))
            .unwrap_or_else(|| {
                peers
                    .iter()
                    .rev()
                    .max_by_key(|(key, _)| {
                        (
                            snap.links.get(key).is_some_and(|link| interrupted(link)),
                            snap.quality.get(key).filter(|q| q.recent()).map(severity),
                        )
                    })
                    .unwrap()
                    .0
            });
        self.header(ui, p, &mut id, &peers);
        self.select(call.start, id);
        self.forwarded = snap.forwarded.contains(&id);
        if self.forwarded {
            if self.metric == Metric::Latency {
                self.metric = Metric::Loss;
            }
            ui.small("Via Haven relay · End-to-end latency unavailable");
        }
        let second = call.start.elapsed().as_secs();
        let link = snap.links.get(&id).map_or("", String::as_str);
        if self.forwarded || interrupted(link) {
            self.pending = None;
            self.latest = None;
        } else {
            if let Some(response) = &mut self.pending {
                use tokio::sync::oneshot::error::TryRecvError;
                match response.try_recv() {
                    Ok(Some(measured)) => {
                        self.pending = None;
                        self.record(second, measured);
                    }
                    Err(TryRecvError::Empty) => {}
                    _ => self.pending = None,
                }
            }
            if self.history.back().is_none_or(|v| v.second != second) && self.pending.is_none() {
                self.pending = call.latency(id);
            }
        }
        let audio = snap
            .quality
            .get(&id)
            .filter(|q| !interrupted(link) && q.recent())
            .copied();
        self.sample(Sample {
            second,
            latency: None,
            audio,
        });
        let muted = peers
            .iter()
            .any(|(key, user)| *key == id && flag(user, "isMuted"));
        self.draw(ui, p, link, muted);
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if self.pending.is_some() {
                120
            } else {
                500
            }));
    }
}

impl Panel {
    fn draw(&mut self, ui: &mut eg::Ui, p: Palette, link: &str, muted: bool) {
        let Some(&current) = self.history.back() else {
            return;
        };
        w::dim(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.;
                let width = if self.forwarded {
                    (ui.available_width() - 5.) / 2.
                } else {
                    (ui.available_width() - 10.) / 3.
                };
                for metric in Metric::ALL.into_iter().skip(usize::from(self.forwarded)) {
                    let value = current.value(metric);
                    let text = value.map_or_else(|| "—".to_string(), |v| metric.format(v));
                    let selected = self.metric == metric;
                    let (rect, response) =
                        ui.allocate_exact_size(eg::vec2(width, 54.), eg::Sense::click());
                    response.widget_info(|| {
                        eg::WidgetInfo::selected(
                            eg::WidgetType::SelectableLabel,
                            response.enabled(),
                            selected,
                            format!("{} {text}", metric.label()),
                        )
                    });
                    if selected || response.hovered() || response.has_focus() {
                        ui.painter().rect_filled(
                            rect,
                            8,
                            if selected { p.active } else { p.hover },
                        );
                    }
                    let scale = if width < 90. { 0.88 } else { 1. };
                    let label = if selected { p.accent } else { p.secondary };
                    let tint = if current.grade(metric) > 0 {
                        p.danger
                    } else {
                        p.text
                    };
                    ui.painter().text(
                        rect.center() - eg::vec2(0., 11.),
                        eg::Align2::CENTER_CENTER,
                        metric.label(),
                        eg::FontId::proportional(12. * scale),
                        label,
                    );
                    ui.painter().text(
                        rect.center() + eg::vec2(0., 9.),
                        eg::Align2::CENTER_CENTER,
                        text,
                        eg::FontId::proportional(17. * scale),
                        tint,
                    );
                    let mut help = metric.help().to_owned();
                    if let (Metric::Loss, Some(q)) = (metric, current.audio) {
                        help.push_str(&format!(
                            "\n{} missing of {} expected · {} reordered",
                            q.missing,
                            q.packets + q.missing,
                            q.reordered
                        ));
                    }
                    if w::hand(response).on_hover_text(help).clicked() {
                        self.metric = metric;
                    }
                }
            });
            ui.add_space(3.);
            self.timeline(ui, p, current.second);
            ui.add_space(3.);
            let (advice, tint) = current.advice(link, muted, p);
            ui.label(R::new(advice).size(13.).color(tint));
        });
    }

    fn timeline(&self, ui: &mut eg::Ui, p: Palette, now: u64) {
        let metric = self.metric;
        let (rect, response) =
            ui.allocate_exact_size(eg::vec2(ui.available_width(), 82.), eg::Sense::hover());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let graph =
            eg::Rect::from_min_max(rect.min + eg::vec2(2., 6.), rect.max - eg::vec2(2., 21.));
        let ink = ui.painter();
        let font = eg::FontId::proportional(11.);
        let ceiling = self
            .history
            .iter()
            .filter_map(|v| v.value(metric))
            .fold(metric.limits().0, f32::max);
        let dx = graph.width() / (SECONDS - 1) as f32;
        let x = |s: u64| graph.right() - now.saturating_sub(s) as f32 * dx;
        for y in [graph.top(), graph.center().y, graph.bottom()] {
            ink.hline(graph.x_range(), y, eg::Stroke::new(1_f32, p.line));
        }
        let mut last = None;
        let mut any = false;
        for point in &self.history {
            let Some(value) = point.value(metric) else {
                last = None;
                continue;
            };
            any = true;
            let tint = if metric.grade(value) > 0 {
                p.danger
            } else {
                p.accent
            };
            let pos = eg::pos2(
                x(point.second),
                graph.bottom() - value / ceiling * graph.height(),
            );
            if let Some((second, prev)) = last {
                if point.second == second + 1 {
                    ink.line_segment([prev, pos], eg::Stroke::new(2_f32, tint));
                }
            }
            ink.circle_filled(pos, if point.second == now { 3.5 } else { 1.6 }, tint);
            last = Some((point.second, pos));
        }
        if !any {
            ink.text(
                graph.center(),
                eg::Align2::CENTER_CENTER,
                if metric == Metric::Latency {
                    "Waiting for a round trip"
                } else {
                    "Waiting for incoming voice"
                },
                font.clone(),
                p.secondary,
            );
        }
        ink.text(
            rect.left_bottom(),
            eg::Align2::LEFT_BOTTOM,
            "60s ago",
            font.clone(),
            p.muted,
        );
        ink.text(
            rect.right_bottom(),
            eg::Align2::RIGHT_BOTTOM,
            "Now",
            font.clone(),
            p.muted,
        );
        let mut caption = format!("{} · 0 – {}", metric.label(), metric.format(ceiling));
        if let Some(pointer) = response.hover_pos() {
            let ago = ((graph.right() - pointer.x) / dx).round().clamp(0., 59.) as u64;
            let at = graph.right() - ago as f32 * dx;
            ink.vline(at, graph.y_range(), eg::Stroke::new(1_f32, p.secondary));
            let n = self
                .history
                .iter()
                .find(|s| now.saturating_sub(s.second) == ago)
                .and_then(|s| s.value(metric));
            caption = format!(
                "{ago}s ago · {}",
                n.map_or_else(|| "No sample".to_owned(), |v| metric.format(v))
            );
        }
        ink.text(
            rect.center_bottom(),
            eg::Align2::CENTER_BOTTOM,
            caption,
            font,
            p.secondary,
        );
    }
}

#[cfg(feature = "preview-examples")]
pub(crate) fn example(ui: &mut eg::Ui, p: Palette, issue: bool, link: &str) {
    let mut panel = Panel {
        metric: if issue { Metric::Loss } else { Metric::Latency },
        ..Default::default()
    };
    let mut id = 1;
    let person = serde_json::json!({"username":"Jules"});
    panel.header(ui, p, &mut id, &[(1, &person)]);
    for second in 0..SECONDS {
        if interrupted(link) && second >= SECONDS - 9 {
            panel.sample(Sample {
                second,
                ..Default::default()
            });
            continue;
        }
        let delay = [26., 28., 24., 29., 26., 34., 32., 31., 27., 22., 30., 42.]
            [(second / 3 % 12) as usize];
        let missing = match second {
            14..=18 => 1,
            31..=35 => 2,
            43.. if issue => {
                [1, 2, 4, 7, 5, 11, 8, 12, 10, 9, 8, 6, 4, 9, 9, 7, 6][second as usize - 43]
            }
            _ => 0,
        };
        panel.sample(Sample {
            second,
            latency: Some(delay),
            audio: Some(Quality {
                at: Instant::now(),
                packets: 250 - missing,
                missing,
                reordered: 1,
                jitter_ms: if issue { 18 } else { 5 },
            }),
        });
    }
    panel.draw(ui, p, link, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_has_no_loss_value_and_problems_have_distinct_advice() {
        let p = Palette::default();
        let mut point = Sample::default();
        assert_eq!(point.value(Metric::Loss), None);
        assert!(point
            .advice("connected", false, p)
            .0
            .contains("Waiting for voice"));
        assert!(point.advice("connected", true, p).0.contains("muted"));
        assert!(point
            .advice("connecting", false, p)
            .0
            .contains("Connecting"));
        point.latency = Some(320.);
        assert!(point.advice("connected", false, p).0.contains("delay"));
        let mut q = Quality {
            at: Instant::now(),
            packets: 99,
            missing: 1,
            reordered: 0,
            jitter_ms: 42,
        };
        point.audio = Some(q);
        assert!(point.advice("connected", false, p).0.contains("unevenly"));
        q.packets = 90;
        q.missing = 10;
        point.audio = Some(q);
        assert_eq!(point.value(Metric::Loss), Some(10.));
        assert_eq!(quality_label(&q, p).1, p.danger);
        assert!(point.advice("connected", false, p).0.contains("dropouts"));
        assert!(point.advice("failed", false, p).0.contains("interrupted"));
        assert!(point.advice("retrying", true, p).0.contains("Reconnecting"));
        assert!(point
            .advice("unavailable", false, p)
            .0
            .contains("rejoining"));
        assert_eq!(Metric::Latency.format(0.2), "<1 ms");
    }

    #[test]
    fn history_is_bounded_and_stale_latency_expires_until_a_new_check() {
        let mut panel = Panel::default();
        let start = Instant::now();
        panel.select(start, 1);
        let mut reading = Measurement {
            ms: 89.,
            replies: 3,
            route: 1,
        };
        for second in 0..90 {
            panel.record(second, reading);
            for _ in 0..3 {
                panel.sample(Sample {
                    second,
                    ..Default::default()
                });
            }
            assert_eq!(
                panel.history.back().unwrap().latency,
                (second < 15).then_some(89.)
            );
        }
        assert_eq!(panel.history.len(), 60);
        assert_eq!(panel.history[0].second, 30);
        reading.route += 1;
        panel.record(90, reading);
        panel.sample(Sample {
            second: 90,
            ..Default::default()
        });
        assert_eq!(panel.history.back().unwrap().latency, Some(89.));
        panel.select(start, 2);
        assert!(panel.history.is_empty() && panel.latest.is_none());
        panel.sample(Sample::default());
        panel.select(start + Duration::from_secs(1), 2);
        assert!(panel.history.is_empty());
    }

    #[test]
    fn health_metrics_switch_with_clicks_in_a_narrow_window() {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let p = Palette::default();
        let mut panel = Panel::default();
        panel.sample(Sample {
            second: 1,
            latency: Some(51.),
            ..Default::default()
        });
        let paint = |panel: &mut Panel, events| {
            ctx.run_ui(
                eg::RawInput {
                    screen_rect: Some(eg::Rect::from_min_size(
                        eg::Pos2::ZERO,
                        eg::vec2(310., 390.),
                    )),
                    events,
                    ..Default::default()
                },
                |root| {
                    eg::CentralPanel::default().show_inside(root, |ui| {
                        panel.draw(ui, p, "connected", false);
                    });
                },
            )
        };
        let _ = paint(&mut panel, vec![]);
        for metric in [Metric::Jitter, Metric::Loss, Metric::Latency] {
            let output = paint(&mut panel, vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    eg::Shape::Text(t) if t.galley.text() == metric.label() => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap();
            for pressed in [true, false] {
                let _ = paint(
                    &mut panel,
                    vec![
                        eg::Event::PointerMoved(pos),
                        eg::Event::PointerButton {
                            pos,
                            pressed,
                            button: eg::PointerButton::Primary,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            assert_eq!(panel.metric, metric);
        }
    }
}
