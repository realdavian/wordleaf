//! What the user is told about a written document.

use document_model::{ElementId, ElementKind};
use serde::{Deserialize, Serialize};

/// Saved with the written document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// How many texts there were to translate.
    pub texts: usize,
    /// The texts of which there is something to tell, in the order of the document.
    pub reported: Vec<ReportedText>,
}

impl Report {
    /// Whether everything in the document is translated. A document in which nothing was found to
    /// translate is not.
    pub fn is_complete(&self) -> bool {
        self.texts > 0 && self.kept_original() == 0
    }

    pub fn kept_original(&self) -> usize {
        self.count(Outcome::KeptOriginal)
    }

    pub fn count(&self, outcome: Outcome) -> usize {
        self.reported
            .iter()
            .filter(|text| text.outcome == outcome)
            .count()
    }
}

/// What became of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// It is in the original language.
    KeptOriginal,
    /// It is translated, without some of its bold, italic and the like.
    LostFormatting,
    /// It is translated, and something may be wrong with it.
    WorthChecking,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportedText {
    /// The text that is meant: its number among those of the document, and what sort of text it is.
    pub element: ElementId,
    pub kind: ElementKind,
    /// Where it stands, in words. It may name the heading it stands under.
    pub place: String,
    pub outcome: Outcome,
    /// Why, in a sentence or a few. It names numbers and terms of the glossary, and no other text of the document.
    pub reason: String,
}
