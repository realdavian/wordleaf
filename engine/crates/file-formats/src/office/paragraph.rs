//! A paragraph of an Office file: from its runs to texts with marks, and from translations back to runs.
//!
//! Runs that look alike are one text to the translator, however often the file cuts them. The look that most
//! of a text has is written without a mark, so that only what stands out in it, such as a bold word, is one.
//! A tab divides a paragraph into texts of their own, as what stands behind one stands somewhere else.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use document_model::{Mark, MarkKind, MarkedText, Piece, broken_pairs};

use super::xml::{Chunk, Xml};

/// What a paragraph is made of, in order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Item {
    Text {
        text: String,
        /// Which of the looks of the paragraph it has.
        look: usize,
        /// The runs it comes from.
        xml: Xml,
    },
    /// Where something begins that has words inside, such as a link.
    Open {
        kind: MarkKind,
        xml: Xml,
    },
    Close {
        xml: Xml,
    },
    /// Something that stands among the words and is not translated, such as a formula.
    Thing {
        kind: MarkKind,
        shows: String,
        xml: Xml,
    },
    /// Something that takes no room among the words, such as a bookmark.
    Unseen {
        side: Side,
        xml: Xml,
    },
    /// What divides the paragraph into texts, such as a tab.
    Divider {
        xml: Xml,
    },
}

/// Which side of a text something unseen belongs to when nothing beside it says more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Start,
    End,
}

/// How the letters of a run look.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Look {
    /// The same for runs that look alike.
    pub(crate) key: String,
    /// What sets it apart, the first that is true of it counting most.
    pub(crate) is_link: bool,
    pub(crate) is_bold: bool,
    pub(crate) is_italic: bool,
    pub(crate) is_underlined: bool,
    pub(crate) is_struck_out: bool,
    /// Above or below the line.
    pub(crate) is_raised: bool,
    /// Where the original has the properties of such a run.
    pub(crate) properties: Option<Range<usize>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Paragraph {
    pub(crate) items: Vec<Item>,
    pub(crate) looks: Vec<Look>,
}

/// The looks of a paragraph as they are found, each with the letters of the longest run that has it.
#[derive(Debug, Default)]
pub(crate) struct Looks(Vec<(Look, usize)>);

impl Looks {
    /// The number of a look, for a run of so many letters. What does not make a difference between two looks,
    /// such as the font, is taken from the longest run.
    pub(crate) fn number(&mut self, look: Look, letters: usize) -> usize {
        match self.0.iter().position(|(known, _)| known.key == look.key) {
            Some(number) => {
                if self.0[number].1 < letters {
                    self.0[number] = (look, letters);
                }
                number
            }
            None => {
                self.0.push((look, letters));
                self.0.len() - 1
            }
        }
    }
}

/// Raised text with a word of this many letters is translated; anything shorter is a sign, such as the 2 of a
/// square metre.
const LETTERS_OF_A_RAISED_WORD: usize = 4;

/// The fewest underlined spaces that are a line to write on and not the space between two words.
const SPACES_OF_A_BLANK: usize = 3;

impl Paragraph {
    pub(crate) fn new(items: Vec<Item>, looks: Looks) -> Self {
        let mut paragraph = Self {
            items: Vec::new(),
            looks: looks.0.into_iter().map(|(look, _)| look).collect(),
        };
        let items = paragraph.with_raised_signs(joined(items));
        let items = paragraph.with_blanks(items);
        let items = joined(paragraph.with_looks_of_spaces(items));
        paragraph.items = with_wordless_inside(items);
        paragraph
    }

