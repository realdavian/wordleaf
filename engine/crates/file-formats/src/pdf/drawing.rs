//! Draws the translations in their places. The words come out as pages of their own, one for each page of
//! the original, to be laid over it.

use std::collections::HashMap;
use std::ops::Range;

use document_model::Alignment;
use hayro_interpret::kurbo::Rect;
use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Rect as DrawnRect};
use krilla::page::PageSettings;
use krilla::paint::Fill;
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph};
use parley::layout::Line;
use parley::{Glyph, PositionedLayoutItem};
use skrifa::MetadataProvider;

use super::fitting::Placed;
use super::typesetting::{Ink, JOINER, SOFT_HYPHEN, places_to_widen};
use super::words::Formula;
use crate::FileProblem;

/// A formula and where it goes: its left end and its baseline.
pub(super) struct MovedFormula {
    pub formula: Formula,
    pub left: f64,
    pub baseline: f64,
    pub scale: f64,
    pub colour: [u8; 3],
}

/// What is drawn on one page.
#[derive(Default)]
pub(super) struct Drawn {
    /// The page of the file of drawn pages that it is on, if it has words.
    pub overlay: Option<usize>,
    pub formulas: Vec<MovedFormula>,
    /// Where the words of each link are now, by its page and its number.
    pub links: Vec<((usize, usize), Rect)>,
}

type Fonts = HashMap<(u64, u32), Font>;

/// For each page its size and what is placed on it. Gives a PDF file with the words, and for each page what
/// belongs to it.
pub(super) fn draw(
    pages: &[((f64, f64), Vec<Placed>)],
) -> Result<(Vec<u8>, Vec<Drawn>), FileProblem> {
    let mut document = Document::new();
    let mut fonts = Fonts::new();
    let mut drawn = Vec::with_capacity(pages.len());
    let mut count = 0;
    for ((width, height), placed) in pages {
        let mut on_page = Drawn::default();
        if !placed.is_empty() {
            let settings = PageSettings::from_wh(single(*width), single(*height))
                .ok_or(FileProblem::DamagedPdf)?;
            let mut page = document.start_page_with(settings);
            let mut surface = page.surface();
            for placed in placed {
                on_page.formulas.extend(sign_of(placed));
                let count = placed.layout.len();
                for (number, line) in placed.layout.lines().enumerate() {
                    let widening = Widening::of(&line, placed, number + 1 == count);
                    draw_line(
                        &line,
                        placed,
                        &widening,
                        &mut surface,
                        &mut fonts,
                        &mut on_page,
                    );
                }
            }
            surface.finish();
            page.finish();
            on_page.overlay = Some(count);
            count += 1;
        }
        drawn.push(on_page);
    }
    let content = if count == 0 {
        Vec::new()
    } else {
        document.finish().map_err(|_| FileProblem::FontsMissing)?
    };
    Ok((content, drawn))
}

fn single(value: f64) -> f32 {
    #[expect(clippy::cast_possible_truncation, reason = "lengths on a page")]
    let value = value as f32;
    value
}

/// The sign of a list item, which goes where its first line goes.
fn sign_of(placed: &Placed) -> Option<MovedFormula> {
    let sign = placed.item.sign.clone()?;
    let baseline = placed.top + f64::from(placed.layout.first_baseline().unwrap_or(0.0));
    Some(MovedFormula {
        left: sign.area.x0,
        baseline,
        scale: placed.scale,
        colour: placed.item.setting.colour,
        formula: sign,
    })
}

/// How a line is spread to the full width.
struct Widening {
    places: Vec<usize>,
    each: f32,
    /// Whether its last word is cut.
    ends_in_hyphen: bool,
}

/// The width of a hyphen as a share of the size.
const HYPHEN: f32 = 0.32;

impl Widening {
    fn of(line: &Line<'_, Ink>, placed: &Placed, is_last: bool) -> Self {
        let setting = &placed.item.setting;
        let range = line.text_range();
        let text = &placed.item.styled.text[range.clone()];
        let ends_in_hyphen = text.ends_with(SOFT_HYPHEN);
        let none = Self {
            places: Vec::new(),
            each: 0.0,
            ends_in_hyphen,
        };
        let is_spread = setting.alignment == Alignment::Justified && !placed.layout.is_rtl();
        if !is_spread || (is_last && !setting.goes_on) {
            return none;
        }
        let size = single(setting.size * placed.scale);
        let metrics = line.metrics();
        let places = places_to_widen(text, range.start);
        let free =
            metrics.inline_max_coord - metrics.inline_min_coord - metrics.indent - metrics.advance
                + metrics.hanging_advance
                - if ends_in_hyphen { HYPHEN * size } else { 0.0 };
        #[expect(clippy::cast_precision_loss, reason = "letters in a line")]
        let each = free / places.len().max(1) as f32;
        // A line that ends early because of a long word is better left short.
        let most = if placed.is_east_asian { 0.12 } else { 0.8 };
        if each <= 0.0 || each > most * size {
            none
        } else {
            Self {
                places,
                each,
                ends_in_hyphen,
            }
        }
    }

