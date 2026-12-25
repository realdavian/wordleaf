//! Every text of a Word file, wherever it stands: in the document itself, its notes, headers, text boxes,
//! comments, charts and diagrams.

use std::collections::HashSet;
use std::ops::Range;

use document_model::{ElementKind, Location, Mark, MarkKind, MarkedText, Piece};
use roxmltree::{Document, Node};

use super::styles::Styles;
use super::{items, word};
use crate::office::package::{Package, Part, main_part};
use crate::office::texts::{
    Found, Left, Outline, Spot, SpotPlace, is_picture_description, with_copies_joined,
};
use crate::office::xml::{Vocabulary, attribute, child, name, parse};
use crate::office::{chart, drawing_text};
use crate::{FileProblem, LARGEST_NUMBER_OF_PIECES};

/// The parts of a Word file that hold words, or say something about them.
pub(super) struct Parts {
    /// The document itself comes first.
    pub(super) parts: Vec<(PartKind, Part)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PartKind {
    Document,
    Footnotes,
    Endnotes,
    Header,
    Footer,
    Comments,
    Chart,
    Diagram,
    /// The picture that Word draws of a diagram, with all its words once more.
    DiagramPicture,
    /// How list items are numbered: "Chapter 1".
    Numbering,
    Styles,
    Settings,
}

impl PartKind {
    /// From the kind of the relation that names the part. `None` for a part without words.
    fn of(relation: &str) -> Option<Self> {
        Some(match relation {
            "footnotes" => Self::Footnotes,
            "endnotes" => Self::Endnotes,
            "header" => Self::Header,
            "footer" => Self::Footer,
            "comments" => Self::Comments,
            "chart" | "chartEx" | "chartUserShapes" => Self::Chart,
            "diagramData" => Self::Diagram,
            "diagramDrawing" => Self::DiagramPicture,
            "numbering" => Self::Numbering,
            "styles" => Self::Styles,
            "settings" => Self::Settings,
            _ => return None,
        })
    }

    /// In the order in which they are read out.
    fn rank(self) -> u8 {
        self as u8
    }
}

impl Parts {
    pub(super) fn read(package: &mut Package<'_>) -> Result<Self, FileProblem> {
        let main = main_part(package)?;
        let mut found = vec![(PartKind::Document, main)];
        let mut names: HashSet<String> = found.iter().map(|(_, name)| name.clone()).collect();
        let mut at = 0;
        while let Some((_, part)) = found.get(at) {
            for relation in package.relations(part)? {
                if let Some(kind) = PartKind::of(&relation.kind)
                    && names.insert(relation.part.clone())
                {
                    found.push((kind, relation.part));
                }
            }
            at += 1;
        }
        found.sort_by_key(|(kind, _)| kind.rank());
        let mut parts = Vec::with_capacity(found.len());
        for (kind, name) in found {
            match package.part(&name)? {
                Some(part) => parts.push((kind, part)),
                None if kind == PartKind::Document => return Err(FileProblem::DamagedWord),
                None => {}
            }
        }
        Ok(Self { parts })
    }

    /// The XML of each part. A part other than the document that cannot be read is left out: Word opens such a
    /// file, and its words are not seen there.
    pub(super) fn documents(&self) -> Result<Vec<Option<Document<'_>>>, FileProblem> {
        self.parts
            .iter()
            .map(
                |(kind, part)| match parse(&part.text, FileProblem::DamagedWord) {
                    Ok(document) => Ok(Some(document)),
                    Err(problem) if *kind == PartKind::Document => Err(problem),
                    Err(_) => Ok(None),
                },
            )
            .collect()
    }
}

pub(super) fn outline(
    parts: &Parts,
    documents: &[Option<Document<'_>>],
) -> Result<Outline, FileProblem> {
    let styles = parts
        .parts
        .iter()
        .zip(documents)
        .find(|((kind, _), _)| *kind == PartKind::Styles)
        .and_then(|(_, document)| document.as_ref())
        .map(Styles::read)
        .unwrap_or_default();
    let mut search = Search {
        styles,
        found: Vec::new(),
        left: Vec::new(),
        source: "",
        part: 0,
        part_kind: PartKind::Document,
        section: 1,
        heading: None,
        paragraph: 0,
    };
    for (number, ((kind, part), document)) in parts.parts.iter().zip(documents).enumerate() {
        let Some(document) = document else {
            continue;
        };
        search.source = &part.text;
        search.part = number;
        search.part_kind = *kind;
        if number == 1 {
            search.section += 1;
            search.heading = None;
        }
        search.search_part(document)?;
    }
    Ok(with_copies_joined(search.found, search.left))
}

struct Search<'s> {
    styles: Styles,
    found: Vec<Found>,
    left: Vec<Left>,
    source: &'s str,
    part: usize,
    part_kind: PartKind,
    /// A heading and what stands under it are one section. All other parts of the file are one, too.
    section: u32,
    heading: Option<String>,
    paragraph: u32,
}

