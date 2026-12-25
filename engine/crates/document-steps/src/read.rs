//! The step that reads the document.

use file_formats::{FileType, file_types, load_file, recognise};
use flows::{
    DataKind, IStep, SettingDeclaration, SettingKind, StepError, StepFuture, StepInfo, StepInput,
    StepResults, StepType, Unit,
};

use crate::{
    DOCUMENT, DOCUMENT_TEXT, DocumentText, file_type_in, in_the_background, page_findings,
    stop_with,
};

pub const READ_DOCUMENT: &str = "read the document";

/// The setting that names the type of the file. Whoever makes a job gives it, so that the step's version
/// is that type's reader's. Left empty, the type is found from the name and the content.
pub const FILE_TYPE: &str = "fileType";

/// The setting that says where the file was when the job was made. The step does not use it: whoever made
/// the job finds it again by it.
pub const SOURCE_PATH: &str = "sourcePath";

/// Raised when what this step saves changes its form.
const FORM: u32 = 1;

pub fn read_document() -> StepType {
    StepType::new(
        READ_DOCUMENT,
        "Read the document",
        "Takes the texts to translate out of the file.",
        |settings| {
            let file_type = file_type_in(settings)?;
            Ok(Box::new(ReadDocument { file_type }) as Box<dyn IStep>)
        },
    )
    .takes([DataKind::SOURCE_FILE])
    .gives([DOCUMENT_TEXT])
    .settings([
        SettingDeclaration::new(FILE_TYPE, "File type", SettingKind::Text)
            .summary("The type of the file. Empty: found from its name and content.")
            .default_value(""),
        SettingDeclaration::new(SOURCE_PATH, "Original file", SettingKind::Text)
            .summary("Where the file was when the job was made.")
            .default_value(""),
    ])
}

struct ReadDocument {
    file_type: Option<&'static FileType>,
}

impl IStep for ReadDocument {
    fn info(&self) -> StepInfo {
        // Texts are matched to their places in the file by id, so what a reader numbers otherwise is read
        // again, and then translated again.
        let readers: Vec<String> = match self.file_type {
            Some(file_type) => vec![reader_of(file_type)],
            None => file_types().iter().map(reader_of).collect(),
        };
        StepInfo {
            version: format!("{FORM}; {}", readers.join(", ")),
            ..StepInfo::default()
        }
    }

    fn units<'a>(&'a self, _: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async { Ok(vec![Unit::new(DOCUMENT)]) })
    }

    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        None
    }

    fn perform<'a>(
        &'a self,
        _: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        let (file_type, input, results) = (self.file_type, input.clone(), results.clone());
        Box::pin(in_the_background(move || read(file_type, &input, &results)))
    }
}

fn reader_of(file_type: &FileType) -> String {
    format!("{} {}", file_type.name, file_type.reader.version())
}

fn read(
    file_type: Option<&'static FileType>,
    input: &StepInput,
    results: &StepResults,
) -> Result<(), StepError> {
    let content = load_file(&input.source_file).map_err(stop_with)?;
    let file_type = match file_type {
        Some(file_type) => {
            file_type.reader.recognise(&content).map_err(stop_with)?;
            file_type
        }
        None => recognise(&input.source_file, &content).map_err(stop_with)?,
    };
    let document = DocumentText {
        file_type: file_type.name.into(),
        elements: file_type
            .reader
            .read_with(&content, &page_findings(input)?)
            .map_err(stop_with)?,
    };
    results.finish_value(DOCUMENT, &document)
}
