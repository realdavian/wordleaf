//! Translators that stand in for a model, to show what reading and writing do with what a model may send
//! back. One behaves well; the others each misbehave in one way. None needs a model, and the same text
//! with the same number always gives the same answer.

mod service;

use document_model::{Mark, MarkKind, MarkedText, Piece};

pub use service::{Asked, Reaction, StandInService, in_capitals, usual_answer};

/// Numbers that look random and are the same for the same seed.
pub struct SeededRandom(u64);

impl SeededRandom {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// A number below `limit`, which must not be 0. (SplitMix64.)
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % limit.max(1) as u64) as usize
    }

    fn one_of<'a, Item>(&mut self, items: &'a [Item]) -> &'a Item {
        &items[self.below(items.len())]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandInTranslator {
    /// Gives each text back as it was.
    Unchanged,
    /// Changes every letter visibly, makes the text a third longer and keeps the marks.
    WellBehaved,
    DropsMarks,
    DoublesMarks,
    SwapsMarks,
    InventsMarks,
    AddsSpecialCharacters,
    AddsLineBreaks,
    SaysNothing,
}

impl StandInTranslator {
    pub const MISBEHAVING: [Self; 7] = [
        Self::DropsMarks,
        Self::DoublesMarks,
        Self::SwapsMarks,
        Self::InventsMarks,
        Self::AddsSpecialCharacters,
        Self::AddsLineBreaks,
        Self::SaysNothing,
    ];

    /// `number` varies what a misbehaving one does from text to text.
    pub fn translate(self, text: &MarkedText, number: u64) -> MarkedText {
        if self == Self::Unchanged {
            return text.clone();
        }
        // The misbehaving ones work on top of a visible translation.
        let mut pieces = changed(text);
        let mut random = SeededRandom::new(number.wrapping_mul(31).wrapping_add(self as u64));
        match self {
            Self::Unchanged | Self::WellBehaved => {}
            Self::DropsMarks => drop_marks(&mut pieces, &mut random, number),
            Self::DoublesMarks => double_a_mark(&mut pieces, &mut random),
            Self::SwapsMarks => swap_marks(&mut pieces, &mut random),
            Self::InventsMarks => invent_a_mark(&mut pieces, &mut random),
            Self::AddsSpecialCharacters => add_words(&mut pieces, &mut random, &SPECIAL),
            Self::AddsLineBreaks => add_words(&mut pieces, &mut random, &LINE_BREAKS),
            Self::SaysNothing => match number % 3 {
                0 => pieces.clear(),
                1 => pieces = vec![Piece::Text("  \n ".into())],
                _ => pieces.retain(|piece| !matches!(piece, Piece::Text(_))),
            },
        }
        pieces.into()
    }
}

/// Signs that mean something in Markdown, and others that could upset a writer. No web addresses: they
/// would turn into marks.
const SPECIAL: [&str; 46] = [
    "# ",
    "- ",
    "+ ",
    "* ",
    "> ",
    "1. ",
    "2) ",
    "| ",
    "=== ",
    "---",
    "```",
    "~~~",
    "<!--",
    "<div>",
    "<script",
    "&amp;",
    "&#35;",
    "\\",
    "`",
    "*",
    "**",
    "_",
    "~~",
    "[",
    "]",
    "](",
    "][",
    "[^1]",
    "[x] ",
    "![",
    "$",
    "$$",
    "{#id}",
    "|---|",
    ":--",
    "> [!NOTE]",
    "[a]: b",
    "  ",
    "\t",
    "\u{a0}",
    "\u{3000}",
    "😀",
    "“”",
    "()",
    "\"'",
    "#",
];

const LINE_BREAKS: [&str; 8] = [
    "\n",
    "\r\n",
    "\n\n",
    "\n# ",
    "\n- ",
    "\u{2028}",
    "\n---\n",
    "\n\n```\n",
];

/// Every letter changed, and after every third one another, so that the text is a third longer.
fn changed(text: &MarkedText) -> Vec<Piece> {
    const SMALL: &str = "áƀçðéƒğĥíĵķĺɱñóþʠŕšţúṽŵẋýž";
    const LARGE: &str = "ÁƁÇÐÉƑĞĤÍĴĶĹṀÑÓÞɊŔŠŢÚṼŴẊÝŽ";
    let accented = |c: char| {
        let (from, to) = if c.is_ascii_lowercase() {
            (b'a', SMALL)
        } else {
            (b'A', LARGE)
        };
        c.is_ascii_alphabetic()
            .then(|| to.chars().nth(usize::from(c as u8 - from)))
            .flatten()
    };
    let mut letters = 0;
    text.pieces()
        .iter()
        .map(|piece| match piece {
            Piece::Text(words) => {
                let mut new = String::new();
                for c in words.chars() {
                    if !c.is_alphabetic() {
                        new.push(c);
                        continue;
                    }
                    match accented(c) {
                        Some(accented) => new.push(accented),
                        None => new.extend([c, '\u{301}']),
                    }
                    letters += 1;
                    if letters % 3 == 0 {
                        new.push('ẽ');
                    }
                }
                Piece::Text(new)
            }
            mark => mark.clone(),
        })
        .collect()
}

