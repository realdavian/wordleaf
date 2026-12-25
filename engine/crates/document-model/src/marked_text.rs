//! A paragraph as plain text with numbered marks in it, the way translation tools have long done it
//! (XLIFF's paired and standing codes). A pair stands around formatted or linked text, a single mark for
//! something that stays as it is. What a mark looks like in the file is known only to the reader and writer
//! of that file type.

use std::borrow::Cow;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

/// What a mark stands for, in plain words, so that a model or a window can be told. Open-ended: a reader
/// may come to know a kind that is not named here.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MarkKind(Cow<'static, str>);

impl MarkKind {
    pub const BOLD: Self = Self(Cow::Borrowed("bold"));
    pub const ITALIC: Self = Self(Cow::Borrowed("italic"));
    pub const STRUCK_OUT: Self = Self(Cow::Borrowed("struck-out"));
    pub const UNDERLINED: Self = Self(Cow::Borrowed("underlined"));
    /// Set apart in another way, such as by its colour or size.
    pub const FORMATTED: Self = Self(Cow::Borrowed("formatted"));
    pub const LINK: Self = Self(Cow::Borrowed("link"));
    pub const CODE: Self = Self(Cow::Borrowed("code"));
    pub const FORMULA: Self = Self(Cow::Borrowed("formula"));
    pub const PICTURE: Self = Self(Cow::Borrowed("picture"));
    pub const FOOTNOTE_SIGN: Self = Self(Cow::Borrowed("footnote sign"));
    pub const TAG: Self = Self(Cow::Borrowed("tag"));
    pub const ADDRESS: Self = Self(Cow::Borrowed("address"));
    pub const EMOJI_NAME: Self = Self(Cow::Borrowed("emoji name"));
    pub const LINE_BREAK: Self = Self(Cow::Borrowed("line break"));

    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self(name.into())
    }

    /// Whether it only sets how words look, so that a text can do without it.
    pub fn is_formatting(&self) -> bool {
        [
            Self::BOLD,
            Self::ITALIC,
            Self::STRUCK_OUT,
            Self::UNDERLINED,
            Self::FORMATTED,
        ]
        .contains(self)
    }

    pub fn name(&self) -> &str {
        &self.0
    }
}

/// The most characters of what a single mark shows that are kept.
const LONGEST_SHOWN: usize = 200;

/// One mark. The number tells it apart from the other marks of the same text.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mark {
    pub number: u32,
    pub kind: MarkKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    shows: String,
}

impl Mark {
    pub fn new(number: u32, kind: MarkKind) -> Self {
        Self {
            number,
            kind,
            shows: String::new(),
        }
    }

    /// The same single mark, saying what it shows to a reader, such as the code or the address it stands
    /// for. This is for a model and a window: a file is written by the number alone.
    pub fn showing(mut self, what: &str) -> Self {
        self.shows = first_characters(what, LONGEST_SHOWN).into();
        self
    }

    pub fn shows(&self) -> &str {
        &self.shows
    }
}

/// What a mark shows is left out: a translation that changes or drops it has the same marks still.
impl PartialEq for Mark {
    fn eq(&self, other: &Self) -> bool {
        (self.number, &self.kind) == (other.number, &other.kind)
    }
}

impl Eq for Mark {}

impl Hash for Mark {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.number, &self.kind).hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Piece {
    Text(String),
    /// Where the pair with this mark begins, such as where bold text begins.
    Start(Mark),
    /// Where the pair with this number ends.
    End(u32),
    /// Something that is not translated, such as a piece of code or a picture.
    Single(Mark),
}

/// The pieces in order. It may be nonsense, such as a pair that is never closed: a translation can come
/// back like that, and the writer of the file has to judge it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "Vec<Piece>", into = "Vec<Piece>")]
pub struct MarkedText(Vec<Piece>);

impl MarkedText {
    pub fn pieces(&self) -> &[Piece] {
        &self.0
    }

    /// The words alone.
    pub fn plain_text(&self) -> String {
        self.texts().collect()
    }

    /// Whether there is anything to translate.
    pub fn has_letters(&self) -> bool {
        self.texts()
            .any(|text| text.chars().any(char::is_alphabetic))
    }

    fn texts(&self) -> impl Iterator<Item = &str> {
        self.0.iter().filter_map(|piece| match piece {
            Piece::Text(text) => Some(text.as_str()),
            _ => None,
        })
    }
}

/// Joins pieces of text that touch, so that two texts that read the same are equal.
impl From<Vec<Piece>> for MarkedText {
    fn from(pieces: Vec<Piece>) -> Self {
        let mut joined: Vec<Piece> = Vec::with_capacity(pieces.len());
        for piece in pieces {
            match (joined.last_mut(), piece) {
                (_, Piece::Text(text)) if text.is_empty() => {}
                (Some(Piece::Text(last)), Piece::Text(text)) => last.push_str(&text),
                (_, piece) => joined.push(piece),
            }
        }
        Self(joined)
    }
}

impl From<MarkedText> for Vec<Piece> {
    fn from(text: MarkedText) -> Self {
        text.0
    }
}

impl From<&str> for MarkedText {
    fn from(text: &str) -> Self {
        vec![Piece::Text(text.into())].into()
    }
}

/// The start of a text, no more than `most` characters long and never cut inside a character as a reader
/// sees it, such as a letter with its signs or an emoji of several parts.
pub fn first_characters(text: &str, most: usize) -> &str {
    let (mut counted, mut length) = (0, 0);
    for whole in text.graphemes(true) {
        counted += whole.chars().count();
        if counted > most {
            break;
        }
        length += whole.len();
    }
    &text[..length]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_cut_between_characters_as_a_reader_sees_them() {
        // A family of three is five code points, and the syllable after `a` is two.
        let text = "a👨\u{200d}👩\u{200d}👧 நி";
        for (most, start) in [
            (0, ""),
            (1, "a"),
            (5, "a"),
            (6, "a👨\u{200d}👩\u{200d}👧"),
            (99, text),
        ] {
            assert_eq!(first_characters(text, most), start, "{most}");
        }
        assert_eq!(first_characters("நி", 1), "");
    }
}
