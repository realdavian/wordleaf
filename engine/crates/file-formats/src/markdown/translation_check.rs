//! Whether a translation can be written, and the small changes that make it so. A translation may come
//! back with marks missing, doubled, invented or crossed, and with anything at all in its text.

use std::collections::{BTreeSet, HashMap};

use document_model::{MarkKind, MarkProblem, MarkedText, Piece};
use unicode_segmentation::UnicodeSegmentation;

use super::addresses::{ends_www, is_www, may_come_before_www};
use super::characters::{is_in_a_word, is_letter, is_mark, is_sign};
use super::markup::singles;
use super::outline::{Shape, Slot, SourceMark};
use super::scripts::between_lines;

/// A translation that can be written.
pub(super) struct Checked {
    pub(super) text: MarkedText,
    /// The formatting that could not be kept.
    pub(super) lost: Vec<MarkKind>,
}

/// Why the original has to be kept, in a sentence.
type Refused = String;

pub(super) fn check(slot: &Slot, translation: &MarkedText) -> Result<Checked, Refused> {
    let broken = broken_pairs(slot, translation)?;
    // Bare text inside the words of a link is not an address to GitHub, and outside them it is a link.
    if addresses_in_links(&slot.text, &slot.marks) != addresses_in_links(translation, &slot.marks) {
        return Err(
            "The translation moved an address into or out of the words of a link, so the original \
             is kept."
                .into(),
        );
    }
    if !tags_in_order(&slot.marks, translation) {
        return Err(
            "The translation put HTML tags in another order, which would break them, so the \
             original is kept."
                .into(),
        );
    }
    let lost = slot
        .marks
        .iter()
        .zip(&broken)
        .filter(|(_, broken)| **broken)
        .map(|(mark, _)| mark.kind.clone())
        .collect();
    let mut line = Line::of(translation, &broken);
    let mut checked = Checked {
        text: MarkedText::default(),
        lost,
    };
    line.tidy(slot, &mut checked.lost);
    line.check_link_texts(&slot.marks)?;
    let has_words = line.texts.iter().any(|text| !text.trim().is_empty());
    if !has_words {
        return Err("The translation has no text, so the original is kept.".into());
    }
    checked.text = line.join();
    Ok(checked)
}

/// Elements of HTML that have no closing tag.
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// The name of the element that a tag opens or closes, with whether it closes it. `None` for a tag that
/// does neither.
fn element_of(tag: &str) -> Option<(String, bool)> {
    let inside = tag.strip_prefix('<')?;
    let closes = inside.starts_with('/');
    let name: String = inside[usize::from(closes)..]
        .chars()
        .take_while(|&c| c.is_ascii_alphanumeric() || c == '-')
        .collect::<String>()
        .to_ascii_lowercase();
    let is_alone = VOID.contains(&name.as_str()) || tag.trim_end_matches('>').ends_with('/');
    let is_named = name.starts_with(|c: char| c.is_ascii_alphabetic());
    (is_named && !is_alone).then_some((name, closes))
}

/// The opening tags of a text that a closing tag answers, as the numbers of the two marks.
fn tag_pairs(marks: &[SourceMark]) -> Vec<(u32, u32)> {
    let mut open: Vec<(String, u32)> = Vec::new();
    // How many of each name are open, so that the end of one that isn't needs no search.
    let mut open_of: HashMap<String, usize> = HashMap::new();
    let mut pairs = Vec::new();
    for (mark, number) in marks.iter().zip(1..) {
        let Shape::Single(single) = &mark.shape else {
            continue;
        };
        if mark.kind != MarkKind::TAG {
            continue;
        }
        let Some((name, closes)) = element_of(&single.content) else {
            continue;
        };
        if !closes {
            *open_of.entry(name.clone()).or_default() += 1;
            open.push((name, number));
        } else if open_of.get(&name).is_some_and(|&count| count > 0) {
            // What was opened after it and not closed is closed with it.
            while let Some((opened, start)) = open.pop() {
                if let Some(count) = open_of.get_mut(&opened) {
                    *count -= 1;
                }
                if opened == name {
                    pairs.push((start, number));
                    break;
                }
            }
        }
    }
    pairs
}