    /// How far what stands at this place of the text is moved to the right.
    fn before(&self, place: usize) -> f32 {
        #[expect(clippy::cast_precision_loss, reason = "letters in a line")]
        let count = self.places.partition_point(|&other| other <= place) as f32;
        count * self.each
    }
}

/// The number of the hyphen in a font.
fn hyphen_of(data: &[u8], index: u32) -> Option<u32> {
    let font = skrifa::FontRef::from_index(data, index).ok()?;
    font.charmap().map('-').map(|glyph| glyph.to_u32())
}

/// Not a sign that only says where a line may end.
fn is_drawn(sign: char) -> bool {
    ![SOFT_HYPHEN, JOINER].contains(&sign)
}

/// What the signs of a line say when they are copied: a text, and the part of it that each sign stands for. That is
/// what they show of `text`, but without the places where a line may end, which can lie within an "ffi" drawn as one
/// sign. Signs that show the same letters together also say them together.
fn letters_said<'a>(
    text: &str,
    shown: impl Iterator<Item = &'a Range<usize>>,
) -> (String, Vec<Range<usize>>) {
    let mut said = text.to_owned();
    let mut letters: Vec<Range<usize>> = Vec::new();
    let mut before: Option<&Range<usize>> = None;
    for range in shown {
        let shown = text[range.clone()].chars();
        let drawn: String = shown.filter(|one| is_drawn(*one)).collect();
        let part = match letters.last() {
            Some(last) if before == Some(range) => last.clone(),
            _ if drawn.is_empty() || drawn.len() == range.len() => range.clone(),
            _ => {
                said += &drawn;
                said.len() - drawn.len()..said.len()
            }
        };
        letters.push(part);
        before = Some(range);
    }
    (said, letters)
}

