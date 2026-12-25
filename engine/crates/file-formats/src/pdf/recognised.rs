//! The words of a page that is a picture. A program reads them in it; how large and how dark they are and where
//! exactly they stand is measured in the picture. They then take their place among the letters of the page, and
//! all that finds paragraphs and draws translations works with them as with any others.

use std::collections::BTreeMap;

use document_model::PageBox;
use hayro_interpret::kurbo::{Affine, Point, Rect};
use serde::{Deserialize, Serialize};

use super::blocks::Block;
use super::fonts::Font;
use super::ink::{Ink, Piece, difference};
use super::lines::{is_east_asian, is_read_from_right};
use super::page_content::{Drawing, DrawingKind, Letter, PageContent};
use super::picture::{PagePicture, turned};

/// A line of text as a program found it in a picture. Places are shares of the picture's width and height, from
/// its upper left corner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoundLine {
    pub text: String,
    /// From 0 to 1.
    pub sureness: f64,
    /// Upper left, upper right, lower right, lower left, as the words are read.
    pub corners: [[f64; 2]; 4],
    pub words: Vec<FoundWord>,
}

/// What stands between two spaces.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FoundWord {
    /// Its first letter in the line, and how many it has.
    pub start: usize,
    pub length: usize,
    pub left: f64,
    pub right: f64,
}

/// The same on the page, in points.
#[derive(Debug, Clone, PartialEq)]
pub struct LineOnPage {
    text: String,
    sureness: f64,
    area: Rect,
    words: Vec<FoundWord>,
    /// Whether it runs across the page, and not up or down.
    pub is_level: bool,
    /// Whether it was read in a picture of its own.
    is_closer: bool,
}

/// What is known of a page that is a picture. Lengths are in points.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecognisedPage {
    /// By how much the page has to be turned to make its lines level, in radians, clockwise. All places are
    /// those on the turned page.
    turned: f64,
    lines: Vec<RecognisedLine>,
    /// Straight lines, such as those of a table.
    rules: Vec<PageBox>,
    /// What is drawn there and is no text.
    figures: Vec<PageBox>,
    /// Where there seem to be words that the program did not read.
    unread: Vec<Unread>,

    feet: Feet,
}