/// Whether every pair of tags still opens before it closes, and no two of them cross.
fn tags_in_order(marks: &[SourceMark], translation: &MarkedText) -> bool {
    let pairs = tag_pairs(marks);
    if pairs.is_empty() {
        return true;
    }
    let positions: HashMap<u32, usize> = translation
        .pieces()
        .iter()
        .enumerate()
        .filter_map(|(at, piece)| match piece {
            Piece::Single(mark) => Some((mark.number, at)),
            _ => None,
        })
        .collect();
    let mut spans: Vec<(usize, usize)> = pairs
        .iter()
        .filter_map(|(open, close)| Some((*positions.get(open)?, *positions.get(close)?)))
        .collect();
    if spans.iter().any(|&(open, close)| open > close) {
        return false;
    }
    spans.sort_unstable();
    // The ends of the pairs that are open where the next one begins.
    let mut open: Vec<usize> = Vec::new();
    spans.into_iter().all(|(begins, ends)| {
        while open.last().is_some_and(|&last| last < begins) {
            open.pop();
        }
        let inside = open.last().is_none_or(|&last| ends < last);
        open.push(ends);
        inside
    })
}

/// The kind of the mark that a piece begins, ends or is.
fn mark_of(piece: &Piece, marks: &[SourceMark]) -> Option<MarkKind> {
    let number = match piece {
        Piece::Start(mark) | Piece::Single(mark) => mark.number,
        Piece::End(number) => *number,
        Piece::Text(_) => return None,
    };
    Some(mark_at(marks, number)?.1.kind.clone())
}

/// The addresses that stand in the words of a link. The links must be whole.
fn addresses_in_links(text: &MarkedText, marks: &[SourceMark]) -> BTreeSet<u32> {
    let mut inside = false;
    let mut found = BTreeSet::new();
    for piece in text.pieces() {
        let is_link = |number| {
            mark_at(marks, number).is_some_and(|(_, mark)| matches!(mark.shape, Shape::Link(_)))
        };
        match piece {
            Piece::Start(mark) if is_link(mark.number) => inside = true,
            Piece::End(number) if is_link(*number) => inside = false,
            Piece::Single(mark) if inside && mark.kind == MarkKind::ADDRESS => {
                found.insert(mark.number);
            }
            _ => {}
        }
    }
    found
}

fn mark_at(marks: &[SourceMark], number: u32) -> Option<(usize, &SourceMark)> {
    let position = (number as usize).checked_sub(1)?;
    Some((position, marks.get(position)?))
}

/// Which pairs of formatting cannot be kept, because one half is missing or they cross another pair.
/// Anything else that is wrong with the marks refuses the translation. The marks are checked as in every
/// file type; what only Markdown knows is that a link holds no link.
fn broken_pairs(slot: &Slot, translation: &MarkedText) -> Result<Vec<bool>, Refused> {
    let found = document_model::broken_pairs(&slot.text, translation)
        .map_err(|problem| problem.to_string())?;
    let broken: Vec<bool> = (1..)
        .take(slot.marks.len())
        .map(|number| found.contains(&number))
        .collect();

    let is_link = |number: u32| {
        mark_at(&slot.marks, number).is_some_and(|(_, mark)| matches!(mark.shape, Shape::Link(_)))
    };
    let mut inside_link = false;
    for piece in translation.pieces() {
        match piece {
            Piece::Start(mark) if is_link(mark.number) => {
                if inside_link {
                    return Err(
                        "The translation put a link mark inside another, so the original is kept."
                            .into(),
                    );
                }
                inside_link = true;
            }
            Piece::End(number) if is_link(*number) => inside_link = false,
            _ => {}
        }
    }
    if found.iter().any(|&number| is_link(number)) {
        return Err(MarkProblem::Broken(MarkKind::LINK).to_string());
    }
    Ok(broken)
}

