//! Where GitHub reads a paragraph otherwise than the parser under us does. A translation written there
//! could break a link, a footnote or a table without the read-back noticing, so the original is kept.

use std::collections::HashSet;
use std::ops::Range;

use document_model::{MarkKind, Piece};
use pulldown_cmark::{Event, Options, Parser, Tag};

use super::outline::Slot;

/// Why a text has to stay as it is, if GitHub reads its lines otherwise. `footnotes` are the labels of the
/// footnotes that the document defines.
pub(super) fn reason_to_keep(
    source: &str,
    slot: &Slot,
    footnotes: &HashSet<&str>,
) -> Option<&'static str> {
    if source[slot.range.clone()]
        .lines()
        .skip(1)
        .any(is_delimiter_row)
    {
        return Some(
            "These lines could be a table that cannot be read as one here, so the original is kept.",
        );
    }
    if holds_a_tag_that_ends_the_block(source, &slot.range) {
        return Some(
            "A tag on an unindented line could end this block before it, so the original is kept.",
        );
    }
    if reads_otherwise_past_a_tilde(&source[slot.range.clone()]) {
        return Some(
            "GitHub reads the signs beside `~` here by another rule, so they cannot be read safely, \
             and the original is kept.",
        );
    }
    let has_formula = slot.marks.iter().any(|mark| mark.kind == MarkKind::FORMULA);
    if has_formula && reads_otherwise_without_formulas(&source[slot.range.clone()]) {
        return Some(
            "A formula here takes in signs that GitHub reads first, so these lines cannot be read \
             safely, and the original is kept.",
        );
    }
    let words = slot.text.plain_text();
    // Each `]` closes the last `[^` before it, if any.
    let unread_sign = words.split_inclusive(']').any(|upto| {
        upto.strip_suffix(']')
            .and_then(|upto| upto.rsplit_once("[^"))
            .is_some_and(|(_, label)| footnotes.contains(label))
    });
    (unread_sign || sign_in_a_link(slot.text.pieces())).then_some(
        "A footnote's sign next to brackets cannot be read safely here, so the original is kept.",
    )
}

/// Whether GitHub reads bold and italic here otherwise: to judge a `*` or `_` beside a `~`, it looks past
/// the `~` to what stands behind it, as if there were none.
fn reads_otherwise_past_a_tilde(text: &str) -> bool {
    ["*~", "~*", "_~", "~_"]
        .iter()
        .any(|pair| text.contains(pair))
        && structure(text) != structure(&text.replace('~', ""))
}

/// GitHub looks for formulas in what is left when Markdown has been read, and the parser under us before. A
/// link or emphasis that without formulas has one end inside one and the other outside it means that GitHub
/// reads no formula there.
fn reads_otherwise_without_formulas(text: &str) -> bool {
    let formulas: Vec<Range<usize>> = Parser::new_ext(text, Options::ENABLE_MATH)
        .into_offset_iter()
        .filter(|(event, _)| matches!(event, Event::InlineMath(_) | Event::DisplayMath(_)))
        .map(|(_, range)| range)
        .collect();
    let is_inside = |at: usize| {
        formulas
            .iter()
            .any(|formula| formula.start < at && at + 1 < formula.end)
    };
    constructs(text).any(|(_, range)| is_inside(range.start) != is_inside(range.end - 1))
}

/// Where links, pictures, bold and italic begin and end, counted in the bytes that are no `~`.
fn structure(text: &str) -> Vec<(u8, usize, usize)> {
    let before = |end: usize| text[..end].bytes().filter(|&byte| byte != b'~').count();
    constructs(text)
        .map(|(kind, range)| (kind, before(range.start), before(range.end)))
        .collect()
}

/// The links, pictures, bold and italic of a text read without formulas, each with its kind and its place.
fn constructs(text: &str) -> impl Iterator<Item = (u8, Range<usize>)> {
    Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            let kind = match event {
                Event::Start(Tag::Emphasis) => 1,
                Event::Start(Tag::Strong) => 2,
                Event::Start(Tag::Link { .. }) => 3,
                Event::Start(Tag::Image { .. }) => 4,
                _ => return None,
            };
            Some((kind, range))
        })
}

/// Whether a footnote's sign stands between a `[` and its `]`, and `(` or `[` follows: a link to GitHub.
fn sign_in_a_link(pieces: &[Piece]) -> bool {
    // For each `[` that is open, whether a sign stands after it, or `None` once a link does: no link holds
    // a link.
    let mut open: Vec<Option<bool>> = Vec::new();
    let mut closed_around_a_sign = false;
    for piece in pieces {
        match piece {
            Piece::Text(words) => {
                for c in words.chars() {
                    if closed_around_a_sign && (c == '(' || c == '[') {
                        return true;
                    }
                    closed_around_a_sign = false;
                    match c {
                        '[' => open.push(Some(false)),
                        ']' => {
                            closed_around_a_sign = open.pop().flatten() == Some(true);
                            if let Some(Some(outer)) = open.last_mut() {
                                *outer |= closed_around_a_sign;
                            }
                        }
                        _ => {}
                    }
                }
                continue;
            }
            Piece::Single(mark) if mark.kind == MarkKind::FOOTNOTE_SIGN => {
                if let Some(Some(innermost)) = open.last_mut() {
                    *innermost = true;
                }
            }
            Piece::Start(mark) if mark.kind == MarkKind::LINK => open.fill(None),
            _ => {}
        }
        closed_around_a_sign = false;
    }
    false
}

