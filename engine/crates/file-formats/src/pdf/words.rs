//! The words of a paragraph as a text with marks: what is bold or slanted, what is a link, and formulas,
//! which stay as they are.

use std::collections::{BTreeMap, HashSet};

use document_model::{Mark, MarkKind, MarkedText, Piece};
use hayro_interpret::kurbo::Rect;

use super::blocks::{Block, has_unseen_sign, is_formula_sign};
use super::lines::{Line, is_east_asian, is_word_gap};
use super::page_content::{DrawingKind, Letter, PageContent};
use super::right_to_left::mirrored;
use super::{Part, ReadPage};

/// What a mark of a text stands for.
#[derive(Debug, Clone)]
pub(super) enum Marked {
    /// Drawn again as it was, where the translation has it.
    Formula(Formula),
    Bold,
    Italic,
    Underlined,
    /// By the page and the number of the link on it.
    Link {
        page: usize,
        link: usize,
        is_underlined: bool,
        colour: [u8; 3],
    },
}

/// Letters with their exact places to one another, and the lines drawn among them.
#[derive(Debug, Clone)]
pub(super) struct Formula {
    pub page: usize,
    pub letters: Vec<usize>,
    pub drawings: Vec<usize>,
    pub area: Rect,
    /// Of the line it stands in.
    pub baseline: f64,
}

/// A link that is found again in the translation by what it says, such as "[12]" or a year. That is surer
/// than a mark around each of the hundred in a paper.
#[derive(Debug, Clone)]
pub(super) struct NamedLink {
    pub page: usize,
    pub link: usize,
    pub says: String,
    pub colour: [u8; 3],
}

#[derive(Debug, Clone, Default)]
pub(super) struct Words {
    pub text: MarkedText,
    pub marks: BTreeMap<u32, Marked>,
    pub named_links: Vec<NamedLink>,
    pub is_bold: bool,
    pub is_italic: bool,
}

/// How a letter looks, as far as it is told to a translator.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Look {
    link: Option<(usize, usize)>,
    is_bold: bool,
    is_italic: bool,
    is_underlined: bool,
}

struct Sign<'a> {
    letter: &'a Letter,
    page: usize,
    number: usize,
    baseline: f64,
    /// Whether it is set smaller than the words, and higher or lower.
    is_set_off: bool,
    is_formula: bool,
    /// Whether a line drawn before it stands for a "_".
    has_underscore_before: bool,
    /// Whether it stands only for the end of a line.
    is_line_hyphen: bool,
    /// Whether it is a bracket that is drawn the other way round than it is written.
    is_mirrored: bool,
    look: Look,
}

/// The parts between two spaces.
struct Word<'a> {
    signs: Vec<Sign<'a>>,
}

/// Every word of the document that does not end at a hyphen, to tell a word cut at the end of a line from
/// one written with a hyphen.
pub(super) fn known_words(pages: &[ReadPage]) -> HashSet<String> {
    let mut known = HashSet::new();
    for page in pages {
        for line in page.blocks.iter().flat_map(|block| &block.lines) {
            let text = line.text(&page.content);
            for word in text.split_whitespace() {
                let word =
                    word.trim_matches(|letter: char| !letter.is_alphanumeric() && letter != '-');
                if !word.ends_with('-') {
                    known.insert(word.to_lowercase());
                }
            }
        }
    }
    known
}

/// How many letters a sign at the start of an item has, such as "•" or "(2)". It stays where it is.
pub(super) fn letters_of_item_sign(block: &Block, page: &PageContent) -> usize {
    // On the right it would be at the wrong end of a translation that is read from the left, so it is a part of the
    // text there.
    if block.is_from_right && !page.is_recognised {
        return 0;
    }
    let Some(line) = block
        .lines
        .first()
        .filter(|_| !has_unseen_sign(&block.lines, page))
    else {
        return 0;
    };
    let gap = line
        .as_read(page)
        .iter()
        .position(|letter| letter.begins_a_word);
    // A bullet may touch the word after it.
    match gap {
        Some(at) if at <= 8 => at,
        _ => 1,
    }
}