/// A text as its marks and the words before, between and after them: `texts` is one longer than `marks`.
struct Line {
    texts: Vec<String>,
    marks: Vec<Piece>,
}

impl Line {
    fn of(translation: &MarkedText, broken: &[bool]) -> Self {
        let mut line = Self {
            texts: vec![String::new()],
            marks: Vec::new(),
        };
        for piece in translation.pieces() {
            let number = match piece {
                Piece::Text(text) => {
                    let last = line.texts.len() - 1;
                    add_as_one_line(&mut line.texts[last], text);
                    continue;
                }
                Piece::Start(mark) | Piece::Single(mark) => mark.number,
                Piece::End(number) => *number,
            };
            if !broken[number as usize - 1] {
                line.marks.push(piece.clone());
                line.texts.push(String::new());
            }
        }
        line
    }

    fn join(self) -> MarkedText {
        let mut pieces = Vec::with_capacity(self.texts.len() + self.marks.len());
        let mut marks = self.marks.into_iter();
        for text in self.texts {
            pieces.push(Piece::Text(text));
            pieces.extend(marks.next());
        }
        pieces.into()
    }

    /// Moves spaces and punctuation to where Markdown can have them.
    fn tidy(&mut self, slot: &Slot, lost: &mut Vec<MarkKind>) {
        let marks = &slot.marks;
        for at in 0..self.marks.len() {
            if self.is_line_break(at, marks) {
                let length = self.texts[at].trim_end().len();
                self.texts[at].truncate(length);
                self.texts[at + 1] = self.texts[at + 1].trim_start().into();
            }
        }
        self.move_spaces_out(marks);
        self.keep_characters_whole();
        self.drop_empty_formatting(marks, lost);
        self.move_punctuation_out(marks);
        // What was behind a sign that has moved may be a space.
        self.move_spaces_out(marks);
        self.drop_empty_formatting(marks, lost);
        let first = self.texts[0].len() - self.texts[0].trim_ascii_start().len();
        self.texts[0].drain(..first);
        if let Some(last) = self.texts.last_mut() {
            last.truncate(last.trim_ascii_end().len());
        }
        self.keep_code_apart(marks);
        self.keep_web_addresses_apart(slot);
    }

    /// Spaces just inside a pair of formatting go outside it: the innermost pair first.
    fn move_spaces_out(&mut self, marks: &[SourceMark]) {
        for at in (0..self.marks.len()).rev() {
            if matches!(self.marks[at], Piece::Start(_)) && self.is_formatting(at, marks) {
                let spaces = self.texts[at + 1].len() - self.texts[at + 1].trim_start().len();
                let moved: String = self.texts[at + 1].drain(..spaces).collect();
                self.texts[at].push_str(&moved);
            }
        }
        for at in 0..self.marks.len() {
            if matches!(self.marks[at], Piece::End(_)) && self.is_formatting(at, marks) {
                let length = self.texts[at].trim_end().len();
                let moved = self.texts[at].split_off(length);
                self.texts[at + 1].insert_str(0, &moved);
            }
        }
    }

    /// A pair never begins or ends inside a character as a reader sees it, such as between a letter and the
    /// sign of its vowel: what belongs to the character before the pair's mark goes before the mark.
    fn keep_characters_whole(&mut self) {
        for at in 0..self.marks.len() {
            if matches!(self.marks[at], Piece::Single(_)) {
                continue;
            }
            // The words before the mark, past other ends and beginnings of pairs.
            let Some(base) = (0..=at)
                .rev()
                .take_while(|&k| k == at || !matches!(self.marks[k], Piece::Single(_)))
                .find(|&k| !self.texts[k].is_empty())
            else {
                continue;
            };
            let Some(last) = self.texts[base].graphemes(true).next_back() else {
                continue;
            };
            if begins_after_a_mark(last, &self.texts[at + 1]) {
                continue;
            }
            let joined = format!("{last}{}", self.texts[at + 1]);
            let whole = joined.graphemes(true).next().map_or(0, str::len);
            let continued = whole.saturating_sub(last.len());
            let moved: String = self.texts[at + 1].drain(..continued).collect();
            self.texts[base].push_str(&moved);
        }
    }

