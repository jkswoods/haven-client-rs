//! The model uses a 500-piece English SentencePiece unigram vocabulary.
//! Build keyword tokens only on setup, never from a dictation transcript.
use std::sync::LazyLock;

pub(super) const TOKENS: &str = include_str!("../../../../assets/speech/tokens.txt");
const SCORES: &str = include_str!("../../../../assets/speech/scores.txt");
static VOCAB: LazyLock<Vec<(&str, f32)>> = LazyLock::new(|| {
    TOKENS
        .lines()
        .zip(SCORES.lines())
        .skip(3)
        .map(|(token, score)| (token.split_once(' ').unwrap().0, score.parse().unwrap()))
        .collect()
});

/// Never pass raw user text to the native keyword grammar. In particular
/// the grammar reserves /, @, # and : for multiple phrases and overrides.
pub fn normalize(text: &str) -> Result<String, &'static str> {
    if text.len() > 48 * 4 || text.chars().count() > 48 {
        return Err("Use a phrase of up to 48 characters.");
    }
    let mut cleaned = String::new();
    for c in text.chars() {
        match c {
            'a'..='z' | 'A'..='Z' => cleaned.push(c.to_ascii_uppercase()),
            '\'' | '’' | '‘' => cleaned.push('\''),
            ' ' | ',' | '.' | '!' | '?' | '-' | '–' | '—' | '…' => cleaned.push(' '),
            '0'..='9' => return Err("Spell out numbers as you say them."),
            _ => return Err("Use English words or switch to recordings."),
        }
    }
    let words = cleaned
        .split_whitespace()
        .map(|s| s.trim_matches('\''))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    let phrase = words.join(" ");
    if phrase.bytes().filter(u8::is_ascii_alphabetic).count() < 2 || phrase.contains("''") {
        return Err("Type a distinct word or a short phrase.");
    }
    Ok(phrase)
}

pub(super) fn encode(phrase: &str) -> Option<String> {
    // A word can be segmented in different ways. Reconstruct the highest
    // probability path using the scores from the original training model.
    let mut output = Vec::new();
    for word in phrase.split_whitespace() {
        let input = format!("▁{word}");
        let mut best = vec![(f32::NEG_INFINITY, ""); input.len() + 1];
        best[0].0 = 0.;
        for (at, _) in input.char_indices() {
            let base = best[at].0;
            if !base.is_finite() {
                continue;
            }
            for &(piece, score) in VOCAB.iter() {
                if input[at..].starts_with(piece) {
                    let end = &mut best[at + piece.len()];
                    if base + score > end.0 {
                        *end = (base + score, piece);
                    }
                }
            }
        }
        let start = output.len();
        let mut at = input.len();
        while at > 0 {
            let piece = best[at].1;
            if piece.is_empty() {
                return None;
            }
            output.push(piece);
            at -= piece.len();
        }
        output[start..].reverse();
    }
    (!output.is_empty()).then(|| output.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encoder_matches_the_published_vocabulary() {
        assert_eq!(VOCAB.len(), 497);
        for (i, line) in TOKENS.lines().enumerate() {
            assert_eq!(line.split_once(' ').unwrap().1, i.to_string());
        }
        for (input, tokens) in [
            ("Hello, world!", "▁HE LL O ▁WORLD"),
            ("Hi Google", "▁HI ▁GO O G LE"),
            ("Play music", "▁PLAY ▁MU S IC"),
            ("Merry Christmas", "▁ME R RY ▁ CH R IST MA S"),
            (" Let’s   Go ", "▁LET ' S ▁GO"),
            ("Good game", "▁GOOD ▁GA ME"),
        ] {
            assert_eq!(encode(&normalize(input).unwrap()).unwrap(), tokens);
        }
    }
    #[test]
    fn keyword_syntax_and_unsupported_input_cannot_amend_a_rule() {
        for s in [
            "",
            "!!!",
            "a",
            "我",
            "go\0",
            "game\nother",
            "hey / world",
            "go :3",
            "gg @tag",
            "go #0",
            "1 win",
            &"word ".repeat(10),
        ] {
            assert!(normalize(s).is_err());
        }
        assert_eq!(normalize(" GOOD-game!  ").unwrap(), "GOOD GAME");
    }
}