    /// "19th" with raised letters is a word like any other; the 2 of "m²" stays as it is.
    fn with_raised_signs(&self, items: Vec<Item>) -> Vec<Item> {
        let mut settled: Vec<Item> = Vec::with_capacity(items.len());
        for item in items {
            let Item::Text { text, look, xml } = item else {
                settled.push(item);
                continue;
            };
            let has_word = text
                .split(|c: char| !c.is_alphabetic())
                .any(|word| word.chars().count() >= LETTERS_OF_A_RAISED_WORD);
            if !self.looks[look].is_raised || has_word || text.trim().is_empty() {
                settled.push(Item::Text { text, look, xml });
                continue;
            }
            let before = match settled.last() {
                Some(Item::Text { text, look, .. }) => {
                    Some((text.ends_with(|c: char| c.is_ascii_digit()), *look))
                }
                _ => None,
            };
            let is_ending = text.trim().chars().all(char::is_alphabetic);
            settled.push(match before {
                Some((true, look)) if is_ending => Item::Text { text, look, xml },
                _ => Item::Thing {
                    kind: MarkKind::FORMULA,
                    shows: text,
                    xml,
                },
            });
        }
        settled
    }

    /// A row of underlined spaces is a line to write on.
    fn with_blanks(&self, items: Vec<Item>) -> Vec<Item> {
        items
            .into_iter()
            .map(|item| match item {
                Item::Text { text, look, xml }
                    if self.looks[look].is_underlined
                        && text.trim().is_empty()
                        && text.chars().count() >= SPACES_OF_A_BLANK =>
                {
                    Item::Thing {
                        kind: MarkKind::new("blank"),
                        shows: String::new(),
                        xml,
                    }
                }
                item => item,
            })
            .collect()
    }

    /// Nobody sees how a space looks, so it is given the look of the text before it, or after it.
    fn with_looks_of_spaces(&self, mut items: Vec<Item>) -> Vec<Item> {
        let is_space = |item: &Item| matches!(item, Item::Text { text, .. } if text.chars().all(|c| c.is_whitespace()));
        let look_of = |item: Option<&Item>| match item {
            Some(Item::Text { look, .. }) => Some(*look),
            _ => None,
        };
        for at in 0..items.len() {
            if !is_space(&items[at]) {
                continue;
            }
            let before = at.checked_sub(1).and_then(|at| look_of(items.get(at)));
            let beside = before.or_else(|| look_of(items.get(at + 1)));
            if let (Some(beside), Item::Text { look, .. }) = (beside, &mut items[at]) {
                *look = beside;
            }
        }
        items
    }

    /// The texts of the paragraph that have words in them, in order.
    pub(crate) fn texts(&self) -> Vec<TextOfParagraph> {
        let mut texts = Vec::new();
        let mut start = 0;
        for (at, divides) in self.dividers().into_iter().enumerate() {
            if divides {
                texts.extend(self.text(start..at));
                start = at + 1;
            }
        }
        texts.extend(self.text(start..self.items.len()));
        texts
    }

    /// For each item, whether it divides the paragraph: a divider, or the ends of what has one inside.
    fn dividers(&self) -> Vec<bool> {
        let mut divides = vec![false; self.items.len()];
        let mut open: Vec<(usize, bool)> = Vec::new();
        for (at, item) in self.items.iter().enumerate() {
            match item {
                Item::Open { .. } => open.push((at, false)),
                Item::Close { .. } => {
                    let Some((start, has_divider)) = open.pop() else {
                        divides[at] = true;
                        continue;
                    };
                    if has_divider {
                        divides[start] = true;
                        divides[at] = true;
                        if let Some((_, has_divider)) = open.last_mut() {
                            *has_divider = true;
                        }
                    }
                }
                Item::Divider { .. } => {
                    divides[at] = true;
                    if let Some((_, has_divider)) = open.last_mut() {
                        *has_divider = true;
                    }
                }
                _ => {}
            }
        }
        for (start, _) in open {
            divides[start] = true;
        }
        divides
    }

    /// Without what stands at the edges and has no part in the sentence, such as the sign of a footnote behind
    /// its last word. `None` when there is nothing to translate.
    fn text(&self, mut range: Range<usize>) -> Option<TextOfParagraph> {
        loop {
            let (first, last) = (
                self.items.get(range.start),
                self.items.get(range.end.wrapping_sub(1)),
            );
            if range.is_empty() {
                return None;
            }
            if first.is_some_and(stands_apart) {
                range.start += 1;
            } else if last.is_some_and(stands_apart) {
                range.end -= 1;
            } else if matches!(first, Some(Item::Open { .. }))
                && self.closing(range.start) == Some(range.end - 1)
            {
                range = range.start + 1..range.end - 1;
            } else {
                break;
            }
        }
        let mut filling = Filling::new(self, range.clone());
        filling.fill(range.clone(), None);
        let (spaces, text) = without_spaces_around(filling.pieces.into());
        let plain = text.plain_text();
        if !text.has_letters() || is_address(plain.trim()) {
            return None;
        }
        Some(TextOfParagraph {
            place: range,
            text,
            spaces,
            marks: filling.marks,
            look: filling.look,
            unseen: filling.unseen,
        })
    }

