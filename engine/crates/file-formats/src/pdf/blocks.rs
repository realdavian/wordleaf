//! Paragraphs, headings, cells and formulas, made from the lines of a page.

use std::collections::BTreeMap;

use hayro_interpret::kurbo::Rect;

use super::layout::{LayoutKind, PageLayout};
use super::lines::{Line, UNKNOWN, is_east_asian, lines, with_wide_gaps_closed};
use super::page_content::PageContent;
use super::tables::{Table, rules, tables};
use super::words::is_over_a_root;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BlockKind {
    Text,
    Title,
    ListItem,
    TableCell,
    /// Stays as it is.
    Formula,
    /// The words in a picture or chart, which stay too.
    Figure,
}

#[derive(Debug, Clone)]
pub(super) struct Block {
    pub kind: BlockKind,
    /// From top to bottom.
    pub lines: Vec<Line>,
    pub area: Rect,
    /// Whether its lines begin on the right, as in Hebrew and Arabic.
    pub is_from_right: bool,
}

impl Block {
    fn new(kind: BlockKind, lines: Vec<Line>, page: &PageContent) -> Self {
        let areas = lines.iter().map(|line| line.area);
        let from_right = lines.iter().filter(|line| line.is_read_from_right(page));
        Self {
            kind,
            is_from_right: 2 * from_right.count() > lines.len(),
            area: areas.reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO),
            lines,
        }
    }

    /// Where something stands, counted from the side on which the lines begin.
    pub fn seen_from_its_side(&self, area: Rect) -> Rect {
        if self.is_from_right {
            Rect::new(-area.x1, area.y0, -area.x0, area.y1)
        } else {
            area
        }
    }
}

/// The blocks of a page in the order in which they are read. The layout, where there is one, says what is a figure or a
/// formula and which lines belong together; the rules say the rest.
pub(super) fn blocks(page: &PageContent, layout: Option<&PageLayout>) -> Vec<Block> {
    let no_layout = PageLayout::default();
    let layout = layout.unwrap_or(&no_layout);
    let rules = rules(page);
    let mut staying: BTreeMap<usize, Vec<Line>> = BTreeMap::new();
    let mut lines = lines(page);
    lines.retain(|line| {
        let part = layout.part_of(line.area).filter(|&part| {
            matches!(
                layout.kind_of(part),
                LayoutKind::Figure | LayoutKind::Formula
            )
        });
        if let Some(part) = part {
            staying.entry(part).or_default().push(line.clone());
        }
        part.is_none()
    });
    let tables = tables(&lines, &rules);
    let mut in_tables: Vec<Vec<Line>> = tables.iter().map(|_| Vec::new()).collect();
    let mut running = Vec::new();
    for line in lines {
        // Two columns of text side by side look like cells to the rules.
        let is_text = layout
            .part_of(line.area)
            .is_some_and(|part| layout.is_one_text(part));
        let table = tables.iter().position(|table| table.holds(&line));
        if let Some(at) = table.filter(|_| !is_text) {
            in_tables[at].push(line);
        } else {
            running.push(line);
        }
    }
    let running = with_wide_gaps_closed(running, page, |line| {
        layout
            .part_of(line.area)
            .filter(|&part| layout.is_one_text(part))
    });
    let usual_size = usual_size(&running);
    let mut blocks: Vec<Block> = paragraphs(running, page, &rules, layout)
        .into_iter()
        .map(|Paragraph { lines, part, .. }| {
            let is_formula = lines.iter().all(|line| is_formula(line, page));
            let by_rules = || match kind_of(&lines, page, usual_size) {
                _ if is_formula => BlockKind::Formula,
                kind => kind,
            };
            let kind = match part.map(|part| layout.kind_of(part)) {
                Some(LayoutKind::Title) => BlockKind::Title,
                Some(LayoutKind::Table) if !is_formula => BlockKind::TableCell,
                Some(LayoutKind::Text) => match kind_of(&lines, page, usual_size) {
                    BlockKind::Title => BlockKind::Text,
                    kind => kind,
                },
                _ => by_rules(),
            };
            Block::new(kind, lines, page)
        })
        .collect();
    blocks.extend(staying.into_iter().map(|(part, lines)| {
        let kind = if layout.kind_of(part) == LayoutKind::Figure {
            BlockKind::Figure
        } else {
            BlockKind::Formula
        };
        Block::new(kind, lines, page)
    }));
    let cells = |(table, lines): (&Table, Vec<Line>)| table.cells(lines);
    blocks.extend(
        tables
            .iter()
            .zip(in_tables)
            .flat_map(cells)
            .map(|lines| Block::new(BlockKind::TableCell, lines, page)),
    );
    in_reading_order(blocks)
}

