//! Dollar signs of prices. The parser under us takes `$5 (or $` in "$5 (or $10)" for a formula, and GitHub
//! doesn't. Such signs are escaped in a copy before it is read, so that they come as text.

use std::ops::Range;

use pulldown_cmark::{BrokenLink, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};

/// The first reading finds the signs and pairs them anew, and the second shows that the parser now agrees.
/// Only a text made to prevent it needs more, and keeps what is left as formulas.
const MOST_READINGS: usize = 6;

/// Whether `$…$` is a formula and doesn't lie between two prices, currencies or names such as `$HOME`. GitHub
/// reads none with a letter or digit right before or after it. Here a letter counts only beside a price: in
/// `the $n$th` a formula is meant, and other programs show it.
pub(super) fn is_formula(before: Option<char>, inside: &str, after: Option<char>) -> bool {
    let is_beside_a_word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    let is_digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let may_be_a_price = is_digit(inside.chars().next());
    !(is_digit(before)
        || is_digit(after)
        || inside.ends_with('(')
        || inside.contains('`')
        || may_be_a_price && (is_beside_a_word(before) || is_beside_a_word(after)))
}

/// A copy of a text in which the signs of prices are escaped.
pub(super) struct PricesEscaped {
    pub(super) text: String,
    /// Where the added backslashes stand in the copy, in order.
    added: Vec<usize>,
}

impl PricesEscaped {
    /// `None` when the parser takes no price for a formula. `known` is a parser of the text itself.
    pub(super) fn new(text: &str, known: &Parser<'_>, options: Options) -> Option<Self> {
        let signs = signs_of_prices(text, known, options);
        (!signs.is_empty()).then(|| Self::with(text, &signs))
    }

    fn with(text: &str, signs: &[usize]) -> Self {
        let mut copy = String::with_capacity(text.len() + signs.len());
        let mut added = Vec::with_capacity(signs.len());
        let mut at = 0;
        for &sign in signs {
            copy.push_str(&text[at..sign]);
            added.push(copy.len());
            copy.push('\\');
            at = sign;
        }
        copy.push_str(&text[at..]);
        Self { text: copy, added }
    }

    /// What the parser reads in the copy, each where it stands in the text itself.
    pub(super) fn events<'a, 'e: 'a>(
        &'a self,
        known: &'a Parser<'_>,
        options: Options,
    ) -> impl Iterator<Item = (Event<'e>, Range<usize>)> + 'a {
        self.read(known, options).map(|(event, range)| {
            let event: Event<'e> = with_its_name(event.into_static());
            (event, self.in_text(range))
        })
    }

    fn read<'a>(
        &'a self,
        known: &'a Parser<'_>,
        options: Options,
    ) -> impl Iterator<Item = (Event<'a>, Range<usize>)> + 'a {
        // The name of a link may hold a sign that is escaped here and not where the link is defined.
        let defined = |link: BrokenLink<'a>| {
            let name = without_backslashes(&link.reference);
            let definition = known.reference_definitions().get(&name)?;
            let title = definition.title.as_ref().map(ToString::to_string);
            Some((
                CowStr::from(definition.dest.to_string()),
                CowStr::from(title.unwrap_or_default()),
            ))
        };
        Parser::new_with_broken_link_callback(&self.text, options, Some(defined)).into_offset_iter()
    }

    /// Where something in the copy stands in the text itself.
    fn in_text(&self, range: Range<usize>) -> Range<usize> {
        let of = |at: usize| at - self.added.partition_point(|&added| added < at);
        of(range.start)..of(range.end)
    }
}

fn without_backslashes(name: &str) -> String {
    name.replace("\\$", "$")
}

/// The link or picture as it is read in the text itself, where its name is defined.
fn with_its_name(event: Event<'static>) -> Event<'static> {
    let as_defined = |link_type: &mut LinkType, id: &mut CowStr<'static>| {
        *link_type = match *link_type {
            LinkType::ReferenceUnknown => LinkType::Reference,
            LinkType::CollapsedUnknown => LinkType::Collapsed,
            LinkType::ShortcutUnknown => LinkType::Shortcut,
            _ => return,
        };
        *id = without_backslashes(id).into();
    };
    let mut event = event;
    if let Event::Start(Tag::Link { link_type, id, .. } | Tag::Image { link_type, id, .. }) =
        &mut event
    {
        as_defined(link_type, id);
    }
    event
}

/// Where the signs stand that begin no formula although the parser takes them for that.
fn signs_of_prices(text: &str, known: &Parser<'_>, options: Options) -> Vec<usize> {
    let mut signs = Vec::new();
    if !text.contains('$') {
        return signs;
    }
    for _ in 0..MOST_READINGS {
        let copy = PricesEscaped::with(text, &signs);
        let more = signs_taken_for_a_formula(&copy, known, options);
        if more.is_empty() {
            break;
        }
        signs.extend(more);
        signs.sort_unstable();
    }
    signs
}

