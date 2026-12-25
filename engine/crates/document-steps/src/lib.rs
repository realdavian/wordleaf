//! The two steps that every type of file shares: reading a document, and writing it with its translations.
//! Neither knows a file type by itself; both ask `file-formats`.
//!
//! What stands between them in a flow translates. It takes [`DOCUMENT_TEXT`], a [`DocumentText`] that
//! [`document_text`] puts together. It gives [`flows::DataKind::TRANSLATED_TEXT`]: one unit
//! for each text of [`texts_to_translate`], named by the element's id and holding a [`Translated`] in JSON, or
//! skipped with a reason. A later step may give that kind again, and the writing
//! step takes what the latest one gave.

mod read;
mod report;
mod translated;
mod write;

use std::collections::{BTreeMap, HashSet};
use std::fmt::Display;

use document_model::{Content, Element, Location, MarkedText, Policy};
use file_formats::{FileType, PageFindings, file_types};
use flows::{
    DataKind, StepError, StepFailure, StepInput, StepSettings, StepSettingsError, StopCause, Unit,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub use read::{FILE_TYPE, READ_DOCUMENT, SOURCE_PATH, read_document};
pub use report::{Outcome, Report, ReportedText};
pub use translated::Translated;
pub use write::{WRITE_DOCUMENT, write_document};

/// What the reading step gives.
pub const DOCUMENT_TEXT: DataKind = DataKind::from_static("document text");

/// What was read on each page that is a picture: a [`file_formats::RecognisedPage`] in JSON for each unit, which
/// [`unit_of_page`] names. A flow for files without such pages has no step that gives it.
pub const RECOGNISED_PAGES: DataKind = DataKind::from_static("recognised pages");

/// The parts that a layout model has found on each page: a [`file_formats::PageLayout`] in JSON for each unit, which
/// [`unit_of_page`] names. Only a flow that reads pages with such a model has a step that gives it.
pub const PAGE_LAYOUTS: DataKind = DataKind::from_static("page layouts");

const PAGE: &str = "page ";

pub fn unit_of_page(page: u32) -> String {
    format!("{PAGE}{page}")
}

pub fn page_of_unit(unit: &str) -> Option<u32> {
    unit.strip_prefix(PAGE)?.parse().ok()
}

/// The one unit of the reading step and of the writing step.
pub const DOCUMENT: &str = "document";

/// A document as it was read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentText {
    /// The name of its [`FileType`], which the writing step asks for a writer.
    pub file_type: String,
    /// In reading order.
    pub elements: Vec<Element>,
}

/// The texts that a translating step has to translate, in reading order.
pub fn texts_to_translate(
    document: &DocumentText,
) -> impl Iterator<Item = (&Element, &MarkedText)> {
    document
        .elements
        .iter()
        .filter_map(|element| match &element.source {
            Some(Content::Text(text)) if is_asked_for(element) => Some((element, text)),
            _ => None,
        })
}

/// The units of a translating step: one for each text, named by its element's id. Texts of different parts of a
/// document never share a request.
pub fn units_to_translate(document: &DocumentText) -> Vec<Unit> {
    texts_to_translate(document)
        .map(|(element, text)| {
            let size = u32::try_from(text.plain_text().chars().count()).unwrap_or(u32::MAX);
            Unit::new(element.id.0.clone())
                .size(size)
                .section(section_of(element))
        })
        .collect()
}

fn section_of(element: &Element) -> u32 {
    match element.places.first().map(|place| &place.location) {
        Some(Location::Body { part, .. }) => *part,
        Some(Location::Page { page, .. }) => *page,
        Some(Location::Slide { slide, .. }) => *slide,
        None => 0,
    }
}

/// Whether the element is one that is to be translated, whether or not its words could be had.
fn is_asked_for(element: &Element) -> bool {
    matches!(
        element.policy,
        Policy::Translate | Policy::TranslateTableCells
    )
}

/// The document as the latest step that gives [`DOCUMENT_TEXT`] has it: its units put together, in order.
/// The reading step gives one; a step that reads page by page would give one for each page.
pub fn document_text(input: &StepInput) -> Result<DocumentText, StepError> {
    let not_read = || stop_with("The document was not read, so there is nothing to go on with.");
    let mut document: Option<DocumentText> = None;
    for unit in input.unit_keys(&DOCUMENT_TEXT)? {
        let part: DocumentText = input.value(&DOCUMENT_TEXT, &unit)?.ok_or_else(not_read)?;
        match &mut document {
            Some(document) => document.elements.extend(part.elements),
            None => document = Some(part),
        }
    }
    let document = document.ok_or_else(not_read)?;
    // A translation finds its place by the number, whatever unit of the reading step gave the text.
    let mut numbers = HashSet::new();
    if !document
        .elements
        .iter()
        .all(|element| numbers.insert(&element.id))
    {
        return Err(stop_with(
            "Two texts of the document have the same number, so it cannot be told which translation \
             belongs where.",
        ));
    }
    Ok(document)
}

/// What earlier steps have found on the pages.
fn page_findings(input: &StepInput) -> Result<PageFindings, StepError> {
    Ok(PageFindings {
        recognised: found_on_pages(input, &RECOGNISED_PAGES)?,
        layouts: found_on_pages(input, &PAGE_LAYOUTS)?,
    })
}

/// A page for which the step had no success is not among them.
fn found_on_pages<Found: DeserializeOwned>(
    input: &StepInput,
    kind: &DataKind,
) -> Result<BTreeMap<u32, Found>, StepError> {
    let mut pages = BTreeMap::new();
    if !input.is_given(kind) {
        return Ok(pages);
    }
    for unit in input.unit_keys(kind)? {
        if let (Some(page), Some(found)) = (page_of_unit(&unit), input.value(kind, &unit)?) {
            pages.insert(page, found);
        }
    }
    Ok(pages)
}

/// The type of file that the setting [`FILE_TYPE`] names, or `None` when it is empty.
pub fn file_type_in(
    settings: &StepSettings,
) -> Result<Option<&'static FileType>, StepSettingsError> {
    match settings.text(FILE_TYPE).unwrap_or_default() {
        "" => Ok(None),
        name => file_type_named(name).map(Some).ok_or_else(|| {
            StepSettingsError::new(format!("there is no file type called \"{name}\""))
        }),
    }
}

fn file_type_named(name: &str) -> Option<&'static FileType> {
    file_types().iter().find(|file_type| file_type.name == name)
}

/// Stops the job with a sentence that says what is wrong.
pub fn stop_with(why: impl Display) -> StepError {
    StepFailure::StopJob {
        cause: StopCause::NeedsAttention,
        why: why.to_string(),
    }
    .into()
}

/// Does work that blocks a thread beside the thread that the steps share.
async fn in_the_background(
    work: impl FnOnce() -> Result<(), StepError> + Send + 'static,
) -> Result<(), StepError> {
    tokio::task::spawn_blocking(work).await?
}