    fn kind_at(&self, at: usize, marks: &[SourceMark]) -> Option<MarkKind> {
        mark_of(&self.marks[at], marks)
    }

    fn is_formatting(&self, at: usize, marks: &[SourceMark]) -> bool {
        self.kind_at(at, marks)
            .is_some_and(|kind| kind.is_formatting())
    }

    fn is_line_break(&self, at: usize, marks: &[SourceMark]) -> bool {
        self.kind_at(at, marks) == Some(MarkKind::LINE_BREAK)
    }

    /// Takes out each pair with nothing in it, and then what is empty for having lost it, in one pass.
    fn drop_empty_formatting(&mut self, marks: &[SourceMark], lost: &mut Vec<MarkKind>) {
        let mut texts = std::mem::take(&mut self.texts).into_iter();
        let mut kept_texts = vec![texts.next().unwrap_or_default()];
        for (mark, after) in std::mem::take(&mut self.marks).into_iter().zip(texts) {
            let nothing_since = kept_texts.last().is_some_and(String::is_empty);
            let closes_nothing = nothing_since
                && matches!(
                    (self.marks.last(), &mark),
                    (Some(Piece::Start(start)), Piece::End(number)) if start.number == *number
                );
            let kind = closes_nothing
                .then(|| mark_of(&mark, marks))
                .flatten()
                .filter(MarkKind::is_formatting);
            match kind {
                Some(kind) => {
                    lost.push(kind);
                    self.marks.pop();
                    kept_texts.pop();
                    if let Some(before) = kept_texts.last_mut() {
                        before.push_str(&after);
                    }
                }
                None => {
                    self.marks.push(mark);
                    kept_texts.push(after);
                }
            }
        }
        self.texts = kept_texts;
    }

    /// `是**“重要”**的` is not bold to Markdown: punctuation just inside a pair may not stand against a
    /// letter just outside it. So the punctuation goes outside, where it reads the same.
    fn move_punctuation_out(&mut self, marks: &[SourceMark]) {
        for at in 0..self.marks.len() {
            if !self.is_formatting(at, marks) {
                continue;
            }
            if matches!(self.marks[at], Piece::Start(_)) {
                while self.texts[at].ends_with(is_in_a_word) {
                    let first = self.texts[at + 1].graphemes(true).next();
                    let Some(length) = first
                        .filter(|first| first.starts_with(is_sign))
                        .map(str::len)
                    else {
                        break;
                    };
                    let moved: String = self.texts[at + 1].drain(..length).collect();
                    self.texts[at].push_str(&moved);
                }
            } else {
                while self.texts[at + 1].starts_with(is_in_a_word) {
                    // The side that meets the signs of formatting is its end.
                    let last = self.texts[at].graphemes(true).next_back();
                    let Some(length) = last.filter(|last| last.ends_with(is_sign)).map(str::len)
                    else {
                        break;
                    };
                    let start = self.texts[at].len() - length;
                    let moved = self.texts[at].split_off(start);
                    self.texts[at + 1].insert_str(0, &moved);
                }
            }
        }
    }

    /// Two pieces of code that touch would be read as one.
    fn keep_code_apart(&mut self, marks: &[SourceMark]) {
        for at in 1..self.marks.len() {
            if self.texts[at].is_empty()
                && self.kind_at(at - 1, marks) == Some(MarkKind::CODE)
                && self.kind_at(at, marks) == Some(MarkKind::CODE)
            {
                self.texts[at].push(' ');
            }
        }
    }

