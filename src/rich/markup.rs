//! Reuse the parser's work across consecutive frames in one session.
//! Only byte ranges and formatting kinds survive a draw. Spoiler visibility,
//! timestamps, current text, colours and wrapping are resolved on every pass.
use super::{eg, parse, Media, Span};
use std::{cell::RefCell, hash::Hash, range::Range};

impl<T> Span<T> {
    fn try_map<U>(self, f: impl FnOnce(T) -> Option<U>) -> Option<Span<U>> {
        Some(match self {
            Span::Plain(t) => Span::Plain(f(t)?),
            Span::Emoji(t) => Span::Emoji(f(t)?),
            Span::Link(t, expand) => Span::Link(f(t)?, expand),
            Span::Mention(t) => Span::Mention(f(t)?),
            Span::Code(t) => Span::Code(f(t)?),
            Span::Strong(t) => Span::Strong(f(t)?),
            Span::Italic(t) => Span::Italic(f(t)?),
            Span::Strike(t) => Span::Strike(f(t)?),
            Span::Spoiler(t) => Span::Spoiler(f(t)?),
            Span::Timestamp(t) => Span::Timestamp(f(t)?),
        })
    }
}

#[derive(Clone, Copy)]
struct Source<'a> {
    media: &'a Media,
    text: &'a str,
    editing: bool,
}
impl Hash for Source<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (self.media.emoji_version, self.editing, self.text).hash(state);
    }
}

type Ranges = Vec<Span<Range<usize>>>;
#[derive(Default)]
struct Parser;
impl eg::cache::ComputerMut<Source<'_>, Option<Ranges>> for Parser {
    fn compute(&mut self, source: Source<'_>) -> Option<Ranges> {
        parse(Some(source.media), source.text, source.editing)
            .into_iter()
            .map(|span| span.try_map(|s| source.text.substr_range(s)))
            .collect()
    }
}

#[derive(Default)]
pub(crate) struct Markup(RefCell<eg::cache::FrameCache<Option<Ranges>, Parser>>);
impl Markup {
    pub fn next_frame(&mut self) {
        self.0.get_mut().evict_cache();
    }
}

impl Media {
    pub(super) fn spans<'a>(&self, text: &'a str, editing: bool) -> Vec<Span<&'a str>> {
        if text.is_empty() {
            return Vec::new();
        }
        // Validate every external link from the original input on every draw.
        // Very large pasted blocks also stay out of the frame cache.
        if text.contains("://") || text.len() > 16 * 1024 {
            return parse(Some(self), text, editing);
        }
        let mut cache = self.markup.0.borrow_mut();
        let Some(tokens) = cache.get(Source {
            media: self,
            text,
            editing,
        }) else {
            return parse(Some(self), text, editing);
        };
        let mut spans = Vec::with_capacity(tokens.len());
        for token in tokens {
            let Some(value) = token.try_map(|range| text.get(range)) else {
                return parse(Some(self), text, editing);
            };
            spans.push(value);
        }
        spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eg::cache::CacheTrait;

    #[test]
    fn repeated_layout_only_remembers_ranges_for_the_current_session() {
        let mut media = Media::default();
        let source = "👋🏽 **Ready** @ash *now* _next_ ~~soon~~ `code` ||hidden|| <t:1710000000:R> :local_blob:";
        for editing in [false, true, false] {
            for text in [source, "Revised **text**", "東京 🏳️‍🌈", "``````"] {
                assert_eq!(
                    media.spans(text, editing),
                    parse(Some(&media), text, editing)
                );
            }
        }
        assert_eq!(media.markup.0.borrow().len(), 8);
        media.markup.next_frame();
        media
            .emojis
            .push(("local_blob".into(), "/uploads/blob.png".into()));
        media.emoji_version += 1;
        assert!(media
            .spans(source, false)
            .contains(&Span::Emoji(":local_blob:")));
        let other = Media::default();
        assert!(!other
            .spans(source, false)
            .contains(&Span::Emoji(":local_blob:")));
        media.markup.next_frame();
        assert_eq!(media.markup.0.borrow().len(), 1);
        media.markup.next_frame();
        assert_eq!(media.markup.0.borrow().len(), 0);
        let link = "https://example.org/test";
        assert_eq!(media.spans(link, false), [Span::Link(link, true)]);
        assert_eq!(media.markup.0.borrow().len(), 0);
        media.spans(source, false);
        media.background(true);
        assert_eq!(media.markup.0.borrow().len(), 0);
    }
}
