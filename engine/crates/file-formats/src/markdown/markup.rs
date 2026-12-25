//! A checked translation turned back into Markdown: the marks get their markup from the original, and
//! whatever in the words would be taken for markup is escaped, only there.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use document_model::{MarkKind, MarkedText, Piece};

use super::addresses::{is_linked, is_www, joins_after, joins_before, taken_in};
use super::characters::is_in_a_word;
use super::outline::{Context, Definition, Link, Shape, Single, Slot};

/// How the words of a translation are written, from the neatest to the plainest.
#[derive(Clone, Copy)]
pub(super) enum Escaping {
    /// A `\` before the signs that would be read as markup where they stand.
    WhereNeeded,
    /// A `\` before every sign.
    EverySign,
    /// No `\` at all, for an original that left a sign bare which would do harm with one.
    Nowhere,
}

impl Escaping {
    /// What to try when a text written this way does not read back as meant.
    pub(super) fn next(self) -> Option<Self> {
        match self {
            Escaping::WhereNeeded => Some(Escaping::EverySign),
            Escaping::EverySign => Some(Escaping::Nowhere),
            Escaping::Nowhere => None,
        }
    }
}

/// Stretches of the original to be written differently, none inside another.
#[derive(Default)]
pub(super) struct Replacements(BTreeMap<usize, (usize, String)>);

impl Replacements {
    /// Takes the place of whatever was to be changed inside `range`.
    pub(super) fn replace(&mut self, range: Range<usize>, with: String) {
        let inside: Vec<usize> = self
            .0
            .range(range.clone())
            .map(|(&start, _)| start)
            .collect();
        for start in inside {
            self.0.remove(&start);
        }
        self.0.insert(range.start, (range.end, with));
    }

    /// Where the places of the original come to stand. They are given in order, and none lies inside what
    /// is replaced.
    pub(super) fn moved(&self, places: impl Iterator<Item = usize>) -> Vec<usize> {
        let mut replaced = self.0.iter().peekable();
        let (mut longer, mut shorter) = (0, 0);
        places
            .map(|place| {
                while let Some((&start, (end, with))) =
                    replaced.next_if(|&(_, &(end, _))| end <= place)
                {
                    longer += with.len();
                    shorter += end - start;
                }
                place + longer - shorter
            })
            .collect()
    }

    /// The source in `range`, with the replacements that lie in it.
    pub(super) fn apply(&self, source: &str, range: Range<usize>) -> String {
        let mut text = String::new();
        let mut at = range.start;
        for (&start, (end, with)) in self.0.range(range.clone()) {
            text.push_str(&source[at..start]);
            text.push_str(with);
            at = *end;
        }
        text.push_str(&source[at..range.end]);
        text
    }
}

/// What followed a bare address in the original.
enum After {
    /// Words, of which GitHub took this much into the address.
    Words(String),
    /// The same mark as in the translation.
    SameMark,
    SomethingElse,
}

/// What one piece is written as.
enum Segment {
    /// A bare address, which may have to stand between `<` and `>`, depending on what touched it in the
    /// original.
    Address {
        address: String,
        /// Whether what stands before it did so.
        before_as_was: bool,
        after: After,
    },
    Words(String),
    /// Words in a link, where a `]` would end it.
    LinkWords(String),
    Markup(String),
    /// The `[` of a link, before which a `!` would make a picture of it.
    LinkStart,
}

impl Segment {
    fn as_str(&self) -> &str {
        match self {
            Segment::Words(text) | Segment::LinkWords(text) | Segment::Markup(text) => text,
            Segment::LinkStart => "[",
            Segment::Address { address, .. } => address,
        }
    }
}

pub(super) struct Original<'a> {
    pub(super) source: &'a str,
    /// The labels of the file's definitions, as `labels` gives them.
    pub(super) labels: &'a HashSet<String>,
    pub(super) replacements: &'a Replacements,
}

/// The labels that make a link of `[label]`, in the form in which they are compared.
pub(super) fn labels(definitions: &[Definition]) -> HashSet<String> {
    definitions
        .iter()
        .map(|definition| normal(&definition.label))
        .collect()
}