pub(super) fn words(pages: &[ReadPage], parts: &[Part], known: &HashSet<String>) -> Words {
    let mut words = words_of(pages, parts, known);
    formulas_of_the_layout(&mut words, pages);
    let letters = || {
        words
            .iter()
            .flat_map(|word| &word.signs)
            .filter(|sign| is_wordy(sign))
    };
    let all = letters().count();
    let bold = letters().filter(|sign| sign.look.is_bold).count();
    let italic = letters().filter(|sign| sign.look.is_italic).count();
    let (is_bold, is_italic) = (bold * 10 > all * 9, italic * 10 > all * 9);
    for sign in words.iter_mut().flat_map(|word| &mut word.signs) {
        // Against how the whole text looks.
        sign.look.is_bold &= !is_bold;
        sign.look.is_italic &= !is_italic;
    }
    single_letters_as_formulas(&mut words);
    without_small_looks(&mut words, |look| &mut look.is_bold);
    without_small_looks(&mut words, |look| &mut look.is_italic);
    small_words_as_formulas(&mut words);
    let mut writer = Writer::new(pages);
    let formulas = formulas_of(&words);
    for (at, word) in words.iter().enumerate() {
        writer.word(word, &formulas[at], at > 0);
    }
    writer.finish(is_bold, is_italic)
}

/// A word, most of which a layout model takes for a formula, is one.
fn formulas_of_the_layout(words: &mut [Word<'_>], pages: &[ReadPage]) {
    for word in words {
        let is_in_one = |sign: &Sign<'_>| {
            let layout = pages[sign.page].layout.as_ref();
            let y = sign.baseline - 0.3 * sign.letter.size;
            !sign.letter.is_recognised
                && layout.is_some_and(|layout| layout.is_in_a_formula(sign.letter.middle(), y))
        };
        let is_in_one: Vec<bool> = word.signs.iter().map(is_in_one).collect();
        if 2 * is_in_one.iter().filter(|it| **it).count() > is_in_one.len() {
            for (sign, is_in_one) in word.signs.iter_mut().zip(is_in_one) {
                sign.is_formula |= is_in_one;
            }
        }
    }
}

