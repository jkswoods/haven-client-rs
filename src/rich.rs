//! Native text selection and editing retain the original Unicode, including
//! ZWJ sequences. Paint the matching colour image over its transparent run.
use crate::{
    eg, emoji,
    media::{self, Media},
    theme::Palette,
    widgets as w, C,
};
use eg::text::{LayoutJob, TextFormat};
use regex::Regex;
use std::sync::{Arc, OnceLock};
use unicode_segmentation::UnicodeSegmentation;

mod markup;
pub(crate) use markup::Markup;

#[derive(Debug, PartialEq, Clone, Copy)]
enum Span<T> {
    Plain(T),
    Emoji(T),
    Link(T, bool),
    Mention(T),
    Code(T),
    Strong(T),
    Italic(T),
    Strike(T),
    Spoiler(T),
    Timestamp(T),
}
fn trim_link(t: &str) -> &str {
    let mut v = t;
    loop {
        let rest = v.trim_end_matches(['.', ',', '!', '?', ':', ';', '\'', '"', '…', '”', '’']);
        let next = match rest.chars().next_back() {
            Some(c @ (')' | ']' | '}')) => {
                let opening = if c == ')' {
                    '('
                } else if c == ']' {
                    '['
                } else {
                    '{'
                };
                if rest.matches(c).count() > rest.matches(opening).count() {
                    &rest[..rest.len() - 1]
                } else {
                    rest
                }
            }
            _ => rest,
        };
        if next == v {
            return v;
        }
        v = next;
    }
}
fn plain<'a>(media: Option<&Media>, s: &'a str, out: &mut Vec<Span<&'a str>>) {
    if s.is_empty() {
        return;
    }
    let Some(media) = media.filter(|_| !s.is_ascii()) else {
        out.push(Span::Plain(s));
        return;
    };
    let mut at = 0;
    for (n, g) in s.grapheme_indices(true) {
        if !g.is_ascii() && emoji::known(media, g) {
            if n > at {
                out.push(Span::Plain(&s[at..n]));
            }
            out.push(Span::Emoji(g));
            at = n + g.len();
        }
    }
    if at < s.len() {
        out.push(Span::Plain(&s[at..]));
    }
}
fn parse<'a>(media: Option<&Media>, text: &'a str, editing: bool) -> Vec<Span<&'a str>> {
    // Every markup token below contains one of these bytes (including the
    // colon in links, timestamps and custom emoji). Plain Unicode still goes
    // through grapheme detection. Empty drafts need no regex initialization.
    let mut out = Vec::new();
    if !text
        .bytes()
        .any(|b| matches!(b, b':' | b'@' | b'#' | b'_' | b'*' | b'`' | b'~' | b'|'))
    {
        plain(media, text, &mut out);
        return out;
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?s:```.*?```)|`[^`\n]+`|(?i:https?://)[^\s<>`]+|",
            r"(?s:\|\|.+?\|\|)|<t:\d{1,12}(?::[tTdDfFR])?>|",
            r"<a?:[\w-]{1,64}:\d{15,25}>|:[\p{L}\p{Nd}\p{Mn}\p{Mc}_+\-]+:|_[^_\n]+_|",
            r"#[\pL\pN_\-]{1,96}|@[\pL\pN_\-.]{1,48}|\*\*[^*\n]+\*\*|\*[^*\n]+\*|~~[^~\n]+~~"
        ))
        .unwrap()
    });
    let mut at = 0;
    for mat in re.find_iter(text) {
        let (start, end) = (mat.start(), mat.end());
        plain(media, &text[at..start], &mut out);
        let value = mat.as_str();
        at = end;
        let span = match value.as_bytes()[0] {
            b'<' if !editing && value.starts_with("<t:") => Span::Timestamp(value),
            b'|' if !editing => Span::Spoiler(&value[2..value.len() - 2]),
            b'_' if !editing
                && text[..start]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_alphanumeric())
                && text[end..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric()) =>
            {
                Span::Italic(&value[1..value.len() - 1])
            }
            b':' | b'<' if media.is_some_and(|m| emoji::known(m, value)) => Span::Emoji(value),
            b'h' | b'H' => {
                let url = trim_link(value);
                if media::external(url).is_none() {
                    out.push(Span::Plain(value));
                    continue;
                }
                let suppress = text[..start].ends_with('<') && text[end..].starts_with('>');
                out.push(Span::Link(url, !suppress));
                plain(media, &value[url.len()..], &mut out);
                continue;
            }
            b'@' | b'#'
                if text[..start]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_alphanumeric()) =>
            {
                Span::Mention(value)
            }
            b'`' if !editing => {
                let n = if value.starts_with("```") { 3 } else { 1 };
                Span::Code(&value[n..value.len() - n])
            }
            b'*' if !editing && value.starts_with("**") => Span::Strong(&value[2..value.len() - 2]),
            b'*' if !editing => Span::Italic(&value[1..value.len() - 1]),
            b'~' if !editing => Span::Strike(&value[2..value.len() - 2]),
            _ => {
                plain(media, value, &mut out);
                continue;
            }
        };
        out.push(span);
    }
    plain(media, &text[at..], &mut out);
    out
}