    /// Where the item that begins at `open` ends.
    fn closing(&self, open: usize) -> Option<usize> {
        let mut depth = 0_usize;
        for (at, item) in self.items.iter().enumerate().skip(open) {
            match item {
                Item::Open { .. } => depth += 1,
                Item::Close { .. } => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(at);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The look that most letters of a range have, not counting what stands inside links and the like.
    fn main_look(&self, range: Range<usize>) -> Option<usize> {
        let mut letters: HashMap<usize, usize> = HashMap::new();
        let mut depth = 0_usize;
        for item in &self.items[range] {
            match item {
                Item::Open { .. } => depth += 1,
                Item::Close { .. } => depth = depth.saturating_sub(1),
                Item::Text { text, look, .. } if depth == 0 => {
                    *letters.entry(*look).or_default() +=
                        1 + 8 * text.chars().filter(|c| c.is_alphanumeric()).count();
                }
                _ => {}
            }
        }
        letters
            .into_iter()
            .max_by_key(|&(look, letters)| (letters, std::cmp::Reverse(look)))
            .map(|(look, _)| look)
    }
}

/// A text without the spaces at its ends, and these.
fn without_spaces_around(text: MarkedText) -> ([String; 2], MarkedText) {
    let mut pieces: Vec<Piece> = text.into();
    let mut spaces = [String::new(), String::new()];
    if let Some(Piece::Text(first)) = pieces.first_mut() {
        let words = first.trim_start();
        spaces[0] = first[..first.len() - words.len()].into();
        *first = words.into();
    }
    if let Some(Piece::Text(last)) = pieces.last_mut() {
        let words = last.trim_end();
        spaces[1] = last[words.len()..].into();
        *last = words.into();
    }
    (spaces, pieces.into())
}

/// Whether an item at the edge of a text is no part of its sentence.
fn stands_apart(item: &Item) -> bool {
    match item {
        Item::Text { text, .. } => text.trim().is_empty(),
        Item::Thing { kind, .. } => {
            [
                MarkKind::FOOTNOTE_SIGN,
                MarkKind::PICTURE,
                MarkKind::LINE_BREAK,
            ]
            .contains(kind)
                || kind.name() == "symbol"
        }
        Item::Unseen { .. } => true,
        Item::Open { .. } | Item::Close { .. } | Item::Divider { .. } => false,
    }
}

/// An address on the web or of a mailbox, and nothing else.
fn is_address(text: &str) -> bool {
    !text.contains(char::is_whitespace)
        && (text.contains("://")
            || text.starts_with("www.")
            || text
                .split_once('@')
                .is_some_and(|(name, host)| !name.is_empty() && host.contains('.')))
}

/// Joins texts that stand side by side and look alike.
fn joined(items: Vec<Item>) -> Vec<Item> {
    let mut joined: Vec<Item> = Vec::with_capacity(items.len());
    for item in items {
        match (joined.last_mut(), item) {
            (
                Some(Item::Text { text, look, xml }),
                Item::Text {
                    text: more,
                    look: same,
                    xml: runs,
                },
            ) if *look == same => {
                text.push_str(&more);
                xml.extend(runs);
            }
            (_, item) => joined.push(item),
        }
    }
    joined
}

/// Makes one thing of a link or a field that has no words inside, such as "[12]", or only an address.
fn with_wordless_inside(items: Vec<Item>) -> Vec<Item> {
    let mut settled: Vec<Item> = Vec::with_capacity(items.len());
    let mut open: Vec<usize> = Vec::new();
    for item in items {
        let is_end = matches!(item, Item::Close { .. });
        if matches!(item, Item::Open { .. }) {
            open.push(settled.len());
        }
        settled.push(item);
        if !is_end {
            continue;
        }
        let Some(start) = open.pop() else {
            continue;
        };
        let inside = &settled[start..];
        let shows: String = inside
            .iter()
            .map(|item| match item {
                Item::Text { text, .. } => text.as_str(),
                Item::Thing { shows, .. } => shows,
                _ => "",
            })
            .collect();
        let words: String = inside
            .iter()
            .map(|item| match item {
                Item::Text { text, .. } => text.as_str(),
                _ => "",
            })
            .collect();
        let has_words = words.contains(char::is_alphabetic) && !is_address(words.trim());
        if has_words
            || inside
                .iter()
                .any(|item| matches!(item, Item::Divider { .. }))
        {
            continue;
        }
        let kind = match &settled[start] {
            Item::Open { kind, .. } => kind.clone(),
            _ => continue,
        };
        let xml = settled
            .drain(start..)
            .flat_map(Item::into_xml)
            .collect::<Xml>();
        settled.push(if shows.trim().is_empty() {
            Item::Unseen {
                side: Side::Start,
                xml,
            }
        } else {
            Item::Thing { kind, shows, xml }
        });
    }
    settled
}

impl Item {
    pub(crate) fn into_xml(self) -> Xml {
        match self {
            Self::Text { xml, .. }
            | Self::Open { xml, .. }
            | Self::Close { xml }
            | Self::Thing { xml, .. }
            | Self::Unseen { xml, .. }
            | Self::Divider { xml } => xml,
        }
    }

    fn xml(&self) -> &Xml {
        match self {
            Self::Text { xml, .. }
            | Self::Open { xml, .. }
            | Self::Close { xml }
            | Self::Thing { xml, .. }
            | Self::Unseen { xml, .. }
            | Self::Divider { xml } => xml,
        }
    }

    /// What a reader sees of it as text.
    pub(crate) fn shows(&self) -> &str {
        match self {
            Self::Text { text, .. } => text,
            Self::Thing { shows, .. } => shows,
            _ => "",
        }
    }
}

/// One text of a paragraph, with what is needed to write it again.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextOfParagraph {
    /// The items it takes the place of.
    place: Range<usize>,
    pub(crate) text: MarkedText,
    /// What stood before and behind the text: a translation would lose them.
    spaces: [String; 2],
    /// What the marks stand for, from mark 1.
    marks: Vec<Marked>,
    /// The look without a mark.
    look: usize,
    unseen: Vec<(Anchor, usize)>,
}

impl TextOfParagraph {
    /// What a mark stands for.
    fn mark(&self, number: u32) -> Option<&Marked> {
        self.marks
            .get(usize::try_from(number).ok()?.checked_sub(1)?)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Marked {
    Thing(usize),
    /// A pair that something stands around, such as a link, and the look of the words in it.
    Around {
        open: usize,
        close: usize,
        look: usize,
    },
    Look(usize),
}

/// Where something unseen goes in a translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Anchor {
    Start,
    Before(End),
    After(End),
    End,
}

/// A single mark, or one end of a pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum End {
    Beginning(u32),
    Closing(u32),
}

/// Puts the pieces of a text together.
struct Filling<'p> {
    paragraph: &'p Paragraph,
    pieces: Vec<Piece>,
    marks: Vec<Marked>,
    look: usize,
    unseen: Vec<(Anchor, usize)>,
    /// The ends of marks by the item they stand for.
    ends: HashMap<usize, End>,
}

impl<'p> Filling<'p> {
    fn new(paragraph: &'p Paragraph, range: Range<usize>) -> Self {
        let first = paragraph.items[range.clone()]
            .iter()
            .find_map(|item| match item {
                Item::Text { look, .. } => Some(*look),
                _ => None,
            });
        Self {
            paragraph,
            pieces: Vec::new(),
            marks: Vec::new(),
            look: paragraph.main_look(range).or(first).unwrap_or_default(),
            unseen: Vec::new(),
            ends: HashMap::new(),
        }
    }