/// A letter by itself that is bold or slanted, unlike the words around it, is the name of something in a
/// formula.
fn single_letters_as_formulas(words: &mut [Word<'_>]) {
    for word in words {
        let mut wordy = word.signs.iter_mut().filter(|sign| is_wordy(sign));
        if let (Some(only), None) = (wordy.next(), wordy.next())
            && (only.look.is_bold || only.look.is_italic)
            && !only.letter.is_recognised
        {
            only.is_formula = true;
        }
    }
}

/// The name set small and low beside the sign of a formula, as in "d" with "model".
fn small_words_as_formulas(words: &mut [Word<'_>]) {
    for word in words {
        let Some(main) = word
            .signs
            .iter()
            .find(|sign| sign.is_formula && !sign.is_set_off)
        else {
            continue;
        };
        let (size, baseline) = (main.letter.size, main.letter.baseline);
        for sign in &mut word.signs {
            if sign.letter.size < 0.87 * size
                && (sign.letter.baseline - baseline).abs() > 0.08 * size
            {
                sign.is_set_off = true;
                sign.is_formula = true;
            }
        }
    }
}

/// A comma that is slanted, or "e.g.", is not worth a mark.
fn without_small_looks(words: &mut [Word<'_>], part: impl Fn(&mut Look) -> &mut bool) {
    let mut signs: Vec<&mut Sign<'_>> = words.iter_mut().flat_map(|word| &mut word.signs).collect();
    let mut from = 0;
    while from < signs.len() {
        let is_set = *part(&mut signs[from].look);
        let length = signs[from..]
            .iter_mut()
            .map(|sign| *part(&mut sign.look))
            .take_while(|it| *it == is_set)
            .count();
        let run = &mut signs[from..from + length];
        let letters = run.iter().filter(|sign| is_wordy(sign)).count();
        if is_set && letters < 4 {
            for sign in run {
                *part(&mut sign.look) = false;
            }
        }
        from += length;
    }
}

fn is_wordy(sign: &Sign<'_>) -> bool {
    !sign.is_formula && sign.letter.text.chars().any(char::is_alphabetic)
}

fn words_of<'a>(pages: &'a [ReadPage], parts: &[Part], known: &HashSet<String>) -> Vec<Word<'a>> {
    let mut words: Vec<Word<'a>> = Vec::new();
    let mut ends_open = false;
    for part in parts {
        let page = &pages[part.page];
        let content = &page.content;
        let block = &page.blocks[part.block];
        let mut to_skip = part.skipped_letters;
        for line in &block.lines {
            let mut before: Option<&Letter> = None;
            for read in line.as_read(content) {
                if to_skip > 0 {
                    to_skip -= 1;
                    continue;
                }
                let mut sign = sign(page, part.page, line, read.number);
                sign.is_mirrored = read.is_mirrored;
                sign.has_underscore_before = before.is_some_and(|before| {
                    is_word_gap(before, sign.letter)
                        && underscore(content, before, sign.letter).is_some()
                });
                let begins_a_word = match before {
                    _ if sign.has_underscore_before => false,
                    Some(_) => read.begins_a_word,
                    None => !ends_open,
                };
                before = Some(sign.letter);
                match words.last_mut() {
                    Some(word) if !begins_a_word => word.signs.push(sign),
                    _ => words.push(Word { signs: vec![sign] }),
                }
            }
            let next = next_line_start(pages, parts, part, line);
            ends_open = words
                .last_mut()
                .is_some_and(|word| goes_on_in_next_line(word, next.as_deref(), known, content));
        }
    }
    words
}

/// The first word of the line after this one.
fn next_line_start(pages: &[ReadPage], parts: &[Part], part: &Part, line: &Line) -> Option<String> {
    let mut lines = parts.iter().flat_map(|part| {
        pages[part.page].blocks[part.block]
            .lines
            .iter()
            .map(move |line| (part, line))
    });
    lines.find(|(other, it)| std::ptr::eq(*other, part) && std::ptr::eq(*it, line))?;
    let (part, next) = lines.next()?;
    let text = next.text(&pages[part.page].content);
    text.split_whitespace().next().map(str::to_owned)
}

/// Whether the next line goes on without a space: after a word cut by a hyphen, and in Chinese or Japanese.
fn goes_on_in_next_line(
    word: &mut Word<'_>,
    next: Option<&str>,
    known: &HashSet<String>,
    _: &PageContent,
) -> bool {
    let (Some(last), Some(next)) = (word.signs.last(), next) else {
        return false;
    };
    let text = last.letter.text.as_str();
    if text.chars().any(is_east_asian) && next.starts_with(is_east_asian) {
        return true;
    }
    if !matches!(text, "-" | "\u{ad}" | "\u{2010}") || word.signs.len() < 2 || last.is_formula {
        return false;
    }
    let begin: String = word.signs[..word.signs.len() - 1]
        .iter()
        .map(|sign| sign.letter.text.as_str())
        .collect();
    let begin = begin.trim_start_matches(|letter: char| !letter.is_alphanumeric());
    // Of "low/mid/high" only the last counts.
    let begin = begin
        .rsplit(['/', '—', '–'])
        .next()
        .unwrap_or(begin)
        .to_lowercase();
    let end = next
        .trim_matches(|letter: char| !letter.is_alphanumeric() && letter != '-')
        .to_lowercase();
    let joined = format!("{begin}{end}");
    // "high" and "level" are words by themselves, "residu" and "al" are not.
    let are_words =
        begin.len() > 2 && end.len() > 2 && known.contains(&begin) && known.contains(&end);
    let is_written_with_it =
        !known.contains(&joined) && (are_words || known.contains(&format!("{begin}-{end}")));
    let is_cut = next.starts_with(char::is_lowercase)
        && begin.ends_with(char::is_alphabetic)
        && !begin.contains('-')
        && !is_written_with_it;
    if let Some(last) = word.signs.last_mut() {
        last.is_line_hyphen = is_cut;
    }
    true
}

fn sign<'a>(page: &'a ReadPage, page_number: usize, line: &Line, number: usize) -> Sign<'a> {
    let letter = &page.content.letters[number];
    let font = &page.content.fonts[letter.font];
    let is_set_off = letter.size < 0.87 * line.size
        && (letter.baseline - line.baseline).abs() > 0.08 * line.size;
    let is_sign = letter
        .text
        .chars()
        .any(|one| is_formula_sign(one) && one != '+' && one != '<' && one != '>');
    let middle = (letter.middle(), letter.baseline - 0.25 * letter.size);
    let link = page
        .links
        .iter()
        .position(|link| link.areas.iter().any(|area| area.contains(middle)));
    let mut level_lines = page
        .content
        .level_lines
        .iter()
        .map(|&at| &page.content.drawings[at]);
    let is_underlined = level_lines.any(|drawing| {
        is_underline(drawing.kind, drawing.area, line, &page.content)
            && drawing.area.x0 <= letter.middle()
            && letter.middle() <= drawing.area.x1
    });
    // Without its text it can only be shown as it is.
    // What was read in a picture cannot be shown again as it is.
    let is_formula = !letter.is_recognised
        && (font.is_for_formulas || is_set_off || is_sign || letter.text.is_empty());
    Sign {
        letter,
        page: page_number,
        number,
        baseline: line.baseline,
        is_set_off,
        is_formula,
        has_underscore_before: false,
        is_line_hyphen: false,
        is_mirrored: false,
        look: Look {
            link: link.map(|link| (page_number, link)),
            is_bold: font.is_bold,
            is_italic: font.is_italic,
            is_underlined,
        },
    }
}