/// Reuse chat's markup rules in the single-line inbox. Do not load emoji
/// images, enable links or reveal a spoiler in an otherwise public message.
pub(crate) fn excerpt(body: &str) -> String {
    if body.contains("||") || body.contains("spoiler-img:") {
        return "Spoiler".into();
    }
    if !body.contains(['*', '_', '`', '~']) {
        return crate::chat::preview(body, 150);
    }
    let short = crate::chat::preview(body, 320);
    let mut text = String::with_capacity(short.len());
    for span in parse(None, &short, false) {
        text.push_str(match span {
            Span::Plain(t)
            | Span::Mention(t)
            | Span::Link(t, _)
            | Span::Emoji(t)
            | Span::Code(t)
            | Span::Strong(t)
            | Span::Italic(t)
            | Span::Strike(t)
            | Span::Timestamp(t) => t,
            Span::Spoiler(_) => "Spoiler",
        });
    }
    crate::chat::preview(&text, 150)
}

/// Direct images in the media browser use the same three eligible links as
/// a message row. In particular, never expand inline code or <suppressed URLs>.
pub(crate) fn preview_links(text: &str) -> Vec<&str> {
    let mut links = Vec::new();
    for span in parse(None, text, false) {
        if let Span::Link(url, true) = span {
            if !links.contains(&url) {
                links.push(url);
                if links.len() == 3 {
                    break;
                }
            }
        }
    }
    links
}

