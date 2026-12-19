//! The soundboard fetches the same authenticated library as Haven. A private
//! preview never enters the capture queue. Sharing is a separate user action.
use crate::{
    eg, protocol, s,
    theme::{bold, Palette},
    voice::{
        audio::{self, Controls, RATE},
        Voice,
    },
    App,
};
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    io::Cursor,
    sync::{
        atomic::Ordering::Relaxed,
        mpsc::{self, Receiver},
        Arc,
    },
    time::{Duration, Instant},
};
use symphonia::{
    core::{audio::SampleBuffer, errors::Error, io::MediaSourceStream, probe::Hint},
    default,
};
#[derive(Clone)]
pub struct Clip {
    pub name: String,
    pub path: String,
    pub level: f32,
}
pub fn library(host: &str, token: &str) -> Result<Vec<Clip>, String> {
    let v = protocol::get_json(host, "/api/sounds", Some(token))?;
    Ok(v["sounds"]
        .as_array()
        .ok_or("Bad server sound list.")?
        .iter()
        .take(2000)
        .filter_map(|entry| {
            let path = s(entry, "url");
            if !valid(path) {
                return None;
            }
            Some(Clip {
                name: s(entry, "name").chars().take(80).collect(),
                path: path.into(),
                level: entry["volume"].as_f64().unwrap_or(100.).clamp(0., 100.) as f32 * 0.01,
            })
        })
        .collect())
}
fn valid(path: &str) -> bool {
    (path.starts_with("/sounds/") || path.starts_with("/uploads/"))
        && path.len() < 512
        && !path.contains("..")
        && !path.contains(['\\', '?', '#', '%'])
        && path.matches('/').count() == 2
}
pub fn audio_file(host: &str, token: &str, path: &str) -> Result<Vec<f32>, String> {
    if !valid(path) {
        return Err("Unsafe sound path.".into());
    }
    let mut res = protocol::http()
        .get(format!("{host}{path}"))
        .header("Authorization", format!("Bearer {token}"))
        .call()
        .map_err(|_| "Could not reach the sound library.")?;
    if !res.status().is_success() {
        return Err("Sound unavailable on this server.".into());
    }
    let raw = res
        .body_mut()
        .with_config()
        .limit(10 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| "Sound exceeds 10 MiB or is unavailable.")?;
    decode(raw, path)
        .map_err(|_| "Unable to decode this sound. Try an MP3 or WAV clip.".to_string())
}
fn decode(raw: Vec<u8>, path: &str) -> Result<Vec<f32>, ()> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(raw)), Default::default());
    let mut hint = Hint::new();
    if let Some((_, ext)) = path.rsplit_once('.') {
        hint.with_extension(ext);
    }
    let mut reader = default::get_probe()
        .format(&hint, stream, &Default::default(), &Default::default())
        .map_err(|_| ())?
        .format;
    let track = reader.default_track().ok_or(())?;
    let id = track.id;
    let mut codec = default::get_codecs()
        .make(&track.codec_params, &Default::default())
        .map_err(|_| ())?;
    let mut mono = vec![];
    let mut rate = 0;
    for _ in 0..10000 {
        let Ok(packet) = reader.next_packet() else {
            break;
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded = match codec.decode(&packet) {
            Ok(x) => x,
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *decoded.spec();
        let count = spec.channels.count();
        if count == 0
            || count > 8
            || !(8_000..=192_000).contains(&spec.rate)
            || decoded.capacity() > 384_000
        {
            return Err(());
        }
        rate = spec.rate;
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);
        for frame in buf.samples().chunks_exact(count) {
            let x = frame.iter().sum::<f32>() / count as f32;
            mono.push(if x.is_finite() { x.clamp(-1., 1.) } else { 0. });
        }
        if mono.len() > rate as usize * 30 {
            return Err(());
        }
    }
    if mono.is_empty() || rate == 0 {
        return Err(());
    }
    let len = mono.len() * RATE as usize / rate as usize;
    if len > RATE as usize * 30 {
        return Err(());
    }
    Ok((0..len)
        .map(|n| {
            let pos = n as f64 * rate as f64 / RATE as f64;
            let i = pos as usize;
            let first = mono[i];
            let last = mono.get(i + 1).copied().unwrap_or(first);
            first + (last - first) * pos.fract() as f32
        })
        .collect())
}
#[derive(Default)]
pub struct Board {
    pub open: bool,
    list: Vec<Clip>,
    query: String,
    page: usize,
    selected: Option<usize>,
    loading: Option<Receiver<Result<Vec<Clip>, String>>>,
    pending: Option<Receiver<Result<Vec<f32>, String>>>,
    level: Option<u32>,
    hint: String,
    decoded: Option<Vec<f32>>,
    preview: Option<(cpal::Stream, Instant)>,
}
impl Board {
    pub fn load(&mut self, host: &str, token: &str) {
        let (tx, rx) = mpsc::channel();
        self.loading = Some(rx);
        self.hint = "Loading library…".into();
        self.pending = None;
        self.decoded = None;
        self.selected = None;
        let host = host.to_owned();
        let token = token.to_owned();
        std::thread::spawn(move || {
            let _ = tx.send(library(&host, &token));
        });
    }
    fn select(&mut self, idx: usize, host: &str, token: &str) {
        self.selected = Some(idx);
        self.hint = "Loading sound…".into();
        self.decoded = None;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let host = host.to_owned();
        let token = token.to_owned();
        let path = self.list[idx].path.clone();
        std::thread::spawn(move || {
            let _ = tx.send(audio_file(&host, &token, &path));
        });
    }
    fn pcm(&self) -> Vec<f32> {
        let gain = self.level.unwrap_or(70) as f32
            * 0.01
            * self.selected.map_or(1., |i| self.list[i].level);
        self.decoded.iter().flatten().map(|v| v * gain).collect()
    }
    fn listen(&mut self, call: Option<&Voice>, output: &str) {
        let data = self.pcm();
        if data.is_empty() {
            return;
        }
        self.preview = None;
        if let Some(c) = call.filter(|v| v.snapshot().joined && !v.audio.deaf.load(Relaxed)) {
            c.audio.mixer.lock().unwrap().preview = data.into();
        } else {
            let controls = Arc::new(Controls::default());
            controls.volume.store(100, Relaxed);
            let end =
                Instant::now() + Duration::from_secs_f32(data.len() as f32 / RATE as f32 + 0.25);
            controls.mixer.lock().unwrap().preview = data.into();
            match audio::output(controls, output) {
                Ok(out) => self.preview = Some((out, end)),
                Err(e) => {
                    self.hint = e;
                    return;
                }
            }
        }
        self.hint = "Private preview · only you can hear it".into();
    }
    fn wheel(&self, ui: &mut eg::Ui, items: &[usize], p: Palette) -> Option<usize> {
        let width = (ui.ctx().screen_rect().height() - 355.).clamp(210., 385.);
        let (rect, response) = ui.allocate_exact_size(eg::vec2(width, width), eg::Sense::click());
        let c = rect.center();
        let r = width * 0.49;
        let pointer = response.hover_pos().map(|point| point - c);
        let n = items.len().max(3);
        let step = TAU / n as f32;
        let hovered = pointer
            .filter(|v| v.length() > r * 0.32 && v.length() <= r)
            .map(|v| ((v.angle() + FRAC_PI_2 + step / 2.).rem_euclid(TAU) / step).floor() as usize);
        if hovered.is_some_and(|k| k < items.len()) {
            ui.ctx().set_cursor_icon(eg::CursorIcon::PointingHand);
        }
        let draw = ui.painter();
        for i in 0..n {
            let angle = i as f32 * step - FRAC_PI_2;
            let on = items.get(i).is_some_and(|idx| Some(*idx) == self.selected);
            let lit = hovered == Some(i) && i < items.len();
            let color = if on {
                p.accent
            } else if lit {
                p.active
            } else if i < items.len() {
                p.input
            } else {
                p.nav
            };
            let mut mesh = eg::Mesh::default();
            for k in 0..=30u32 {
                let a = angle + (k as f32 / 30. - 0.5) * (step - 0.033);
                let u = eg::Vec2::angled(a);
                mesh.colored_vertex(c + u * r * 0.32, color);
                mesh.colored_vertex(c + u * r, color);
                if k > 0 {
                    let q = 2 * k;
                    mesh.add_triangle(q - 2, q - 1, q);
                    mesh.add_triangle(q - 1, q + 1, q);
                }
            }
            draw.add(eg::Shape::mesh(mesh));
            if let Some(&id) = items.get(i) {
                let pos = c + eg::Vec2::angled(angle) * r * 0.67;
                let fg = if on { p.on_accent } else { p.text };
                let name = &self.list[id].name;
                let limit = if n <= 5 { 14 } else { 10 };
                let label = wheel_label(name, limit);
                draw.text(
                    pos - eg::vec2(0., 18.),
                    eg::Align2::CENTER_CENTER,
                    (i + 1).to_string(),
                    eg::FontId::proportional(10.),
                    if on { fg } else { p.accent },
                );
                draw.text(
                    pos + eg::vec2(0., 6.),
                    eg::Align2::CENTER_CENTER,
                    label,
                    eg::FontId::proportional((width / 28.).clamp(10., 14.)),
                    fg,
                );
            }
        }
        draw.circle_filled(c, r * 0.285, p.rail);
        for (idx, h) in [9., 17., 29., 15., 35., 22., 12.].iter().enumerate() {
            let x = c.x + (idx as f32 - 3.) * 6.;
            draw.line_segment(
                [eg::pos2(x, c.y - *h / 2.), eg::pos2(x, c.y + *h / 2.)],
                eg::Stroke::new(3.0f32, p.accent),
            );
        }
        if let Some(&idx) = hovered.and_then(|i| items.get(i)) {
            let clicked = response.clicked();
            response
                .on_hover_text(&self.list[idx].name)
                .on_hover_cursor(eg::CursorIcon::PointingHand);
            if clicked {
                return Some(idx);
            }
        }
        None
    }
}
impl App {
    pub fn show_board(&mut self, ctx: &eg::Context, p: Palette) {
        let b = &mut self.board;
        if b.preview
            .as_ref()
            .is_some_and(|(_, at)| Instant::now() > *at)
        {
            b.preview = None
        }
        if !self.addons.wheel() {
            b.open = false;
            return;
        }
        if !self.addons.open
            && !ctx.wants_keyboard_input()
            && ctx.input(|i| {
                i.modifiers.alt
                    && i.modifiers.shift
                    && !i.modifiers.command
                    && !i.modifiers.ctrl
                    && i.key_pressed(eg::Key::S)
            })
        {
            b.open = !b.open;
        }
        if !b.open {
            b.pending = None;
            return;
        }
        if b.list.is_empty() && b.loading.is_none() && b.hint.is_empty() {
            b.load(&self.host, &self.token)
        }
        if let Some(result) = b.loading.as_ref().and_then(|rx| rx.try_recv().ok()) {
            b.loading = None;
            match result {
                Ok(list) => {
                    b.list = list;
                    b.hint = if b.list.is_empty() {
                        "No sounds on this server.".into()
                    } else {
                        "Choose a sound to load it.".into()
                    }
                }
                Err(e) => b.hint = e,
            }
        }
        if let Some(result) = b.pending.as_ref().and_then(|rx| rx.try_recv().ok()) {
            b.pending = None;
            match result {
                Ok(pcm) => {
                    b.hint = format!("Ready  ·  {:.1} s", pcm.len() as f32 / RATE as f32);
                    b.decoded = Some(pcm)
                }
                Err(e) => b.hint = e,
            }
        }
        let call = self.call.as_ref();
        let enabled = call.is_some_and(|call| {
            call.snapshot().joined
                && self.channels.iter().any(|c| {
                    s(c, "code") == call.code
                        && c["soundboard_enabled"] != 0
                        && c["soundboard_enabled"] != false
                })
        });
        let response = eg::Modal::new("wheel".into())
            .frame(
                eg::Frame::new()
                    .fill(p.bg)
                    .inner_margin(18)
                    .corner_radius(18)
                    .stroke(eg::Stroke::new(1.0f32, p.line)),
            )
            .show(ctx, |ui| {
                ui.set_width(440.);
                ui.horizontal(|ui| {
                    ui.label(bold("Soundboard", 21.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            b.open = false;
                        }
                        if ui.button("Refresh").clicked() {
                            b.load(&self.host, &self.token)
                        }
                        ui.colored_label(p.muted, "Alt + Shift + S");
                    });
                });
                let edit = ui.add(
                    eg::TextEdit::singleline(&mut b.query)
                        .desired_width(f32::INFINITY)
                        .hint_text("Find a sound")
                        .margin(8),
                );
                if edit.changed() {
                    b.page = 0;
                    b.selected = None;
                    b.pending = None;
                    b.decoded = None;
                }
                let query = b.query.to_lowercase();
                let all = b
                    .list
                    .iter()
                    .enumerate()
                    .filter_map(|(i, x)| x.name.to_lowercase().contains(&query).then_some(i))
                    .collect::<Vec<_>>();
                let pages = all.len().div_ceil(8).max(1);
                b.page = b.page.min(pages - 1);
                let items = &all[b.page * 8..all.len().min(b.page * 8 + 8)];
                ui.vertical_centered(|ui| {
                    if !items.is_empty() {
                        let clicked = b.wheel(ui, items, p);
                        let keys = [
                            eg::Key::Num1,
                            eg::Key::Num2,
                            eg::Key::Num3,
                            eg::Key::Num4,
                            eg::Key::Num5,
                            eg::Key::Num6,
                            eg::Key::Num7,
                            eg::Key::Num8,
                        ];
                        let hotkey = if edit.has_focus() {
                            None
                        } else {
                            keys.iter()
                                .position(|k| ui.input(|i| i.key_pressed(*k)))
                                .and_then(|i| items.get(i))
                                .copied()
                        };
                        if let Some(i) = clicked.or(hotkey) {
                            b.select(i, &self.host, &self.token)
                        }
                    } else if !b.list.is_empty() {
                        ui.label("No sounds match your search.");
                    }
                    if let Some(id) = b.selected {
                        ui.label(bold(&b.list[id].name, 15.).color(p.text));
                    }
                    ui.colored_label(p.muted, &b.hint);
                });
                ui.horizontal(|ui| {
                    if pages > 1 {
                        if ui.button("‹").clicked() {
                            b.page = (b.page + pages - 1) % pages;
                        }
                        ui.label(format!("{} / {pages}", b.page + 1));
                        if ui.button("›").clicked() {
                            b.page = (b.page + 1) % pages;
                        }
                    }
                    ui.add(
                        eg::Slider::new(b.level.get_or_insert(70), 0..=100)
                            .text("Level")
                            .suffix("%"),
                    );
                });
                ui.horizontal(|ui| {
                    let ready = b.decoded.is_some();
                    if ui
                        .add_enabled(ready, eg::Button::new("Private preview"))
                        .clicked()
                    {
                        b.listen(call, &self.devices.devices.output)
                    }
                    if ui.button("Stop").clicked() {
                        b.preview = None;
                        if let Some(c) = call {
                            c.stop_sound()
                        }
                        b.hint = "Playback stopped.".into();
                    }
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                ready && enabled && call.is_some_and(|v| !v.audio.silent()),
                                eg::Button::new(bold("Play to voice", 14.).color(p.on_accent))
                                    .fill(p.accent),
                            )
                            .clicked()
                        {
                            if let Some(c) = call {
                                if c.play(b.pcm()) {
                                    b.preview = None;
                                    b.hint = format!("Playing in {}", c.name);
                                }
                            }
                        }
                    });
                });
                let info = match call {
                    None => "Join voice to share a sound.",
                    Some(_) if !enabled => "Soundboard disabled for this channel.",
                    Some(c) if c.audio.silent() => "Unmute to share a sound.",
                    Some(_) => "Only Play to voice sends audio to the room.",
                };
                ui.small(info);
            });
        if response.should_close() {
            b.open = false
        }
    }
}
fn wheel_label(name: &str, limit: usize) -> String {
    if name.chars().count() <= limit {
        return name.to_string();
    }
    let words: Vec<_> = name.split_whitespace().collect();
    if words.len() > 1 {
        let i = (1..words.len())
            .min_by_key(|i| {
                let a = words[..*i].join(" ").chars().count();
                let b = words[*i..].join(" ").chars().count();
                a.abs_diff(b)
            })
            .unwrap_or(1);
        return format!(
            "{}\n{}",
            crate::chat::preview(&words[..i].join(" "), limit),
            crate::chat::preview(&words[i..].join(" "), limit)
        );
    }
    crate::chat::preview(name, limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_site_only() {
        assert!(valid("/sounds/ding.mp3"));
        assert!(valid("/uploads/demo.wav"));
        for path in [
            "//other.test/a",
            "/sounds/../api",
            "/uploads/%2e%2e/",
            "/api/test",
            "/sounds/ding?token=x",
        ] {
            assert!(!valid(path))
        }
    }
    #[test]
    fn bad_audio_is_rejected() {
        assert!(decode(vec![5u8; 2048], "invalid.mp3").is_err())
    }
}