/// Runs of ink at the feet of the letters of a page, and how many of them are as narrow as a stem.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Feet {
    all: usize,
    narrow: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Unread {
    area: PageBox,
    what: UnreadKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum UnreadKind {
    /// A line, or most of one.
    Line,
    /// A few letters beside a line.
    Word,
    /// Words that run up or down the page.
    Sideways,
    /// A line of which letters at an end were left out.
    EndOfLine,
}

/// The pages that have been recognised, by their numbers from 1.
pub type RecognisedPages = BTreeMap<u32, RecognisedPage>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecognisedLine {
    text: String,
    sureness: f64,
    words: Vec<FoundWord>,
    baseline: f64,
    size: f64,
    colour: [u8; 3],
    is_bold: bool,
}

/// The size of letters by their height: that of capitals, and of those without a part that reaches up.
const CAPITALS: f64 = 0.7;
const SMALL_LETTERS: f64 = 0.47;
const EAST_ASIAN: f64 = 0.9;

impl PagePicture {
    /// Where lines found in this picture stand on the page.
    pub fn on_page(&self, lines: &[FoundLine]) -> Vec<LineOnPage> {
        #[expect(clippy::cast_precision_loss, reason = "places in the picture")]
        let (width, height) = (
            self.width as f64 / self.scale,
            self.height as f64 / self.scale,
        );
        let across = |share: f64| self.left + share * width;
        lines
            .iter()
            .map(|line| {
                let corners = line
                    .corners
                    .map(|[x, y]| Point::new(across(x), self.top + y * height));
                let area = Rect::from_points(corners[0], corners[2])
                    .union_pt(corners[1])
                    .union_pt(corners[3]);
                let along = corners[1] - corners[0];
                let whole = FoundWord {
                    start: 0,
                    length: line.text.chars().count(),
                    left: line.corners[0][0],
                    right: line.corners[1][0],
                };
                let words = if line.words.is_empty() {
                    std::slice::from_ref(&whole)
                } else {
                    &line.words
                };
                let words = words.iter().map(|word| FoundWord {
                    left: across(word.left),
                    right: across(word.right),
                    ..*word
                });
                LineOnPage {
                    text: line.text.clone(),
                    sureness: line.sureness,
                    area,
                    words: words.collect(),
                    is_level: along.x > 0.0 && along.y.abs() < 0.2 * along.x,
                    is_closer: self.is_closer,
                }
            })
            .collect()
    }
}

/// A line while it is measured, in pixels.
struct Measured {
    line: LineOnPage,
    area: Rect,
    pieces: Vec<usize>,
    baseline: f64,
    size: f64,
    /// How thick its strokes are.
    stroke: f64,
    colour: [u8; 3],
}

impl RecognisedPage {
    /// Where words may have been missed, so that they can be looked at more closely, but for the places that were
    /// already. A few letters are looked at by themselves first, then with the line they seem to belong to.
    pub fn to_look_at(&self, looked_at: &[PageBox]) -> Vec<PageBox> {
        let mut places: Vec<PageBox> = Vec::new();
        for unread in &self.unread {
            let line = || self.line_with(&unread.area);
            let place = match unread.what {
                UnreadKind::Sideways => None,
                UnreadKind::EndOfLine => Some(unread.area),
                UnreadKind::Line | UnreadKind::Word if looked_at.contains(&unread.area) => line(),
                UnreadKind::Line | UnreadKind::Word => Some(unread.area),
            };
            if let Some(place) =
                place.filter(|place| !looked_at.contains(place) && !places.contains(place))
            {
                places.push(place);
            }
        }
        places
    }

    /// The whole line that a part of it belongs to.
    fn line_with(&self, place: &PageBox) -> Option<PageBox> {
        let area = rect_of(place);
        let mut whole = area;
        // The parts of a line may have been read one by one.
        for _ in 0..3 {
            for line in &self.lines {
                let (Some(first), Some(last)) = (line.words.first(), line.words.last()) else {
                    continue;
                };
                let line_area = Rect::new(
                    first.left,
                    line.baseline - 0.8 * line.size,
                    last.right,
                    line.baseline + 0.25 * line.size,
                );
                let gap = (line_area.x0 - whole.x1).max(whole.x0 - line_area.x1);
                let middle = area.center().y;
                if line_area.y0 < middle && middle < line_area.y1 && gap < 2.0 * line.size {
                    whole = whole.union(line_area);
                }
            }
        }
        (whole != area).then_some(PageBox {
            x: whole.x0,
            y: whole.y0,
            width: whole.width(),
            height: whole.height(),
        })
    }

    /// `picture` is of the whole page, and `looked_at` are the places on it that were looked at more closely. What
    /// is wrong with a line can be put right by that, so until then such a line counts as not read.
    pub fn of(picture: &PagePicture, mut lines: Vec<LineOnPage>, looked_at: &[PageBox]) -> Self {
        let ink = Ink::of(picture);
        let to_pixels = |area: Rect| area.scale_from_origin(picture.scale);
        let to_page = |area: Rect| {
            let area = area.scale_from_origin(1.0 / picture.scale);
            PageBox {
                x: area.x0,
                y: area.y0,
                width: area.width(),
                height: area.height(),
            }
        };
        let mut wrong: Vec<Rect> = Vec::new();
        let closer: Vec<Rect> = lines
            .iter()
            .filter(|line| line.is_closer)
            .map(|line| line.area)
            .collect();
        // Two rows read as one line say nothing true. It stays when a closer look at them found next to nothing.
        lines.retain(|line| {
            let area = to_pixels(line.area);
            let is_within = |place: &Rect| line.area.contains(place.center());
            let was_looked_at = looked_at.iter().map(rect_of).any(|place| is_within(&place));
            let read: f64 = closer
                .iter()
                .filter(|place| is_within(place))
                .map(Rect::width)
                .sum();
            let is_wrong = line.is_level
                && !line.is_closer
                && gap_between_rows(area, &ink).is_some()
                && (!was_looked_at || 2.0 * read > line.area.width());
            if is_wrong {
                wrong.push(area);
            }
            !is_wrong
        });
        let (lines, others): (Vec<_>, Vec<_>) = without_doubles(lines)
            .into_iter()
            .partition(|line| line.is_level);
        let mut measured: Vec<Measured> = lines
            .into_iter()
            .map(|line| Measured {
                area: to_pixels(line.area),
                line,
                pieces: Vec::new(),
                baseline: 0.0,
                size: 0.0,
                stroke: 0.0,
                colour: [0; 3],
            })
            .collect();

        share_out(&ink, &mut measured);
        measured.retain(|line| is_there(line, &ink));
        let was_looked_at = |line: &Measured| {
            let shared = |place| line.area.intersect(to_pixels(rect_of(place))).area();
            line.line.is_closer
                || looked_at
                    .iter()
                    .any(|place| shared(place) > 0.6 * line.area.area())
        };
        let left_out: Vec<Option<Rect>> = measured
            .iter()
            .map(|line| left_out_beside(line, &measured, &ink).filter(|_| !was_looked_at(line)))
            .collect();
        let mut left_out = left_out.into_iter();
        let mut cut: Vec<Rect> = Vec::new();
        measured.retain(|line| {
            let Some(letters) = left_out.next().flatten() else {
                return true;
            };
            // What is left of a word says nothing true; most of a line does.
            let is_a_bit = line.letters() < SHORTEST_CUT_LINE;
            if is_a_bit { &mut wrong } else { &mut cut }.push(line.area.union(letters));
            !is_a_bit
        });
        let mut is_free = share_out(&ink, &mut measured);
        for line in &mut measured {
            measure(line, &ink, picture);
        }
        size_by_width(&mut measured);
        even_out_sizes(&mut measured);
        even_out_baselines(&mut measured);
        for line in &mut measured {
            let rows = line.baseline - 0.85 * line.size..line.baseline + 0.4 * line.size;
            // A letter beside the line that belongs to another row has not been read.
            line.pieces.retain(|&at| {
                let is_of_it = rows.contains(&area_of(&ink.pieces[at]).center().y);
                is_free[at] |= !is_of_it;
                is_of_it
            });
        }
        let height = CAPITALS
            * usual(measured.iter().map(|line| (line.size, line.letters())))
                .unwrap_or(HEIGHT_WITHOUT_LINES);
        let rules = rules(&ink, picture, height);
        let figures = figures(&ink, &is_free, &measured, height);
        let sideways = others
            .iter()
            .filter(|line| line.text.chars().filter(|one| one.is_alphabetic()).count() > 2)
            .map(|line| Unread {
                area: to_page(to_pixels(line.area)),
                what: UnreadKind::Sideways,
            });
        let mut missed = missed(&ink, &is_free, &figures, &measured, height);
        for area in wrong {
            let is_read = measured
                .iter()
                .any(|line| area.contains(line.area.center()));
            if !is_read
                && !missed.iter().any(|(other, _)| {
                    area.contains(other.center()) || other.contains(area.center())
                })
            {
                missed.push((area, UnreadKind::Line));
            }
        }
        let unread = missed
            .into_iter()
            .map(|(area, what)| Unread {
                area: to_page(area),
                what,
            })
            .chain(cut.into_iter().map(|area| Unread {
                area: to_page(area),
                what: UnreadKind::EndOfLine,
            }))
            .chain(sideways)
            .collect();
        let feet = feet(&ink, &measured);
        let usual_stroke = usual(
            measured
                .iter()
                .map(|line| (line.stroke / line.size, line.letters())),
        );
        let lines = measured.into_iter().map(|line| RecognisedLine {
            is_bold: usual_stroke.is_some_and(|usual| line.stroke / line.size > 1.35 * usual),
            baseline: line.baseline / picture.scale,
            size: line.size / picture.scale,
            colour: line.colour,
            text: line.line.text,
            sureness: line.line.sureness,
            words: line.line.words,
        });
        Self {
            turned: picture.turned,
            lines: lines.collect(),
            rules: rules.into_iter().map(to_page).collect(),
            figures: figures.into_iter().map(to_page).collect(),
            unread,
            feet,
        }
    }

    pub(super) fn turned(&self) -> f64 {
        self.turned
    }

    /// Puts the lines among the letters of the page. What a scanner's program has laid under the picture before
    /// is no longer read, and where a page has letters of its own, those count.
    pub(super) fn take_into(&self, page: &mut PageContent, is_serif: bool) {
        page.to_page = turned(page.width, page.height, self.turned) * page.to_page;
        page.is_recognised = true;
        let own: Vec<Point> = page
            .letters
            .iter()
            .filter(|letter| !letter.is_hidden && !letter.text.trim().is_empty())
            .map(|letter| Point::new(letter.middle(), letter.baseline - 0.25 * letter.size))
            .collect();
        let plain = page.fonts.len();
        let font = |is_bold| Font {
            is_bold,
            is_serif,
            ..Font::default()
        };
        page.fonts.extend([font(false), font(true)]);
        for line in &self.lines {
            let letters = letters_of(line, plain + usize::from(line.is_bold));
            let area = letters
                .iter()
                .map(super::lines::area_of)
                .reduce(|a, b| a.union(b));
            let is_known = area.is_some_and(|area| {
                own.iter().filter(|&&letter| area.contains(letter)).count() * 2 > letters.len()
            });
            if !is_known {
                page.letters.extend(letters);
            }
        }
        let drawings = |areas: &[PageBox], kind| {
            let areas = areas.iter().map(rect_of);
            areas
                .map(|area| Drawing {
                    kind,
                    instruction: usize::MAX,
                    piece: None,
                    area,
                })
                .collect::<Vec<_>>()
        };
        page.drawings
            .extend(drawings(&self.rules, DrawingKind::Lines));
        page.drawings
            .extend(drawings(&self.figures, DrawingKind::Picture));
    }

    pub(super) fn unread_areas(&self) -> impl Iterator<Item = Rect> {
        self.unread.iter().map(|unread| rect_of(&unread.area))
    }

    /// What is to be told of the words that were not read: where they are and why. A few letters by themselves,
    /// such as the sign that a line explains, are still seen where they are; within a paragraph they go with it.
    pub(super) fn untold(&self, blocks: &[Block]) -> (Vec<Rect>, &'static str) {
        let is_within = |area: Rect| {
            blocks
                .iter()
                .any(|block| block.area.contains(area.center()))
        };
        let (mut areas, mut are_sideways) = (Vec::new(), true);
        for unread in &self.unread {
            let area = rect_of(&unread.area);
            let is_told = match unread.what {
                UnreadKind::Line | UnreadKind::Sideways => true,
                UnreadKind::Word => is_within(area),
                UnreadKind::EndOfLine => false,
            };
            if !is_told {
                continue;
            }
            are_sideways &= unread.what == UnreadKind::Sideways;
            areas.push(area);
        }
        let reason = if are_sideways {
            "Words that run up or down the page are not translated yet."
        } else {
            "Some words on the page, which is a picture, could not be read."
        };
        (areas, reason)
    }
}

/// Whether the letters of a document have serifs. These are wide feet; without them a letter such as "n" ends as
/// narrow as it is.
pub(super) fn have_serifs(pages: &RecognisedPages) -> bool {
    // Measured on scans of either kind: at most 0.47 with serifs, at least 0.55 without.
    const BETWEEN: f64 = 0.52;
    let feet = pages.values().map(|page| page.feet);
    let (narrow, all) = feet.fold((0, 0), |(narrow, all), feet| {
        (narrow + feet.narrow, all + feet.all)
    });
    #[expect(clippy::cast_precision_loss, reason = "letters of a document")]
    let is_wide = (narrow as f64) < BETWEEN * all as f64;
    all < 100 || is_wide
}

/// Fewer letters than this say nothing true when others beside them were left out.
const SHORTEST_CUT_LINE: usize = 8;
/// The height of capitals where there is no line to tell it, in pixels.
const HEIGHT_WITHOUT_LINES: f64 = 30.0;

pub(super) fn rect_of(area: &PageBox) -> Rect {
    Rect::new(area.x, area.y, area.x + area.width, area.y + area.height)
}

/// The letters of a line, each word spread evenly over its width.
fn letters_of(line: &RecognisedLine, font: usize) -> Vec<Letter> {
    let signs: Vec<char> = line.text.chars().collect();
    let size = line.size;
    let whole = || {
        let ends = line.words.iter().map(|word| (word.left, word.right));
        ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    };
    // From right to left the first word stands last. Which place a word has counts only for the gaps between
    // them, and the words have to stay in the order in which they are read.
    let is_from_right = signs.iter().copied().any(is_read_from_right);
    let spread: Vec<FoundWord> = match whole() {
        Some((left, right)) if is_from_right => {
            let width = (right - left) / signs.len().max(1) as f64;
            line.words
                .iter()
                .map(|word| FoundWord {
                    left: left + width * word.start as f64,
                    right: left + width * (word.start + word.length) as f64,
                    ..*word
                })
                .collect()
        }
        _ => line.words.clone(),
    };
    let mut letters = Vec::with_capacity(signs.len());
    for (at, word) in spread.iter().enumerate() {
        let Some(signs) = signs.get(word.start..word.start + word.length) else {
            continue;
        };
        // Two words are always seen as two.
        let next = spread.get(at + 1).map_or(f64::MAX, |next| next.left);
        let right = word
            .right
            .min(next - 0.25 * size)
            .max(word.left + 0.1 * size);
        #[expect(clippy::cast_precision_loss, reason = "letters of a word")]
        let width = (right - word.left) / signs.len().max(1) as f64;
        for (number, sign) in signs.iter().enumerate() {
            #[expect(clippy::cast_precision_loss, reason = "letters of a word")]
            let left = word.left + width * number as f64;
            letters.push(Letter {
                text: sign.to_string(),
                instruction: usize::MAX,
                left,
                right: left + width,
                advance: 1000.0 * width / size,
                baseline: line.baseline,
                top: line.baseline - 0.74 * size,
                bottom: line.baseline + 0.22 * size,
                size,
                font,
                colour: line.colour,
                is_upright: true,
                is_hidden: true,
                is_recognised: true,
                transform: Affine::IDENTITY,
                code: 0,
                code_length: 0,
            });
        }
    }
    letters
}

/// A line that was read twice counts once: as it was read when it was looked at more closely, or else more surely.
fn without_doubles(mut lines: Vec<LineOnPage>) -> Vec<LineOnPage> {
    lines.retain(|line| !line.text.trim().is_empty() && line.area.area() > 0.0);
    let closer: Vec<Rect> = lines
        .iter()
        .filter(|line| line.is_closer)
        .map(|line| line.area)
        .collect();
    lines.retain(|line| {
        let is_at_its_height =
            |area: &&Rect| (line.area.y0..line.area.y1).contains(&area.center().y);
        let covered: f64 = closer
            .iter()
            .filter(is_at_its_height)
            .map(|area| (area.x1.min(line.area.x1) - area.x0.max(line.area.x0)).max(0.0))
            .sum();
        line.is_closer || covered < 0.8 * line.area.width()
    });
    let weight = |line: &LineOnPage| line.sureness * line.text.chars().count() as f64;
    lines.sort_by(|a, b| weight(b).total_cmp(&weight(a)));
    let mut kept: Vec<LineOnPage> = Vec::new();
    for line in lines {
        let is_known = kept.iter().any(|other| {
            let shared = other.area.x1.min(line.area.x1) - other.area.x0.max(line.area.x0);
            let apart = (other.area.center().y - line.area.center().y).abs();
            shared > 0.5 * other.area.width().min(line.area.width())
                && apart < 0.4 * other.area.height().min(line.area.height())
        });
        if !is_known {
            kept.push(line);
        }
    }
    kept
}

impl Measured {
    fn letters(&self) -> usize {
        self.line
            .text
            .chars()
            .filter(|one| !one.is_whitespace())
            .count()
    }
}

fn area_of(piece: &Piece) -> Rect {
    #[expect(clippy::cast_precision_loss, reason = "places in the picture")]
    let place = |at: usize| at as f64;
    Rect::new(
        place(piece.left),
        place(piece.top),
        place(piece.right),
        place(piece.bottom),
    )
}

/// Dust.
const SMALLEST: usize = 5;

/// Gives each piece of ink to the line it stands in, and tells which are left.
fn share_out(ink: &Ink, lines: &mut [Measured]) -> Vec<bool> {
    let mut is_free = vec![true; ink.pieces.len()];
    for line in &mut *lines {
        line.pieces.clear();
    }
    for (number, piece) in ink.pieces.iter().enumerate() {
        let area = area_of(piece);
        let middle = area.center();
        let nearest = lines
            .iter_mut()
            .filter(|line| {
                let height = line.area.height();
                line.area
                    .inflate(0.4 * height, 0.2 * height)
                    .contains(middle)
                    && area.height() < 1.7 * height
            })
            .min_by(|a, b| {
                let off =
                    |line: &Measured| (line.area.center().y - middle.y).abs() / line.area.height();
                off(a).total_cmp(&off(b))
            });
        if let Some(line) = nearest {
            is_free[number] = false;
            if piece.pixels >= SMALLEST {
                line.pieces.push(number);
            }
        }
    }
    is_free
}

/// A program may see a line between two others where there is none, made of the ends of their letters.
fn is_there(line: &Measured, ink: &Ink) -> bool {
    let mut covered: Vec<(f64, f64)> = line
        .pieces
        .iter()
        .map(|&at| area_of(&ink.pieces[at]))
        .filter(|area| area.height() > 0.2 * line.area.height())
        .map(|area| (area.x0, area.x1))
        .collect();
    covered.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut width = 0.0;
    let mut end = f64::MIN;
    for (from, to) in covered {
        width += (to - from.max(end)).max(0.0);
        end = end.max(to);
    }
    width > 0.35 * line.area.width()
}

fn measure(line: &mut Measured, ink: &Ink, picture: &PagePicture) {
    let height = line.area.height();
    let areas: Vec<Rect> = line
        .pieces
        .iter()
        .map(|&at| area_of(&ink.pieces[at]))
        .filter(|area| area.height() > 0.25 * height)
        .collect();
    let mut tops: Vec<f64> = areas.iter().map(|area| area.y0).collect();
    tops.sort_by(f64::total_cmp);
    let top_among = |highest: usize| tops.get(highest / 2).copied().unwrap_or(line.area.y0);
    let text = &line.line.text;
    let letters = || text.chars().filter(|one| !one.is_whitespace());

    if is_mostly(text, is_east_asian_or_korean) {
        let mut bottoms: Vec<f64> = areas.iter().map(|area| area.y1).collect();
        bottoms.sort_by(f64::total_cmp);
        let bottom = bottoms.get(bottoms.len() * 9 / 10).copied();
        let bottom = bottom.unwrap_or(line.area.y1);
        line.size = ((bottom - top_among(tops.len() / 5)) / EAST_ASIAN).max(0.5 * height);
        line.baseline = bottom - 0.07 * line.size;
    } else if has_a_plain_baseline(text) && !areas.is_empty() {
        let baseline = most_common(areas.iter().map(|area| area.y1).collect(), 0.06 * height);
        line.baseline = baseline.unwrap_or(line.area.y1);
        let reaches_up = |one: char| {
            one.is_uppercase() || one.is_numeric() || "bdfhkl!?".contains(one) || !one.is_ascii()
        };
        // The text says how many of the letters are high ones.
        let high = letters().filter(|&one| reaches_up(one)).count();
        let (top, share) = if high * 12 >= letters().count() {
            (top_among(high.min(tops.len())), CAPITALS)
        } else {
            (top_among(tops.len()), SMALL_LETTERS)
        };
        line.size = ((line.baseline - top) / share).clamp(0.45 * height, 1.3 * height);
    } else {
        line.size = 0.75 * height;
        line.baseline = line.area.y1 - 0.25 * height;
    }
    look(line, ink, picture);
}

/// The height of a line in Thai, Arabic and their like depends on the marks above and below its letters. How wide
/// these are together says more about their size.
fn size_by_width(lines: &mut [Measured]) {
    let width = |line: &Measured| line.area.width() / line.line.text.chars().count() as f64;
    let is_one = |line: &Measured| {
        let text = &line.line.text;
        line.letters() >= 20
            && !has_a_plain_baseline(text)
            && !is_mostly(text, is_east_asian_or_korean)
    };
    let shares = lines.iter().filter(|line| is_one(line));
    let Some(share) = usual(shares.map(|line| (line.size / width(line), line.letters()))) else {
        return;
    };
    for line in lines.iter_mut().filter(|line| is_one(line)) {
        line.size = share * width(line);
    }
}

fn is_mostly(text: &str, is: fn(char) -> bool) -> bool {
    let letters = || text.chars().filter(|one| !one.is_whitespace());
    2 * letters().filter(|&one| is(one)).count() > letters().count()
}

fn is_east_asian_or_korean(letter: char) -> bool {
    is_east_asian(letter) || matches!(letter, '\u{ac00}'..='\u{d7af}')
}

/// Whether the letters stand on a line, as those of Latin, Cyrillic and Greek do.
fn has_a_plain_baseline(text: &str) -> bool {
    is_mostly(
        text,
        |letter| matches!(letter, '!'..='\u{52f}' | '\u{1e00}'..='\u{206f}'),
    )
}

/// Finds the thickness of the strokes, and the colour of the darkest part of the letters.
fn look(line: &mut Measured, ink: &Ink, picture: &PagePicture) {
    let own: std::collections::HashSet<usize> = line.pieces.iter().copied().collect();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rows of the picture"
    )]
    let rows = (
        line.area.y0.max(0.0) as usize,
        line.area.y1.max(0.0) as usize,
    );
    let mut widths = Vec::new();
    let mut colours: Vec<(i32, [u8; 3])> = Vec::new();
    for run in ink.in_rows(rows.0, rows.1) {
        if !own.contains(&run.piece) {
            continue;
        }
        #[expect(clippy::cast_precision_loss, reason = "a few pixels")]
        widths.push((run.to - run.from) as f64);
        let middle = (run.from + run.to) / 2;
        let colour = picture.pixel(middle, run.y);
        colours.push((difference(colour, ink.paper.at(middle, run.y)), colour));
    }
    widths.sort_by(f64::total_cmp);
    line.stroke = widths.get(widths.len() / 2).copied().unwrap_or(0.0);
    colours.sort_by_key(|&(difference, _)| std::cmp::Reverse(difference));
    colours.truncate((colours.len() / 3).max(1));
    let count = colours.len().max(1);
    line.colour = [0, 1, 2].map(|part| {
        let sum: usize = colours
            .iter()
            .map(|(_, colour)| usize::from(colour[part]))
            .sum();
        u8::try_from(sum / count).unwrap_or(0)
    });
}