    fn mark(&mut self, marked: Marked) -> u32 {
        self.marks.push(marked);
        u32::try_from(self.marks.len()).unwrap_or(u32::MAX)
    }

    /// `around` is the look outside when this is the inside of something.
    fn fill(&mut self, range: Range<usize>, around: Option<usize>) {
        let paragraph = self.paragraph;
        let main = paragraph
            .main_look(range.clone())
            .or(around)
            .unwrap_or(self.look);
        // The pair that is open, and its look.
        let mut open: Option<(u32, usize)> = None;
        // Spaces that may turn out to stand behind the pair.
        let mut spaces = String::new();
        let mut at = range.start;
        while at < range.end {
            let item = &paragraph.items[at];
            if let Item::Unseen { .. } = item {
                at += 1;
                continue;
            }
            let look = match item {
                Item::Text { look, .. } => Some(*look).filter(|look| *look != main),
                _ => None,
            };
            if open.is_some_and(|(_, now)| look != Some(now)) {
                if let Some((number, _)) = open.take() {
                    self.pieces.push(Piece::End(number));
                }
                self.pieces.push(Piece::Text(std::mem::take(&mut spaces)));
            }
            match item {
                Item::Text { text, .. } => match look {
                    None => self.pieces.push(Piece::Text(text.clone())),
                    Some(look) => {
                        self.pieces.push(Piece::Text(std::mem::take(&mut spaces)));
                        let mut text = text.as_str();
                        if open.is_none() {
                            let words = text.trim_start();
                            self.pieces
                                .push(Piece::Text(text[..text.len() - words.len()].into()));
                            text = words;
                            let number = self.mark(Marked::Look(look));
                            self.pieces
                                .push(Piece::Start(Mark::new(number, self.kind_of(look, main))));
                            open = Some((number, look));
                        }
                        let words = text.trim_end();
                        self.pieces.push(Piece::Text(words.into()));
                        spaces = text[words.len()..].into();
                    }
                },
                Item::Thing { kind, shows, .. } => {
                    let number = self.mark(Marked::Thing(at));
                    self.ends.insert(at, End::Beginning(number));
                    self.pieces.push(Piece::Single(
                        Mark::new(number, kind.clone()).showing(shows.trim()),
                    ));
                }
                Item::Open { kind, .. } => {
                    if let Some(close) = paragraph.closing(at).filter(|close| *close < range.end) {
                        let inside = at + 1..close;
                        let look = paragraph.main_look(inside.clone()).unwrap_or(main);
                        let number = self.mark(Marked::Around {
                            open: at,
                            close,
                            look,
                        });
                        self.ends.insert(at, End::Beginning(number));
                        self.ends.insert(close, End::Closing(number));
                        self.pieces
                            .push(Piece::Start(Mark::new(number, kind.clone())));
                        self.fill(inside, Some(main));
                        self.pieces.push(Piece::End(number));
                        at = close;
                    }
                }
                Item::Unseen { .. } | Item::Close { .. } | Item::Divider { .. } => {}
            }
            at += 1;
        }
        if let Some((number, _)) = open {
            self.pieces.push(Piece::End(number));
            self.pieces.push(Piece::Text(spaces));
        }
        self.find_places_of_unseen(range);
    }