fn normal(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl Original<'_> {
    /// The Markdown for a translation of this slot.
    pub(super) fn write(&self, slot: &Slot, text: &MarkedText, escaping: Escaping) -> String {
        let segments = self.segments(slot, text);
        // As it would be without any escaping, for looking around.
        let plain: String = segments.iter().map(Segment::as_str).collect();
        let surroundings = Surroundings::new(&plain, slot.context, self.labels);
        let mut written = String::with_capacity(plain.len());
        // Where the bare addresses stand in what has been written.
        let mut addresses = Vec::new();
        let mut at = 0;
        for (index, segment) in segments.iter().enumerate() {
            match segment {
                Segment::Words(words) | Segment::LinkWords(words) => {
                    let in_link = matches!(segment, Segment::LinkWords(_));
                    let before_link = matches!(segments.get(index + 1), Some(Segment::LinkStart));
                    for (offset, c) in words.char_indices() {
                        let last = offset + c.len_utf8() == words.len();
                        let needed = || match slot.context.title_end {
                            Some(end) => surroundings.title_needs_escape(at + offset, c, end),
                            None => {
                                surroundings.needs_escape(at + offset, c, in_link)
                                    || c == '!' && last && before_link
                            }
                        };
                        let escape = match escaping {
                            Escaping::WhereNeeded => needed(),
                            Escaping::EverySign => c.is_ascii_punctuation(),
                            Escaping::Nowhere => false,
                        };
                        if escape {
                            written.push('\\');
                        }
                        written.push(c);
                    }
                }
                Segment::Address {
                    address,
                    before_as_was,
                    after,
                } => {
                    let start = written.len();
                    written.push_str(address);
                    addresses.push((start..written.len(), *before_as_was, after));
                }
                other => written.push_str(other.as_str()),
            }
            at += segment.as_str().len();
        }
        set_apart(written, &addresses)
    }

    fn segments(&self, slot: &Slot, text: &MarkedText) -> Vec<Segment> {
        let pieces = text.pieces();
        let delimiters = self.delimiters(slot, pieces);
        let (now, before) = (spans(pieces), spans(slot.text.pieces()));
        let original = slot.text.pieces();
        let singles = singles(original);
        // In a link's words, a picture's description and a title, an address is no link by itself.
        let in_other_things = slot.context.in_brackets || slot.context.title_end.is_some();
        let mut segments: Vec<Segment> = Vec::with_capacity(pieces.len());
        let mut in_link = false;
        for (index, piece) in pieces.iter().enumerate() {
            let segment = match piece {
                Piece::Text(words) if in_link => Segment::LinkWords(words.clone()),
                Piece::Text(words) => Segment::Words(words.clone()),
                Piece::Start(mark) => match &slot.marks[mark.number as usize - 1].shape {
                    Shape::Link(_) => {
                        in_link = true;
                        Segment::LinkStart
                    }
                    _ => Segment::Markup(delimiters[mark.number as usize - 1].clone()),
                },
                Piece::End(number) => match &slot.marks[*number as usize - 1].shape {
                    Shape::Link(link) => {
                        in_link = false;
                        let words_are_new = pieces[inside(&now, *number)]
                            != slot.text.pieces()[inside(&before, *number)];
                        Segment::Markup(self.end_of_link(link, words_are_new))
                    }
                    _ => Segment::Markup(delimiters[*number as usize - 1].clone()),
                },
                Piece::Single(mark) => match &slot.marks[mark.number as usize - 1].shape {
                    Shape::Single(Single {
                        markup: Some(markup),
                        ..
                    }) => Segment::Markup(self.replacements.apply(self.source, markup.clone())),
                    // `www.` alone is not a link between `<` and `>`; it is given room beforehand.
                    Shape::Single(single)
                        if slot.marks[mark.number as usize - 1].kind == MarkKind::ADDRESS
                            && !in_link
                            && !in_other_things
                            && is_linked(&single.content)
                            && !is_www(&single.content) =>
                    {
                        let was = singles.get(&mark.number).copied();
                        let before_as_was = was.is_some_and(|was| {
                            last_before(pieces, index) == last_before(original, was)
                        });
                        let after = match was.and_then(|was| original.get(was + 1)) {
                            Some(Piece::Text(words)) => After::Words(taken_in(words).into()),
                            mark if mark.is_some() && mark == pieces.get(index + 1) => {
                                After::SameMark
                            }
                            _ => After::SomethingElse,
                        };
                        Segment::Address {
                            address: single.content.clone(),
                            before_as_was,
                            after,
                        }
                    }
                    Shape::Single(single) => Segment::Markup(single.content.clone()),
                    _ => continue,
                },
            };
            segments.push(segment);
        }
        segments
    }

    /// The signs for each pair of formatting: those of the original, but `*` for `_` against a letter,
    /// where `_` would not count.
    fn delimiters(&self, slot: &Slot, pieces: &[Piece]) -> Vec<String> {
        let mut delimiters: Vec<String> = slot
            .marks
            .iter()
            .map(|mark| match &mark.shape {
                Shape::Formatting(signs) => self.source[signs.clone()].into(),
                _ => String::new(),
            })
            .collect();
        for (index, piece) in pieces.iter().enumerate() {
            let (number, neighbour) = match piece {
                Piece::Start(mark) => (
                    mark.number,
                    index
                        .checked_sub(1)
                        .and_then(|before| words_of(&pieces[before]).chars().next_back()),
                ),
                Piece::End(number) => (
                    *number,
                    pieces
                        .get(index + 1)
                        .and_then(|after| words_of(after).chars().next()),
                ),
                _ => continue,
            };
            let delimiter = &mut delimiters[number as usize - 1];
            if delimiter.starts_with('_') && neighbour.is_some_and(is_in_a_word) {
                *delimiter = "*".repeat(delimiter.len());
            }
        }
        delimiters
    }

    fn end_of_link(&self, link: &Link, words_are_new: bool) -> String {
        match &link.label {
            // `[text]` finds its definition by its text, so new text has to bring the label along.
            Some(label) if words_are_new => format!("][{label}]"),
            _ => self.replacements.apply(self.source, link.closing.clone()),
        }
    }
}

