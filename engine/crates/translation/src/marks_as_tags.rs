//! How the marks of a text are written for a model, and read in its answer: `<1>words</1>` around formatted or
//! linked words and `<2/>` for what stays as it is. Of the ways that were tried, the small local model keeps this
//! one best (all marks in 97 to 100 of 100 paragraphs).

use std::collections::{HashMap, HashSet};

use document_model::{Mark, MarkKind, MarkedText, Piece};

/// A text with its marks written as tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tagged {
    pub text: String,
    /// The marks by the numbers in their tags, and whether each stands alone.
    marks: HashMap<u32, (Mark, bool)>,
    /// Numbers of what looks like a tag in the text itself, such as in `List<1>`. The marks have others.
    of_the_text: HashSet<u32>,
}

pub fn tagged(text: &MarkedText) -> Tagged {
    let of_the_text: HashSet<u32> = text
        .pieces()
        .iter()
        .filter_map(|piece| match piece {
            Piece::Text(text) => Some(text),
            _ => None,
        })
        .flat_map(|text| tags(text).map(|tag| tag.number))
        .collect();
    let shift = of_the_text.iter().max().copied().unwrap_or(0);
    let mut tagged = Tagged {
        text: String::new(),
        marks: HashMap::new(),
        of_the_text,
    };
    for piece in text.pieces() {
        match piece {
            Piece::Text(text) => tagged.text.push_str(text),
            Piece::Start(mark) => {
                let number = mark.number.saturating_add(shift);
                tagged.text.push_str(&format!("<{number}>"));
                tagged.marks.insert(number, (mark.clone(), false));
            }
            Piece::End(number) => {
                let number = number.saturating_add(shift);
                tagged.text.push_str(&format!("</{number}>"));
            }
            Piece::Single(mark) => {
                let number = mark.number.saturating_add(shift);
                tagged.text.push_str(&format!("<{number}/>"));
                tagged.marks.insert(number, (mark.clone(), true));
            }
        }
    }
    tagged
}

impl Tagged {
    /// The answer with its tags as marks again. A tag that was not asked for becomes a mark that the text does not
    /// have, which the check of the marks finds.
    pub fn read(&self, answer: &str) -> MarkedText {
        let mut pieces = Vec::new();
        let mut at = 0;
        let mut last_single = None;
        for tag in tags(answer) {
            let piece = match self.marks.get(&tag.number) {
                Some((mark, true)) => {
                    // Some models write `<2></2>` for `<2/>`.
                    let closes_the_last =
                        tag.closes && last_single == Some((tag.number, tag.range.start));
                    last_single = Some((tag.number, tag.range.end));
                    if closes_the_last {
                        at = tag.range.end;
                        continue;
                    }
                    Piece::Single(mark.clone())
                }
                Some((mark, false)) if tag.closes => Piece::End(mark.number),
                Some((mark, false)) => Piece::Start(mark.clone()),
                None if self.of_the_text.contains(&tag.number) => continue,
                None => Piece::Single(Mark::new(u32::MAX, MarkKind::TAG)),
            };
            pieces.push(Piece::Text(answer[at..tag.range.start].into()));
            pieces.push(piece);
            at = tag.range.end;
        }
        pieces.push(Piece::Text(answer[at..].into()));
        pieces.into()
    }
}

struct Tag {
    range: std::ops::Range<usize>,
    number: u32,
    closes: bool,
}

/// What looks like a tag, also with spaces inside or in full-width signs, as models write them in Chinese.
fn tags(text: &str) -> impl Iterator<Item = Tag> {
    text.char_indices()
        .filter(|(_, c)| matches!(c, '<' | '＜'))
        .filter_map(|(start, sign)| {
            let mut rest = text[start + sign.len_utf8()..].trim_start_matches(' ');
            let after_slash = rest.trim_start_matches(['/', '／']);
            let closes = after_slash.len() < rest.len();
            rest = after_slash.trim_start_matches(' ');
            let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let number = rest[..digits].parse().ok()?;
            rest = rest[digits..].trim_start_matches([' ', '/', '／']);
            let rest = rest.strip_prefix(['>', '＞'])?;
            Some(Tag {
                range: start..text.len() - rest.len(),
                number,
                closes,
            })
        })
}

#[cfg(test)]
mod tests {
    use document_model::check_marks;

    use super::*;

    fn linked() -> MarkedText {
        vec![
            Piece::Text("See ".into()),
            Piece::Start(Mark::new(1, MarkKind::LINK)),
            Piece::Text("the docs".into()),
            Piece::End(1),
            Piece::Text(" of ".into()),
            Piece::Single(Mark::new(2, MarkKind::CODE).showing("cargo")),
            Piece::Text(".".into()),
        ]
        .into()
    }

    #[test]
    fn marks_are_written_as_numbered_tags_and_read_back() {
        let tagged = tagged(&linked());

        assert_eq!(tagged.text, "See <1>the docs</1> of <2/>.");
        assert_eq!(tagged.read(&tagged.text), linked());
    }

    #[test]
    fn an_answer_may_write_the_tags_a_little_otherwise() {
        let tagged = tagged(&linked());
        for answer in [
            "< 1 >文档< /1 >和< 2 / >。",
            "＜1＞文档＜/1＞和＜2／＞。",
            "<1>文档</1>和<2></2>。",
            "<1>文档</1>和<2>。",
        ] {
            let read = tagged.read(answer);

            assert_eq!(check_marks(&linked(), &read), Ok(()), "{answer}");
            assert_eq!(read.plain_text(), "文档和。", "{answer}");
        }
    }

    #[test]
    fn what_is_wrong_with_the_tags_is_wrong_with_the_marks() {
        let tagged = tagged(&linked());
        for answer in [
            "文档和 cargo。",
            "<1>文档和<2/>。",
            "<1>文档</1>和<2/>，<2/>。",
            "<1>文档</1>和<2/><3/>。",
            "</1>文档<1>和<2/>。",
        ] {
            assert!(
                check_marks(&linked(), &tagged.read(answer)).is_err(),
                "{answer}"
            );
        }
    }

    #[test]
    fn what_looks_like_a_tag_in_the_text_itself_stays_text() {
        let text: MarkedText = vec![
            Piece::Text("Use List<1> or a <3 b> ".into()),
            Piece::Single(Mark::new(1, MarkKind::CODE)),
            Piece::Text(" and 2 < 4 > 3.".into()),
        ]
        .into();
        let tagged = tagged(&text);

        assert_eq!(tagged.text, "Use List<1> or a <3 b> <5/> and 2 < 4 > 3.");
        assert_eq!(tagged.read(&tagged.text), text);
    }
}
