use std::collections::HashMap;
use std::path::PathBuf;

use document_model::{Element, ElementId, MarkedText, Place};

use crate::{FileProblem, PageLayouts, PagePicture, RecognisedPages};

/// What steps before the reading have found on the pages of a file, by their numbers from 1.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageFindings {
    /// The words of the pages that are pictures.
    pub recognised: RecognisedPages,
    /// The parts of each page that a layout model has looked at. Without them the rules alone say what belongs together.
    pub layouts: PageLayouts,
}

/// Takes the text out of a file of one type.
pub trait IDocumentReader: Send + Sync {
    /// Whether the content can be a file of this type at all. It looks no further than it has to.
    fn recognise(&self, content: &[u8]) -> Result<(), FileProblem>;

    /// Every element to be translated, in reading order, each with its places. One that only a picture of a
    /// page shows comes without its text, which a later step finds. Never an empty list: a file without any
    /// is a [`FileProblem::NothingToTranslate`].
    fn read(&self, content: &[u8]) -> Result<Vec<Element>, FileProblem>;

    /// The same with what earlier steps have found on its pages. A file whose pages are pictures needs it.
    fn read_with(
        &self,
        content: &[u8],
        findings: &PageFindings,
    ) -> Result<Vec<Element>, FileProblem> {
        let _ = findings;
        self.read(content)
    }

    /// How many pages or slides the file has. `None` for a type whose text is laid out anew by every program that
    /// opens it.
    fn pages(&self, content: &[u8]) -> Result<Option<u32>, FileProblem> {
        let _ = content;
        Ok(None)
    }

    /// A number that is raised whenever the same file would give other texts or other ids than before, so
    /// that work saved by id is not put in the wrong places.
    fn version(&self) -> u32;
}

/// Gives the pages of a file as pictures: those that are pictures themselves, such as those from a scanner, for a program
/// that reads the words in them, and all for one that finds the parts of a page.
pub trait IPagePictures: Send + Sync {
    fn number_of_pages(&self, content: &[u8]) -> Result<u32, FileProblem>;

    /// The numbers of the pages that are pictures themselves, from 1. Empty for a file with real text on every page.
    fn pages_to_recognise(&self, content: &[u8]) -> Result<Vec<u32>, FileProblem>;

    /// One of them, turned so that its lines are level.
    fn picture(&self, content: &[u8], page: u32) -> Result<PagePicture, FileProblem>;

    /// Any page, smaller, for a program that finds its parts. One that is itself a picture is turned as by [`Self::picture`]
    /// when `is_a_picture` says so.
    fn small_picture(
        &self,
        content: &[u8],
        page: u32,
        is_a_picture: bool,
    ) -> Result<PagePicture, FileProblem>;
}

/// The translation of each text that has one. A text without one stays as it is.
pub type Translations = HashMap<ElementId, MarkedText>;

/// Writes a file of one type from the original and the translations.
pub trait IDocumentWriter: Send + Sync {
    /// Whether it can write with these settings at all. Asked before anything is translated, so that no work
    /// is done for a file that cannot be written.
    fn check(&self, settings: &WritingSettings) -> Result<(), FileProblem> {
        let _ = settings;
        Ok(())
    }

    /// A copy of `original` with the translations in their places. It has been read back and found to be
    /// laid out as the original is; when that cannot be had, there is no file.
    ///
    /// `elements` are the ones the reader gave for this original, with what later steps have found out
    /// about them, such as the text of a scanned page: what the original does not say itself, a writer
    /// finds there. They are handed over, so that it can let go of them once it has what it needs. Elements
    /// that are not of this original are a [`FileProblem::TranslationsDoNotFit`].
    fn write(
        &self,
        original: &[u8],
        elements: Vec<Element>,
        translations: &Translations,
        settings: &WritingSettings,
    ) -> Result<WrittenDocument, FileProblem>;
}

/// What a writer has to know beside the texts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WritingSettings {
    /// As a code, such as "zh" or "pt-BR".
    pub target_language: String,
    /// The folder of the fonts for files that hold their own, such as PDF.
    pub fonts: Option<PathBuf>,
    /// What the elements were read with.
    pub findings: PageFindings,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WrittenDocument {
    pub content: Vec<u8>,
    /// The texts that could not be written as translated, in reading order.
    pub notes: Vec<TextNote>,
}

/// Something about one text that the user should be told.
#[derive(Debug, Clone, PartialEq)]
pub struct TextNote {
    pub element: ElementId,
    /// Every place the text stands in.
    pub places: Vec<Place>,
    /// Whether the text is in the original language. If not, it was translated, but not in full.
    pub kept_original: bool,
    /// One sentence, with no text of the document in it.
    pub reason: String,
}
