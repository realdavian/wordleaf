//! Dividing a long text at the ends of its sentences, so that a model gets it in parts, and joining the parts again.

use document_model::{MarkedText, Piece};

use crate::sentences::sentence_ends;

/// The text in parts of about the same size. None is longer than `longest`, counted by `size_of`, unless a single
/// sentence is. It is never divided inside a sentence, a link or formatted words.
pub(crate) fn divided(
    text: &MarkedText,
    longest: u32,
    size_of: impl Fn(&str) -> u32,
) -> Vec<MarkedText> {
    let size = size_of(&text.plain_text());
    if size <= longest {
        return vec![text.clone()];
    }
    let aim = size / size.div_ceil(longest);
    let mut parts = Vec::new();
    let mut part: Vec<Piece> = Vec::new();
    let mut part_size = 0;
    for sentences in sentences_outside_marks(text) {
        let sentences_size = size_of(&sentences.plain_text());
        let is_full = part_size >= aim || part_size + sentences_size > longest;
        if part_size > 0 && is_full && sentences.has_letters() {
            parts.push(std::mem::take(&mut part).into());
            part_size = 0;
        }
        part.extend_from_slice(sentences.pieces());
        part_size += sentences_size;
    }
    parts.push(part.into());
    parts
}

/// The sentences one by one, or a few together where formatting or a link goes on from one to the next.
fn sentences_outside_marks(text: &MarkedText) -> Vec<MarkedText> {
    const SINGLE_MARK: &str = "\u{FFFC}";
    let words: String = text
        .pieces()
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.as_str(),
            Piece::Single(_) => SINGLE_MARK,
            Piece::Start(_) | Piece::End(_) => "",
        })
        .collect();
    let mut ends = sentence_ends(&words).into_iter().peekable();
    let mut found: Vec<MarkedText> = Vec::new();
    let mut current: Vec<Piece> = Vec::new();
    let (mut at, mut open_pairs) = (0, 0_usize);
    for piece in text.pieces() {
        let mut rest = match piece {
            Piece::Text(text) => text.as_str(),
            other => {
                match other {
                    Piece::Start(_) => open_pairs += 1,
                    Piece::End(_) => open_pairs = open_pairs.saturating_sub(1),
                    _ => at += SINGLE_MARK.len(),
                }
                current.push(other.clone());
                continue;
            }
        };
        let end_of_piece = at + rest.len();
        while let Some(end) = ends.next_if(|&end| end <= end_of_piece) {
            if open_pairs == 0 && end > at {
                let (sentence, after) = rest.split_at(end - at);
                current.push(Piece::Text(sentence.into()));
                found.push(std::mem::take(&mut current).into());
                (rest, at) = (after, end);
            }
        }
        current.push(Piece::Text(rest.into()));
        at = end_of_piece;
    }
    found.push(current.into());
    found.retain(|sentences| !sentences.pieces().is_empty());
    found
}

/// The translations of the parts as one text, with a space between them in languages that write one there.
pub(crate) fn joined(parts: impl IntoIterator<Item = MarkedText>, with_spaces: bool) -> MarkedText {
    let mut pieces: Vec<Piece> = Vec::new();
    for part in parts {
        if with_spaces && !pieces.is_empty() {
            pieces.push(Piece::Text(" ".into()));
        }
        pieces.extend(Vec::from(part));
    }
    pieces.into()
}

#[cfg(test)]
mod tests {
    use document_model::{Mark, MarkKind};

    use super::*;

    fn characters(text: &str) -> u32 {
        text.chars().count() as u32
    }

    #[test]
    fn a_long_text_is_divided_between_sentences_into_parts_of_the_same_size() {
        let text: MarkedText = "One two three. ".repeat(10).as_str().into();

        let parts = divided(&text, 60, characters);

        let sizes: Vec<u32> = parts
            .iter()
            .map(|part| characters(&part.plain_text()))
            .collect();
        assert_eq!(sizes, [60, 60, 30]);
        assert_eq!(joined(parts, false), text);
        assert_eq!(divided(&text, 150, characters), std::slice::from_ref(&text));
        let without_an_end: MarkedText = "word ".repeat(50).as_str().into();
        assert_eq!(divided(&without_an_end, 60, characters), [without_an_end]);
    }

    #[test]
    fn a_link_or_formatted_words_are_not_divided() {
        let bold = Mark::new(1, MarkKind::BOLD);
        let code = Mark::new(2, MarkKind::CODE);
        let text: MarkedText = vec![
            Piece::Text("First one. Then ".into()),
            Piece::Start(bold),
            Piece::Text("bold one. Bold two.".into()),
            Piece::End(1),
            Piece::Text(" And ".into()),
            Piece::Single(code),
            Piece::Text(". The last one.".into()),
        ]
        .into();

        let parts = divided(&text, 12, characters);

        let words: Vec<String> = parts.iter().map(MarkedText::plain_text).collect();
        assert_eq!(
            words,
            [
                "First one. ",
                "Then bold one. Bold two. ",
                "And . ",
                "The last one."
            ]
        );
        assert_eq!(joined(parts, false), text);
    }

    #[test]
    fn parts_are_joined_as_the_language_writes() {
        let parts = || [MarkedText::from("Eins."), MarkedText::from("Zwei.")];

        assert_eq!(joined(parts(), true).plain_text(), "Eins. Zwei.");
        assert_eq!(joined(parts(), false).plain_text(), "Eins.Zwei.");
    }
}