/// The middle of the closest values.
fn most_common(mut values: Vec<f64>, within: f64) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let mut best = (0, 0);
    let mut from = 0;
    for at in 0..values.len() {
        while values[at] - values[from] > within.max(1.0) {
            from += 1;
        }
        if at + 1 - from > best.1 - best.0 {
            best = (from, at + 1);
        }
    }
    values.get(usize::midpoint(best.0, best.1)).copied()
}

/// The value that lies in the middle when each counts as often as it is said to.
fn usual(values: impl Iterator<Item = (f64, usize)>) -> Option<f64> {
    let mut values: Vec<(f64, usize)> = values.collect();
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    let all: usize = values.iter().map(|(_, count)| count).sum();
    let mut before = 0;
    let middle = values.iter().find(|(_, count)| {
        before += count;
        2 * before >= all
    });
    middle.map(|&(value, _)| value)
}

/// Lines of nearly the same size were set in the same one: it is measured a little differently in each.
fn even_out_sizes(lines: &mut [Measured]) {
    const NEARLY: f64 = 0.1;
    let mut waiting: Vec<usize> = (0..lines.len()).collect();
    while !waiting.is_empty() {
        // The size around which the most letters are.
        let letters_near = |size: f64| -> usize {
            let near = waiting
                .iter()
                .filter(|&&at| (lines[at].size - size).abs() < NEARLY * size);
            near.map(|&at| lines[at].letters()).sum()
        };
        let Some(centre) = waiting
            .iter()
            .map(|&at| lines[at].size)
            .max_by_key(|&size| letters_near(size))
        else {
            return;
        };
        let (near, others): (Vec<usize>, Vec<usize>) = waiting
            .iter()
            .partition(|&&at| (lines[at].size - centre).abs() < NEARLY * centre);
        let size = usual(near.iter().map(|&at| (lines[at].size, lines[at].letters())));
        for at in near {
            lines[at].size = size.unwrap_or(centre);
        }
        if others.len() == waiting.len() {
            break;
        }
        waiting = others;
    }
    // A few letters or numbers do not say it well; they mostly are as large as what is around them.
    let sizes: Vec<(f64, usize)> = lines
        .iter()
        .map(|line| (line.size, line.letters()))
        .collect();
    let is_common = |size: f64| {
        let same = sizes
            .iter()
            .filter(|(other, _)| (other - size).abs() < 0.01 * size);
        same.map(|(_, letters)| letters).sum::<usize>() >= 60
    };
    for line in lines.iter_mut().filter(|line| line.letters() < 20) {
        let near = sizes
            .iter()
            .map(|&(size, _)| size)
            .filter(|&size| (0.78..1.28).contains(&(size / line.size)) && is_common(size))
            .min_by(|a, b| (a - line.size).abs().total_cmp(&(b - line.size).abs()));
        line.size = near.unwrap_or(line.size);
    }
    even_out_by_width(lines);
}

