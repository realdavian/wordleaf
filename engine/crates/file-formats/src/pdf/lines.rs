//! Lines of text, made from the letters of a page by where they stand.

use hayro_interpret::kurbo::Rect;

use super::fonts::Font;
use super::page_content::{DrawingKind, Letter, PageContent};
use super::right_to_left::{ReadLetter, as_read, is_mostly_from_right, is_only_signs, mirrored};

/// Letters further apart than this, as a share of their size, do not belong to one line: a gap between
/// columns or cells. Between words of a justified line it is hardly ever as wide.
const WIDEST_GAP: f64 = 1.05;

/// Stands for a letter of which the file does not say what it is.
pub(super) const UNKNOWN: &str = "\u{fffd}";

/// A gap from which two letters belong to two words, as a share of their size.
const WORD_GAP: f64 = 0.16;

/// Letters beside one another. A page with two columns has two lines at one height.
#[derive(Debug, Clone)]
pub(super) struct Line {
    /// The numbers of its letters on the page, from left to right.
    pub letters: Vec<usize>,
    pub area: Rect,
    /// Of most of its letters.
    pub baseline: f64,
    pub size: f64,
    pub font: usize,
}

/// A piece of a line whose letters were drawn one after another at one height.
struct Run {
    letters: Vec<usize>,
    area: Rect,
    /// The area of its largest letters, which others may be set higher or lower beside.
    main: Rect,
    baseline: f64,
    size: f64,
    /// Whether it is only signs of formulas, such as a root or a sum, which stand at a height of their own.
    is_signs: bool,
}

pub(super) fn area_of(letter: &Letter) -> Rect {
    Rect::new(letter.left, letter.top, letter.right, letter.bottom)
}