    /// Something unseen stays beside the mark it stands beside: the bookmark around "Figure 3" ends behind the
    /// 3 also in the translation.
    fn find_places_of_unseen(&mut self, range: Range<usize>) {
        let items = &self.paragraph.items;
        for at in range.clone() {
            let Item::Unseen { side, .. } = &items[at] else {
                continue;
            };
            if self.unseen.iter().any(|(_, known)| *known == at) {
                continue;
            }
            let is_unseen = |at: &usize| matches!(items[*at], Item::Unseen { .. });
            let before = (range.start..at).rev().find(|at| !is_unseen(at));
            let after = (at + 1..range.end).find(|at| !is_unseen(at));
            let before = before
                .and_then(|at| self.ends.get(&at))
                .map(|end| Anchor::After(*end));
            let after = after
                .and_then(|at| self.ends.get(&at))
                .map(|end| Anchor::Before(*end));
            let anchor = match side {
                Side::Start => after.or(before).unwrap_or(Anchor::Start),
                Side::End => before.or(after).unwrap_or(Anchor::End),
            };
            self.unseen.push((anchor, at));
        }
    }

    /// What sets a look apart from the main one.
    fn kind_of(&self, look: usize, main: usize) -> MarkKind {
        let (look, main) = (&self.paragraph.looks[look], &self.paragraph.looks[main]);
        for (is_so, was_so, kind) in [
            (look.is_link, main.is_link, MarkKind::LINK),
            (look.is_bold, main.is_bold, MarkKind::BOLD),
            (look.is_italic, main.is_italic, MarkKind::ITALIC),
            (look.is_underlined, main.is_underlined, MarkKind::UNDERLINED),
            (look.is_struck_out, main.is_struck_out, MarkKind::STRUCK_OUT),
        ] {
            if is_so && !was_so {
                return kind;
            }
        }
        MarkKind::FORMATTED
    }
}

/// A translation that can be written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Checked {
    text: MarkedText,
    /// What it lost, in a sentence.
    pub(crate) lost: Option<String>,
}