/// A line whose letters are as wide as those of most lines is as large as these, whatever its own height says: on a
/// typewritten page that differs by a tenth and more.
fn even_out_by_width(lines: &mut [Measured]) {
    #[expect(clippy::cast_precision_loss, reason = "letters of a line")]
    let widths: Vec<(f64, f64, usize)> = lines
        .iter()
        .map(|line| {
            let letters = line.letters();
            (
                line.size,
                line.area.width() / letters.max(1) as f64,
                letters,
            )
        })
        .collect();
    let letters_of = |size: f64| -> usize {
        let same = widths
            .iter()
            .filter(|(other, ..)| (other - size).abs() < 0.01 * size);
        same.map(|(_, _, letters)| letters).sum()
    };
    let baselines: Vec<f64> = lines.iter().map(|line| line.baseline).collect();
    for (line, &(size, width, letters)) in lines.iter_mut().zip(&widths) {
        if letters < 20 {
            continue;
        }
        let as_wide = widths
            .iter()
            .zip(&baselines)
            .filter(|((other, wide, many), _)| {
                *many >= 20
                    && (0.78..1.28).contains(&(other / size))
                    && (wide / width - 1.0).abs() < 0.08
                    && letters_of(*other) > 3 * letters_of(size)
            });
        let nearest = as_wide.min_by(|(_, a), (_, b)| {
            (*a - line.baseline)
                .abs()
                .total_cmp(&(*b - line.baseline).abs())
        });
        if let Some(((size, ..), _)) = nearest {
            line.size = *size;
        }
    }
}

