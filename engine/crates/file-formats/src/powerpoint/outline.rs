//! Every text of a PowerPoint file: on the slides, in their charts, diagrams and comments, in the speaker's notes, and
//! what a layout shows on each slide.

use std::ops::Range;

use document_model::{ElementKind, Location, MarkedText};
use roxmltree::{Document, Node};

use super::inheritance::placeholder;
use super::parts::{PartKind, Parts};
use crate::office::texts::{
    Found, Outline, Spot, SpotPlace, is_picture_description, with_copies_joined,
};
use crate::office::xml::{Vocabulary, inside, name, text_in};
use crate::office::{chart, drawing_text};
use crate::{FileProblem, LARGEST_NUMBER_OF_PIECES};

pub(super) fn outline(
    parts: &Parts,
    documents: &[Option<Document<'_>>],
) -> Result<Outline, FileProblem> {
    let mut found = Vec::new();
    let mut last_slide = 0;
    let mut text_box = 0;
    for (number, (part, document)) in parts.parts.iter().zip(documents).enumerate() {
        let Some(document) = document else {
            continue;
        };
        if part.slide != last_slide {
            last_slide = part.slide;
            text_box = 0;
        }
        let mut search = Search {
            found: &mut found,
            source: &part.part.text,
            part: number,
            part_kind: part.kind,
            slide: part.slide,
            text_box,
        };
        search.search_part(document.root_element())?;
        text_box = search.text_box;
    }
    Ok(with_copies_joined(found, Vec::new()))
}

struct Search<'s> {
    found: &'s mut Vec<Found>,
    source: &'s str,
    part: usize,
    part_kind: PartKind,
    slide: u32,
    /// How many shapes and tables of the slide were met so far.
    text_box: u32,
}

#[derive(Clone)]
struct Around {
    kind: ElementKind,
    /// In what says again what stands elsewhere, such as the way of drawing for older programs.
    is_copy: bool,
}

impl Search<'_> {
    fn search_part(&mut self, root: Node<'_, '_>) -> Result<(), FileProblem> {
        let (kind, is_copy) = match self.part_kind {
            PartKind::Presentation | PartKind::Theme => return Ok(()),
            PartKind::Chart => (ElementKind::CHART, false),
            PartKind::Comments => (ElementKind::new("comment"), false),
            PartKind::Notes => (ElementKind::new("speaker note"), false),
            PartKind::DiagramPicture | PartKind::Layout | PartKind::Master => {
                (ElementKind::TEXT, true)
            }
            PartKind::Slide | PartKind::Diagram => (ElementKind::TEXT, false),
        };
        self.search(root, &Around { kind, is_copy })?;
        if self.part_kind == PartKind::Chart {
            for (place, words) in chart::names(self.source, root) {
                self.find_plain(ElementKind::CHART, &words, place, true);
            }
        }
        Ok(())
    }

    fn search(&mut self, node: Node<'_, '_>, around: &Around) -> Result<(), FileProblem> {
        if self.found.len() > LARGEST_NUMBER_OF_PIECES {
            return Err(FileProblem::TooManyPieces);
        }
        let mut inside_it = around.clone();
        match name(node) {
            (Vocabulary::Drawing, "p") => {
                self.find_paragraph(node, around);
                return Ok(());
            }
            (Vocabulary::Slides, "sp" | "graphicFrame") => {
                self.text_box += 1;
                match placeholder(node).map(|placeholder| placeholder.kind) {
                    // What a layout has there is a hint for whoever writes the slides, such as "Click to add
                    // title", and no slide shows it.
                    Some(_) if self.is_base() => return Ok(()),
                    Some("title" | "ctrTitle") => inside_it.kind = ElementKind::TITLE,
                    // The same on all slides.
                    Some("ftr") => {
                        inside_it.kind = ElementKind::FOOTER;
                        inside_it.is_copy = true;
                    }
                    _ => {}
                }
            }
            (Vocabulary::Drawing, "tc") => inside_it.kind = ElementKind::TABLE_CELL,
            (Vocabulary::Choices, "AlternateContent") => {
                for (number, way) in node.children().filter(Node::is_element).enumerate() {
                    inside_it.is_copy = around.is_copy || number > 0;
                    self.search(way, &inside_it)?;
                }
                return Ok(());
            }
            (Vocabulary::Slides, "cNvPr") if !self.is_base() => self.find_description(node, around),
            // A comment as PowerPoint wrote it until 2021.
            (Vocabulary::Slides, "text") if self.part_kind == PartKind::Comments => {
                let place = inside(self.source, node);
                self.find_plain(around.kind.clone(), &text_in(node), place, false);
            }
            (Vocabulary::Slides, "txStyles" | "timing" | "transition") => return Ok(()),
            _ => {}
        }
        for part in node.children().filter(Node::is_element) {
            self.search(part, &inside_it)?;
        }
        Ok(())
    }

    fn is_base(&self) -> bool {
        matches!(self.part_kind, PartKind::Layout | PartKind::Master)
    }

    fn find_paragraph(&mut self, node: Node<'_, '_>, around: &Around) {
        let texts = drawing_text::paragraph(self.source, node).texts();
        for (number, text) in texts.into_iter().enumerate() {
            let place = SpotPlace::Paragraph {
                node: node.id(),
                text: number,
            };
            self.find(around.kind.clone(), text.text, place, around.is_copy);
        }
    }

    fn find_description(&mut self, node: Node<'_, '_>, around: &Around) {
        let description = node
            .attributes()
            .find(|attribute| attribute.name() == "descr")
            .filter(|description| is_picture_description(description.value()));
        if let Some(description) = description {
            self.find_plain(
                ElementKind::PICTURE_DESCRIPTION,
                description.value().trim(),
                description.range_value(),
                around.is_copy,
            );
        }
    }

    fn find_plain(&mut self, kind: ElementKind, words: &str, place: Range<usize>, is_copy: bool) {
        let text: MarkedText = words.into();
        if text.has_letters() {
            self.find(kind, text, SpotPlace::Plain(place), is_copy);
        }
    }

    fn find(&mut self, kind: ElementKind, text: MarkedText, place: SpotPlace, is_copy: bool) {
        self.found.push(Found {
            kind,
            location: Location::Slide {
                slide: self.slide,
                text_box: self.text_box.max(1),
            },
            text,
            spot: Spot {
                part: self.part,
                place,
            },
            is_copy,
        });
    }
}