/// The size most lines have, counted by their letters.
fn usual_size(lines: &[Line]) -> f64 {
    let mut sizes: Vec<(f64, usize)> = Vec::new();
    for line in lines {
        match sizes
            .iter_mut()
            .find(|(size, _)| (size - line.size).abs() < 0.3)
        {
            Some((_, count)) => *count += line.letters.len(),
            None => sizes.push((line.size, line.letters.len())),
        }
    }
    sizes
        .into_iter()
        .max_by_key(|&(_, count)| count)
        .map_or(10.0, |(size, _)| size)
}

fn kind_of(lines: &[Line], page: &PageContent, usual_size: f64) -> BlockKind {
    let first = &lines[0];
    let is_bold = lines.iter().all(|line| line.font(page).is_bold);
    if lines.len() <= 4
        && (first.size > 1.12 * usual_size || (is_bold && first.size > 0.95 * usual_size))
    {
        return BlockKind::Title;
    }
    if begins_an_item(&text_of(first, page)) || has_unseen_sign(lines, page) {
        return BlockKind::ListItem;
    }
    BlockKind::Text
}

/// Whether a line is a formula by itself, and not words with one among them.
fn is_formula(line: &Line, page: &PageContent) -> bool {
    let letters = line.letters.iter().map(|&at| &page.letters[at]);
    let (mut for_formulas, mut all) = (0, 0);
    for letter in letters {
        all += 1;
        let is_sign = letter.text.chars().any(is_formula_sign);
        for_formulas += usize::from(page.fonts[letter.font].is_for_formulas || is_sign);
    }
    if for_formulas == 0 {
        return false;
    }
    let text = line.text(page);
    // "softmax(" is a word of a formula too.
    let is_word = |word: &&str| {
        !word.ends_with('(') && word.chars().filter(|one| one.is_alphabetic()).count() >= 4
    };
    let in_words: usize = text
        .split_inclusive(|letter: char| !letter.is_alphabetic())
        .filter(is_word)
        .map(|word| word.chars().count())
        .sum();
    in_words * 2 < all && for_formulas * 5 >= all
}

pub(super) fn is_formula_sign(letter: char) -> bool {
    matches!(letter, '=' | '<' | '>' | '+' | '±' | '×' | '÷' | '√' | '∂' | '\u{2200}'..='\u{22ff}' | '\u{2700}'..='\u{27bf}' | '\u{2a00}'..='\u{2aff}' | '\u{1d400}'..='\u{1d7ff}')
}

/// Whether it is an item whose sign is only drawn. Hidden text then begins where the sign does, to the left
/// of the other lines.
pub(super) fn has_unseen_sign(lines: &[Line], page: &PageContent) -> bool {
    let [first, others @ ..] = lines else {
        return false;
    };
    let is_hidden = first
        .letters
        .first()
        .is_some_and(|&at| page.letters[at].is_hidden && !page.letters[at].is_recognised);
    let hang = |line: &Line| line.area.x0 - first.area.x0;
    is_hidden
        && !others.is_empty()
        && others
            .iter()
            .all(|line| (0.5 * first.size..3.0 * first.size).contains(&hang(line)))
}

/// The words of a line. The "1" of many typewriters is read as another letter that looks like it.
fn text_of(line: &Line, page: &PageContent) -> String {
    let text = line.text(page);
    match text.strip_prefix(['I', 'l']) {
        Some(rest) if page.is_recognised && rest.starts_with(['.', ')']) => format!("1{rest}"),
        _ => text,
    }
}

