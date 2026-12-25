//! Keep character-index cursor operations separate from byte-index parsing.
use super::*;
use crate::{chat::public_channel, flag, Value};

pub(super) fn channels(channels: &[Value], prefix: &str) -> Vec<(String, String)> {
    let words = prefix.replace('_', " ");
    let mut rows = std::collections::BTreeSet::new();
    for ch in channels {
        if s(ch, "code").is_empty()
            || flag(ch, "is_dm")
            || flag(ch, "is_category")
            || !public_channel(ch, channels)
        {
            continue;
        }
        let name = s(ch, "name").trim();
        let lower = name.to_lowercase();
        if name.is_empty() || name.len() > 256 || !lower.contains(prefix) && !lower.contains(&words)
        {
            continue;
        }
        let tag = name.split_whitespace().collect::<Vec<_>>().join("_");
        if tag.contains(['#', '@', '/', '\\', ':', '`', '|', '<', '>']) {
            continue;
        }
        let rank = !lower.starts_with(prefix) && !lower.starts_with(&words);
        rows.insert((rank, lower, format!("#{tag}"), name.to_owned()));
        if rows.len() > 7 {
            rows.pop_last();
        }
    }
    rows.into_iter()
        .map(|(_, _, code, label)| (code, label))
        .collect()
}

struct Item<'a> {
    indent: &'a str,
    marker: &'a str,
    gap: &'a str,
    body: &'a str,
    number: Option<u32>,
}
fn item(line: &str) -> Option<Item<'_>> {
    let rest = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - rest.len()];
    let end = rest.find([' ', '\t'])?;
    let (marker, rest) = rest.split_at(end);
    let body = rest.trim_start_matches([' ', '\t']);
    let gap = &rest[..rest.len() - body.len()];
    let number = if matches!(marker, "-" | "*" | "+") {
        None
    } else {
        let digits = marker.strip_suffix('.')?;
        if digits.len() > 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(digits.parse().ok()?)
    };
    Some(Item {
        indent,
        marker,
        gap,
        body,
        number,
    })
}
#[derive(Clone, Copy)]
enum Change {
    Next,
    Indent,
    Outdent,
}
fn change(draft: &str, caret: usize, action: Change) -> Option<(Range<usize>, String, usize)> {
    let byte = draft
        .char_indices()
        .nth(caret)
        .map_or(draft.len(), |(i, _)| i);
    let start = draft[..byte].rfind('\n').map_or(0, |n| n + 1);
    let end = byte + draft[byte..].find('\n').unwrap_or(draft.len() - byte);
    let Item {
        indent,
        marker,
        gap,
        body,
        number,
    } = item(&draft[start..end])?;
    if draft[..start].matches("```").count() % 2 == 1 {
        return None;
    }
    let line = caret - draft[start..byte].chars().count();
    let prefix = indent.len() + marker.len() + gap.len();
    let next = match action {
        Change::Next if body.trim().is_empty() && caret >= line + indent.len() + marker.len() => {
            return Some((
                line..line + prefix + body.chars().count(),
                String::new(),
                line,
            ))
        }
        Change::Next if caret < line + prefix => return None,
        Change::Next => {
            let next = number.map_or_else(|| marker.to_owned(), |n| format!("{}.", n + 1));
            let text = format!("\n{indent}{next}{gap}");
            return Some((caret..caret, text.clone(), caret + text.len()));
        }
        Change::Indent => {
            if indent.len() >= 32 {
                return None;
            }
            format!(
                "  {indent}{}{gap}",
                if number.is_some() { "1." } else { marker }
            )
        }
        Change::Outdent => {
            let less = indent
                .strip_suffix("  ")
                .or_else(|| indent.strip_suffix([' ', '\t']))?;
            let next = if number.is_some() {
                let previous = draft[..start]
                    .lines()
                    .rev()
                    .map_while(item)
                    .find(|i| i.indent.len() <= less.len());
                let n = previous
                    .filter(|i| i.indent == less)
                    .and_then(|i| i.number)
                    .unwrap_or(0);
                format!("{}.", n + 1)
            } else {
                marker.into()
            };
            format!("{less}{next}{gap}")
        }
    };
    let pos = line + next.len() + caret.saturating_sub(line + prefix);
    Some((line..line + prefix, next, pos))
}