/// Two parts of one line stand at one height, though each was measured by itself.
fn even_out_baselines(lines: &mut [Measured]) {
    for at in 0..lines.len() {
        let right = &lines[at];
        let size = right.size;
        let left = lines.iter().position(|left| {
            let gap = right.area.x0 - left.area.x1;
            left.area.x0 < right.area.x0
                && (-0.5..2.6).contains(&(gap / size))
                && (left.size - size).abs() < 0.05 * size
                && (left.baseline - right.baseline).abs() < 0.25 * size
        });
        if let Some(left) = left {
            let longer = if lines[left].letters() < lines[at].letters() {
                at
            } else {
                left
            };
            let baseline = lines[longer].baseline;
            lines[left].baseline = baseline;
            lines[at].baseline = baseline;
        }
    }
}

fn feet(ink: &Ink, lines: &[Measured]) -> Feet {
    let (mut feet, mut stems) = (Vec::new(), Vec::new());
    for line in lines
        .iter()
        .filter(|line| line.letters() >= 20 && has_a_plain_baseline(&line.line.text))
    {
        let widths = |from: f64, to: f64| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "rows of the picture"
            )]
            let row = |part: f64| (line.baseline - part * line.size).max(0.0) as usize;
            #[expect(clippy::cast_precision_loss, reason = "places in the picture")]
            let is_within = |place: usize| (line.area.x0..line.area.x1).contains(&(place as f64));
            ink.in_rows(row(from), row(to))
                .iter()
                .filter(move |run| is_within(run.from))
                .map(|run| run.to - run.from)
        };
        feet.extend(widths(0.06, 0.0));
        stems.extend(widths(0.3, 0.16));
    }
    stems.sort_unstable();
    let stem = stems.get(stems.len() / 2).copied().unwrap_or_default();
    Feet {
        all: feet.len(),
        narrow: feet.iter().filter(|&&width| 2 * width <= 3 * stem).count(),
    }
}