fn mark_positions(pieces: &[Piece]) -> Vec<usize> {
    (0..pieces.len())
        .filter(|&at| !matches!(pieces[at], Piece::Text(_)))
        .collect()
}

fn number_of(piece: &Piece) -> Option<u32> {
    match piece {
        Piece::Start(mark) | Piece::Single(mark) => Some(mark.number),
        Piece::End(number) => Some(*number),
        Piece::Text(_) => None,
    }
}

fn drop_marks(pieces: &mut Vec<Piece>, random: &mut SeededRandom, number: u64) {
    let marks = mark_positions(pieces);
    if marks.is_empty() {
        return;
    }
    let chosen = *random.one_of(&marks);
    match number % 3 {
        0 => pieces.retain(|piece| matches!(piece, Piece::Text(_))),
        // One half of a pair, or a single mark.
        1 => {
            pieces.remove(chosen);
        }
        _ => {
            let number = number_of(&pieces[chosen]);
            pieces.retain(|piece| number_of(piece) != number);
        }
    }
}

fn double_a_mark(pieces: &mut Vec<Piece>, random: &mut SeededRandom) {
    let marks = mark_positions(pieces);
    if marks.is_empty() {
        return;
    }
    let chosen = *random.one_of(&marks);
    let number = number_of(&pieces[chosen]);
    let first = pieces.iter().position(|piece| number_of(piece) == number);
    let last = pieces.iter().rposition(|piece| number_of(piece) == number);
    match (first, last) {
        // The whole of it once more, or one piece of it.
        (Some(first), Some(last)) if random.below(2) == 0 => {
            let again = pieces[first..=last].to_vec();
            pieces.splice(last + 1..last + 1, again);
        }
        _ => pieces.insert(chosen + 1, pieces[chosen].clone()),
    }
}

fn swap_marks(pieces: &mut [Piece], random: &mut SeededRandom) {
    let marks = mark_positions(pieces);
    if marks.len() < 2 {
        return;
    }
    match random.below(3) {
        0 => {
            let first = random.below(marks.len());
            let second = (first + 1 + random.below(marks.len() - 1)) % marks.len();
            pieces.swap(marks[first], marks[second]);
        }
        1 => {
            for pair in 0..marks.len() / 2 {
                pieces.swap(marks[pair], marks[marks.len() - 1 - pair]);
            }
        }
        _ => {
            for pair in marks.windows(2) {
                pieces.swap(pair[0], pair[1]);
            }
        }
    }
}

fn invent_a_mark(pieces: &mut Vec<Piece>, random: &mut SeededRandom) {
    let marks = mark_positions(pieces);
    let new = marks.len() as u32 + 1;
    let at = random.below(pieces.len() + 1);
    match random.below(4) {
        0 => pieces.insert(at, Piece::Single(Mark::new(new, MarkKind::CODE))),
        1 => {
            pieces.insert(at, Piece::End(new));
            pieces.insert(0, Piece::Start(Mark::new(new, MarkKind::BOLD)));
        }
        // A number that is taken, in the other sort of mark.
        2 => pieces.insert(at, Piece::Single(Mark::new(1, MarkKind::PICTURE))),
        _ => pieces.insert(at, Piece::End(*random.one_of(&[0, 99]))),
    }
}

/// One to three of these, at the start, at the end or inside a word.
fn add_words(pieces: &mut Vec<Piece>, random: &mut SeededRandom, words: &[&str]) {
    for _ in 0..=random.below(3) {
        let added = (*random.one_of(words)).to_string();
        let texts: Vec<usize> = (0..pieces.len())
            .filter(|&at| matches!(pieces[at], Piece::Text(_)))
            .collect();
        match random.below(4) {
            0 => pieces.insert(0, Piece::Text(added)),
            1 => pieces.push(Piece::Text(added)),
            _ if texts.is_empty() => pieces.push(Piece::Text(added)),
            _ => {
                let at = *random.one_of(&texts);
                if let Piece::Text(text) = &mut pieces[at] {
                    let ends: Vec<usize> = text.char_indices().map(|(end, _)| end).collect();
                    let end = ends.get(random.below(ends.len().max(1)));
                    text.insert_str(end.copied().unwrap_or(0), &added);
                }
            }
        }
    }
}
