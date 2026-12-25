//! The words that a reader of the file sees and that are not translated: those in figures, and pages that are
//! pictures as a whole. They are told in the report, one line for each page.

use document_model::{
    Element, ElementId, ElementKind, ElementState, Location, PageBox, Place, Policy,
};
use hayro_interpret::kurbo::Rect;

use super::ReadPage;
use super::blocks::{Block, BlockKind};
use super::page_content::{DrawingKind, PageContent};
use super::texts::{has_words, is_unseen, text_of};

pub(super) struct LeftOut {
    pub element: Element,
    pub reason: &'static str,
}

pub(super) fn left_out(pages: &[ReadPage]) -> Vec<LeftOut> {
    pages
        .iter()
        .enumerate()
        .filter_map(|(number, page)| {
            let figures = &page.content.letters_in_figures;
            let untold = page.recognised.as_ref();
            let untold = untold.map(|recognised| recognised.untold(&page.blocks));
            let (areas, reason): (Vec<Rect>, _) =
                if let Some(untold) = untold.filter(|(areas, _)| !areas.is_empty()) {
                    untold
                } else if page.blocks.iter().any(|block| is_figure(block, page)) {
                    let figures = page.blocks.iter().filter(|block| is_figure(block, page));
                    (figures.map(|block| block.area).collect(), IN_FIGURES)
                } else if page.recognised.is_some() {
                    return None;
                } else if is_a_picture(&page.content) {
                    let whole = Rect::new(0.0, 0.0, page.content.width, page.content.height);
                    (
                        vec![whole],
                        "The page is a picture, and its words could not be read.",
                    )
                } else if figures.iter().map(|figure| figure.letters).sum::<usize>() > 2 {
                    let areas = figures
                        .iter()
                        .filter(|figure| figure.letters > 0)
                        .map(|figure| figure.area);
                    (areas.collect(), IN_FIGURES)
                } else {
                    let unseen = page.blocks.iter().filter(|block| is_unseen(block, page));
                    let unseen = unseen.filter(|block| has_words(&text_of(block, page)));
                    let reason = "Words that are part of a picture are not translated yet.";
                    (unseen.map(|block| block.area).collect(), reason)
                };
            let area = areas.into_iter().reduce(|all, area| all.union(area))?;
            Some(LeftOut {
                element: element(number, area),
                reason,
            })
        })
        .collect()
}

const IN_FIGURES: &str = "The words within figures are not translated yet.";

/// Whether the layout has a figure there, with words in it.
fn is_figure(block: &Block, page: &ReadPage) -> bool {
    block.kind == BlockKind::Figure && has_words(&text_of(block, page))
}

/// The most letters that a page has beside its picture, such as a line that says where it was downloaded.
const FEW_LETTERS: usize = 400;

/// Whether a picture fills most of the page and little that can be read stands beside it.
pub(super) fn is_a_picture(content: &PageContent) -> bool {
    let seen = content.letters.iter().filter(|letter| !letter.is_hidden);
    let pictures = content
        .drawings
        .iter()
        .filter(|drawing| drawing.kind == DrawingKind::Picture);
    seen.count() < FEW_LETTERS
        && pictures.map(|picture| picture.area.area()).sum::<f64>()
            > 0.5 * content.width * content.height
}

fn element(page: usize, area: Rect) -> Element {
    let place = Place::new(Location::Page {
        page: u32::try_from(page + 1).unwrap_or(u32::MAX),
        paragraph: 0,
        area: PageBox {
            x: area.x0,
            y: area.y0,
            width: area.width(),
            height: area.height(),
        },
    });
    Element {
        id: ElementId(format!("{}.picture", page + 1)),
        kind: ElementKind::IMAGE,
        places: vec![place],
        source: None,
        policy: Policy::KeepAsIs,
        style: None,
        translation: None,
        state: ElementState::Pending,
    }
}