fn begins_an_item(text: &str) -> bool {
    let mut letters = text.chars();
    let Some(first) = letters.next() else {
        return false;
    };
    if matches!(
        first,
        '•' | '◦' | '▪' | '■' | '●' | '○' | '‣' | '–' | '·' | '∙' | '►' | '✓'
    ) {
        return true;
    }
    if matches!(first, '-' | '—') && letters.next().is_some_and(char::is_whitespace) {
        return true;
    }
    let word = text.split_whitespace().next().unwrap_or(text);
    if !text.trim_end().contains(' ') {
        return false;
    }
    if word.chars().count() <= 4 && word.chars().all(|one| UNKNOWN.contains(one)) {
        return true;
    }
    let inner = word.trim_start_matches(['(', '[']);
    let label = inner.trim_end_matches([')', ']', '.']);
    let is_closed = label.len() < inner.len();
    let is_number =
        !label.is_empty() && label.len() <= 3 && label.bytes().all(|byte| byte.is_ascii_digit());
    let is_letter = label.len() == 1 && label.bytes().all(|byte| byte.is_ascii_lowercase());
    let is_closed_by_bracket = inner.ends_with([')', ']']);
    is_closed && (is_number || (is_letter && is_closed_by_bracket))
}

/// Whether it begins with a sign that stands only before an item. A dash may stand between two words of a sentence.
fn begins_with_a_bullet(text: &str) -> bool {
    begins_an_item(text)
        && !text.starts_with(|first: char| first.is_ascii_alphanumeric() || "([-–—".contains(first))
}

struct Paragraph {
    /// At least one.
    lines: Vec<Line>,
    /// The part of the layout that its last line is in.
    part: Option<usize>,
    /// Whether the last line has another beside it in that part.
    is_in_a_row: bool,
}

impl Paragraph {
    fn last(&self) -> &Line {
        &self.lines[self.lines.len() - 1]
    }
}

/// From this distance on, in letter sizes, a layout model often takes each line for a paragraph, and the rules, which
/// learn from the page how far apart its lines are, know better.
const FAR_APART: f64 = 1.7;

/// Puts the lines of each paragraph together.
fn paragraphs(
    lines: Vec<Line>,
    page: &PageContent,
    rules: &[Rect],
    layout: &PageLayout,
) -> Vec<Paragraph> {
    let spacings = LineSpacings::new(&lines, page);
    let parts: Vec<_> = lines.iter().map(|line| layout.part_of(line.area)).collect();
    let mut paragraphs: Vec<Paragraph> = Vec::new();
    for at in 0..lines.len() {
        let line = &lines[at];
        let part = parts[at];
        let is_in_a_row = part.is_some()
            && lines.iter().zip(&parts).any(|(other, of_other)| {
                *of_other == part
                    && other.area != line.area
                    && (other.baseline - line.baseline).abs() < 0.3 * line.size
            });
        if let Some(number) = same_text_above(&paragraphs, line, part, page, layout, &spacings) {
            paragraphs[number].lines.push(line.clone());
            continue;
        }
        // The paragraph right above, when there is only one.
        let mut above = paragraphs
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, paragraph)| {
                let last = paragraph.last();
                is_right_under(last, line, &spacings) && !is_only_an_accent(last, page)
            });
        let nearest = above.next().map(|(number, _)| number);
        // Two side by side, and it is not clear to which it belongs.
        let height = |number: usize| paragraphs[number].last().baseline;
        let is_only_one = nearest.is_none_or(|nearest| {
            above.all(|(other, _)| (height(other) - height(nearest)).abs() > 0.5 * line.size)
        });
        // Another piece at the same height under the same paragraph: columns begin here.
        let has_neighbour = nearest.is_some_and(|number| {
            let last = paragraphs[number].last();
            lines.iter().enumerate().any(|(other, neighbour)| {
                other != at
                    && (neighbour.baseline - line.baseline).abs() < 0.3 * line.size
                    && is_right_under(last, neighbour, &spacings)
                    && !is_only_an_accent(neighbour, page)
            })
        });
        match nearest {
            Some(number)
                if is_only_one
                    && !has_neighbour
                    && (paragraphs[number].part == part
                        || !is_in_a_row && may_go_on(&paragraphs[number], line, part, layout))
                    && goes_on(&paragraphs[number].lines, line, page, &spacings)
                    && !is_ruled_off(&paragraphs[number].lines, line, rules, page) =>
            {
                paragraphs[number].lines.push(line.clone());
                paragraphs[number].part = part;
                paragraphs[number].is_in_a_row = is_in_a_row;
            }
            _ => paragraphs.push(Paragraph {
                lines: vec![line.clone()],
                part,
                is_in_a_row,
            }),
        }
    }
    paragraphs
}

