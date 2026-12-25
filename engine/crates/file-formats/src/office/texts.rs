//! The texts of an Office file, each with every spot it stands in.

use std::collections::HashMap;
use std::ops::Range;

use document_model::{
    Content, Element, ElementId, ElementKind, ElementState, Location, MarkedText, Piece, Place,
    Policy,
};
use roxmltree::NodeId;

/// One text, with every spot it stands in.
pub(crate) struct Text {
    pub(crate) kind: ElementKind,
    pub(crate) location: Location,
    pub(crate) text: MarkedText,
    pub(crate) spots: Vec<Spot>,
}

/// Where a text stands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Spot {
    /// Which of the parts.
    pub(crate) part: usize,
    pub(crate) place: SpotPlace,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpotPlace {
    /// One of the texts of a paragraph.
    Paragraph { node: NodeId, text: usize },
    /// Text and nothing else, such as the value of an attribute.
    Plain(Range<usize>),
}

/// Something with words that are not translated.
pub(crate) struct Left {
    /// Before which of the texts it stands.
    pub(crate) before: usize,
    pub(crate) location: Location,
    pub(crate) reason: &'static str,
}

#[derive(Default)]
pub(crate) struct Outline {
    pub(crate) texts: Vec<Text>,
    pub(crate) left: Vec<Left>,
}

/// A text as it is found.
pub(crate) struct Found {
    pub(crate) kind: ElementKind,
    pub(crate) location: Location,
    pub(crate) text: MarkedText,
    pub(crate) spot: Spot,
    /// Whether it says again what stands elsewhere, so that it takes the translation of that.
    pub(crate) is_copy: bool,
}

/// Gives each copy to the text it repeats. One that repeats nothing is a text of its own.
pub(crate) fn with_copies_joined(found: Vec<Found>, left: Vec<Left>) -> Outline {
    let mut first: HashMap<MarkedText, usize> = HashMap::new();
    for (at, found) in found.iter().enumerate().filter(|(_, found)| !found.is_copy) {
        first.entry(found.text.clone()).or_insert(at);
    }
    for (at, found) in found.iter().enumerate() {
        first.entry(found.text.clone()).or_insert(at);
    }
    let mut copies: HashMap<usize, Vec<Spot>> = HashMap::new();
    for (at, found) in found.iter().enumerate().filter(|(_, found)| found.is_copy) {
        if let Some(&original) = first.get(&found.text)
            && original != at
        {
            copies.entry(original).or_default().push(found.spot.clone());
        }
    }
    let mut outline = Outline::default();
    let mut left = left.into_iter().peekable();
    for (at, found) in found.into_iter().enumerate() {
        while let Some(mut thing) = left.next_if(|thing| thing.before <= at) {
            thing.before = outline.texts.len();
            outline.left.push(thing);
        }
        if found.is_copy && first.get(&found.text) != Some(&at) {
            continue;
        }
        let mut spots = vec![found.spot];
        spots.extend(copies.remove(&at).unwrap_or_default());
        outline.texts.push(Text {
            kind: found.kind,
            location: found.location,
            text: found.text,
            spots,
        });
    }
    for mut thing in left {
        thing.before = outline.texts.len();
        outline.left.push(thing);
    }
    outline
}

/// The number that a text goes by.
pub(crate) fn id_of(text: usize) -> ElementId {
    ElementId((text + 1).to_string())
}

pub(crate) fn left_id(left: usize) -> ElementId {
    ElementId(format!("left {}", left + 1))
}

/// The texts, and among them what is left as it is.
pub(crate) fn elements(outline: &Outline) -> Vec<Element> {
    let mut elements = Vec::with_capacity(outline.texts.len() + outline.left.len());
    let mut left = outline.left.iter().enumerate().peekable();
    for number in 0..=outline.texts.len() {
        while let Some((at, thing)) = left.next_if(|(_, thing)| thing.before <= number) {
            elements.push(element(
                left_id(at),
                ElementKind::new("another file"),
                &thing.location,
                None,
            ));
        }
        if let Some(text) = outline.texts.get(number) {
            elements.push(element(
                id_of(number),
                text.kind.clone(),
                &text.location,
                Some(&text.text),
            ));
        }
    }
    elements
}

fn element(
    id: ElementId,
    kind: ElementKind,
    location: &Location,
    text: Option<&MarkedText>,
) -> Element {
    Element {
        id,
        kind,
        places: vec![Place::new(location.clone())],
        source: text.map(|text| Content::Text(text.clone())),
        policy: match text {
            Some(_) => Policy::Translate,
            None => Policy::KeepAsIs,
        },
        style: None,
        translation: None,
        state: ElementState::Pending,
    }
}

/// Text for a place that holds text and nothing else.
pub(crate) fn plain(text: &MarkedText) -> String {
    text.pieces()
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.clone(),
            Piece::Single(mark) => format!("%{}", mark.number),
            Piece::Start(_) | Piece::End(_) => String::new(),
        })
        .collect()
}

/// Whether what a picture says about itself is a description for people who cannot see it. Old versions of Office
/// put the name of the picture file there.
pub(crate) fn is_picture_description(words: &str) -> bool {
    let words = words.trim();
    let is_file_name = !words.contains(' ') || words.contains([':', '\\', '/']);
    !is_file_name || words.contains(". ")
}