impl Checked {
    pub(crate) fn text(&self) -> &MarkedText {
        &self.text
    }
}

/// Whether a translation can be written in the place of an original, or a sentence that says why not.
pub(crate) fn checked(original: &MarkedText, translation: &MarkedText) -> Result<Checked, String> {
    if !translation.has_letters() && !translation.plain_text().contains(char::is_numeric) {
        return Err("The translation is empty, so the original is kept.".into());
    }
    let broken = broken_pairs(original, translation).map_err(|problem| problem.to_string())?;
    let is_whole = |piece: &&Piece| match piece {
        Piece::Start(mark) => !broken.contains(&mark.number),
        Piece::End(number) => !broken.contains(number),
        _ => true,
    };
    let text: Vec<Piece> = translation
        .pieces()
        .iter()
        .filter(is_whole)
        .cloned()
        .collect();
    Ok(Checked {
        text: text.into(),
        lost: lost(original, &broken),
    })
}

fn lost(original: &MarkedText, broken: &BTreeSet<u32>) -> Option<String> {
    let kinds: Vec<&MarkKind> = original
        .pieces()
        .iter()
        .filter_map(|piece| match piece {
            Piece::Start(mark) | Piece::Single(mark) => Some(mark),
            _ => None,
        })
        .filter(|mark| broken.contains(&mark.number))
        .map(|mark| &mark.kind)
        .collect();
    let what = if kinds.contains(&&MarkKind::LINK) {
        "a link"
    } else if kinds.iter().any(|kind| **kind != MarkKind::LINE_BREAK) {
        "some of the formatting, such as bold words"
    } else if !kinds.is_empty() {
        "a line break"
    } else {
        return None;
    };
    Some(format!("The translation lost {what}."))
}

impl Paragraph {
    /// The items with translations in the places of some texts. `run` writes a run of a text in one of the
    /// looks.
    pub(crate) fn written(
        &self,
        translated: &[(&TextOfParagraph, Checked)],
        run: &dyn Fn(&str, usize) -> String,
    ) -> Xml {
        let mut xml = Xml::new();
        let mut at = 0;
        for (text, translation) in translated {
            self.copy(at..text.place.start, &mut xml);
            self.write_text(text, &translation.text, run, &mut xml);
            at = text.place.end;
        }
        self.copy(at..self.items.len(), &mut xml);
        xml
    }

    /// What a reader sees with these translations in their places.
    pub(crate) fn shown(&self, translated: &[(&TextOfParagraph, Checked)]) -> String {
        let mut shown = String::new();
        let mut at = 0;
        let original = |items: Range<usize>| self.items[items].iter().map(Item::shows);
        for (text, translation) in translated {
            shown.extend(original(at..text.place.start));
            for piece in translation.text.pieces() {
                match piece {
                    Piece::Text(words) => shown.push_str(words),
                    Piece::Single(mark) => {
                        if let Some(Marked::Thing(item)) = text.mark(mark.number) {
                            shown.push_str(self.items[*item].shows());
                        }
                    }
                    Piece::Start(_) | Piece::End(_) => {}
                }
            }
            at = text.place.end;
        }
        shown.extend(original(at..self.items.len()));
        shown
    }