pub(super) fn lines(page: &PageContent) -> Vec<Line> {
    let separators = separators(page);
    let mut runs = runs(page, &separators);
    // Signs over letters are drawn apart from them at times.
    let are_signs = |run: &mut Run| {
        run.letters
            .iter()
            .all(|&at| is_only_signs(&page.letters[at].text))
    };
    let signs: Vec<Run> = runs.extract_if(.., are_signs).collect();
    runs.sort_by(|a, b| a.area.x0.total_cmp(&b.area.x0));
    // Those that touch are joined, from left to right.
    let mut joined: Vec<Run> = Vec::new();
    let mut by_height: Vec<usize> = Vec::new();
    for run in runs {
        let nearest = by_height
            .iter()
            .copied()
            .filter(|&at| belong_together(&joined[at], &run))
            .filter(|&at| !is_separated(&separators, joined[at].area, run.area))
            .max_by(|&a, &b| joined[a].area.x1.total_cmp(&joined[b].area.x1));
        match nearest {
            Some(at) => {
                let line = &mut joined[at];
                line.area = line.area.union(run.area);
                if (line.is_signs && !run.is_signs)
                    || (run.size > 1.05 * line.size && !run.is_signs)
                {
                    line.main = run.main;
                    line.baseline = run.baseline;
                    line.size = run.size;
                    line.is_signs = run.is_signs;
                } else if run.is_signs && !line.is_signs {
                    // The line stays as high as its words.
                } else if run.size > 0.95 * line.size {
                    line.main = line.main.union(run.main);
                }
                line.letters.extend(run.letters);
            }
            None => {
                by_height.push(joined.len());
                joined.push(run);
            }
        }
    }
    for run in signs {
        let is_over = |line: &&mut Run| {
            let around = line.area.inflate(0.5 * line.size, 0.0);
            around.x0 <= run.area.x0
                && run.area.x1 <= around.x1
                && (line.baseline - run.baseline).abs() < 0.5 * line.size
        };
        match joined.iter_mut().find(is_over) {
            Some(line) => line.letters.extend(run.letters),
            None => joined.push(run),
        }
    }
    let mut lines: Vec<Line> = with_small_ones_in_them(joined)
        .into_iter()
        .filter_map(|run| line(run, page))
        .collect();
    lines.sort_by(|a, b| {
        (a.baseline, a.area.x0)
            .partial_cmp(&(b.baseline, b.area.x0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    lines
}

/// The lower part of a fraction within a fraction reaches too little into its line to be joined before.
fn with_small_ones_in_them(mut lines: Vec<Run>) -> Vec<Run> {
    let mut at = 0;
    while at < lines.len() {
        let small = &lines[at];
        let area = small.area;
        let holder = (0..lines.len()).find(|&other| {
            let line = &lines[other];
            let shared = line.area.y1.min(area.y1) - line.area.y0.max(area.y0);
            other != at
                && small.letters.len() <= 6
                && small.size < 0.75 * line.size
                && line.area.x0 < area.x0
                && area.x1 < line.area.x1
                && shared > 0.15 * area.height()
        });
        let Some(holder) = holder else {
            at += 1;
            continue;
        };
        let small = lines.remove(at);
        let line = &mut lines[if holder > at { holder - 1 } else { holder }];
        line.area = line.area.union(small.area);
        line.letters.extend(small.letters);
    }
    lines
}

/// Joins what stands side by side with a wide gap, where a line right above or below has none: the words of
/// that line were only spread to fill it, or a typewriter left two spaces after a sentence. `text_of` gives the number of
/// the text that a line is known to belong to.
pub(super) fn with_wide_gaps_closed(
    mut lines: Vec<Line>,
    page: &PageContent,
    text_of: impl Fn(&Line) -> Option<usize>,
) -> Vec<Line> {
    let mut at = 0;
    while at < lines.len() {
        let left = &lines[at];
        let is_right_part = |right: &Line| {
            let gap = right.area.x0 - left.area.x1;
            (right.baseline - left.baseline).abs() < 0.1 * left.size
                && (right.size - left.size).abs() < 0.05 * left.size
                && gap > 0.0
                && gap < 2.5 * left.size
        };
        let is_closed = |right: &Line| {
            let text = text_of(left).filter(|_| text_of(left) == text_of(right));
            lines.iter().any(|line| {
                let goes_over_it = line.area.x0 < left.area.x1 && line.area.x1 > right.area.x0;
                if goes_over_it && text.is_some() && text_of(line) == text {
                    return true;
                }
                let distance = (line.baseline - left.baseline).abs();
                let is_near = |a: f64, b: f64| (a - b).abs() < 0.3 * left.size;
                distance > 0.5 * left.size
                    && distance < 1.6 * left.size
                    && (line.size - left.size).abs() < 0.05 * left.size
                    && (is_near(line.area.x0, left.area.x0)
                        || (page.is_recognised
                            && line.area.x0 < left.area.x0 + 5.0 * left.size
                            && line.area.x0 < left.area.x1 - 2.0 * left.size))
                    && line.area.x1 > right.area.x0 + left.size
            })
        };
        let right = lines
            .iter()
            .position(|right| is_right_part(right) && is_closed(right));
        let Some(right) = right else {
            at += 1;
            continue;
        };
        let right = lines.remove(right);
        if let Some(left) = lines.iter_mut().find(|line| {
            (line.baseline - right.baseline).abs() < 0.1 * line.size
                && line.area.x1 < right.area.x0
                && right.area.x0 - line.area.x1 < 2.5 * line.size
        }) {
            left.area = left.area.union(right.area);
            left.letters.extend(right.letters);
            left.letters
                .sort_by(|&a, &b| page.letters[a].left.total_cmp(&page.letters[b].left));
        }
        at = 0;
    }
    lines
}

/// The upright lines on a page, such as those between the cells of a table.
fn separators(page: &PageContent) -> Vec<Rect> {
    page.drawings
        .iter()
        .filter(|drawing| drawing.kind != DrawingKind::Picture)
        .map(|drawing| drawing.area)
        .filter(|area| area.width() < 1.5 && area.height() > 6.0)
        .collect()
}

fn is_separated(separators: &[Rect], left: Rect, right: Rect) -> bool {
    let height = left.height().min(right.height());
    if right.x0 - left.x1 < 0.1 * height {
        return false;
    }
    let middle = (left.center().y + right.center().y) / 2.0;
    separators.iter().any(|line| {
        let x = line.center().x;
        x > left.x1
            && x < right.x0
            && line.y0 < middle
            && line.y1 > middle
            && line.height() > 0.9 * height
    })
}

fn runs(page: &PageContent, separators: &[Rect]) -> Vec<Run> {
    let letters = &page.letters;
    let mut runs: Vec<Run> = Vec::new();
    for (number, letter) in letters.iter().enumerate() {
        let is_empty = letter.text.trim().is_empty() && !letter.text.is_empty();
        // What a scanner's program laid under the picture has been read anew.
        let is_replaced = page.is_recognised && letter.is_hidden && !letter.is_recognised;
        if !letter.is_upright || is_empty || letter.size < 1.0 || is_replaced {
            continue;
        }
        let follows = runs.last().is_some_and(|run| {
            run.letters.last().is_some_and(|&last| {
                let last = &letters[last];
                let gap = letter.left - last.right;
                (letter.baseline - last.baseline).abs() < 0.05 * letter.size
                    && (letter.size - last.size).abs() < 0.05 * letter.size
                    && gap > -0.5 * letter.size
                    && gap < WIDEST_GAP * letter.size
                    && !is_separated(separators, area_of(last), area_of(letter))
            })
        });
        let area = area_of(letter);
        let is_sign = page.fonts[letter.font].is_for_formulas
            && !letter.text.chars().any(|one| one.is_alphanumeric());
        match runs.last_mut() {
            Some(run) if follows && run.is_signs == is_sign => {
                run.letters.push(number);
                run.area = run.area.union(area);
                run.main = run.main.union(area);
            }
            _ => runs.push(Run {
                letters: vec![number],
                area,
                main: area,
                baseline: letter.baseline,
                size: letter.size,
                is_signs: is_sign,
            }),
        }
    }
    runs
}

fn belong_together(line: &Run, run: &Run) -> bool {
    let size = line.size.max(run.size);
    let gap = run.area.x0 - line.area.x1;
    // What is set small may stand above or below what was set small before it, as in a fraction.
    let is_small = run.size < 0.85 * line.size || run.is_signs || line.is_signs;
    let furthest_back = if is_small { 4.0 } else { 0.6 };
    if gap > WIDEST_GAP * size || gap < -furthest_back * size {
        return false;
    }
    let shares = |above: Rect, below: Rect, needed: f64| {
        let shared = above.y1.min(below.y1) - above.y0.max(below.y0);
        shared > needed * above.height().min(below.height())
    };
    // Two of the same size stand at one height, or they are lines close to one another.
    let is_same_size = (line.size - run.size).abs() < 0.1 * size;
    if is_same_size && !run.is_signs && !line.is_signs {
        return shares(line.main, run.main, 0.6)
            && (line.baseline - run.baseline).abs() < 0.5 * size;
    }
    // Letters set high or low, such as a sign for a footnote, reach into the line beside them.
    shares(line.main, run.main, 0.3)
}

fn line(mut run: Run, page: &PageContent) -> Option<Line> {
    run.letters
        .sort_by(|&a, &b| page.letters[a].left.total_cmp(&page.letters[b].left));
    // Of the letters in the size that most have, or in a larger one that is common too: in a short line
    // that is a formula, those set small may be as many.
    let sizes = || run.letters.iter().map(|&at| page.letters[at].size);
    let size = most_common(sizes())?;
    let larger = most_common(sizes().filter(|&other| other > 1.1 * size)).filter(|larger| {
        10 * sizes()
            .filter(|other| (other - larger).abs() < 0.05 * larger)
            .count()
            >= 3 * run.letters.len()
    });
    let size = larger.unwrap_or(size);
    let usual = |at: &&usize| (page.letters[**at].size - size).abs() < 0.05 * size;
    let baseline = most_common(
        run.letters
            .iter()
            .filter(usual)
            .map(|&at| page.letters[at].baseline),
    )?;
    let mut fonts = vec![0; page.fonts.len()];
    for at in run.letters.iter().filter(usual) {
        fonts[page.letters[*at].font] += 1;
    }
    let font = (0..fonts.len()).max_by_key(|&font| fonts[font])?;
    Some(Line {
        area: run.area,
        letters: run.letters,
        baseline,
        size,
        font,
    })
}

/// The value that most have, within a tenth of a point.
fn most_common(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut values: Vec<f64> = values.collect();
    values.sort_by(f64::total_cmp);
    let mut best: Option<(usize, f64)> = None;
    let mut from = 0;
    for at in 0..values.len() {
        while values[at] - values[from] > 0.1 {
            from += 1;
        }
        let count = at + 1 - from;
        if best.is_none_or(|(most, _)| count > most) {
            best = Some((count, values[(from + at) / 2]));
        }
    }
    best.map(|(_, value)| value)
}

/// Whether there is a space between two letters that stand one after the other in a line.
pub(super) fn is_word_gap(before: &Letter, after: &Letter) -> bool {
    let gap = after.left - before.right;
    let size = before.size.min(after.size);
    let sets_no_spaces =
        |letter: &Letter| letter.text.chars().next_back().is_some_and(is_east_asian);
    if sets_no_spaces(before) && sets_no_spaces(after) {
        return gap > 0.6 * size;
    }
    gap > WORD_GAP * size
}

/// Hebrew, Arabic and their like.
pub(super) fn is_read_from_right(letter: char) -> bool {
    matches!(letter, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

/// Chinese and Japanese, which set no spaces between words.
pub(super) fn is_east_asian(letter: char) -> bool {
    matches!(letter, '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}')
}

impl Line {
    /// Its words, for the rules that look at them.
    pub fn text(&self, page: &PageContent) -> String {
        let mut text = String::new();
        for read in self.as_read(page) {
            if read.begins_a_word {
                text.push(' ');
            }
            let letter = &page.letters[read.number].text;
            if letter.is_empty() {
                text.push_str(UNKNOWN);
            } else if read.is_mirrored {
                text.push_str(&mirrored(letter));
            } else {
                text.push_str(letter);
            }
        }
        text
    }

    /// Its letters in the order in which they are read.
    pub fn as_read(&self, page: &PageContent) -> Vec<ReadLetter> {
        as_read(&self.letters, page)
    }

    pub fn is_read_from_right(&self, page: &PageContent) -> bool {
        is_mostly_from_right(self.letters.iter().map(|&at| &page.letters[at]))
    }

    /// Where it begins and ends across the page, counted in the direction in which it is read.
    pub fn ends(&self, page: &PageContent) -> (f64, f64) {
        if self.is_read_from_right(page) {
            (-self.area.x1, -self.area.x0)
        } else {
            (self.area.x0, self.area.x1)
        }
    }

    pub fn font<'a>(&self, page: &'a PageContent) -> &'a Font {
        &page.fonts[self.font]
    }
}