/// The paragraph above that a line goes on with because the layout has both in one text.
fn same_text_above(
    paragraphs: &[Paragraph],
    line: &Line,
    part: Option<usize>,
    page: &PageContent,
    layout: &PageLayout,
    spacings: &LineSpacings,
) -> Option<usize> {
    let part = part.filter(|&part| layout.is_one_text(part))?;
    let shared = |above: &Line| above.area.x1.min(line.area.x1) - above.area.x0.max(line.area.x0);
    // The line that it stands under. A small piece of a formula may stand beside another one under a line of words.
    let line_above = |paragraph: &Paragraph| {
        let is_above =
            |above: &&Line| above.baseline < line.baseline - 0.3 * line.size && shared(above) > 0.0;
        let last = Some(paragraph.last()).filter(is_above);
        let is_small = |above: &&Line| line.size < 0.85 * above.size;
        let found = last.or_else(|| {
            let mut above = paragraph.lines.iter().rev().filter(is_above);
            above.next().filter(is_small)
        });
        found.map(|above| (above.baseline, shared(above)))
    };
    let (_, number) = paragraphs
        .iter()
        .enumerate()
        .filter(|(_, above)| above.part == Some(part))
        .filter_map(|(number, above)| Some((line_above(above)?, number)))
        .max_by(|((a, shared_a), _), ((b, shared_b), _)| {
            a.total_cmp(b).then(shared_a.total_cmp(shared_b))
        })?;
    let above = &paragraphs[number];
    // What a model may overlook.
    let is_another_note = begins_with_a_raised_number(&above.lines[0], page)
        && begins_with_a_raised_number(line, page);
    let is_an_item = begins_with_a_bullet(&text_of(line, page));
    let is_after_a_gap = spacings.is_a_gap((line.baseline - above.last().baseline) / line.size);
    (!is_another_note && !is_an_item && !is_after_a_gap).then_some(number)
}

/// Whether the rules may join a line with the paragraph above although the layout has them in two parts.
fn may_go_on(above: &Paragraph, line: &Line, part: Option<usize>, layout: &PageLayout) -> bool {
    let is_in_a_table =
        |part: Option<usize>| part.is_some_and(|part| layout.kind_of(part) == LayoutKind::Table);
    let last = above.last();
    let is_far = line.baseline - last.baseline > FAR_APART * line.size.min(last.size);
    is_far && !above.is_in_a_row && !is_in_a_table(above.part) && !is_in_a_table(part)
}

/// How far apart the lines within paragraphs are on this page, in letter sizes. Only a line that is full tells
/// it: the first word of the next one would not have fitted into it, so the next one goes on with it.
#[derive(Default)]
struct LineSpacings {
    /// What most of them say.
    usual: Option<f64>,
    /// Those of three lines or more that follow one another evenly, as a page may have more than one.
    even: Vec<f64>,
}

impl LineSpacings {
    fn new(lines: &[Line], page: &PageContent) -> Self {
        let after_full: Vec<Option<(usize, f64)>> = (0..lines.len())
            .map(|at| line_after_a_full_one(at, lines, page))
            .collect();
        let mut all: Vec<f64> = after_full.iter().flatten().map(|next| next.1).collect();
        all.sort_by(f64::total_cmp);
        let even = after_full.iter().flatten().filter_map(|&(next, first)| {
            let (_, second) = after_full[next]?;
            ((first - second).abs() < 0.04 * first).then_some(first)
        });
        Self {
            usual: (all.len() >= 2).then(|| all[all.len() / 2]),
            even: even.collect(),
        }
    }

    /// Whether there is a gap between two lines on a page with lines far apart, where a model may overlook it.
    fn is_a_gap(&self, distance: f64) -> bool {
        self.usual
            .is_some_and(|usual| usual > FAR_APART && distance > 1.2 * usual)
            && !self.allow(distance, 0.0)
    }

