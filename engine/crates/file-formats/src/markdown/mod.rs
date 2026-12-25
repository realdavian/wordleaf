//! Markdown: CommonMark with GitHub's additions.

mod addresses;
mod anchors;
mod characters;
mod github_differences;
mod html;
mod markup;
mod outline;
mod prices;
mod scripts;
#[cfg(test)]
mod text_ranges_tests;
mod translation_check;
mod words;
mod writer;

use document_model::{
    Content, Element, ElementId, ElementKind, ElementState, Location, MarkedText, Place, Policy,
};

use outline::{LeftKind, Outline, SlotKind, outline};

use crate::text_encoding::decode;

use crate::{
    FileProblem, IDocumentReader, IDocumentWriter, Translations, WritingSettings, WrittenDocument,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct MarkdownReader;

impl IDocumentReader for MarkdownReader {
    fn version(&self) -> u32 {
        5
    }

    fn recognise(&self, content: &[u8]) -> Result<(), FileProblem> {
        decode(content).map(|_| ())
    }

    fn read(&self, content: &[u8]) -> Result<Vec<Element>, FileProblem> {
        let (source, _) = decode(content)?;
        let outline = outline(&source);
        if outline.too_many_pieces {
            return Err(FileProblem::TooManyPieces);
        }
        let elements: Vec<Element> = parts(&outline)
            .into_iter()
            .zip(1..)
            .map(|(part, number)| element(&outline, part, number))
            .collect();
        if elements.is_empty() {
            return Err(FileProblem::NothingToTranslate);
        }
        Ok(elements)
    }
}

/// What of a document is an element of it.
#[derive(Debug, Clone, Copy)]
enum Part {
    /// A slot, whose words are translated.
    Slot(usize),
    /// Words that are seen and stay as they are: [`Outline::left`].
    Left(usize),
}

/// The slots that have words in them and what is left, in the order in which they stand in the file. A
/// part's number is its place in this list, from 1.
fn parts(outline: &Outline<'_>) -> Vec<Part> {
    let slots = (0..outline.slots.len())
        .filter(|&slot| outline.slots[slot].text.has_letters())
        .map(|slot| (outline.slots[slot].range.start, Part::Slot(slot)));
    let left = (0..outline.left.len()).map(|at| (outline.left[at].position, Part::Left(at)));
    let mut parts: Vec<(usize, Part)> = slots.chain(left).collect();
    // What is left beside a text, at its end, comes after it.
    parts.sort_by_key(|&(position, part)| (position, matches!(part, Part::Left(_))));
    parts.into_iter().map(|(_, part)| part).collect()
}

fn id_of(number: u32) -> ElementId {
    ElementId(number.to_string())
}

fn place_of(outline: &Outline<'_>, part: Part) -> Place {
    let (paragraph, part, heading) = match part {
        Part::Slot(slot) => {
            let slot = &outline.slots[slot];
            (slot.paragraph, slot.part, &slot.heading)
        }
        Part::Left(at) => {
            let left = &outline.left[at];
            (left.paragraph, left.part, &left.heading)
        }
    };
    Place::new(Location::Body {
        paragraph,
        part,
        heading: heading.clone(),
    })
}

/// The words that an element of this part holds.
fn words_of(outline: &Outline<'_>, part: Part) -> MarkedText {
    match part {
        Part::Slot(slot) => outline.slots[slot].text.clone(),
        Part::Left(at) => outline.left[at].words.as_str().into(),
    }
}

fn kind_of(outline: &Outline<'_>, part: Part) -> ElementKind {
    match part {
        Part::Slot(slot) => match outline.slots[slot].kind {
            SlotKind::Text => ElementKind::TEXT,
            SlotKind::Heading => ElementKind::TITLE,
            SlotKind::ListItem => ElementKind::LIST_ITEM,
            SlotKind::TableCell => ElementKind::TABLE_CELL,
            SlotKind::Footnote => ElementKind::FOOTNOTE,
            SlotKind::PictureDescription => ElementKind::PICTURE_DESCRIPTION,
            SlotKind::LinkTitle => ElementKind::LINK_TITLE,
        },
        Part::Left(at) => match outline.left[at].kind {
            LeftKind::HtmlBlock => ElementKind::new("HTML block"),
            LeftKind::HtmlTags => ElementKind::new("HTML tag"),
            LeftKind::LinkTitle => ElementKind::LINK_TITLE,
        },
    }
}

fn element(outline: &Outline<'_>, part: Part, number: u32) -> Element {
    Element {
        id: id_of(number),
        kind: kind_of(outline, part),
        places: vec![place_of(outline, part)],
        source: Some(Content::Text(words_of(outline, part))),
        policy: match part {
            Part::Slot(_) => Policy::Translate,
            Part::Left(_) => Policy::KeepAsIs,
        },
        style: None,
        translation: None,
        state: ElementState::Pending,
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MarkdownWriter;

impl IDocumentWriter for MarkdownWriter {
    fn write(
        &self,
        original: &[u8],
        elements: Vec<Element>,
        translations: &Translations,
        _: &WritingSettings,
    ) -> Result<WrittenDocument, FileProblem> {
        writer::write(original, elements, translations)
    }
}
