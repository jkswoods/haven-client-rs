//! Built-in colour emoji share one texture. A server's custom emoji are
//! resolved against its own authenticated media cache only.
use crate::widgets::EditMenu as _;
use crate::{
    eg, icons as i,
    media::{Load, Media},
    theme::{bold, Palette},
    widgets as w, C,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

const SHEET: f32 = 2108.;
const TILE: f32 = SHEET / 2.;
const TONES: [&str; 6] = ["", "1F3FB", "1F3FC", "1F3FD", "1F3FE", "1F3FF"];
const CATEGORIES: [(&str, char); 12] = [
    ("Recent", i::CLOCK),
    ("Server", i::SPARKLES),
    ("Smileys & Emotion", i::SMILE),
    ("People & Body", i::USER_ROUND),
    ("Animals & Nature", i::CAT),
    ("Food & Drink", i::PIZZA),
    ("Travel & Places", i::PLANE),
    ("Activities", i::GAMEPAD_2),
    ("Objects", i::LIGHTBULB),
    ("Symbols", i::HEART),
    ("Flags", i::FLAG),
    ("Skin tone", i::CIRCLE),
];
const COMMON: [&str; 16] = [
    "😂", "❤️", "👍", "🔥", "🎉", "😅", "😭", "👀", "👋", "😊", "😎", "🙌", "💯", "🚀", "🙏", "🤔",
];
#[derive(Debug)]
struct Item {
    value: &'static str,
    tile: usize,
    uv: eg::Rect,
    category: &'static str,
    aliases: &'static str,
    label: &'static str,
}
impl Item {
    fn name(&self) -> &'static str {
        self.aliases.split_ascii_whitespace().next().unwrap_or("")
    }
}
struct Atlas {
    items: Vec<Item>,
    by_value: HashMap<String, usize>,
    by_name: HashMap<&'static str, usize>,
    variants: HashMap<&'static str, [usize; 6]>,
}
fn atlas() -> &'static Atlas {
    static DATA: OnceLock<Atlas> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut items = vec![];
        let mut by_name = HashMap::new();
        let mut by_value = HashMap::new();
        let mut variants = HashMap::new();
        for line in include_str!("../assets/emoji.tsv").lines() {
            let mut it = line.split('\t');
            let mut take = || it.next().unwrap();
            let value = take();
            let x = take().parse::<f32>().unwrap() * 34. + 1.;
            let y = take().parse::<f32>().unwrap() * 34. + 1.;
            let tile = (x / TILE) as usize + 2 * (y / TILE) as usize;
            let uv = eg::Rect::from_min_size(
                eg::pos2((x % TILE) / TILE, (y % TILE) / TILE),
                eg::Vec2::splat(32. / TILE),
            );
            let item = Item {
                value,
                tile,
                uv,
                category: take(),
                aliases: take(),
                label: take(),
            };
            let index = items.len();
            by_value.insert(value.to_owned(), index);
            if value.contains('\u{fe0f}') {
                by_value
                    .entry(value.replace('\u{fe0f}', ""))
                    .or_insert(index);
            }
            if item.category == "Variant" {
                if let Some((name, suffix)) = item.aliases.split_once(' ') {
                    if let Some(k) = TONES.iter().position(|&v| v == suffix) {
                        variants.entry(name).or_insert([0; 6])[k] = index;
                    }
                }
            } else {
                for name in item.aliases.split_ascii_whitespace() {
                    by_name.insert(name, index);
                }
            }
            items.push(item);
        }
        Atlas {
            items,
            by_value,
            by_name,
            variants,
        }
    })
}
fn toned(item: &'static Item, tone: usize) -> &'static Item {
    let a = atlas();
    a.variants
        .get(item.name())
        .and_then(|v| v.get(tone))
        .filter(|&&n| n > 0)
        .map_or(item, |&n| &a.items[n])
}
fn item(s: &str) -> Option<&'static Item> {
    let a = atlas();
    let index = if let Some(name) = s.strip_prefix(':').and_then(|s| s.strip_suffix(':')) {
        a.by_name
            .get(name)
            .or_else(|| a.by_name.get(name.replace('_', "-").as_str()))
    } else {
        a.by_value.get(s)
    }?;
    a.items.get(*index)
}
fn custom<'a>(media: &'a Media, code: &str) -> Option<&'a str> {
    let name = code.strip_prefix(':')?.strip_suffix(':')?;
    media
        .emojis
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, u)| u.as_str())
}
fn bridged(s: &str) -> Option<String> {
    let (start, ext) = if s.starts_with("<a:") {
        ("<a:", "gif")
    } else {
        ("<:", "png")
    };
    let (_, id) = s.strip_prefix(start)?.strip_suffix('>')?.split_once(':')?;
    ((15..=25).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("/api/ferry/emote/{id}.{ext}"))
}
pub fn known(media: &Media, s: &str) -> bool {
    item(s).is_some() || custom(media, s).is_some() || bridged(s).is_some()
}
fn description(s: &str) -> String {
    if let Some(v) = item(s) {
        format!(":{}:   {}", v.name(), v.label)
    } else {
        s.to_owned()
    }
}
fn tex_id(tile: usize) -> eg::Id {
    eg::Id::new(("emoji-atlas-16", tile))
}
// Convert straight from the decoded sheet into each texture's final pixels.
// A 2,108 pixel atlas exceeds the default 2,048 texture limit.
fn atlas_tile(sheet: &image::RgbaImage, tile: usize) -> eg::ColorImage {
    let side = TILE as usize;
    let x = (tile % 2) * side;
    let y = (tile / 2) * side;
    let mut pixels = Vec::with_capacity(side * side);
    for row in sheet.rows().skip(y).take(side) {
        pixels.extend(row.skip(x).take(side).map(|pixel| {
            let [r, g, b, a] = pixel.0;
            C::from_rgba_unmultiplied(r, g, b, a)
        }));
    }
    eg::ColorImage::new([side; 2], pixels)
}
pub fn preload(ctx: &eg::Context) -> std::thread::JoinHandle<()> {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        atlas();
        let img = image::load_from_memory(include_bytes!("../assets/twemoji.png"))
            .unwrap()
            .into_rgba8();
        for tile in 0..4 {
            let tex = ctx.load_texture(
                "Colour emoji",
                atlas_tile(&img, tile),
                eg::TextureOptions::LINEAR,
            );
            // egui clones temporary data on lookup. Sharing the handle avoids
            // locking the texture manager twice for each emoji in each frame.
            ctx.data_mut(|d| d.insert_temp(tex_id(tile), Arc::new(tex)));
        }
        ctx.request_repaint();
    })
}
pub fn paint(ui: &eg::Ui, media: &Media, code: &str, rect: eg::Rect) {
    paint_rotated(ui, media, code, rect, 0.);
}
pub fn paint_rotated(ui: &eg::Ui, media: &Media, code: &str, rect: eg::Rect, angle: f32) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    let bridge = bridged(code);
    if let Some(url) = custom(media, code).or(bridge.as_deref()) {
        match media.image(ui.ctx(), url, None, 96, true) {
            Load::Ready(tex) => {
                w::picture(p, rect, &tex, 2);
                return;
            }
            Load::Waiting => {
                p.circle_filled(
                    rect.center(),
                    rect.height() * 0.39,
                    ui.visuals().faint_bg_color,
                );
                return;
            }
            Load::Failed(_) => {}
        }
    }
    if let Some(v) = item(code) {
        if let Some(tex) = ui
            .ctx()
            .data(|d| d.get_temp::<Arc<eg::TextureHandle>>(tex_id(v.tile)))
        {
            if angle == 0. {
                p.image(tex.id(), rect, v.uv, C::WHITE);
            } else {
                let mut mesh = eg::Mesh::with_texture(tex.id());
                mesh.add_rect_with_uv(rect, v.uv, C::WHITE);
                mesh.rotate(eg::emath::Rot2::from_angle(angle), rect.center());
                p.add(mesh);
            }
            return;
        }
        p.circle_filled(rect.center(), rect.width() * 0.4, C::from_rgb(255, 207, 85));
    } else {
        w::icon(
            p,
            rect.center(),
            i::SMILE,
            rect.height(),
            ui.visuals().weak_text_color(),
        );
    }
}
pub enum Target {
    Message,
    Reaction(Value),
}
#[derive(Default)]
pub struct Picker {
    target: Option<Target>,
    category: usize,
    search: String,
    tone: usize,
    recent: Vec<String>,
    focus: bool,
    scroll: bool,
}
impl Picker {
    pub fn open(&mut self, t: Target) {
        self.target = Some(t);
        self.search.clear();
        self.focus = true;
        self.scroll = true;
    }
    pub fn close(&mut self) {
        self.target = None
    }
    pub fn visible(&self) -> bool {
        self.target.is_some()
    }
    pub fn remember(&mut self, code: &str) {
        self.recent.retain(|v| v != code);
        self.recent.insert(0, code.to_owned());
        self.recent.truncate(32)
    }
    fn results(&self, media: &Media) -> Vec<String> {
        let needle = self.search.trim().trim_matches(':').to_ascii_lowercase();
        let searching = !needle.is_empty();
        let mut results = Vec::new();
        if self.category == 0 && !searching {
            results.clone_from(&self.recent);
            for key in COMMON {
                let code = toned(item(key).unwrap(), self.tone).value;
                if !results.iter().any(|v| v == code) {
                    results.push(code.to_owned());
                }
            }
            return results;
        }
        if searching || self.category == 1 {
            results.extend(
                media
                    .emojis
                    .iter()
                    .filter(|(name, _)| name.to_ascii_lowercase().contains(&needle))
                    .map(|(name, _)| format!(":{name}:")),
            );
        }
        for v in &atlas().items {
            if matches!(v.category, "Variant" | "Component") {
                continue;
            }
            if if searching {
                v.aliases.contains(&needle) || v.label.contains(&needle) || v.value == needle
            } else {
                v.category == CATEGORIES[self.category].0
            } {
                results.push(toned(v, self.tone).value.to_string());
            }
        }
        results
    }
    pub fn show(
        &mut self,
        ctx: &eg::Context,
        p: Palette,
        media: &Media,
    ) -> Option<(Target, String)> {
        let title = match self.target.as_ref()? {
            Target::Message => "Emoji",
            Target::Reaction(_) => "Add reaction",
        };
        let mut chosen = None;
        let mut close = false;
        let modal = eg::Modal::new(eg::Id::new("emoji-picker"))
            .frame(w::panel(p))
            .show(ctx, |ui| {
                let width = (ctx.content_rect().width() - 62.).clamp(306., 420.);
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.heading(bold(title, 19.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center), |ui| {
                        close = w::tool(ui, p, i::X, "Close", false).clicked();
                        let (rect, r) =
                            ui.allocate_exact_size(eg::Vec2::splat(30.), eg::Sense::click());
                        if w::hand(r).on_hover_text("Change skin tone").clicked() {
                            self.tone = (self.tone + 1) % 6;
                        }
                        paint(
                            ui,
                            media,
                            toned(item("👋").unwrap(), self.tone).value,
                            rect.shrink(3.),
                        );
                    });
                });
                let input = ui.edit(
                    eg::TextEdit::singleline(&mut self.search)
                        .hint_text("Search emoji by name")
                        .margin(9)
                        .desired_width(width - 18.),
                );
                if self.focus {
                    input.request_focus();
                    self.focus = false;
                }
                if input.changed() {
                    self.scroll = true
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    for (index, &(label, g)) in CATEGORIES.iter().take(11).enumerate() {
                        let on = self.category == index && self.search.is_empty();
                        if w::tool_at(
                            ui,
                            p,
                            g,
                            label,
                            on,
                            ((width - 20.) / 11.).floor(),
                            18.,
                            if on { p.accent } else { p.secondary },
                        )
                        .clicked()
                        {
                            self.category = index;
                            self.search.clear();
                            self.scroll = true;
                        }
                    }
                });
                let all = self.results(media);
                let cols = (width / 42.).floor() as usize;
                let height = (ctx.content_rect().height() - 280.).clamp(112., 276.);
                let mut caption = if self.search.is_empty() {
                    CATEGORIES[self.category].0.to_string()
                } else {
                    format!("{} results", all.len())
                };
                let mut scroll = eg::ScrollArea::vertical()
                    .id_salt("emoji-grid")
                    .min_scrolled_height(height)
                    .max_height(height)
                    .auto_shrink([false, false]);
                if std::mem::take(&mut self.scroll) {
                    scroll = scroll.vertical_scroll_offset(0.)
                }
                if all.is_empty() {
                    ui.allocate_ui(eg::vec2(width, height), |ui| {
                        ui.add_space(22.);
                        ui.vertical_centered(|ui| {
                            ui.colored_label(
                                p.muted,
                                if self.search.is_empty() {
                                    "No custom emoji on this server."
                                } else {
                                    "No emoji found."
                                },
                            )
                        });
                    });
                } else {
                    ui.spacing_mut().item_spacing.y = 2.;
                    scroll.show_rows(ui, 38., all.len().div_ceil(cols), |ui, rows| {
                        for row in rows {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.;
                                for code in all.iter().skip(row * cols).take(cols) {
                                    let (rect, r) = ui.allocate_exact_size(
                                        eg::Vec2::splat(38.),
                                        eg::Sense::click(),
                                    );
                                    if r.hovered() || r.has_focus() {
                                        caption = description(code);
                                        ui.painter().rect_filled(rect, 7, p.hover);
                                    }
                                    paint(ui, media, code, rect.shrink(5.));
                                    if w::hand(r).clicked() {
                                        chosen = Some(code.clone())
                                    }
                                }
                            });
                        }
                    });
                    if input.lost_focus() && ui.input(|s| s.key_pressed(eg::Key::Enter)) {
                        chosen = all.first().cloned();
                    }
                }
                ui.add_space(5.);
                ui.separator();
                ui.add(eg::Label::new(bold(caption, 13.).color(p.secondary)).truncate());
            });
        if let Some(code) = chosen {
            self.remember(&code);
            return self.target.take().map(|target| (target, code));
        }
        if close || modal.should_close() {
            self.close()
        }
        None
    }
}
pub fn completions(media: &Media, prefix: &str, tone: &Picker) -> Vec<(String, String)> {
    let query = prefix.to_ascii_lowercase();
    let mut result = media
        .emojis
        .iter()
        .filter(|(n, _)| n.to_ascii_lowercase().starts_with(&query))
        .map(|(n, _)| (format!(":{n}:"), format!(":{n}:")))
        .take(7)
        .collect::<Vec<_>>();
    for v in &atlas().items {
        if matches!(v.category, "Variant" | "Component") {
            continue;
        }
        if let Some(name) = v.aliases.split(' ').find(|n| n.starts_with(&query)) {
            result.push((toned(v, tone.tone).value.to_string(), format!(":{name}:")));
            if result.len() >= 7 {
                break;
            }
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atlas_has_color_flags_families_and_tones() {
        for v in COMMON {
            assert!(item(v).is_some(), "{v}")
        }
        assert_eq!(item("❤️").unwrap().value, item("❤").unwrap().value);
        assert_eq!(item(":flag_us:").unwrap().value, "🇺🇸");
        assert_eq!(item(":thumbsup:").unwrap().value, "👍");
        assert_eq!(toned(item("👋").unwrap(), 3).value, "👋🏽");
        assert!(item("👨‍👩‍👧‍👦").is_some());
        assert!(atlas()
            .items
            .iter()
            .all(|v| v.tile < 4 && v.uv.min.x >= 0. && v.uv.max.x <= 1. && v.uv.max.y <= 1.));
        let img = image::load_from_memory(include_bytes!("../assets/twemoji.png"))
            .unwrap()
            .into_rgba8();
        assert_eq!(img.dimensions(), (SHEET as u32, SHEET as u32));
        let side = TILE as u32;
        for tile in 0..4 {
            let x = (tile % 2) * side;
            let y = (tile / 2) * side;
            let page = image::imageops::crop_imm(&img, x, y, side, side).to_image();
            let expected = eg::ColorImage::from_rgba_unmultiplied([side as usize; 2], &page);
            assert!(atlas_tile(&img, tile as usize).pixels == expected.pixels);
        }
    }
    #[test]
    fn custom_search_stays_in_its_session() {
        let mut a = Media::default();
        let b = Media::default();
        a.emojis
            .push(("party_blob".to_owned(), "/uploads/blob.png".to_owned()));
        let picker = Picker::default();
        assert!(known(&a, ":party_blob:") && !known(&b, ":party_blob:"));
        assert_eq!(completions(&a, "party_", &picker)[0].0, ":party_blob:");
        assert_eq!(
            bridged("<a:test:1234567891234567>").as_deref(),
            Some("/api/ferry/emote/1234567891234567.gif")
        );
    }
}