    /// Whether lines may be so far apart. On any page they may be `always` apart.
    fn allow(&self, distance: f64, always: f64) -> bool {
        distance <= always
            || self.usual.is_some_and(|usual| distance <= 1.1 * usual)
            || self
                .even
                .iter()
                .any(|even| (distance - even).abs() < 0.04 * even)
    }
}

/// The line under one that is full, and how far below it is in letter sizes.
fn line_after_a_full_one(at: usize, lines: &[Line], page: &PageContent) -> Option<(usize, f64)> {
    let line = &lines[at];
    if line.area.width() < 12.0 * line.size || is_a_line_of_contents(line, page) {
        return None;
    }
    // The first line of a paragraph may be set in.
    let is_like_it = |other: &Line| {
        (other.size - line.size).abs() < 0.08 * line.size
            && other.area.x0 < line.area.x0 + 0.5 * line.size
            && other.area.x0 > line.area.x0 - 4.0 * line.size
    };
    let is_under = |next: &Line| {
        next.baseline > line.baseline + 0.6 * line.size
            && next.area.x0 < line.area.x1
            && next.area.x1 > line.area.x0
            && !is_only_an_accent(next, page)
    };
    let next = (at + 1..lines.len()).find(|&next| is_under(&lines[next]))?;
    let below = &lines[next];
    let right = lines
        .iter()
        .filter(|other| is_like_it(other))
        .map(|other| other.area.x1)
        .fold(f64::MIN, f64::max);
    let is_full = line.area.x1 + first_word_width(below, page) + 0.2 * line.size >= right;
    (is_like_it(below) && is_full).then(|| (next, (below.baseline - line.baseline) / line.size))
}

/// Whether it is no line of its own but the sign over a letter of a formula, such as a hat.
fn is_only_an_accent(line: &Line, page: &PageContent) -> bool {
    let is_accent =
        |letter: char| ('\u{300}'..='\u{36f}').contains(&letter) || "^~ˆ˜¯".contains(letter);
    let text = line.text(page);
    let mut letters = text.chars().filter(|letter| !letter.is_whitespace());
    letters.next().is_some_and(is_accent) && letters.all(is_accent)
}

/// Whether the second line may be the next one of the paragraph that the first one ends, by where they are.
fn is_right_under(above: &Line, line: &Line, spacings: &LineSpacings) -> bool {
    let distance = line.baseline - above.baseline;
    let size = above.size.min(line.size);
    let shared = above.area.x1.min(line.area.x1) - above.area.x0.max(line.area.x0);
    let narrower = above.area.width().min(line.area.width());
    distance > 0.6 * size && spacings.allow(distance / size, 2.1) && shared > 0.4 * narrower
}

fn is_ruled_off(paragraph: &[Line], line: &Line, rules: &[Rect], page: &PageContent) -> bool {
    let last = &paragraph[paragraph.len() - 1];
    let is_underlined_heading = |rule: &Rect| {
        page.is_recognised
            && paragraph.len() == 1
            && rule.y0 > last.baseline
            && rule.y0 < last.baseline + 0.5 * last.size
            && (rule.x0 - last.area.x0).abs() < 0.6 * last.size
            && (rule.x1 - last.area.x1).abs() < 0.6 * last.size
    };
    rules.iter().any(|rule| {
        if is_underlined_heading(rule) {
            return true;
        }
        // An underline begins right below the words.
        rule.y0 > last.baseline + 0.3 * last.size
            && rule.y0 < line.baseline - 0.6 * line.size
            && rule.x0 < line.area.x1
            && rule.x1 > line.area.x0
            && !is_over_a_root(*rule, page)
    })
}