fn draw_line(
    line: &Line<'_, Ink>,
    placed: &Placed,
    widening: &Widening,
    surface: &mut Surface<'_>,
    fonts: &mut Fonts,
    on_page: &mut Drawn,
) {
    let text = placed.item.styled.text.as_str();
    // Which part of the text each letter shows, in the order in which they stand.
    let mut ranges = line.runs().flat_map(|run| {
        // Letters that are drawn as one sign, such as "fl": the sign is the first one's, and it shows the others too.
        let joined: HashMap<usize, usize> = run
            .visual_clusters()
            .filter(|cluster| cluster.is_ligature_continuation())
            .map(|cluster| (cluster.text_range().start, cluster.text_range().end))
            .collect();
        let ranges: Vec<Range<usize>> = run
            .visual_clusters()
            .flat_map(|cluster| {
                let mut range = cluster.text_range();
                while let Some(end) = joined.get(&range.end).filter(|end| **end > range.end) {
                    range.end = *end;
                }
                cluster.glyphs().map(move |_| range.clone())
            })
            .collect();
        ranges
    });
    for item in line.items() {
        match item {
            PositionedLayoutItem::GlyphRun(run) => {
                let ink = run.style().brush;
                let size = run.run().font_size();
                let (data, id) = run.run().font().data.clone().into_raw_parts();
                let index = run.run().font().index;
                let font_data = data.clone();
                let font = match fonts.get(&(id, index)) {
                    Some(font) => font.clone(),
                    None => {
                        let Some(font) = Font::new(data.into(), index) else {
                            continue;
                        };
                        fonts.insert((id, index), font.clone());
                        font
                    }
                };
                let mut positioned: Vec<(Glyph, Range<usize>)> = run
                    .positioned_glyphs()
                    .map(|glyph| (glyph, ranges.next().unwrap_or(0..0)))
                    .collect();
                let end = positioned
                    .last()
                    .map(|(glyph, range)| (glyph.x + glyph.advance, range.clone()));
                // Signs that only say where a line may end are not drawn.
                positioned.retain(|(_, range)| text[range.clone()].chars().any(is_drawn));
                let is_at_the_end = end
                    .as_ref()
                    .is_some_and(|(_, range)| range.end >= line.text_range().end);
                let hyphen = (widening.ends_in_hyphen && is_at_the_end)
                    .then(|| hyphen_of(font_data.as_ref().as_ref(), index))
                    .flatten();
                if let (Some(id), Some((x, range))) = (hyphen, end) {
                    positioned.push((
                        Glyph {
                            id,
                            x,
                            y: run.baseline(),
                            advance: HYPHEN * size,
                        },
                        range,
                    ));
                }
                for (glyph, range) in &mut positioned {
                    glyph.x += widening.before(range.start);
                }
                let (Some((first, _)), Some((last, _))) = (positioned.first(), positioned.last())
                else {
                    continue;
                };
                let (start, end, baseline) = (first.x, last.x + last.advance, run.baseline());
                let (said, letters) = letters_said(text, positioned.iter().map(|(_, range)| range));
                let glyphs: Vec<KrillaGlyph> = positioned
                    .iter()
                    .zip(letters)
                    .enumerate()
                    .map(|(at, ((glyph, _), letters))| {
                        let next = positioned.get(at + 1);
                        let advance = next.map_or(glyph.advance, |(next, _)| next.x - glyph.x);
                        let raised = (baseline - glyph.y) / size;
                        KrillaGlyph::new(
                            GlyphId::new(glyph.id),
                            advance / size,
                            0.0,
                            raised,
                            0.0,
                            letters,
                            None,
                        )
                    })
                    .collect();
                let [red, green, blue] = ink.colour;
                surface.set_fill(Some(Fill {
                    paint: rgb::Color::new(red, green, blue).into(),
                    ..Fill::default()
                }));
                let (left, top) = (single(placed.left), single(placed.top));
                let at = Point::from_xy(left + start, top + baseline);
                surface.draw_glyphs(at, &glyphs, font, &said, size, false);
                let (from, to) = (left + start, left + end);
                if ink.is_underlined {
                    underline(surface, from, to, top + baseline, size);
                }
                if let Some(link) = ink.link {
                    let (from, to) = (f64::from(from), f64::from(to));
                    let (baseline, size) = (f64::from(top + baseline), f64::from(size));
                    let area = Rect::new(from, baseline - 0.8 * size, to, baseline + 0.25 * size);
                    match on_page.links.last_mut() {
                        // Pieces in several fonts, side by side.
                        Some((last, before))
                            if *last == link && (before.y0 - area.y0).abs() < 1.0 =>
                        {
                            *before = before.union(area);
                        }
                        _ => on_page.links.push((link, area)),
                    }
                }
            }
            PositionedLayoutItem::InlineBox(place) => {
                let number = usize::try_from(place.id).unwrap_or(usize::MAX);
                if let Some((at, formula)) = placed.item.styled.formulas.get(number) {
                    let baseline = place.y + place.baseline.unwrap_or(place.height);
                    on_page.formulas.push(MovedFormula {
                        formula: formula.clone(),
                        left: placed.left + f64::from(place.x + widening.before(*at)),
                        baseline: placed.top + f64::from(baseline),
                        scale: placed.scale,
                        colour: placed.item.setting.colour,
                    });
                }
            }
        }
    }
}

fn underline(surface: &mut Surface<'_>, from: f32, to: f32, baseline: f32, size: f32) {
    let top = baseline + 0.12 * size;
    let line = DrawnRect::from_ltrb(from, top, to, top + 0.05 * size);
    let mut path = PathBuilder::new();
    if let Some(line) = line {
        path.push_rect(line);
        if let Some(path) = path.finish() {
            surface.draw_path(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_say_the_letters_they_show_and_no_places_for_a_line_to_end() {
        // "ö", then "ff" as one sign and what is left of the hyphen between them, then "e", and a hyphen that is drawn.
        let text = "öf\u{ad}fe\u{ad}";
        let shown = [0..2, 2..6, 2..6, 6..7, 7..9];
        let (said, letters) = letters_said(text, shown.iter());
        let said: Vec<&str> = letters.iter().map(|part| &said[part.clone()]).collect();
        assert_eq!(said, ["ö", "ff", "ff", "e", "\u{ad}"]);
        // The two signs of the "ff" say it together, once.
        assert_eq!(letters[1], letters[2]);
    }
}
