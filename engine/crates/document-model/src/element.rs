use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::{MarkedText, Place, places_in_words};

/// The same for the life of the document. The reader of the file type chooses it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ElementId(pub String);

/// Open-ended: an extractor may come to know a kind that is not named here.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ElementKind(Cow<'static, str>);

impl ElementKind {
    pub const TITLE: Self = Self(Cow::Borrowed("title"));
    pub const TEXT: Self = Self(Cow::Borrowed("text"));
    pub const LIST_ITEM: Self = Self(Cow::Borrowed("list item"));
    pub const TABLE: Self = Self(Cow::Borrowed("table"));
    pub const EQUATION: Self = Self(Cow::Borrowed("equation"));
    pub const IMAGE: Self = Self(Cow::Borrowed("image"));
    pub const CHART: Self = Self(Cow::Borrowed("chart"));
    pub const CAPTION: Self = Self(Cow::Borrowed("caption"));
    pub const HEADER: Self = Self(Cow::Borrowed("header"));
    pub const FOOTER: Self = Self(Cow::Borrowed("footer"));
    pub const PAGE_NUMBER: Self = Self(Cow::Borrowed("page number"));
    pub const TABLE_CELL: Self = Self(Cow::Borrowed("table cell"));
    pub const FOOTNOTE: Self = Self(Cow::Borrowed("footnote"));
    pub const PICTURE_DESCRIPTION: Self = Self(Cow::Borrowed("picture description"));
    pub const LINK_TITLE: Self = Self(Cow::Borrowed("link title"));

    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self(name.into())
    }

    pub fn name(&self) -> &str {
        &self.0
    }
}

/// What the element holds in the original.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Content {
    Text(MarkedText),
    TableHtml(String),
    Latex(String),
}

/// What is done with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Policy {
    Translate,
    TranslateTableCells,
    KeepAsIs,
    Image,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ElementState {
    Pending,
    Done,
    KeptSource { reason: String },
    Edited,
}

/// Red, green and blue, each from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Colour {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Alignment {
    Left,
    Centre,
    Right,
    Justified,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextStyle {
    /// In PDF points.
    pub size: f64,
    pub colour: Colour,
    /// From 100 (thin) to 900 (black); 400 is regular.
    pub weight: u16,
    pub is_italic: bool,
    pub is_serif: bool,
    /// Where the first line stands, in PDF points.
    pub first_baseline: f64,
    pub alignment: Alignment,
    pub line_count: u32,
}

/// One block of a document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub id: ElementId,
    pub kind: ElementKind,
    /// At least one. A paragraph that runs over a page break has more than one.
    pub places: Vec<Place>,
    /// `None` for an element with nothing to read, such as a picture.
    pub source: Option<Content>,
    pub policy: Policy,
    /// `None` until the style has been read.
    pub style: Option<TextStyle>,
    pub translation: Option<Content>,
    pub state: ElementState,
}

impl Element {
    /// Where it came from, in words.
    pub fn place_in_words(&self) -> String {
        places_in_words(&self.places)
    }
}
