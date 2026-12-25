//! The common form of a document of any file type, as plain values that can be saved.
//! Nothing here reads or writes anything.

mod element;
mod mark_check;
mod marked_text;
mod place;

use serde::{Deserialize, Serialize};

pub use element::{
    Alignment, Colour, Content, Element, ElementId, ElementKind, ElementState, Policy, TextStyle,
};
pub use mark_check::{MarkProblem, broken_pairs, check_marks};
pub use marked_text::{Mark, MarkKind, MarkedText, Piece, first_characters};
pub use place::{Location, PageBox, Place, places_in_words};

/// One document being translated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub id: String,
    /// The name of the job's private copy of the source file.
    pub source_file: String,
    pub source_language: String,
    pub target_language: String,
    /// Everything on it, in reading order. Each element says where it came from.
    pub elements: Vec<Element>,
    /// Only for file types that have fixed pages; empty for Word and Markdown.
    pub pages: Vec<Page>,
}

/// In PDF points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageSize {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PageKind {
    BornDigital,
    Scanned,
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PageState {
    Pending,
    Extracted,
    Translated,
    LaidOut,
    KeptOriginal { reason: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub number: u32,
    pub size: PageSize,
    /// In degrees, clockwise.
    pub rotation: u16,
    pub kind: PageKind,
    pub state: PageState,
}