/// The straight lines, across and down.
fn rules(ink: &Ink, picture: &PagePicture, height: f64) -> Vec<Rect> {
    let across = ink.runs.iter().map(|run| (run.y, run.from, run.to));
    let mut rules = long_and_thin(across, height);
    let mut is_ink = vec![false; picture.width * picture.height];
    for run in &ink.runs {
        is_ink[run.y * picture.width + run.from..run.y * picture.width + run.to].fill(true);
    }
    let mut down = Vec::new();
    for x in 0..picture.width {
        let mut from = None;
        for y in 0..=picture.height {
            match (y < picture.height && is_ink[y * picture.width + x], from) {
                (true, None) => from = Some(y),
                (false, Some(begin)) => {
                    down.push((x, begin, y));
                    from = None;
                }
                _ => {}
            }
        }
    }
    let upright = long_and_thin(down.into_iter(), height);
    rules.extend(
        upright
            .into_iter()
            .map(|rule| Rect::new(rule.y0, rule.x0, rule.y1, rule.x1)),
    );
    rules
}

/// Runs of ink given by their row and their ends, in the order of the rows: those that lie on one another, are
/// long and together no thicker than a line.
fn long_and_thin(runs: impl Iterator<Item = (usize, usize, usize)>, height: f64) -> Vec<Rect> {
    /// How far a line may be from level, for its length.
    const CROOKED: f64 = 0.01;
    /// Each with how much ink it has.
    type Rules = Vec<(Rect, f64)>;
    let mut open: Rules = Vec::new();
    let mut done: Rules = Vec::new();
    #[expect(clippy::cast_precision_loss, reason = "places in the picture")]
    for (row, from, to) in runs.map(|(row, from, to)| (row as f64, from as f64, to as f64)) {
        if to - from < 4.0 * height {
            continue;
        }
        let (ended, still): (Rules, Rules) =
            open.into_iter().partition(|(rule, _)| rule.y1 < row - 1.0);
        done.extend(ended);
        open = still;
        let run = Rect::new(from, row, to, row + 1.0);
        match open
            .iter_mut()
            .find(|(rule, _)| rule.x0 <= to && rule.x1 >= from)
        {
            Some((rule, ink)) => {
                *rule = rule.union(run);
                *ink += to - from;
            }
            None => open.push((run, to - from)),
        }
    }
    done.extend(open);
    done.into_iter()
        .filter(|(rule, ink)| {
            ink / rule.width() < 0.4 * height
                && rule.height() < 0.4 * height + CROOKED * rule.width()
        })
        .map(|(rule, _)| rule)
        .collect()
}