fn signs_taken_for_a_formula(
    copy: &PricesEscaped,
    known: &Parser<'_>,
    options: Options,
) -> Vec<usize> {
    let text = copy.text.as_str();
    let mut prices = Vec::new();
    // The signs of one paragraph, heading or cell, in order, and whether the parser pairs any wrongly.
    let mut signs: Vec<usize> = Vec::new();
    let mut is_wrong = false;
    let lone_signs = |range: Range<usize>| {
        let signs = text[range.clone()].match_indices('$');
        signs
            .map(move |(at, _)| range.start + at)
            .filter(|&at| is_lone(text, at))
    };
    for (event, range) in copy.read(known, options) {
        match event {
            Event::Text(_) => signs.extend(lone_signs(range)),
            Event::InlineMath(_) => {
                let (start, end) = (range.start, range.end - 1);
                is_wrong |= !holds_a_formula(text, start, end);
                signs.push(start);
                // In code or an address they would be no signs.
                if !text[start..end].contains(['`', '<', '[']) {
                    signs.extend(lone_signs(start + 1..end));
                }
                signs.push(end);
            }
            Event::Start(
                Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Link { .. }
                | Tag::Image { .. },
            )
            | Event::End(
                TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image,
            )
            | Event::Code(_)
            | Event::InlineHtml(_)
            | Event::DisplayMath(_)
            | Event::FootnoteReference(_)
            | Event::SoftBreak
            | Event::HardBreak => {}
            _ => {
                if std::mem::take(&mut is_wrong) {
                    prices.extend(beginning_no_formula(text, &signs));
                }
                signs.clear();
            }
        }
    }
    prices
        .into_iter()
        .map(|at| copy.in_text(at..at).start)
        .collect()
}

/// Whether the sign is neither escaped nor beside another one, as those of a formula on its own line are.
fn is_lone(text: &str, at: usize) -> bool {
    let backslashes = text[..at].bytes().rev().take_while(|&b| b == b'\\').count();
    backslashes % 2 == 0 && !text[..at].ends_with('$') && !text[at + 1..].starts_with('$')
}

fn holds_a_formula(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    is_formula(
        before,
        &text[start + 1..end],
        text[end + 1..].chars().next(),
    )
}

/// Pairs the signs from left to right as the parser does, each with the first one that can end a formula, and
/// gives those for which that makes none.
fn beginning_no_formula(text: &str, signs: &[usize]) -> Vec<usize> {
    let can_end = |at: usize| !text[..at].ends_with(char::is_whitespace);
    let can_begin = |at: usize| !text[at + 1..].starts_with(char::is_whitespace);
    // For each sign, the first from there on that can end a formula.
    let mut ends = vec![None; signs.len() + 1];
    for at in (0..signs.len()).rev() {
        ends[at] = if can_end(signs[at]) {
            Some(at)
        } else {
            ends[at + 1]
        };
    }
    let mut prices = Vec::new();
    let mut at = 0;
    while let Some(&start) = signs.get(at) {
        let Some(end) = ends[at + 1] else { break };
        if can_begin(start) && holds_a_formula(text, start, signs[end]) {
            at = end;
        } else if can_begin(start) {
            prices.push(start);
        }
        at += 1;
    }
    prices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_ends_before_no_digit_and_no_currency_begins_one() {
        assert!(is_formula(Some('('), "x", Some(')')));
        assert!(is_formula(None, "5x", None));
        assert!(is_formula(Some('a'), "x", Some('b')));
        assert!(!is_formula(None, "5-", Some('1')));
        assert!(!is_formula(None, "x (", Some('5')));
        assert!(!is_formula(None, "HOME (", Some('x')));
        assert!(!is_formula(None, "6 or ", Some('a')));
        assert!(!is_formula(Some('S'), "5 to 10 US", Some(' ')));
        assert!(!is_formula(Some('0'), "/month or 200", Some('/')));
        assert!(!is_formula(None, "HOME, then use `", Some('P')));
        assert!(is_formula(None, "x + y", Some(')')));
    }

    #[test]
    fn places_in_the_copy_are_those_of_the_text() {
        let text = "é $5/$6 ($x$) US$7/$8";
        let new = |text: &str| {
            let known = Parser::new_ext(text, Options::ENABLE_MATH);
            PricesEscaped::new(text, &known, Options::ENABLE_MATH)
        };
        let copy = new(text).unwrap();

        assert_eq!(copy.text, "é \\$5/\\$6 ($x$) US\\$7/$8");
        for (at, _) in text.match_indices(['5', '6', 'x', '7', '8']) {
            let in_copy = copy.text.find(&text[at..=at]).unwrap();
            assert_eq!(copy.in_text(in_copy..in_copy + 1), at..at + 1);
        }
        // An escaped sign begins where its backslash does.
        let sign = copy.text.find('\\').unwrap();
        assert_eq!(
            copy.in_text(sign..sign + 2),
            copy.in_text(sign + 1..sign + 2)
        );
        assert!(new("a $x$ and $5").is_none());
    }
}