enum Overlay {
    Emoji(String, f32),
    Spoiler(eg::Id),
    Link(String),
}
#[derive(Default)]
pub struct Decor {
    // Exclusive character end and decoration for each formatted span.
    sections: Vec<(usize, Option<Overlay>)>,
    pub links: Vec<String>,
}
fn add_emoji(ui: &eg::Ui, job: &mut LayoutJob, decor: &mut Decor, code: &str, size: f32) {
    // Give the first codepoint the width of one square. Keeping each character
    // in the layout keeps cursor offsets and pasted text in sync with egui.
    let ch = code.chars().next().unwrap();
    let n = ch.len_utf8();
    let width = ui.fonts_mut(|f| f.glyph_width(&eg::FontId::proportional(24.), ch));
    let font_size = (24. * (size + 2.) / width.max(5.)).clamp(2., 84.);
    let fmt = |font_size| TextFormat {
        font_id: eg::FontId::proportional(font_size),
        line_height: Some(size + 4.),
        color: C::TRANSPARENT,
        ..Default::default()
    };
    decor.append(&code[..n], Some(Overlay::Emoji(code.to_string(), size)));
    job.append(&code[..n], 0., fmt(font_size));
    if n < code.len() {
        job.append(&code[n..], 0., fmt(0.1));
        decor.append(&code[n..], None);
    }
}
/// Treat third-party text as plain text. Only built-in Unicode emoji get
/// an overlay, never links, mentions, custom emotes or chat formatting.
pub(crate) fn preview_job(
    ui: &eg::Ui,
    media: &Media,
    text: &str,
    font: eg::FontId,
    ink: C,
    width: f32,
) -> (LayoutJob, Decor) {
    let mut decor = Decor::default();
    let mut spans = Vec::new();
    if !text.is_ascii() {
        plain(Some(media), text, &mut spans);
    }
    if spans.len() <= 1 && !matches!(spans.first(), Some(Span::Emoji(_))) {
        return (LayoutJob::simple(text.to_owned(), font, ink, width), decor);
    }
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let size = font.size;
    let normal = TextFormat {
        font_id: font,
        color: ink,
        ..Default::default()
    };
    for span in spans {
        match span {
            Span::Emoji(code) => add_emoji(ui, &mut job, &mut decor, code, size),
            Span::Plain(s) => {
                job.append(s, 0., normal.clone());
                decor.append(s, None);
            }
            _ => unreachable!("plain text only contains text and emoji"),
        }
    }
    (job, decor)
}

pub fn layout(
    ui: &eg::Ui,
    media: &Media,
    text: &str,
    p: Palette,
    size: f32,
    width: f32,
    editing: bool,
) -> (Arc<eg::Galley>, Decor) {
    let spans = media.spans(text, editing);
    let large = !editing
        && spans.iter().filter(|s| matches!(s, Span::Emoji(_))).count() <= 6
        && spans.iter().all(|s| {
            matches!(s, Span::Emoji(_)) || matches!(s,Span::Plain(v) if v.trim().is_empty())
        });
    let mut job = LayoutJob {
        text: String::with_capacity(text.len()),
        sections: Vec::with_capacity(spans.len()),
        ..Default::default()
    };
    job.wrap.max_width = width.max(24.);
    let mut decor = Decor {
        sections: Vec::with_capacity(spans.len()),
        links: Vec::new(),
    };
    let normal = media.reading.format(size, p);
    let size = normal.font_id.size;
    for span in spans {
        let mut fmt = normal.clone();
        let mut overlay = None;
        let timestamp;
        let value = match span {
            Span::Emoji(code) => {
                add_emoji(
                    ui,
                    &mut job,
                    &mut decor,
                    code,
                    if large { 40. } else { size + 4. },
                );
                continue;
            }
            Span::Link(url, expand) => {
                media.reading.link(&mut fmt, p);
                overlay = Some(Overlay::Link(url.to_owned()));
                if expand
                    && !editing
                    && decor.links.len() < 3
                    && !decor.links.iter().any(|s| s == url)
                {
                    decor.links.push(url.to_owned());
                }
                url
            }
            Span::Mention(s) if s.starts_with('#') => {
                if let Some(link) = media
                    .channel_tags
                    .get(&s[1..].to_lowercase())
                    .filter(|v| !v.is_empty())
                {
                    media.reading.link(&mut fmt, p);
                    if !editing {
                        overlay = Some(Overlay::Link(link.clone()));
                    }
                }
                s
            }
            Span::Mention(s) => {
                fmt.color = p.accent;
                fmt.background = p.active;
                s
            }
            Span::Code(s) => {
                fmt.font_id = eg::FontId::monospace(size - 1.);
                fmt.background = p.rail;
                fmt.color = p.secondary;
                s
            }
            Span::Strong(s) => {
                fmt.font_id.family = eg::FontFamily::Name("Semibold".into());
                s
            }
            Span::Italic(s) => {
                fmt.italics = true;
                s
            }
            Span::Strike(s) => {
                fmt.strikethrough = eg::Stroke::new(1_f32, p.text);
                s
            }
            Span::Timestamp(token) => {
                timestamp = crate::composer::timestamps::render(token);
                fmt.background = p.active;
                fmt.color = p.accent;
                if token.ends_with(":R>") {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_secs(1));
                }
                timestamp.as_deref().unwrap_or(token)
            }
            Span::Spoiler(body) => {
                let id = ui.id().with(("spoiler", text, decor.sections.len()));
                let visible = ui.data(|d| d.get_temp::<bool>(id).unwrap_or_default());
                overlay = Some(Overlay::Spoiler(id));
                fmt.background = p.hover;
                if visible {
                    body
                } else {
                    fmt.color = p.secondary;
                    "  Reveal spoiler  "
                }
            }
            Span::Plain(s) => s,
        };
        job.append(value, 0., fmt);
        decor.append(value, overlay);
    }
    if job.sections.is_empty() {
        job.append("", 0., normal);
    }
    (ui.fonts_mut(|f| f.layout_job(job)), decor)
}
impl Decor {
    fn append(&mut self, text: &str, overlay: Option<Overlay>) {
        let offset = self.sections.last().map_or(0, |s| s.0);
        self.sections.push((offset + text.chars().count(), overlay));
    }