/// Puts `<` and `>` around each address that what was written around it would otherwise join, or take
/// the link from. What did so in the original may, unless it is now a `\`.
fn set_apart(written: String, addresses: &[(Range<usize>, bool, &After)]) -> String {
    let mut apart = String::with_capacity(written.len() + 2 * addresses.len());
    let mut done = 0;
    for (range, before_as_was, after) in addresses {
        let address = &written[range.clone()];
        let (preceding, following) = (&written[..range.start], &written[range.end..]);
        let joined_before = !before_as_was && joins_before(address, preceding);
        let joined_after = joins_after(address, following)
            && match after {
                // GitHub takes in as much as it did, if the same is followed by nothing more. What follows
                // is compared as far as that alone: the rest of the text may be long.
                After::Words(taken) => !following
                    .strip_prefix(taken.as_str())
                    .is_some_and(|rest| !joins_after(address, rest)),
                // Its markup is as it was, unless an escape now stands before it. A `\` at the end of a
                // line breaks it, and was taken in before too.
                After::SameMark => {
                    following.starts_with('\\') && !following[1..].starts_with(['\r', '\n'])
                }
                After::SomethingElse => true,
            };
        if joined_before || joined_after {
            apart.push_str(&written[done..range.start]);
            apart.push('<');
            apart.push_str(address);
            apart.push('>');
            done = range.end;
        }
    }
    apart.push_str(&written[done..]);
    apart
}

fn words_of(piece: &Piece) -> &str {
    match piece {
        Piece::Text(words) => words,
        _ => "",
    }
}

/// What stands right before the piece at `at`: of words, their last character.
fn last_before(pieces: &[Piece], at: usize) -> Option<Piece> {
    at.checked_sub(1).map(|before| match &pieces[before] {
        Piece::Text(words) => Piece::Text(words.chars().next_back().into_iter().collect()),
        mark => mark.clone(),
    })
}

/// Where each single mark stands among the pieces, by its number.
pub(super) fn singles(pieces: &[Piece]) -> HashMap<u32, usize> {
    pieces
        .iter()
        .enumerate()
        .filter_map(|(at, piece)| match piece {
            Piece::Single(mark) => Some((mark.number, at)),
            _ => None,
        })
        .collect()
}

/// Where each pair begins and ends among the pieces, by its number.
fn spans(pieces: &[Piece]) -> HashMap<u32, Range<usize>> {
    let mut spans: HashMap<u32, Range<usize>> = HashMap::new();
    for (index, piece) in pieces.iter().enumerate() {
        match piece {
            Piece::Start(mark) => {
                spans.insert(mark.number, index + 1..index + 1);
            }
            Piece::End(number) => {
                if let Some(span) = spans.get_mut(number) {
                    span.end = index;
                }
            }
            Piece::Text(_) | Piece::Single(_) => {}
        }
    }
    spans
}

/// The pieces between the beginning and the end of a pair; none when it is not there.
fn inside(spans: &HashMap<u32, Range<usize>>, number: u32) -> Range<usize> {
    spans.get(&number).cloned().unwrap_or(0..0)
}

/// What the signs of a text stand among. It is looked over once, not again for every sign.
struct Surroundings<'a> {
    plain: &'a str,
    context: Context,
    labels: &'a HashSet<String>,
    dollars: usize,
    tildes: usize,
    /// Where the last `](`, `][` and `]:` begin: a `[` before one of them may open a link.
    last_inline_link: Option<usize>,
    last_reference_link: Option<usize>,
    last_definition: Option<usize>,
    /// Each end of a line, with where the text of the next line begins, past what continues a quote or a
    /// list item.
    lines: Vec<(usize, usize)>,
}

/// A label has at most this many characters.
const LONGEST_LABEL: usize = 999;

impl<'a> Surroundings<'a> {
    fn new(plain: &'a str, context: Context, labels: &'a HashSet<String>) -> Self {
        let lines = plain
            .match_indices('\n')
            .map(|(newline, _)| {
                let text = plain[newline + 1..].trim_start_matches([' ', '\t', '>']);
                (newline, plain.len() - text.len())
            })
            .collect();
        Self {
            plain,
            context,
            labels,
            dollars: plain.matches('$').count(),
            tildes: plain.matches('~').count(),
            last_inline_link: plain.rfind("]("),
            last_reference_link: plain.rfind("]["),
            last_definition: plain.rfind("]:"),
            lines,
        }
    }