/// Whether something drawn is a line under the words of this line of text.
pub(super) fn is_underline(kind: DrawingKind, area: Rect, line: &Line, page: &PageContent) -> bool {
    // It begins and ends where a letter does, which the line over a root in the next line hardly will.
    let is_an_end = |x: f64, end: fn(&Letter) -> f64| {
        line.letters
            .iter()
            .any(|&at| (end(&page.letters[at]) - x).abs() < 0.12 * line.size)
    };
    kind != DrawingKind::Picture
        && area.height() < 0.15 * line.size
        && area.y0 > line.baseline
        && area.y1 < line.baseline + 0.35 * line.size
        && area.x0 > line.area.x0 - 0.3 * line.size
        && area.x1 < line.area.x1 + 0.3 * line.size
        && is_an_end(area.x0, |letter| letter.left)
        && is_an_end(area.x1, |letter| letter.right)
        && !is_over_a_root(area, page)
}

/// Whether it is the line over what is under a root, in the line of text below.
pub(super) fn is_over_a_root(area: Rect, page: &PageContent) -> bool {
    page.letters.iter().any(|letter| {
        letter.text.contains('√')
            && (letter.right - area.x0).abs() < 0.2 * letter.size
            && letter.top < area.y1 + 0.3 * letter.size
            && letter.bottom > area.y1
    })
}

/// The number of the drawing between two letters that is a "_", which some programs draw as a line.
pub(super) fn underscore(page: &PageContent, before: &Letter, after: &Letter) -> Option<usize> {
    let size = before.size;
    page.level_lines.iter().copied().find(|&number| {
        let area = page.drawings[number].area;
        area.height() < 0.1 * size
            && area.width() > 0.15 * size
            && area.width() < 0.7 * size
            && area.x0 > before.right - 0.1 * size
            && area.x1 < after.left + 0.1 * size
            && area.y0 > before.baseline - 0.05 * size
            && area.y1 < before.baseline + 0.3 * size
    })
}