    // Use the same Unicode character offsets as egui's cursor. A formatted
    // span can cross a soft wrap or an explicit paragraph boundary.
    fn section(&self, offset: usize) -> usize {
        self.sections.partition_point(|(end, _)| *end <= offset)
    }

    pub fn paint(
        &self,
        ui: &eg::Ui,
        media: &Media,
        galley: &eg::Galley,
        pos: eg::Pos2,
        clip: eg::Rect,
        active: bool,
    ) {
        if self.sections.iter().all(|(_, overlay)| overlay.is_none()) {
            return;
        }
        let clip = clip.intersect(ui.clip_rect());
        let mut offset = 0;
        for (n, row) in galley.rows.iter().enumerate() {
            let row_start = offset;
            offset += row.char_count_including_newline();
            let bounds = row.rect().translate(pos.to_vec2());
            if !clip.intersects(bounds) {
                continue;
            }
            let mut start = 0;
            while start < row.glyphs.len() {
                let section = self.section(row_start + start);
                let Some((limit, overlay)) = self.sections.get(section) else {
                    break;
                };
                let end = (*limit - row_start).min(row.glyphs.len());
                let x = bounds.left() + row.glyphs[start].pos.x;
                let region = eg::Rect::from_min_max(
                    eg::pos2(x, bounds.top()),
                    eg::pos2(bounds.left() + row.glyphs[end - 1].max_x(), bounds.bottom()),
                )
                .intersect(clip);
                if let Some(v) = overlay {
                    match v {
                        Overlay::Emoji(code, size) => {
                            let rect = eg::Rect::from_center_size(
                                eg::pos2(x + size * 0.5 + 1., bounds.center().y),
                                eg::Vec2::splat(*size),
                            );
                            if clip.intersects(rect) && row.glyphs[start].chr != '…' {
                                emoji::paint(ui, media, code, rect);
                            }
                        }
                        Overlay::Spoiler(id) if active && region.is_positive() => {
                            let r = ui.interact(region, id.with((n, section)), eg::Sense::click());
                            if w::hand(r).on_hover_text("Show or hide spoiler").clicked() {
                                ui.data_mut(|d| {
                                    let old = d.get_temp::<bool>(*id).unwrap_or_default();
                                    d.insert_temp(*id, !old);
                                });
                            }
                        }
                        Overlay::Link(url) if active && region.is_positive() => {
                            let r = ui.interact(
                                region,
                                ui.id().with(("link", n, section)),
                                eg::Sense::click(),
                            );
                            if r.hovered() {
                                ui.painter().hline(
                                    region.x_range(),
                                    region.bottom() - 1.,
                                    eg::Stroke::new(1_f32, ui.visuals().hyperlink_color),
                                );
                            }
                            if r.secondary_clicked() || r.context_menu_opened() {
                                r.context_menu(|ui| {
                                    if w::hand(ui.button("Open link")).clicked() {
                                        ui.ctx().open_url(eg::OpenUrl::new_tab(url));
                                        ui.close();
                                    }
                                    if w::hand(ui.button("Copy link address")).clicked() {
                                        ui.ctx().copy_text(url.to_string());
                                        ui.close();
                                    }
                                });
                            }
                            if w::hand(r).on_hover_text(url).clicked() {
                                ui.ctx().open_url(eg::OpenUrl::new_tab(url));
                            }
                        }
                        _ => {}
                    }
                }
                start = end;
            }
        }
    }
}
pub fn show(ui: &mut eg::Ui, media: &Media, text: &str, p: Palette, size: f32) -> Vec<String> {
    let (galley, decor) = layout(ui, media, text, p, size, ui.available_width(), false);
    let r = ui.add(eg::Label::new(galley.clone()).selectable(true));
    if ui.is_rect_visible(r.rect) {
        decor.paint(ui, media, &galley, r.rect.min, ui.clip_rect(), true);
    }
    decor.links
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parsing_preserves_graphemes_and_suppression() {
        let m = Media::default();
        let result=parse(Some(&m),"Hello 👋🏽👨‍👩‍👧‍👦 :heart: <https://example.org/no> (https://example.org/post_(1)). `https://example.org/a`",false);
        assert_eq!(
            result
                .iter()
                .filter(|s| matches!(s, Span::Emoji(_)))
                .count(),
            3
        );
        assert!(result.contains(&Span::Link("https://example.org/no", false)));
        assert!(result.contains(&Span::Link("https://example.org/post_(1)", true)));
        assert!(result.contains(&Span::Code("https://example.org/a")));
        assert!(!result.contains(&Span::Link("https://example.org/a", true)));
    }
    #[test]
    fn wrapped_links_and_emoji_keep_character_offsets_after_newlines() {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let _ = ctx.run_ui(Default::default(), |ui| {
            let url = "https://example.org/a/very/long/link/for/wrapping";
            let text = format!("café 👋🏽\n\n{url} after");
            let (galley, decor) = layout(
                ui,
                &Media::default(),
                &text,
                Palette::default(),
                15.,
                94.,
                false,
            );
            let mut linked = String::new();
            let mut lines = 0;
            let mut emojis = 0;
            let mut first = 0;
            for row in &galley.rows {
                let mut hit = false;
                for (column, glyph) in row.glyphs.iter().enumerate() {
                    let section = decor.section(first + column);
                    match &decor.sections[section].1 {
                        Some(Overlay::Link(link)) => {
                            assert_eq!(link, url);
                            linked.push(glyph.chr);
                            hit = true;
                        }
                        Some(Overlay::Emoji(_, _)) => emojis += 1,
                        _ => {}
                    }
                }
                if hit {
                    lines += 1;
                }
                first += row.char_count_including_newline();
            }
            assert_eq!(linked, url);
            assert!(lines > 1);
            assert_eq!(emojis, 1);
        });
    }

    #[test]
    fn editor_offsets_and_coloured_emoji_wrap() {
        let ctx = eg::Context::default();
        crate::theme::fonts(&ctx);
        let _ = ctx.run_ui(Default::default(), |root| {
            eg::CentralPanel::default().show_inside(root, |ui| {
                let text = "**Bold** 😊 🎉 :wave: 👋🏽 a\nnext";
                let (galley, d) = layout(
                    ui,
                    &Media::default(),
                    text,
                    Palette::default(),
                    15.,
                    100.,
                    true,
                );
                assert_eq!(galley.job.text, text);
                assert_eq!(galley.job.sections.len(), d.sections.len());
                assert!(galley.rows.len() >= 2);
                assert!(galley.rows.iter().all(|r| r.rect().height() < 30.));
            });
        });
    }
}