/// Where in a part the search is.
#[derive(Debug, Clone, Copy, Default)]
struct Around {
    is_in_table: bool,
    is_in_box: bool,
    /// In what is only there for older programs, and says again what stands beside it.
    is_copy: bool,
}

impl Search<'_> {
    fn search_part(&mut self, document: &Document<'_>) -> Result<(), FileProblem> {
        let root = document.root_element();
        match self.part_kind {
            PartKind::Styles | PartKind::Settings => {}
            PartKind::Numbering => self.search_numbering(root),
            PartKind::Chart => {
                self.search(root, Around::default())?;
                for (place, words) in chart::names(self.source, root) {
                    self.find_plain(ElementKind::CHART, words.as_str().into(), place, true);
                }
            }
            _ => {
                let around = Around {
                    is_copy: self.part_kind == PartKind::DiagramPicture,
                    ..Around::default()
                };
                self.search(root, around)?;
            }
        }
        Ok(())
    }

    fn search(&mut self, node: Node<'_, '_>, around: Around) -> Result<(), FileProblem> {
        if self.found.len() > LARGEST_NUMBER_OF_PIECES {
            return Err(FileProblem::TooManyPieces);
        }
        let mut inside = around;
        match name(node) {
            (Vocabulary::Word, "p") => self.find_paragraph(node, around),
            (Vocabulary::Drawing, "p") => {
                let paragraph = drawing_text::paragraph(self.source, node);
                let kind = match self.part_kind {
                    PartKind::Chart => ElementKind::CHART,
                    _ => ElementKind::TEXT,
                };
                for (number, text) in paragraph.texts().into_iter().enumerate() {
                    self.find(Found {
                        kind: kind.clone(),
                        location: self.location(None),
                        text: text.text,
                        spot: self.spot(node, number),
                        is_copy: around.is_copy,
                    });
                }
                return Ok(());
            }
            (Vocabulary::Word, "tc") => inside.is_in_table = true,
            (Vocabulary::Word, "txbxContent") => {
                inside.is_in_box = true;
                inside.is_in_table = false;
            }
            (Vocabulary::Choices, "AlternateContent") => {
                for (number, way) in node.children().filter(Node::is_element).enumerate() {
                    let inside = Around {
                        is_copy: around.is_copy || number > 0,
                        ..around
                    };
                    self.search(way, inside)?;
                }
                return Ok(());
            }
            // Taken out while changes were tracked.
            (Vocabulary::Word, "del" | "moveFrom" | "sectPr") => return Ok(()),
            (Vocabulary::Word, "altChunk") => {
                let left = Left {
                    before: self.found.len(),
                    location: self.location(None),
                    reason: "Another file is put in here, and its words are not translated.",
                };
                self.left.push(left);
            }
            (Vocabulary::OldDrawing, "textpath") => {
                self.find_attribute(node, "string", ElementKind::TEXT, around);
            }
            (Vocabulary::WordDrawing, "docPr") => {
                self.find_attribute(node, "descr", ElementKind::PICTURE_DESCRIPTION, around);
            }
            (_, "cNvPr") => {
                // The same description once more, within the picture.
                let copy = Around {
                    is_copy: true,
                    ..around
                };
                self.find_attribute(node, "descr", ElementKind::PICTURE_DESCRIPTION, copy);
            }
            _ => {}
        }
        for part in node.children().filter(Node::is_element) {
            self.search(part, inside)?;
        }
        Ok(())
    }

    fn find_paragraph(&mut self, node: Node<'_, '_>, around: Around) {
        let texts = items::paragraph(self.source, node).paragraph.texts();
        if texts.is_empty() {
            return;
        }
        let by_style = self.styles.kind(node);
        let is_in_document = self.part_kind == PartKind::Document;
        let stands_in_text = is_in_document && !around.is_in_table && !around.is_in_box;
        let kind = match self.part_kind {
            PartKind::Footnotes | PartKind::Endnotes => ElementKind::FOOTNOTE,
            PartKind::Header => ElementKind::HEADER,
            PartKind::Footer => ElementKind::FOOTER,
            PartKind::Comments => ElementKind::new("comment"),
            _ if around.is_in_table && by_style != ElementKind::TITLE => ElementKind::TABLE_CELL,
            _ => by_style,
        };
        if stands_in_text {
            self.paragraph += 1;
            if kind == ElementKind::TITLE {
                self.section += 1;
                let words: Vec<String> = texts.iter().map(|text| text.text.plain_text()).collect();
                self.heading = Some(words.join(" "));
            }
        }
        // The words of a list of contents are those of the headings, and headers often are the same on all pages.
        let is_copy = around.is_copy
            || kind.name() == "contents entry"
            || matches!(self.part_kind, PartKind::Header | PartKind::Footer);
        let location = self.location(stands_in_text.then_some(self.paragraph));
        for (number, text) in texts.into_iter().enumerate() {
            self.find(Found {
                kind: kind.clone(),
                location: location.clone(),
                text: text.text,
                spot: self.spot(node, number),
                is_copy,
            });
        }
    }

    fn find_attribute(
        &mut self,
        node: Node<'_, '_>,
        wanted: &str,
        kind: ElementKind,
        around: Around,
    ) {
        let Some(attribute) = node
            .attributes()
            .find(|attribute| attribute.name() == wanted)
        else {
            return;
        };
        let words = attribute.value().trim();
        if kind == ElementKind::PICTURE_DESCRIPTION && !is_picture_description(words) {
            return;
        }
        self.find_plain(kind, words.into(), attribute.range_value(), around.is_copy);
    }

    /// The words around the number of a list item, which stands as "%1" in them.
    fn search_numbering(&mut self, root: Node<'_, '_>) {
        for level in root.descendants().filter(|node| name(*node) == word("lvl")) {
            let is_sign = child(level, word("numFmt"))
                .and_then(|format| attribute(format, "val"))
                .is_some_and(|format| format == "bullet");
            let label = child(level, word("lvlText")).and_then(|label| {
                label
                    .attributes()
                    .find(|attribute| attribute.name() == "val")
            });
            if let Some(label) = label.filter(|_| !is_sign) {
                let text = label_with_marks(label.value());
                let has_word = text
                    .plain_text()
                    .split(|c: char| !c.is_alphabetic())
                    .any(|word| word.chars().count() > 1);
                if has_word {
                    let kind = ElementKind::new("list label");
                    self.find_plain(kind, text, label.range_value(), true);
                }
            }
        }
    }

    fn find_plain(
        &mut self,
        kind: ElementKind,
        text: MarkedText,
        place: Range<usize>,
        is_copy: bool,
    ) {
        if !text.has_letters() {
            return;
        }
        self.find(Found {
            kind,
            location: self.location(None),
            text,
            spot: Spot {
                part: self.part,
                place: SpotPlace::Plain(place),
            },
            is_copy,
        });
    }

    fn find(&mut self, found: Found) {
        self.found.push(found);
    }

    fn spot(&self, node: Node<'_, '_>, text: usize) -> Spot {
        Spot {
            part: self.part,
            place: SpotPlace::Paragraph {
                node: node.id(),
                text,
            },
        }
    }

    fn location(&self, paragraph: Option<u32>) -> Location {
        Location::Body {
            paragraph,
            part: self.section,
            heading: self.heading.clone(),
        }
    }
}

/// The label of a list item, with a mark for each number in it. The mark has the number of the level.
fn label_with_marks(label: &str) -> MarkedText {
    let mut pieces = Vec::new();
    let mut parts = label.split('%');
    pieces.push(Piece::Text(parts.next().unwrap_or_default().into()));
    for part in parts {
        let digit = part.chars().next().and_then(|c| c.to_digit(10));
        match digit {
            Some(level) => {
                let mark = Mark::new(level, MarkKind::new("number")).showing("1");
                pieces.push(Piece::Single(mark));
                pieces.push(Piece::Text(part[1..].into()));
            }
            None => pieces.push(Piece::Text(format!("%{part}"))),
        }
    }
    pieces.into()
}