/// For each sign of each word, whether it belongs to a formula.
fn formulas_of(words: &[Word<'_>]) -> Vec<Vec<bool>> {
    let mut formulas: Vec<Vec<bool>> = words.iter().map(formula_in).collect();
    let is_whole = |formula: &[bool]| !formula.is_empty() && formula.iter().all(|it| *it);
    // "= 64" and "3 +" belong to the formula beside them.
    let is_number = |word: &Word<'_>| {
        let text: String = word
            .signs
            .iter()
            .map(|sign| sign.letter.text.as_str())
            .collect();
        text.starts_with(|first: char| first.is_ascii_digit())
            && text
                .chars()
                .all(|one| one.is_ascii_digit() || ".,%".contains(one))
    };
    let is_operator = |word: &Word<'_>| {
        word.signs.len() == 1
            && word.signs[0]
                .letter
                .text
                .chars()
                .all(|one| !one.is_alphanumeric())
    };
    for at in 0..words.len() {
        if is_whole(&formulas[at]) || !is_number(&words[at]) {
            continue;
        }
        let after = at > 0 && is_whole(&formulas[at - 1]) && is_operator(&words[at - 1]);
        let before =
            at + 1 < words.len() && is_whole(&formulas[at + 1]) && is_operator(&words[at + 1]);
        if after || before {
            let signs = &words[at].signs;
            let ends = signs
                .iter()
                .rposition(|sign| !matches!(sign.letter.text.as_str(), "." | ","))
                .map_or(0, |at| at + 1);
            formulas[at] = (0..signs.len()).map(|at| at < ends).collect();
        }
    }
    formulas
}

fn formula_in(word: &Word<'_>) -> Vec<bool> {
    let signs = &word.signs;
    let own: Vec<bool> = signs.iter().map(|sign| sign.is_formula).collect();
    if !own.contains(&true) {
        return own;
    }
    let mut longest = 0;
    let mut length = 0;
    for sign in signs {
        length = if is_wordy(sign) { length + 1 } else { 0 };
        longest = longest.max(length);
    }
    // Words with a formula or a footnote sign beside them.
    let has_only_signs_set_off = signs.iter().all(|sign| sign.is_set_off || !sign.is_formula);
    if longest >= 3 || (longest == 2 && has_only_signs_set_off) {
        return own;
    }
    let is_end = |sign: &Sign<'_>| {
        !sign.is_set_off && matches!(sign.letter.text.as_str(), "." | "," | ";" | ":" | "?" | "!")
    };
    let mut end = signs.len();
    while end > 0 && is_end(&signs[end - 1]) {
        end -= 1;
    }
    let mut start = 0;
    // Brackets around it are of the sentence when their partner is not within.
    let count = |from: usize, to: usize, which: &str| {
        signs[from..to]
            .iter()
            .filter(|sign| sign.letter.text == which)
            .count()
    };
    if start < end
        && signs[start].letter.text == "("
        && count(start, end, "(") > count(start, end, ")")
    {
        start += 1;
    }
    while end > start
        && signs[end - 1].letter.text == ")"
        && count(start, end, ")") > count(start, end, "(")
    {
        end -= 1;
        while end > start && is_end(&signs[end - 1]) {
            end -= 1;
        }
    }
    (0..signs.len())
        .map(|at| (start..end).contains(&at))
        .collect()
}

/// Puts the pieces together.
struct Writer<'a> {
    pages: &'a [ReadPage],
    pieces: Vec<Piece>,
    marks: BTreeMap<u32, Marked>,
    named_links: Vec<NamedLink>,
    /// The marks that are open, the outermost first.
    open: Vec<(u32, LookPart)>,
    formula: Vec<(usize, usize, f64)>,
    formula_is_set_off: bool,
    link_words: Option<((usize, usize), String, [u8; 3])>,
    next: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum LookPart {
    Link((usize, usize), bool),
    Bold,
    Italic,
    Underlined,
}

impl<'a> Writer<'a> {
    fn new(pages: &'a [ReadPage]) -> Self {
        Self {
            pages,
            pieces: Vec::new(),
            marks: BTreeMap::new(),
            named_links: Vec::new(),
            open: Vec::new(),
            formula: Vec::new(),
            formula_is_set_off: true,
            link_words: None,
            next: 1,
        }
    }