/// Whether a line that is not indented as far as the first one holds a tag and nothing else. For GitHub
/// that ends the list, quote or footnote before it; here the line belongs to it.
fn holds_a_tag_that_ends_the_block(source: &str, range: &Range<usize>) -> bool {
    let mut lines = source[range.clone()].lines().skip(1).peekable();
    // Only then is the start of the first line looked for: cells of a table may share one long line.
    if lines.peek().is_none() {
        return false;
    }
    let first_line = source[..range.start].rfind('\n').map_or(0, |at| at + 1);
    let indent = source[first_line..range.start].chars().count();
    lines.any(|line| {
        let words = line.trim_start_matches([' ', '\t', '>']);
        line.len() - words.len() < indent && is_one_tag(words.trim_end())
    })
}

fn is_one_tag(words: &str) -> bool {
    let Some(tag) = words.strip_prefix('<') else {
        return false;
    };
    let tag = tag.strip_prefix('/').unwrap_or(tag);
    let after_name = tag.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '-');
    tag.starts_with(|c: char| c.is_ascii_alphabetic())
        && after_name.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>')
        && words.find('>') == Some(words.len() - 1)
}

/// Whether the line could stand under the head of a table, which needs no `|` of its own for GitHub.
fn is_delimiter_row(line: &str) -> bool {
    let row = line
        .trim_start_matches(|c: char| c == '>' || c.is_whitespace())
        .trim_end();
    row.contains('-') && row.contains(['|', ':']) && row.chars().all(|c| "|-: \t".contains(c))
}

#[cfg(test)]
mod tests {
    use document_model::Mark;

    use super::*;

    #[test]
    fn a_sign_that_github_reads_past_a_tilde_is_told_from_one_it_reads_as_we_do() {
        for text in ["*a, [b](c)*~~3*4 d~~", "a **~~#1~~**b"] {
            assert!(reads_otherwise_past_a_tilde(text), "{text:?}");
        }
        for text in [
            "**~~old~~** new",
            "~~*a*~~",
            "a *b* ~c~",
            "~~*(a)*~~ 3*4",
            "x_~y_",
        ] {
            assert!(!reads_otherwise_past_a_tilde(text), "{text:?}");
        }
    }

    #[test]
    fn a_formula_that_takes_in_markdown_is_told_from_one_that_does_not() {
        for text in ["![a $5](p.png) **$b**", "**1) $5 a** *$x$*"] {
            assert!(reads_otherwise_without_formulas(text), "{text:?}");
        }
        for text in [
            "$x^2$ and **$a_1 + b_2$**",
            "$$\\sum_{i} x_i$$ [a](u)",
            "$5 and $6",
        ] {
            assert!(!reads_otherwise_without_formulas(text), "{text:?}");
        }
    }

    #[test]
    fn a_sign_between_brackets_that_make_a_link_is_told_from_one_that_does_not() {
        let sign = || Piece::Single(Mark::new(1, MarkKind::FOOTNOTE_SIGN));
        let around = |before: &str, after: &str| {
            sign_in_a_link(&[
                Piece::Text(before.into()),
                sign(),
                Piece::Text(after.into()),
            ])
        };
        for (before, after) in [("[", "](u)"), ("[a ", " b][r]"), ("[[", "] c](u)")] {
            assert!(around(before, after), "{before} {after}");
        }
        for (before, after) in [("[a] ", " [b](u)"), ("", "](u)"), ("[", "] (u)")] {
            assert!(!around(before, after), "{before} {after}");
        }
        assert!(!sign_in_a_link(&[
            Piece::Text("[".into()),
            Piece::Start(Mark::new(2, MarkKind::LINK)),
            Piece::End(2),
            sign(),
            Piece::Text("](u)".into()),
        ]));
    }

    #[test]
    fn one_tag_is_told_from_an_address_and_from_words_with_a_tag() {
        for tag in ["<br>", "</sup>", "<br />", "<a href=u>"] {
            assert!(is_one_tag(tag), "{tag}");
        }
        for other in ["<http://a.b>", "<br> u", "<a>x</a>", "< br>", "<1>", "a"] {
            assert!(!is_one_tag(other), "{other}");
        }
    }

    #[test]
    fn rows_of_dashes_with_bars_or_colons_could_make_a_table() {
        for row in ["|---|", "-|", ":--", "> | --- |", "   :-: "] {
            assert!(is_delimiter_row(row), "{row}");
        }
        for other in ["---", "- - -", "|", "a |-", "| : |", ""] {
            assert!(!is_delimiter_row(other), "{other}");
        }
    }
}