fn goes_on(paragraph: &[Line], line: &Line, page: &PageContent, spacings: &LineSpacings) -> bool {
    let last = &paragraph[paragraph.len() - 1];
    let begin = |line: &Line| line.ends(page).0;
    let end = |line: &Line| line.ends(page).1;
    // A formula between two lines of words stands by itself; one that begins where the words do is the rest
    // of their paragraph.
    let left = paragraph.iter().map(&begin).fold(f64::MAX, f64::min);
    let is_formula_alone = is_formula(line, page) && (begin(line) - left).abs() > 0.5 * line.size;
    if is_formula_alone || paragraph.iter().all(|line| is_formula(line, page)) {
        return false;
    }
    if (last.size - line.size).abs() > 0.08 * line.size {
        return false;
    }
    if is_a_line_of_contents(last, page) {
        return false;
    }
    // One footnote after another.
    if begins_with_a_raised_number(&paragraph[0], page) && begins_with_a_raised_number(line, page) {
        return false;
    }
    let distance = line.baseline - last.baseline;
    let size = line.size;
    if paragraph.len() > 1 {
        let usual = (last.baseline - paragraph[0].baseline) / (paragraph.len() - 1) as f64;
        // A formula that reaches out of its line pushes the lines beside it away.
        let below = last.area.y1 - last.baseline - 0.3 * size;
        let above = line.baseline - line.area.y0 - 0.8 * size;
        let pushed = below.max(0.0) + above.max(0.0);
        let pushed = if pushed > 0.0 {
            pushed + 0.15 * size
        } else {
            0.0
        };
        // The rows of a typewriter are pushed apart by half a row or less where a letter is set low.
        let allowed = if page.is_recognised { 0.35 } else { 0.12 } * usual.max(size);
        if distance < usual - allowed || distance > usual + allowed + pushed {
            return false;
        }
    } else if !spacings.allow(distance / size, 1.75) {
        return false;
    }
    // A heading in bold and the text under it.
    let (before, now) = (last.font(page), line.font(page));
    let all_bold = |line: &Line| {
        let letters = line.letters.iter().map(|&at| &page.letters[at]);
        letters
            .filter(|letter| letter.text.chars().any(char::is_alphabetic))
            .all(|letter| page.fonts[letter.font].is_bold)
    };
    if before.is_bold != now.is_bold && all_bold(last) != all_bold(line) {
        let bold_so_far = paragraph.iter().all(&all_bold);
        if bold_so_far || all_bold(line) {
            return false;
        }
    }
    let text = text_of(line, page);
    if begins_an_item(&text) {
        // A number may begin any line; it begins an item when others do, or when the line before has ended.
        let first_is_item = begins_an_item(&text_of(&paragraph[0], page));
        let ended = last
            .text(page)
            .trim_end()
            .ends_with(['.', ':', ';', '!', '?']);
        if first_is_item || ended || begins_with_a_bullet(&text) {
            return false;
        }
    }
    let right = paragraph
        .iter()
        .chain([line])
        .map(&end)
        .fold(f64::MIN, f64::max);
    let centre = |line: &Line| line.area.center().x;
    let is_centred = (centre(last) - centre(line)).abs() < 0.3 * size
        && (begin(last) - begin(line)).abs() > 0.5 * size;
    if is_centred {
        return true;
    }
    let first_word = first_word_width(line, page);
    // The first word would have fitted into the line before, so that line was the last of its paragraph.
    // Without the end of a sentence it takes more than that: not every program fills its lines.
    let left = paragraph.iter().map(&begin).fold(begin(line), f64::min);
    let needed = if last
        .text(page)
        .trim_end()
        .ends_with(['.', '!', '?', ':', '。', '！', '？', '：', '”'])
    {
        0.8 * size
    } else {
        0.2 * (right - left)
    };
    if end(last) + first_word + needed < right {
        return false;
    }
    if let [first, rest @ ..] = paragraph
        && !rest.is_empty()
    {
        let left = rest.iter().map(&begin).fold(f64::MAX, f64::min);
        let is_set_in = begin(line) > left + 0.7 * size;
        let hangs = begin(first) < left - 0.7 * size && begin(line) < left - 0.7 * size;
        return !is_set_in && !hangs;
    }
    // Only the second line of an item is set in further than its first, whose sign may not be told by the
    // file. A new paragraph would come after the end of a sentence.
    let has_ended = last
        .text(page)
        .trim_end()
        .ends_with(['.', '!', '?', ':', '。', '！', '？', '：']);
    let is_a_little_further = begin(line) < begin(last) + if has_ended { 0.7 } else { 2.0 } * size;
    is_a_little_further || begins_an_item(&text_of(last, page))
}

