//! What a layout model has found on a page: texts, headings, figures, tables and formulas. Together with the rules it
//! says which lines belong together, and what is not translated.

use std::collections::BTreeMap;

use document_model::PageBox;
use hayro_interpret::kurbo::Rect;
use serde::{Deserialize, Serialize};

use super::picture::PagePicture;
use super::recognised::rect_of;

/// What a part of a page is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LayoutKind {
    /// One paragraph, caption, footnote or the like.
    Text,
    Title,
    /// Several texts that are not told apart, such as a table of contents.
    Texts,
    Table,
    /// A picture, chart or seal, with the words in it.
    Figure,
    Formula,
    /// A formula among the words of a line.
    FormulaInWords,
}

/// A part as a program finds it in a picture.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundPart {
    pub kind: LayoutKind,
    /// From 0 to 1.
    pub sureness: f64,
    /// As shares of the width and the height of the picture, from its upper left corner.
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LayoutPart {
    kind: LayoutKind,
    sureness: f64,
    area: PageBox,
}

/// The parts of one page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageLayout {
    parts: Vec<LayoutPart>,
}

/// The layout of the pages that have one, by their numbers from 1.
pub type PageLayouts = BTreeMap<u32, PageLayout>;

/// A share of a part or line that is most of it.
const MOST: f64 = 0.7;
/// A picture that fills so much of a page lies behind its words.
const BACKGROUND: f64 = 0.7;

impl PageLayout {
    /// The parts that were found in this picture of the page.
    pub fn of(picture: &PagePicture, found: &[FoundPart]) -> Self {
        #[expect(clippy::cast_precision_loss, reason = "places in the picture")]
        let (width, height) = (
            picture.width as f64 / picture.scale,
            picture.height as f64 / picture.scale,
        );
        let parts = found.iter().map(|part| LayoutPart {
            kind: part.kind,
            sureness: part.sureness,
            area: PageBox {
                x: picture.left + part.left * width,
                y: picture.top + part.top * height,
                width: (part.right - part.left) * width,
                height: (part.bottom - part.top) * height,
            },
        });
        Self::cleaned(parts.collect(), width * height)
    }

    /// Without what was found twice, and without the parts of a figure.
    fn cleaned(mut parts: Vec<LayoutPart>, page: f64) -> Self {
        parts.retain(|part| {
            let is_background =
                part.kind == LayoutKind::Figure && rect_of(&part.area).area() > BACKGROUND * page;
            part.area.width > 0.0 && part.area.height > 0.0 && !is_background
        });
        let size = |part: &LayoutPart| rect_of(&part.area).area();
        parts.sort_by(|a, b| size(b).total_cmp(&size(a)));
        let mut kept: Vec<LayoutPart> = Vec::with_capacity(parts.len());
        for part in parts {
            let is_in_another = kept.iter().any(|other| {
                holds_the_like_of(other.kind, part.kind)
                    && shared(rect_of(&part.area), rect_of(&other.area)) > MOST
            });
            if !is_in_another {
                kept.push(part);
            }
        }
        Self { parts: kept }
    }

    /// The number of the part that a line, or something else with this area, belongs to.
    pub(super) fn part_of(&self, area: Rect) -> Option<usize> {
        let parts = self.parts.iter().enumerate();
        let holding = parts.filter_map(|(number, part)| {
            let share = shared(area, rect_of(&part.area));
            (part.kind != LayoutKind::FormulaInWords && share > 0.5).then_some((
                number,
                part,
                share * part.sureness,
            ))
        });
        // What tells more of a line counts first.
        let tells = |kind: LayoutKind| match kind {
            LayoutKind::Texts | LayoutKind::Table => 0,
            _ => 1,
        };
        holding
            .max_by(|(_, a, sure_a), (_, b, sure_b)| {
                tells(a.kind)
                    .cmp(&tells(b.kind))
                    .then(sure_a.total_cmp(sure_b))
            })
            .map(|(number, ..)| number)
    }