    /// Whether the sign `c` at byte `at` would be read as markup.
    fn needs_escape(&self, at: usize, c: char, in_link: bool) -> bool {
        if !c.is_ascii_punctuation() {
            return false;
        }
        let before = self.plain[..at].chars().next_back();
        let rest = &self.plain[at..];
        let after = rest[1..].chars().next();
        let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
        let ahead = |last: Option<usize>| last.is_some_and(|last| last >= at);
        let alone = space(before) && space(after);
        let line = self.line_start(at);
        let line_begins_here = line == Some(at);
        // The rest of the line is this one sign, over and over.
        let ruled = || {
            rest.lines()
                .next()
                .is_some_and(|rest| rest.chars().all(|x| x == c))
        };
        match c {
            '\\' => after.is_none_or(|next| next.is_ascii_punctuation() || "\r\n".contains(next)),
            '`' => true,
            '*' => !alone || line_begins_here && (space(after) || ruled()),
            '_' => {
                let in_a_word = before.is_some_and(is_in_a_word) && after.is_some_and(is_in_a_word);
                !in_a_word && !alone || line_begins_here && ruled()
            }
            '~' => self.tildes >= 2,
            '[' => {
                self.context.in_brackets
                    || in_link
                    || after == Some('^')
                    || ahead(self.last_inline_link)
                    || ahead(self.last_reference_link)
                    || self.is_defined(rest)
                    || line_begins_here
                        && (["[ ]", "[x]", "[X]", "[!"]
                            .iter()
                            .any(|start| rest.starts_with(start))
                            || ahead(self.last_definition))
            }
            ']' => in_link || self.context.in_brackets,
            '<' => after.is_some_and(|next| next.is_ascii_alphabetic() || "/!?".contains(next)),
            '>' => line_begins_here,
            '&' => looks_like_entity(rest),
            '|' => self.context.in_table || line_begins_here,
            '$' => self.dollars >= 2,
            '#' => {
                let heading = || {
                    let level = rest.len() - rest.trim_start_matches('#').len();
                    level <= 6 && space(rest[level..].chars().next())
                };
                // After `#` signs, more of them at the end would be dropped.
                let closing = self.context.in_hash_heading
                    && before.is_none_or(|x| x == ' ' || x == '\t')
                    && rest.chars().all(|x| x == '#');
                line_begins_here && heading() || closing
            }
            '-' => line_begins_here && (space(after) || ruled()),
            '+' => line_begins_here && space(after),
            '=' => line_begins_here && ruled(),
            ':' => line_begins_here && after == Some('-'),
            '.' | ')' => {
                space(after)
                    && line.is_some_and(|start| {
                        let number = &self.plain[start..at];
                        (1..=9).contains(&number.len())
                            && number.bytes().all(|byte| byte.is_ascii_digit())
                    })
            }
            _ => false,
        }
    }

    /// Where the line of byte `at` begins, when a block could begin there.
    fn line_start(&self, at: usize) -> Option<usize> {
        let ended = self.lines.partition_point(|&(newline, _)| newline < at);
        match ended.checked_sub(1) {
            Some(line) => Some(self.lines[line].1.min(at)),
            None => self.context.starts_line.then_some(0),
        }
    }

    /// Whether `[…]` at the start of `rest` is the label of a definition, and would become a link.
    fn is_defined(&self, rest: &str) -> bool {
        if self.labels.is_empty() {
            return false;
        }
        rest.get(1..).is_some_and(|label| {
            label
                .char_indices()
                .take(LONGEST_LABEL + 1)
                .find(|&(_, c)| c == ']')
                .is_some_and(|(end, _)| self.labels.contains(&normal(&label[..end])))
        })
    }

    fn title_needs_escape(&self, at: usize, c: char, end: char) -> bool {
        if !c.is_ascii_punctuation() {
            return false;
        }
        let rest = &self.plain[at..];
        c == end
            || end == ')' && c == '('
            || c == '\\'
                && rest[1..]
                    .chars()
                    .next()
                    .is_none_or(|next| next.is_ascii_punctuation())
            || c == '&' && looks_like_entity(rest)
    }
}

/// Such as `&amp;` or `&#65;`, which is shown as another character.
fn looks_like_entity(rest: &str) -> bool {
    let Some(after) = rest.strip_prefix('&') else {
        return false;
    };
    let after = after.strip_prefix('#').unwrap_or(after);
    let name = after
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(after.len());
    name > 0 && after[name..].starts_with(';')
}