/// Whether it ends with dots that lead to the number of a page.
fn is_a_line_of_contents(line: &Line, page: &PageContent) -> bool {
    let text = line.text(page);
    let text = text.trim_end();
    let before_number = text.trim_end_matches(|letter: char| letter.is_ascii_alphanumeric());
    if before_number.len() == text.len() {
        return false;
    }
    let dots = before_number
        .chars()
        .rev()
        .filter(|letter| !letter.is_whitespace())
        .take_while(|letter| ".·…‥・".contains(*letter));
    dots.map(|letter| if letter == '…' { 3 } else { 1 })
        .sum::<usize>()
        >= 5
}

/// Whether a small number or sign stands high before the first word, as at a footnote.
fn begins_with_a_raised_number(line: &Line, page: &PageContent) -> bool {
    let letters = line.as_read(page).into_iter();
    let mut letters = letters.map(|read| &page.letters[read.number]);
    let first = letters.find(|letter| !letter.text.trim().is_empty());
    first.is_some_and(|first| {
        first.size < 0.8 * line.size
            && first.baseline < line.baseline - 0.15 * line.size
            && first
                .text
                .chars()
                .all(|letter| letter.is_numeric() || "*†‡§¶".contains(letter))
    })
}

fn first_word_width(line: &Line, page: &PageContent) -> f64 {
    let mut width: f64 = 0.0;
    let is_from_right = line.is_read_from_right(page) && !page.is_recognised;
    for read in line.as_read(page) {
        let letter = &page.letters[read.number];
        if read.begins_a_word || letter.text.starts_with(char::is_whitespace) {
            break;
        }
        width = width.max(if is_from_right {
            line.area.x1 - letter.left
        } else {
            letter.right - line.area.x0
        });
        if letter.text.chars().any(is_east_asian) {
            break;
        }
    }
    width
}

/// Cuts the page where nothing stands, across and down in turn, and reads what is left from the top left.
fn in_reading_order(blocks: Vec<Block>) -> Vec<Block> {
    let mut ordered = Vec::with_capacity(blocks.len());
    cut(blocks, &mut ordered, 0);
    ordered
}

fn cut(mut blocks: Vec<Block>, ordered: &mut Vec<Block>, depth: usize) {
    if blocks.len() < 2 || depth > 40 {
        blocks.sort_by(|a, b| a.area.y0.total_cmp(&b.area.y0));
        ordered.extend(blocks);
        return;
    }
    // A gap between columns counts first when it is there, then the widest gap across.
    if let Some((left, right)) = split(&blocks, |area| (area.x0, area.x1), 6.0, true) {
        cut(left, ordered, depth + 1);
        cut(right, ordered, depth + 1);
        return;
    }
    if let Some((upper, lower)) = split(&blocks, |area| (area.y0, area.y1), 0.0, false) {
        cut(upper, ordered, depth + 1);
        cut(lower, ordered, depth + 1);
        return;
    }
    blocks.sort_by(|a, b| {
        a.area
            .y0
            .total_cmp(&b.area.y0)
            .then(a.area.x0.total_cmp(&b.area.x0))
    });
    ordered.extend(blocks);
}

/// The blocks before and after a gap that goes all the way through: the first one, or the widest.
fn split(
    blocks: &[Block],
    ends: impl Fn(Rect) -> (f64, f64),
    least: f64,
    widest: bool,
) -> Option<(Vec<Block>, Vec<Block>)> {
    let mut spans: Vec<(f64, f64)> = blocks.iter().map(|block| ends(block.area)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut end = spans[0].1;
    let mut best: Option<(f64, f64)> = None;
    for &(from, to) in &spans[1..] {
        let gap = from - end;
        if gap > least && best.is_none_or(|(width, _)| widest && gap > width) {
            best = Some((gap, (from + end) / 2.0));
        }
        end = end.max(to);
    }
    let (_, at) = best?;
    let (before, after): (Vec<Block>, Vec<Block>) = blocks
        .iter()
        .cloned()
        .partition(|block| ends(block.area).1 <= at);
    Some((before, after))
}