    fn word(&mut self, word: &Word<'_>, is_formula: &[bool], has_space_before: bool) {
        for (at, (sign, &is_formula)) in word.signs.iter().zip(is_formula).enumerate() {
            let has_space = at == 0 && has_space_before;
            if is_formula {
                if has_space && self.formula.is_empty() {
                    self.space(sign.look);
                }
                if self.formula.is_empty() {
                    self.formula_is_set_off = true;
                }
                self.formula_is_set_off &= sign.is_set_off;
                self.formula.push((sign.page, sign.number, sign.baseline));
                continue;
            }
            self.end_formula();
            if has_space {
                self.space(sign.look);
            }
            self.change_look(sign.look, sign.letter.colour);
            if sign.has_underscore_before {
                self.pieces.push(Piece::Text("_".into()));
            }
            if !sign.is_line_hyphen {
                if let Some((_, says, _)) = &mut self.link_words {
                    says.push_str(&sign.letter.text);
                }
                let mut text = normal(&sign.letter.text);
                if sign.is_mirrored {
                    text = mirrored(&text);
                }
                self.pieces.push(Piece::Text(text));
            }
        }
    }

    /// The space belongs to what both words beside it look like.
    fn space(&mut self, next: Look) {
        self.end_formula();
        let wanted = parts_of(next);
        let stays = self
            .open
            .iter()
            .zip(&wanted)
            .take_while(|((_, a), b)| a == *b)
            .count();
        self.close_down_to(stays);
        if let Some((_, says, _)) = &mut self.link_words {
            says.push(' ');
        }
        self.pieces.push(Piece::Text(" ".into()));
    }

    fn change_look(&mut self, look: Look, colour: [u8; 3]) {
        // Links that are found by what they say have no marks.
        if self.link_words.as_ref().map(|(link, ..)| *link) != look.link {
            self.end_named_link();
            self.link_words = look.link.map(|link| (link, String::new(), colour));
        }
        let wanted = parts_of(look);
        let stays = self
            .open
            .iter()
            .zip(&wanted)
            .take_while(|((_, a), b)| a == *b)
            .count();
        if stays == self.open.len() && stays == wanted.len() {
            return;
        }
        self.close_down_to(stays);
        for part in wanted.into_iter().skip(stays) {
            let number = self.next;
            self.next += 1;
            let (kind, marked) = match part {
                LookPart::Link((page, link), is_underlined) => (
                    MarkKind::LINK,
                    Marked::Link {
                        page,
                        link,
                        is_underlined,
                        colour,
                    },
                ),
                LookPart::Bold => (MarkKind::BOLD, Marked::Bold),
                LookPart::Italic => (MarkKind::ITALIC, Marked::Italic),
                LookPart::Underlined => (MarkKind::UNDERLINED, Marked::Underlined),
            };
            self.marks.insert(number, marked);
            self.pieces.push(Piece::Start(Mark::new(number, kind)));
            self.open.push((number, part));
        }
    }

    fn close_down_to(&mut self, stays: usize) {
        while self.open.len() > stays {
            if let Some((number, _)) = self.open.pop() {
                self.pieces.push(Piece::End(number));
            }
        }
    }

    fn end_named_link(&mut self) {
        if let Some(((page, link), says, colour)) = self.link_words.take() {
            let says = says.trim().to_owned();
            if !says.is_empty() {
                self.named_links.push(NamedLink {
                    page,
                    link,
                    says,
                    colour,
                });
            }
        }
    }

    fn end_formula(&mut self) {
        // One that runs over the end of a line cannot be drawn as one.
        let mut lines: Vec<(usize, f64, Vec<usize>)> = Vec::new();
        for (page, number, baseline) in std::mem::take(&mut self.formula) {
            match lines.last_mut() {
                Some((last, height, letters)) if *last == page && *height == baseline => {
                    letters.push(number)
                }
                _ => lines.push((page, baseline, vec![number])),
            }
        }
        for (page, baseline, letters) in lines {
            let content = &self.pages[page].content;
            let formula = formula(content, page, baseline, letters);
            let shows: String = formula
                .letters
                .iter()
                .map(|&at| content.letters[at].text.as_str())
                .collect();
            let kind = if self.formula_is_set_off && shows.chars().count() <= 3 {
                MarkKind::FOOTNOTE_SIGN
            } else {
                MarkKind::FORMULA
            };
            let number = self.next;
            self.next += 1;
            self.marks.insert(number, Marked::Formula(formula));
            self.pieces
                .push(Piece::Single(Mark::new(number, kind).showing(&shows)));
        }
    }

