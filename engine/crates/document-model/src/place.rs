use std::fmt;

use serde::{Deserialize, Serialize};

/// A rectangle on a page, in PDF points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// What can be said about a place in each sort of file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Location {
    /// PDF: the page, which block of text on it this is (from 1, or 0 for what is no text), and where it
    /// lies.
    Page {
        page: u32,
        paragraph: u32,
        area: PageBox,
    },
    /// PowerPoint.
    Slide { slide: u32, text_box: u32 },
    /// Word and Markdown, which have no fixed pages: which paragraph of the document this is in, as a
    /// reader counts them, the part of the document it belongs to (a heading and what stands under it) and
    /// that heading. A table cell is no paragraph.
    Body {
        paragraph: Option<u32>,
        part: u32,
        heading: Option<String>,
    },
}

/// Where a piece of text came from, so that its translation goes back there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub location: Location,
    /// Whatever the writer of this file type needs to find the exact spot again. The reader of the same file
    /// type makes it, and nothing else reads it.
    pub anchor: Option<String>,
}

impl Place {
    pub fn new(location: Location) -> Self {
        Self {
            location,
            anchor: None,
        }
    }
}

/// In words, for a report to the user.
impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.location {
            Location::Page {
                page, paragraph: 0, ..
            } => write!(f, "page {page}"),
            Location::Page {
                page, paragraph, ..
            } => write!(f, "page {page}, paragraph {paragraph}"),
            Location::Slide { slide, text_box } => write!(f, "slide {slide}, text box {text_box}"),
            Location::Body {
                paragraph, heading, ..
            } => match (paragraph, heading) {
                (Some(paragraph), Some(heading)) => {
                    write!(f, "paragraph {paragraph}, under “{heading}”")
                }
                (Some(paragraph), None) => write!(f, "paragraph {paragraph}"),
                (None, Some(heading)) => write!(f, "under “{heading}”"),
                (None, None) => write!(f, "outside the paragraphs"),
            },
        }
    }
}

/// The places of one text, in words.
pub fn places_in_words(places: &[Place]) -> String {
    places
        .iter()
        .map(Place::to_string)
        .collect::<Vec<_>>()
        .join(" and ")
}