    /// GitHub makes a link of `www.…` only after a space, and ends it at one. An address with `http` or an
    /// `@` can be put between `<` and `>` instead, which the writing does. An address that the original
    /// held badly is left that way.
    fn keep_web_addresses_apart(&mut self, slot: &Slot) {
        let neighbours = Neighbours::of(&slot.text);
        for at in 0..self.marks.len() {
            let Piece::Single(mark) = &self.marks[at] else {
                continue;
            };
            let Some((_, source)) = mark_at(&slot.marks, mark.number) else {
                continue;
            };
            let Shape::Single(single) = &source.shape else {
                continue;
            };
            if single.markup.is_some() || !is_www(&single.content) {
                continue;
            }
            let (before, after) = neighbours.of_single(mark.number);
            let (words_after, more_after) = neighbours.after_single(mark.number);
            let touching = self.texts[at].chars().next_back();
            if before.is_none_or(may_come_before_www)
                && touching.is_some_and(|c| !may_come_before_www(c))
            {
                self.texts[at].push(' ');
            }
            // What did not end the address in the original is not pulled away from it.
            let ended = after.is_none() || ends_www(words_after, more_after);
            let following = &self.texts[at + 1];
            let nothing_there = after.is_none() && following.is_empty();
            if ended && !nothing_there && !ends_www(following, at + 1 < self.marks.len()) {
                self.texts[at + 1].insert(0, ' ');
            }
        }
    }

    /// A link that had words must still have some.
    fn check_link_texts(&self, marks: &[SourceMark]) -> Result<(), Refused> {
        let empty = self.marks.windows(2).enumerate().any(|(at, pair)| {
            matches!(
                (&pair[0], &pair[1]),
                (Piece::Start(mark), Piece::End(number)) if mark.number == *number
            ) && self.texts[at + 1].trim().is_empty()
                && self.kind_at(at, marks) == Some(MarkKind::LINK)
        });
        if empty {
            return Err(
                "The translation left a link without any text, so the original is kept.".into(),
            );
        }
        Ok(())
    }
}

/// The characters that touch each single mark of a text.
struct Neighbours<'a> {
    pieces: &'a [Piece],
    /// Where each single mark stands, by its number.
    singles: HashMap<u32, usize>,
}

impl<'a> Neighbours<'a> {
    fn of(text: &'a MarkedText) -> Self {
        let pieces = text.pieces();
        Self {
            pieces,
            singles: singles(pieces),
        }
    }

    /// The words that follow a single mark, and whether another mark follows them.
    fn after_single(&self, number: u32) -> (&'a str, bool) {
        let Some(&at) = self.singles.get(&number) else {
            return ("", false);
        };
        match self.pieces.get(at + 1) {
            Some(Piece::Text(words)) => (words, at + 2 < self.pieces.len()),
            next => ("", next.is_some()),
        }
    }

    fn of_single(&self, number: u32) -> (Option<char>, Option<char>) {
        let Some(&at) = self.singles.get(&number) else {
            return (None, None);
        };
        let words = |piece: Option<&'a Piece>| match piece {
            Some(Piece::Text(words)) => words.as_str(),
            _ => "",
        };
        let before = words(at.checked_sub(1).map(|before| &self.pieces[before]));
        let after = words(self.pieces.get(at + 1));
        (before.chars().next_back(), after.chars().next())
    }
}

/// A letter after a sign written on the letter before it, such as a consonant after a virama. Unicode
/// counts the two as one character, but a word may be set apart there, as before an ending.
fn begins_after_a_mark(before: &str, after: &str) -> bool {
    before.ends_with(is_mark) && after.starts_with(is_letter)
}

/// Adds text to a line. Ends of lines become what joins two lines, and control characters go.
fn add_as_one_line(line: &mut String, text: &str) {
    let mut ended = false;
    for (at, c) in text.char_indices() {
        if matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        ) {
            ended = true;
        } else if !c.is_control() || c == '\t' {
            if ended && !c.is_whitespace() && !line.ends_with(char::is_whitespace) {
                line.push_str(between_lines(line.chars().next_back(), &text[at..]));
            }
            ended = false;
            line.push(c);
        }
    }
    if ended && !line.ends_with(char::is_whitespace) {
        line.push(' ');
    }
}