    fn copy(&self, items: Range<usize>, xml: &mut Xml) {
        for item in &self.items[items] {
            xml.extend(item.xml().iter().cloned());
        }
    }

    fn write_text(
        &self,
        text: &TextOfParagraph,
        translation: &MarkedText,
        run: &dyn Fn(&str, usize) -> String,
        xml: &mut Xml,
    ) {
        let unseen = self.places_of_unseen(text, translation);
        let write_unseen = |wanted: Anchor, xml: &mut Xml| {
            for (_, item) in unseen.iter().filter(|(anchor, _)| *anchor == wanted) {
                self.copy(*item..*item + 1, xml);
            }
        };
        let mut looks = vec![text.look];
        let write_spaces = |spaces: &str, xml: &mut Xml| {
            if !spaces.is_empty() {
                xml.push(Chunk::New(run(spaces, text.look)));
            }
        };
        write_unseen(Anchor::Start, xml);
        write_spaces(&text.spaces[0], xml);
        for piece in translation.pieces() {
            match piece {
                Piece::Text(words) => {
                    let look = looks.last().copied().unwrap_or(text.look);
                    if !words.is_empty() {
                        xml.push(Chunk::New(run(words, look)));
                    }
                }
                Piece::Start(mark) => {
                    let end = End::Beginning(mark.number);
                    write_unseen(Anchor::Before(end), xml);
                    match text.mark(mark.number) {
                        Some(Marked::Around { open, look, .. }) => {
                            self.copy(*open..*open + 1, xml);
                            looks.push(*look);
                        }
                        Some(Marked::Look(look)) => looks.push(*look),
                        _ => {}
                    }
                    write_unseen(Anchor::After(end), xml);
                }
                Piece::End(number) => {
                    let end = End::Closing(*number);
                    write_unseen(Anchor::Before(end), xml);
                    if let Some(Marked::Around { close, .. }) = text.mark(*number) {
                        self.copy(*close..*close + 1, xml);
                    }
                    looks.pop();
                    write_unseen(Anchor::After(end), xml);
                }
                Piece::Single(mark) => {
                    let end = End::Beginning(mark.number);
                    write_unseen(Anchor::Before(end), xml);
                    if let Some(Marked::Thing(item)) = text.mark(mark.number) {
                        self.copy(*item..*item + 1, xml);
                    }
                    write_unseen(Anchor::After(end), xml);
                }
            }
        }
        write_spaces(&text.spaces[1], xml);
        write_unseen(Anchor::End, xml);
    }

    /// Where the unseen items go in this translation. They keep their order, as a bookmark cannot end before it
    /// begins: when a translation has moved the marks they stand beside past one another, all go to the edges.
    fn places_of_unseen(
        &self,
        text: &TextOfParagraph,
        translation: &MarkedText,
    ) -> Vec<(Anchor, usize)> {
        let ends: HashMap<End, usize> = translation
            .pieces()
            .iter()
            .enumerate()
            .filter_map(|(at, piece)| match piece {
                Piece::Start(mark) | Piece::Single(mark) => Some((End::Beginning(mark.number), at)),
                Piece::End(number) => Some((End::Closing(*number), at)),
                Piece::Text(_) => None,
            })
            .collect();
        let place = |anchor: Anchor| match anchor {
            Anchor::Start => Some(0),
            Anchor::Before(end) => ends.get(&end).map(|at| 2 * at + 1),
            Anchor::After(end) => ends.get(&end).map(|at| 2 * at + 2),
            Anchor::End => Some(usize::MAX),
        };
        let mut unseen = text.unseen.clone();
        unseen.sort_by_key(|(_, item)| *item);
        let places: Vec<Option<usize>> = unseen.iter().map(|(anchor, _)| place(*anchor)).collect();
        if places.iter().all(Option::is_some) && places.is_sorted() {
            return unseen;
        }
        for (anchor, item) in &mut unseen {
            *anchor = match self.items[*item] {
                Item::Unseen {
                    side: Side::End, ..
                } => Anchor::End,
                _ => Anchor::Start,
            };
        }
        unseen
    }
}
