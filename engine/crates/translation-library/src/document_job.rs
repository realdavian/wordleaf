//! What a job that translates a document looks like: its steps, and what is found in a saved one.

use std::path::{Path, PathBuf};

use document_steps::{DOCUMENT, FILE_TYPE, READ_DOCUMENT, Report, SOURCE_PATH, WRITE_DOCUMENT};
use file_formats::{FileProblem, FileType};
use flows::{Flow, FlowStep, SettingValue};
use page_pictures::{
    FIND_LAYOUT, ILayoutFinder, ITextRecogniser, LAYOUT_FINDER, RECOGNISE_PAGES, RECOGNISER,
};
use storage::{JobRecord, JobStorage, StorageError, StoredResult};

/// The names of the steps in the flow.
pub const RECOGNISE: &str = "recognise";
pub const LAYOUT: &str = "layout";
pub const READ: &str = "read";
pub const TRANSLATE_TEXTS: &str = "translate";
pub const WRITE: &str = "write";

/// The flow for a document. `translating` is the step that translates, named [`TRANSLATE_TEXTS`]. `recogniser` is
/// given only for a file with pages that are pictures, and `layout_finder` only for one with pages at all, when these are
/// to be looked at with a layout model.
pub fn document_flow(
    file_type: &FileType,
    source: &Path,
    recogniser: Option<&dyn ITextRecogniser>,
    layout_finder: Option<&dyn ILayoutFinder>,
    translating: FlowStep,
) -> Flow {
    let recognising = recogniser.map(|recogniser| {
        FlowStep::new(RECOGNISE, RECOGNISE_PAGES)
            .setting(FILE_TYPE, file_type.name)
            .setting(RECOGNISER, recogniser.name())
    });
    let finding_the_layout = layout_finder.map(|finder| {
        FlowStep::new(LAYOUT, FIND_LAYOUT)
            .setting(FILE_TYPE, file_type.name)
            .setting(LAYOUT_FINDER, finder.name())
    });
    let steps = [
        FlowStep::new(READ, READ_DOCUMENT)
            .setting(FILE_TYPE, file_type.name)
            .setting(SOURCE_PATH, source.to_string_lossy().as_ref()),
        translating,
        FlowStep::new(WRITE, WRITE_DOCUMENT),
    ];
    Flow::straight(
        "translate a file",
        recognising
            .into_iter()
            .chain(finding_the_layout)
            .chain(steps),
    )
}

/// The pages of a file that are pictures, by their numbers.
pub fn pages_to_recognise(file_type: &FileType, content: &[u8]) -> Result<Vec<u32>, FileProblem> {
    match file_type.pictures {
        Some(pictures) => pictures.pages_to_recognise(content),
        None => Ok(Vec::new()),
    }
}

/// A setting of a saved job's flow, from whichever step has it.
pub fn setting_of(job: &JobRecord, name: &str) -> Option<SettingValue> {
    let flow = Flow::decode(&job.flow).ok()?;
    flow.steps
        .iter()
        .find_map(|step| step.settings.get(name).cloned())
}

pub fn text_setting_of(job: &JobRecord, name: &str) -> Option<String> {
    match setting_of(job, name)? {
        SettingValue::Text(text) => Some(text),
        _ => None,
    }
}

/// The file that a finished job has made, in the job's own folder, and what there is to tell about it. `None` when it
/// has made none.
pub fn finished_file(
    storage: &JobStorage,
    job: &storage::JobId,
) -> Result<Option<(PathBuf, Report)>, StorageError> {
    let Some(list) = storage.unit_list(WRITE, job)? else {
        return Ok(None);
    };
    let Some(StoredResult::File { path, data, .. }) = storage.stored(DOCUMENT, &list)? else {
        return Ok(None);
    };
    let report = serde_json::from_slice(&data).map_err(|_| StorageError::Damaged)?;
    Ok(Some((path, report)))
}