    pub(super) fn kind_of(&self, part: usize) -> LayoutKind {
        self.parts[part].kind
    }

    /// Whether all lines in this part belong together.
    pub(super) fn is_one_text(&self, part: usize) -> bool {
        matches!(self.kind_of(part), LayoutKind::Text | LayoutKind::Title)
    }

    /// Whether a formula among words covers this point of the page.
    pub(super) fn is_in_a_formula(&self, x: f64, y: f64) -> bool {
        self.parts.iter().any(|part| {
            part.kind == LayoutKind::FormulaInWords && rect_of(&part.area).contains((x, y))
        })
    }
}

/// Whether a part within another one of this kind says nothing more.
fn holds_the_like_of(outer: LayoutKind, inner: LayoutKind) -> bool {
    match outer {
        LayoutKind::Figure | LayoutKind::Formula => true,
        LayoutKind::Text | LayoutKind::Title => {
            matches!(inner, LayoutKind::Text | LayoutKind::Title)
        }
        // The rules cut such lists better than the models do.
        LayoutKind::Texts => matches!(inner, LayoutKind::Text | LayoutKind::Texts),
        LayoutKind::Table => matches!(inner, LayoutKind::Table | LayoutKind::Texts),
        LayoutKind::FormulaInWords => inner == LayoutKind::FormulaInWords,
    }
}

/// How much of the first area lies in the second.
fn shared(area: Rect, other: Rect) -> f64 {
    let both = area.intersect(other);
    if area.area() <= 0.0 {
        return 0.0;
    }
    both.width().max(0.0) * both.height().max(0.0) / area.area()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(kind: LayoutKind, [left, top, right, bottom]: [f64; 4], sureness: f64) -> LayoutPart {
        LayoutPart {
            kind,
            sureness,
            area: PageBox {
                x: left,
                y: top,
                width: right - left,
                height: bottom - top,
            },
        }
    }

    fn kinds(parts: &[LayoutPart]) -> Vec<LayoutKind> {
        let layout = PageLayout::cleaned(parts.to_vec(), 100.0 * 100.0);
        layout.parts.iter().map(|part| part.kind).collect()
    }

    #[test]
    fn what_was_found_twice_or_lies_in_a_figure_counts_once() {
        let figure = part(LayoutKind::Figure, [10.0, 10.0, 60.0, 60.0], 0.8);
        let words_in_it = part(LayoutKind::Text, [20.0, 20.0, 40.0, 25.0], 0.9);
        assert_eq!(kinds(&[words_in_it, figure]), [LayoutKind::Figure]);

        let text = part(LayoutKind::Text, [10.0, 70.0, 90.0, 90.0], 0.8);
        let again = part(LayoutKind::Title, [10.0, 70.0, 88.0, 89.0], 0.6);
        assert_eq!(kinds(&[again, text]), [LayoutKind::Text]);

        // A formula in a line, and a text in a table, say something more.
        let table = part(LayoutKind::Table, [10.0, 60.0, 90.0, 95.0], 0.8);
        let formula = part(LayoutKind::FormulaInWords, [20.0, 72.0, 30.0, 76.0], 0.8);
        let all = [table, text, formula];
        assert_eq!(kinds(&all), all.map(|part| part.kind));
    }

    #[test]
    fn a_line_belongs_to_the_part_that_has_most_of_it_and_tells_most() {
        let list = part(LayoutKind::Table, [0.0, 0.0, 90.0, 50.0], 0.99);
        let text = part(LayoutKind::Text, [0.0, 0.0, 90.0, 10.0], 0.6);
        let layout = PageLayout::cleaned(vec![list, text], 1e6);
        let kind = |area: Rect| layout.part_of(area).map(|part| layout.kind_of(part));
        let line = |y: f64| Rect::new(5.0, y, 80.0, y + 8.0);
        assert_eq!(kind(line(1.0)), Some(LayoutKind::Text));
        assert_eq!(kind(line(20.0)), Some(LayoutKind::Table));
        // More than half of it lies below.
        assert_eq!(kind(line(47.0)), None);
    }
}