    fn finish(mut self, is_bold: bool, is_italic: bool) -> Words {
        self.end_formula();
        self.close_down_to(0);
        self.end_named_link();
        let mut words = Words {
            text: self.pieces.into(),
            marks: self.marks,
            named_links: self.named_links,
            is_bold,
            is_italic,
        };
        words.without_marks_for_named_links();
        words
    }
}

fn parts_of(look: Look) -> Vec<LookPart> {
    let mut parts = Vec::new();
    match look.link {
        Some(link) => parts.push(LookPart::Link(link, look.is_underlined)),
        None if look.is_underlined => parts.push(LookPart::Underlined),
        None => {}
    }
    if look.is_bold {
        parts.push(LookPart::Bold);
    }
    if look.is_italic {
        parts.push(LookPart::Italic);
    }
    parts
}

pub(super) fn formula(
    content: &PageContent,
    page: usize,
    baseline: f64,
    letters: Vec<usize>,
) -> Formula {
    let areas = letters.iter().map(|&at| {
        let letter = &content.letters[at];
        Rect::new(letter.left, letter.top, letter.right, letter.bottom)
    });
    let area = areas.reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO);
    let size = letters
        .iter()
        .map(|&at| content.letters[at].size)
        .fold(0.0, f64::max);
    let around = area.inflate(1.0, (0.3 * size).max(2.0));
    // The line of a fraction or over a root.
    let drawings: Vec<usize> = (0..content.drawings.len())
        .filter(|&at| {
            let drawing = &content.drawings[at];
            drawing.kind != DrawingKind::Picture
                && drawing.area.height() < 1.5
                && around.contains_rect(drawing.area)
        })
        .collect();
    let area = drawings
        .iter()
        .fold(area, |area, &at| area.union(content.drawings[at].area));
    Formula {
        page,
        letters,
        drawings,
        area,
        baseline,
    }
}

/// Joined letters such as "ﬁ" as the letters they are.
fn normal(text: &str) -> String {
    text.chars()
        .flat_map(|letter| match letter {
            'ﬀ' => vec!['f', 'f'],
            'ﬁ' => vec!['f', 'i'],
            'ﬂ' => vec!['f', 'l'],
            'ﬃ' => vec!['f', 'f', 'i'],
            'ﬄ' => vec!['f', 'f', 'l'],
            other => vec![other],
        })
        .collect()
}

impl Words {
    /// A link that says something with a digit in it is found again by that.
    fn without_marks_for_named_links(&mut self) {
        let is_findable =
            |says: &str| says.chars().count() <= 14 && says.chars().any(|one| one.is_ascii_digit());
        self.named_links.retain(|link| is_findable(&link.says));
        let named: HashSet<(usize, usize)> = self
            .named_links
            .iter()
            .map(|link| (link.page, link.link))
            .collect();
        let unneeded: HashSet<u32> = self
            .marks
            .iter()
            .filter(|(_, marked)| matches!(marked, Marked::Link { page, link, .. } if named.contains(&(*page, *link))))
            .map(|(&number, _)| number)
            .collect();
        self.marks.retain(|number, _| !unneeded.contains(number));
        let pieces = Vec::from(std::mem::take(&mut self.text));
        let is_needed = |piece: &Piece| match piece {
            Piece::Start(mark) => !unneeded.contains(&mark.number),
            Piece::End(number) => !unneeded.contains(number),
            _ => true,
        };
        self.text = pieces
            .into_iter()
            .filter(is_needed)
            .collect::<Vec<_>>()
            .into();
    }
}
