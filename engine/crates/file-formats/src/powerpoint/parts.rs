//! The parts of a PowerPoint file that hold words, or say how these look.

use std::collections::HashMap;

use roxmltree::Document;

use super::slides;
use crate::FileProblem;
use crate::office::package::{Package, Part, Relation, main_part};
use crate::office::xml::{child, name, parse};

pub(super) struct Parts {
    /// The presentation comes first, then each slide with what belongs to it, then what the slides are based on.
    pub(super) parts: Vec<PartOfSlides>,
}

pub(super) struct PartOfSlides {
    pub(super) kind: PartKind,
    pub(super) part: Part,
    /// The slide it belongs to, from 1. For a layout, the first slide that has it.
    pub(super) slide: u32,
    /// What it takes its looks from, as a number in the list.
    pub(super) based_on: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PartKind {
    Presentation,
    Slide,
    Chart,
    Diagram,
    /// The picture that PowerPoint draws of a diagram, with all its words once more.
    DiagramPicture,
    Comments,
    /// What the speaker wants to say.
    Notes,
    Layout,
    /// What layouts are based on.
    Master,
    Theme,
}

impl PartKind {
    /// What belongs to a slide, in the order in which it is read out, from the kind of the relation that names it.
    fn beside_slide(relation: &str) -> Option<Self> {
        Some(match relation {
            "chart" | "chartEx" | "chartUserShapes" => Self::Chart,
            "diagramData" => Self::Diagram,
            "diagramDrawing" => Self::DiagramPicture,
            "comments" => Self::Comments,
            "notesSlide" => Self::Notes,
            _ => return None,
        })
    }
}

impl Parts {
    pub(super) fn read(package: &mut Package<'_>) -> Result<Self, FileProblem> {
        let main = main_part(package)?;
        let presentation = package.part(&main)?.ok_or(FileProblem::DamagedPowerPoint)?;
        let relations = package.relations(&main)?;
        let slides = slides_in_order(&presentation, relations)?;
        let mut reading = Reading {
            package,
            parts: Vec::new(),
            known: HashMap::new(),
        };
        reading.add(PartKind::Presentation, presentation, 0);
        let mut layouts = Vec::new();
        for (name, slide) in slides.iter().zip(1..) {
            layouts.push(reading.slide(name, slide)?);
        }
        for (slide, layout) in layouts.into_iter().flatten() {
            let layout = reading.base(PartKind::Layout, &layout, slide)?;
            reading.parts[slide].based_on = layout;
        }
        Ok(Self {
            parts: reading.parts,
        })
    }

    pub(super) fn slides(&self) -> u32 {
        let slides = self
            .parts
            .iter()
            .filter(|part| part.kind == PartKind::Slide);
        u32::try_from(slides.count()).unwrap_or(u32::MAX)
    }

    /// The XML of each part. A part other than the presentation that cannot be read is left out.
    pub(super) fn documents(&self) -> Result<Vec<Option<Document<'_>>>, FileProblem> {
        self.parts
            .iter()
            .map(
                |part| match parse(&part.part.text, FileProblem::DamagedPowerPoint) {
                    Ok(document) => Ok(Some(document)),
                    Err(problem) if part.kind == PartKind::Presentation => Err(problem),
                    Err(_) => Ok(None),
                },
            )
            .collect()
    }
}

/// The names of the slides as they are shown. The file may still have others that were taken out.
fn slides_in_order(
    presentation: &Part,
    relations: Vec<Relation>,
) -> Result<Vec<String>, FileProblem> {
    let document = parse(&presentation.text, FileProblem::DamagedPowerPoint)?;
    let by_id: HashMap<String, String> = relations
        .into_iter()
        .filter(|relation| relation.kind == "slide")
        .map(|relation| (relation.id, relation.part))
        .collect();
    let Some(list) = child(document.root_element(), slides("sldIdLst")) else {
        return Ok(Vec::new());
    };
    let slides = list
        .children()
        .filter(|node| name(*node) == slides("sldId"))
        .filter_map(|slide| {
            // It has two attributes of that name: its own number, and the relation, which is of another set.
            let relation = slide
                .attributes()
                .find(|attribute| attribute.name() == "id" && attribute.namespace().is_some())?;
            by_id.get(relation.value()).cloned()
        });
    Ok(slides.collect())
}

struct Reading<'p, 'c> {
    package: &'p mut Package<'c>,
    parts: Vec<PartOfSlides>,
    /// The number of each part that was read, by its name.
    known: HashMap<String, usize>,
}

impl Reading<'_, '_> {
    fn add(&mut self, kind: PartKind, part: Part, slide: u32) -> usize {
        self.known.insert(part.name.clone(), self.parts.len());
        self.parts.push(PartOfSlides {
            kind,
            part,
            slide,
            based_on: None,
        });
        self.parts.len() - 1
    }

    /// Reads a slide and what belongs to it. Gives its number in the list and the name of its layout.
    fn slide(&mut self, name: &str, slide: u32) -> Result<Option<(usize, String)>, FileProblem> {
        let Some(part) = self.new_part(name)? else {
            return Ok(None);
        };
        let number = self.add(PartKind::Slide, part, slide);
        let mut layout = None;
        let mut beside: Vec<(PartKind, String)> = Vec::new();
        let mut at = 0;
        let mut relations = self.package.relations(name)?;
        loop {
            for relation in relations {
                if relation.kind == "slideLayout" {
                    layout = Some(relation.part);
                } else if let Some(kind) = PartKind::beside_slide(&relation.kind)
                    && !beside.iter().any(|(_, known)| *known == relation.part)
                {
                    beside.push((kind, relation.part));
                }
            }
            // A chart may have words in a part of its own.
            let Some((_, next)) = beside.get(at) else {
                break;
            };
            relations = self.package.relations(next)?;
            relations.retain(|relation| relation.kind != "slideLayout");
            at += 1;
        }
        beside.sort_by_key(|(kind, _)| *kind as u8);
        for (kind, name) in beside {
            if let Some(part) = self.new_part(&name)? {
                let own = self.add(kind, part, slide);
                // It has the fonts of the slide. Notes have their own.
                if kind == PartKind::DiagramPicture {
                    self.parts[own].based_on = Some(number);
                }
            }
        }
        Ok(layout.map(|layout| (number, layout)))
    }

    /// Reads a layout or what it is based on, unless it was read already. Gives its number in the list.
    fn base(
        &mut self,
        kind: PartKind,
        name: &str,
        user: usize,
    ) -> Result<Option<usize>, FileProblem> {
        if let Some(number) = self.known.get(name) {
            return Ok(Some(*number));
        }
        let Some(part) = self.new_part(name)? else {
            return Ok(None);
        };
        let slide = self.parts[user].slide;
        let number = self.add(kind, part, slide);
        let (relation, next) = match kind {
            PartKind::Layout => ("slideMaster", PartKind::Master),
            PartKind::Master => ("theme", PartKind::Theme),
            _ => return Ok(Some(number)),
        };
        let relations = self.package.relations(name)?;
        if let Some(found) = relations.into_iter().find(|found| found.kind == relation) {
            let based_on = self.base(next, &found.part, number)?;
            self.parts[number].based_on = based_on;
        }
        Ok(Some(number))
    }

    /// A part that was not read yet.
    fn new_part(&mut self, name: &str) -> Result<Option<Part>, FileProblem> {
        if self.known.contains_key(name) {
            return Ok(None);
        }
        self.package.part(name)
    }
}