pub(super) fn list(ctx: &eg::Context, id: eg::Id, draft: &mut String, suggestions: bool) -> bool {
    if draft.is_empty() {
        return false;
    }
    let range = cursor(ctx, id, draft);
    if !range.is_empty() {
        return false;
    }
    let shift = eg::Modifiers::SHIFT;
    let action = ctx.input(|s| {
        if s.key_pressed(eg::Key::Enter) && s.modifiers == shift {
            Some((Change::Next, shift, eg::Key::Enter))
        } else if !suggestions
            && s.key_pressed(eg::Key::Tab)
            && (s.modifiers.is_none() || s.modifiers == shift)
        {
            Some((
                if s.modifiers.shift {
                    Change::Outdent
                } else {
                    Change::Indent
                },
                s.modifiers,
                eg::Key::Tab,
            ))
        } else {
            None
        }
    });
    if let Some((action, mods, key)) = action {
        if let Some((range, text, pos)) = change(draft, range.start, action) {
            if ctx.input_mut(|s| s.consume_key(mods, key)) {
                insert(ctx, id, draft, range, &text);
                let mut state = eg::TextEdit::load_state(ctx, id).unwrap_or_default();
                state
                    .cursor
                    .set_char_range(Some(CCursorRange::one(CCursor::new(pos))));
                state.store(ctx, id);
            }
        }
    }
    // Keep Tab in the editor only when it can actually change a list.
    let caret = cursor(ctx, id, draft).start;
    let byte = draft
        .char_indices()
        .nth(caret)
        .map_or(draft.len(), |(i, _)| i);
    let start = draft[..byte].rfind('\n').map_or(0, |n| n + 1);
    item(draft[start..].split('\n').next().unwrap_or_default()).is_some()
        && draft[..start].matches("```").count() % 2 == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    fn edited(s: &str, caret: usize, action: Change) -> Option<(String, usize)> {
        let (range, text, pos) = change(s, caret, action)?;
        let mut s = s.to_owned();
        insert(
            &eg::Context::default(),
            eg::Id::new("list"),
            &mut s,
            range,
            &text,
        );
        Some((s, pos))
    }
    #[test]
    fn numbered_unicode_lists_split_indent_renumber_and_end() {
        let input = "1. Map\n2. 🎮 Ready";
        assert_eq!(
            edited(input, 11, Change::Next),
            Some(("1. Map\n2. 🎮\n3.  Ready".to_owned(), 15))
        );
        let (sub, pos) = edited(input, 11, Change::Indent).unwrap();
        assert_eq!((&*sub, pos), ("1. Map\n  1. 🎮 Ready", 13));
        assert_eq!(edited(&sub, pos, Change::Outdent), Some((input.into(), 11)));
        assert_eq!(
            edited("🙂\n  * ", 6, Change::Next),
            Some(("🙂\n".into(), 2))
        );
        assert!(edited("```\n- code", 10, Change::Next).is_none());
        assert!(edited("1.5 points", 10, Change::Next).is_none());
    }
    #[test]
    fn autocomplete_matches_underscores_without_disclosing_private_names() {
        let rooms = vec![
            json!({"code":"a","name":"Big game night"}),
            json!({"code":"b","name":"Game night"}),
            json!({"code":"c","name":"Game night 2","is_dm":1}),
            json!({"id":4,"is_private":1}),
            json!({"parent_channel_id":4,"code":"d","name":"Game night 3"}),
        ];
        let (token, range) = partial("🙂 #game_n", 9).unwrap();
        assert_eq!(range, 2..9);
        let result = channels(&rooms, &token[1..]);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].0, "#Game_night");
        assert!(partial("https://example.org/#x", 22).is_none());
    }
}