/// What is large and no text: photographs, drawings, stamps.
fn figures(ink: &Ink, is_free: &[bool], lines: &[Measured], height: f64) -> Vec<Rect> {
    let mut figures: Vec<Rect> = Vec::new();
    for (piece, _) in ink
        .pieces
        .iter()
        .zip(is_free)
        .filter(|(_, is_free)| **is_free)
    {
        let area = area_of(piece);
        if area.width() < 2.0 * height || area.height() < 2.0 * height {
            continue;
        }
        // The frame around words, or the lines of a table.
        let holds_words = lines.iter().any(|line| area.contains(line.area.center()));
        if !holds_words {
            figures.push(area);
        }
    }
    // Pieces that lie within one another or touch are one.
    let mut at = 0;
    while at < figures.len() {
        let area = figures[at].inflate(0.5 * height, 0.5 * height);
        let other = (at + 1..figures.len()).find(|&other| figures[other].overlaps(area));
        match other {
            Some(other) => {
                let other = figures.swap_remove(other);
                figures[at] = figures[at].union(other);
                at = 0;
            }
            None => at += 1,
        }
    }
    figures
}

/// How much ink stands in each row of pixels of an area.
fn widths_of_ink(area: Rect, ink: &Ink) -> Vec<usize> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "places in the picture"
    )]
    let pixel = |place: f64| place.max(0.0) as usize;
    let (left, right) = (pixel(area.x0), pixel(area.x1));
    (pixel(area.y0)..pixel(area.y1))
        .map(|y| {
            let runs = ink.in_rows(y, y + 1).iter();
            runs.map(|run| run.to.min(right).saturating_sub(run.from.max(left)))
                .sum()
        })
        .collect()
}

/// The height at which next to no ink stands between two rows of it. The lower one is not only an underline.
fn gap_between_rows(area: Rect, ink: &Ink) -> Option<f64> {
    let widths = widths_of_ink(area, ink);
    let height = widths.len();
    if height < 12 || area.width() < 2.0 * area.height() {
        return None;
    }
    let most = |rows: &[usize]| rows.iter().max().copied().unwrap_or(0);
    let ink_in = |rows: &[usize]| rows.iter().sum::<usize>();
    let is_gap = |cut: &usize| {
        let (above, below) = widths.split_at(*cut);
        let least_of_both = most(above).min(most(below));
        let has_letters = |rows: &[usize]| {
            6 * rows.iter().filter(|&&row| 5 * row > least_of_both).count() > height
        };
        // Measured on 3,469 lines: the rows of one line leave hardly ever less than a third.
        10 * widths[*cut] < 3 * least_of_both
            && 10 * ink_in(above).min(ink_in(below)) > 3 * ink_in(above).max(ink_in(below))
            && has_letters(above)
            && has_letters(below)
    };
    let cuts = (height / 4..=3 * height / 4).filter(is_gap);
    #[expect(clippy::cast_precision_loss, reason = "places in the picture")]
    cuts.min_by_key(|&cut| widths[cut])
        .map(|cut| area.y0.max(0.0).floor() + cut as f64)
}

/// The letters that stand beside a line without any line reaching over them: it was cut short.
fn left_out_beside(line: &Measured, lines: &[Measured], ink: &Ink) -> Option<Rect> {
    let height = line.area.height();
    line.pieces
        .iter()
        .map(|&at| area_of(&ink.pieces[at]))
        .filter(|letter| {
            let middle = letter.center();
            let is_beside = middle.x < line.area.x0 || middle.x > line.area.x1;
            let is_reached = || {
                lines
                    .iter()
                    .any(|other| other.area.inflate(0.0, 0.2 * height).contains(middle))
            };
            is_beside
                && letter.height() > 0.4 * height
                && letter.width() > 0.15 * letter.height()
                && !is_reached()
        })
        .reduce(|all, letter| all.union(letter))
}

/// Rows of pieces as large as letters that no line of text has: those that stand on one line, and single words
/// beside a line.
fn missed(
    ink: &Ink,
    is_free: &[bool],
    figures: &[Rect],
    lines: &[Measured],
    height: f64,
) -> Vec<(Rect, UnreadKind)> {
    let mut letters: Vec<Rect> = ink
        .pieces
        .iter()
        .zip(is_free)
        .filter(|(piece, is_free)| **is_free && piece.pixels >= SMALLEST)
        .map(|(piece, _)| area_of(piece))
        .filter(|area| (0.5 * height..1.8 * height).contains(&area.height()))
        .filter(|area| area.width() < 6.0 * height)
        .filter(|area| !figures.iter().any(|figure| figure.contains(area.center())))
        .collect();
    letters.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut rows = rows_of(letters, height);
    // Letters of two rows may touch.
    let mut at = 0;
    while at < rows.len() {
        let gap = whole(&rows[at]).and_then(|area| gap_between_rows(area, ink));
        let parts = gap.map(|gap| rows[at].iter().partition(|letter| letter.center().y < gap));
        match parts {
            Some((above, below)) if !Vec::is_empty(&above) && !Vec::is_empty(&below) => {
                rows[at] = above;
                rows.push(below);
            }
            _ => at += 1,
        }
    }
    let stands_on_a_line = |row: &[Rect]| {
        let Some(line) = most_common(row.iter().map(|letter| letter.y1).collect(), 0.12 * height)
        else {
            return false;
        };
        let on_it = row
            .iter()
            .filter(|letter| (letter.y1 - line).abs() < 0.15 * height)
            .count();
        row.len() >= 6 && 2 * on_it > row.len()
    };
    rows.into_iter()
        .filter_map(|row| {
            let area = whole(&row)?;
            let is_beside = |line: &Measured| {
                let (above, below) = (line.baseline - line.size, line.baseline + 0.3 * line.size);
                let gap = (line.area.x0 - area.x1).max(area.x0 - line.area.x1);
                (above..below).contains(&area.center().y) && gap < 2.5 * height
            };
            let is_line = stands_on_a_line(&row);
            let is_word = || {
                lines
                    .iter()
                    .any(|line| line.letters() >= 8 && is_beside(line))
            };
            let kind = if is_line {
                UnreadKind::Line
            } else if is_word() {
                UnreadKind::Word
            } else {
                return None;
            };
            (!is_grain(area, ink) && !are_bars(&row, ink)).then_some((area, kind))
        })
        .collect()
}

fn whole(letters: &[Rect]) -> Option<Rect> {
    letters
        .iter()
        .copied()
        .reduce(|all, letter| all.union(letter))
}

/// Puts letters into rows. They come from left to right.
fn rows_of(letters: Vec<Rect>, height: f64) -> Vec<Vec<Rect>> {
    let mut rows: Vec<Vec<Rect>> = Vec::new();
    for letter in letters {
        let row = rows.iter_mut().find(|row| {
            let last = row[row.len() - 1];
            // Most of the letters before it: one of them may reach into the row above or below.
            let before = row.iter().rev().take(5);
            let beside = before.clone().filter(|other| {
                let shared = other.y1.min(letter.y1) - other.y0.max(letter.y0);
                shared > 0.5 * other.height().min(letter.height())
            });
            letter.x0 - last.x1 < 1.5 * height && 2 * beside.count() > before.count()
        });
        match row {
            Some(row) => row.push(letter),
            None => rows.push(vec![letter]),
        }
    }
    rows
}

/// Whether a row is a part of the grain of a printed photograph: that goes on right above and below it, while
/// next to no ink stands between two rows of letters, however tightly they are set.
fn is_grain(row: Rect, ink: &Ink) -> bool {
    let height = row.height();
    let widths = widths_of_ink(row.inflate(0.0, 0.4 * height), ink);
    let most = widths.iter().max().copied().unwrap_or(0);
    let third = widths.len() / 3;
    let least = |rows: &[usize]| rows.iter().min().copied().unwrap_or(0);
    let (above, below) = (
        least(&widths[..third]),
        least(&widths[widths.len() - third..]),
    );
    // Measured: at most 0.03 beside text, at least 0.37 within photographs.
    100 * above.max(below) > 15 * most
}

/// Whether a row are the bars of a code: these are full of ink, and most letters are not.
fn are_bars(row: &[Rect], ink: &Ink) -> bool {
    let full = ink.pieces.iter().filter(|piece| {
        10 * piece.pixels > 9 * (piece.right - piece.left) * (piece.bottom - piece.top)
    });
    row.len() >= 6 && 2 * full.filter(|piece| row.contains(&area_of(piece))).count() > row.len()
}

/// By how much a page has to be turned to make its lines level, in radians, clockwise. The feet of the letters
/// then stand at the fewest heights.
pub(super) fn slant(ink: &Ink) -> f64 {
    let feet: Vec<(f64, f64)> = ink
        .pieces
        .iter()
        .map(area_of)
        .filter(|area| (10.0..80.0).contains(&area.height()) && area.width() < 160.0)
        .map(|area| (area.center().x, area.y1))
        .collect();
    if feet.len() < 60 {
        return 0.0;
    }
    let evenness = |angle: f64| {
        let mut rows: BTreeMap<i64, u64> = BTreeMap::new();
        for (x, y) in &feet {
            #[expect(clippy::cast_possible_truncation, reason = "rows of the picture")]
            let row = ((y + x * angle.tan()) / 2.0).round() as i64;
            *rows.entry(row).or_default() += 1;
        }
        rows.values().map(|count| count * count).sum::<u64>()
    };
    // In steps of a twentieth of a degree, which over the width of a page is a third of a letter's height.
    let step = 0.05_f64.to_radians();
    let steps = (-60..=60).map(|number: i32| f64::from(number) * step);
    let best = steps.max_by_key(|&angle| evenness(angle)).unwrap_or(0.0);
    let gains = evenness(best) as f64 / evenness(0.0).max(1) as f64;
    if best.abs() < 1.5 * step || gains < 1.1 {
        0.0
    } else {
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line of 40 letters, each as wide as `width`.
    fn line(baseline: f64, size: f64, width: f64) -> Measured {
        let area = Rect::new(100.0, baseline - size, 100.0 + 40.0 * width, baseline);
        Measured {
            line: LineOnPage {
                text: "x".repeat(40),
                sureness: 1.0,
                area,
                words: Vec::new(),
                is_level: true,
                is_closer: false,
            },
            area,
            pieces: Vec::new(),
            baseline,
            size,
            stroke: 1.0,
            colour: [0; 3],
        }
    }

    #[test]
    fn a_drawn_line_may_be_a_little_crooked_but_not_thick() {
        // Four pixels thick, and five lower at its right end than at its left.
        let crooked = (0..5)
            .flat_map(|step| (0..4).map(move |row| (step + row, 200 * step, 200 * step + 200)));
        let mut crooked: Vec<_> = crooked.collect();
        crooked.sort_unstable();
        assert_eq!(
            long_and_thin(crooked.into_iter(), 16.0),
            [Rect::new(0.0, 0.0, 1000.0, 8.0)]
        );

        let bar = (0..12).map(|row| (row, 0, 1000));
        assert_eq!(long_and_thin(bar, 16.0), []);
    }

    #[test]
    fn a_line_of_a_paragraph_is_as_large_as_the_others_when_its_letters_are_as_wide() {
        let mut lines: Vec<Measured> = [100.0, 130.0, 160.0, 190.0, 220.0]
            .map(|baseline| line(baseline, 20.0, 12.0))
            .into();
        lines.push(line(250.0, 23.0, 12.4));
        // A heading: its letters are larger and wider.
        lines.push(line(50.0, 23.5, 14.0));

        even_out_by_width(&mut lines);

        let sizes: Vec<f64> = lines.iter().map(|line| line.size).collect();
        assert_eq!(sizes, [20.0, 20.0, 20.0, 20.0, 20.0, 20.0, 23.5]);
    }
}
