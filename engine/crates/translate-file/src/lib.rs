//! Translates one file with a local model, a model of the user's own or a stand-in for one: reading, translating and writing as the steps of a job
//! that is kept in a data folder, so that it goes on where it was when it is run again.

mod translate;

use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf, is_separator};
use std::sync::Arc;

use document_steps::{
    DocumentText, FILE_TYPE, Outcome, Report, SOURCE_PATH, read_document, write_document,
};
use file_formats::{FileProblem, FileType, WritingSettings, load_file, recognise};
use flows::{Flow, FlowStep, JobStop, StepCatalog, StepType, StopCause};
use jobs::{JobRunner, JobRunnerError, RunOptions, why_stopped};
use sha2::{Digest, Sha256};
use storage::{
    JobId, JobRecord, JobState, JobStorage, Observer, StorageError, is_reserved_on_windows,
    translated_name,
};

use network_access::NetworkAccess;
use page_pictures::{
    ILayoutFinder, ITextRecogniser, LAYOUT_FINDER, LayoutProgram, RecognitionProgram, find_layout,
    recognise_pages,
};
use translation::{
    GLOSSARY, Glossary, HY_MT3, MODEL, ModelProfile, Service, ServiceEngine, TRANSLATE, Tokens,
    tokens_for, translate_step,
};
use translation_library::{
    TRANSLATE_TEXTS, document_flow, finished_file, pages_to_recognise, profile_of, setting_of,
    text_setting_of,
};

pub use crate::translate::STAND_INS;
use crate::translate::{Load, STAND_IN, STAND_IN_TRANSLATE, stand_in_step};

/// The stand-ins need no language to translate into; a job has to have one.
const INTO: &str = "xx";

#[derive(Debug, Clone)]
pub struct Request {
    pub file: PathBuf,
    /// A folder, or the name of the file to write.
    pub to: PathBuf,
    /// Where jobs are kept.
    pub data: PathBuf,
    pub translator: Translator,
    /// The user's own words for terms. The stand-ins do not use it.
    pub glossary: Glossary,
    /// Write over a file that has the name asked for.
    pub replace: bool,
    pub requests_at_once: usize,
    pub units_per_request: usize,
    /// The folder of the fonts that a PDF is written with.
    pub fonts: Option<PathBuf>,
    /// The program that reads text in pictures, for pages that come from a scanner.
    pub text_recogniser: Option<PathBuf>,
    /// The program that finds the parts of pages, for a file that has pages. Without it they are read by rules alone.
    pub layout_finder: Option<PathBuf>,
}

impl Request {
    fn recogniser(&self) -> Option<Arc<dyn ITextRecogniser>> {
        let program = self.text_recogniser.as_ref()?;
        Some(Arc::new(RecognitionProgram::new(program)))
    }

    fn finder(&self) -> Option<Arc<dyn ILayoutFinder>> {
        let program = self.layout_finder.as_ref()?;
        Some(Arc::new(LayoutProgram::new(program)))
    }
}

#[derive(Debug, Clone)]
pub enum Translator {
    /// One of [`STAND_INS`], to try the rest without a model.
    StandIn {
        name: String,
        /// The language of the file, by its code.
        from: String,
    },
    LocalModel(LocalModel),
    Service(OwnModel),
}

/// A model of the user's own, at a service or in a program such as Ollama.
#[derive(Debug, Clone)]
pub struct OwnModel {
    pub service: Service,
    /// The language of the file and the one it is translated into, by their codes.
    pub from: String,
    pub into: String,
}

/// A model on this computer.
#[derive(Debug, Clone)]
pub struct LocalModel {
    pub model: translation_library::LocalModel,
    /// The language of the file and the one it is translated into, by their codes.
    pub from: String,
    pub into: String,
}

impl Translator {
    fn languages(&self) -> (&str, &str) {
        match self {
            Self::StandIn { from, .. } => (from, INTO),
            Self::LocalModel(model) => (&model.from, &model.into),
            Self::Service(model) => (&model.from, &model.into),
        }
    }

    /// The step of the flow that translates with it.
    fn step(&self, glossary: &Glossary) -> FlowStep {
        let with_model = |name: String| {
            let step = FlowStep::new(TRANSLATE_TEXTS, TRANSLATE).setting(MODEL, name);
            if glossary.is_empty() {
                step
            } else {
                step.setting(GLOSSARY, glossary.as_setting())
            }
        };
        match self {
            Self::StandIn { name, .. } => {
                FlowStep::new(TRANSLATE_TEXTS, STAND_IN_TRANSLATE).setting(STAND_IN, name.as_str())
            }
            Self::LocalModel(model) => with_model(model.model.saved_name()),
            Self::Service(model) => with_model(model.service.name()),
        }
    }

    /// Whether the step of a saved job does the same as this one would.
    fn is_the_same_as(&self, job: &JobRecord, glossary: &Glossary) -> bool {
        let is_set = |setting, wanted: &str| {
            text_setting_of(job, setting).is_some_and(|name| name == wanted)
        };
        let has_the_glossary =
            || Glossary::of_setting(setting_of(job, GLOSSARY).as_ref()).as_ref() == Some(glossary);
        (job.source_language.as_str(), job.target_language.as_str()) == self.languages()
            && match self {
                Self::StandIn { name, .. } => is_set(STAND_IN, name),
                Self::LocalModel(model) => {
                    is_set(MODEL, &model.model.saved_name()) && has_the_glossary()
                }
                Self::Service(model) => is_set(MODEL, &model.service.name()) && has_the_glossary(),
            }
    }

    /// The step, and the engine that counts what it uses of a service.
    fn step_type(&self, load: Load) -> Result<(StepType, Option<Arc<ServiceEngine>>), NotDone> {
        let step_type = match self {
            Self::StandIn { .. } => stand_in_step(load),
            Self::LocalModel(model) => translate_step(Arc::new(model.model.engine()), HY_MT3),
            Self::Service(model) => {
                let network = NetworkAccess::new()
                    .ok_or_else(|| failed("This computer allows no secure connections."))?;
                let engine = Arc::new(ServiceEngine::new(network, model.service.clone()));
                return Ok((
                    translate_step(engine.clone(), profile_of(&model.service)),
                    Some(engine),
                ));
            }
        };
        Ok((step_type, None))
    }

    /// What is wrong with what was asked for, before any work is done.
    fn check(&self) -> Result<(), NotDone> {
        match self {
            Self::StandIn { name, .. } if !STAND_INS.contains(&name.as_str()) => {
                Err(failed(format!(
                    "There is no stand-in called \"{name}\"; choose one of {}.",
                    STAND_INS.join(", ")
                )))
            }
            Self::StandIn { .. } => Ok(()),
            Self::LocalModel(model) => check_language(&model.into, &HY_MT3),
            Self::Service(model) => check_language(&model.into, &profile_of(&model.service)),
        }
    }
}

fn check_language(into: &str, profile: &ModelProfile) -> Result<(), NotDone> {
    if profile.languages.find(into).is_some() {
        return Ok(());
    }
    let known: Vec<&str> = profile
        .languages
        .all()
        .map(|language| language.code)
        .collect();
    Err(failed(format!(
        "The model cannot translate into \"{into}\"; choose one of {}.",
        known.join(", ")
    )))
}

/// What a service will be sent, to be told before it is. `None` when nothing leaves the computer, or when the file
/// cannot be read, which [`translate_file`] says better.
pub fn announcement(request: &Request) -> Option<String> {
    let Translator::Service(model) = &request.translator else {
        return None;
    };
    if model.service.address.is_on_this_computer() {
        return None;
    }
    let content = load_file(&request.file).ok()?;
    let file_type = recognise(&request.file, &content).ok()?;
    if request.text_recogniser.is_some()
        && !pages_to_recognise(file_type, &content).ok()?.is_empty()
    {
        return Some(format!(
            "Pages of the file are pictures. They are read on this computer, and then the text of the file goes \
             to {}.",
            model.service.address.host()
        ));
    }
    let document = DocumentText {
        file_type: file_type.name.into(),
        elements: file_type.reader.read(&content).ok()?,
    };
    let tokens = tokens_for(&document, &profile_of(&model.service));
    Some(format!(
        "The text of the file goes to {}: about {} tokens there and {} back{}.",
        model.service.address.host(),
        tokens.sent,
        tokens.received,
        dollars(&model.service, tokens)
    ))
}

/// The cost as the end of a sentence, or nothing when the price is not known.
fn dollars(service: &Service, tokens: Tokens) -> String {
    match service.cost(tokens) {
        Some(cost) if cost < 0.01 => ", less than $0.01".into(),
        Some(cost) => format!(", at most about ${cost:.2}"),
        None => String::new(),
    }
}

/// The file has been written.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub file: PathBuf,
    pub report: Report,
    /// A job started earlier for the same work was taken up again.
    pub went_on: bool,
    /// What this run used of a service, in a sentence.
    pub used: Option<String>,
}

impl Done {
    /// 0 when every text is translated; 3 when some kept their original, or none was found.
    pub fn exit_code(&self) -> u8 {
        if self.report.is_complete() { 0 } else { 3 }
    }
}

/// Why there is no file, in sentences for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotDone {
    /// Running it again goes on from where it is.
    Paused(String),
    /// It cannot be done as asked.
    Failed(String),
}

impl NotDone {
    /// 4 when paused, 1 when failed.
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Paused(_) => 4,
            Self::Failed(_) => 1,
        }
    }
}

/// What to tell at the end: every text of which there is something to tell, then the sum.
pub fn lines(done: &Done) -> Vec<String> {
    let report = &done.report;
    let mut lines: Vec<String> = report
        .reported
        .iter()
        .map(|text| {
            let what = match text.outcome {
                Outcome::KeptOriginal => "kept its original",
                Outcome::LostFormatting => "lost formatting",
                Outcome::WorthChecking => "worth checking",
            };
            let (kind, number) = (text.kind.name(), &text.element.0);
            format!("{kind} {number}, {}: {what}. {}", text.place, text.reason)
        })
        .collect();
    if report.texts == 0 {
        lines.push(format!(
            "No text was found to translate, so nothing is translated. The file at {} is a copy of the \
             original.",
            done.file.display()
        ));
        return lines;
    }
    let kept = report.kept_original();
    let lost = report.count(Outcome::LostFormatting);
    let doubtful = report.count(Outcome::WorthChecking);
    let mut sum = format!(
        "Translated {} of {} texts",
        report.texts - kept,
        report.texts
    );
    if kept > 0 {
        sum.push_str(&format!(", {kept} kept their original"));
    }
    if lost > 0 {
        sum.push_str(&format!(", {lost} lost some formatting"));
    }
    if doubtful > 0 {
        sum.push_str(&format!(", {doubtful} worth checking"));
    }
    lines.push(format!("{sum}. The file is at {}", done.file.display()));
    lines
}

fn failed(why: impl Display) -> NotDone {
    NotDone::Failed(why.to_string())
}

fn of_storage(error: StorageError) -> NotDone {
    match error {
        StorageError::DiskFull => {
            NotDone::Paused("The disk is full. Free some space, then run again.".into())
        }
        StorageError::AlreadyOpen => failed(
            "Another translate-file is working with this data folder; wait for it to finish, then \
             run again.",
        ),
        error => failed(format!("The data folder cannot be used. {error}")),
    }
}

fn of_runner(error: JobRunnerError) -> NotDone {
    match error {
        JobRunnerError::Storage(error) => of_storage(error),
        error => failed(error),
    }
}

/// Does what the request asks, or goes on with it. `observer` is told the named moments of the work.
pub async fn translate_file(request: &Request, observer: Observer) -> Result<Done, NotDone> {
    request.translator.check()?;
    // A folder names no file, so there would be none that the user has said may be written over.
    if request.replace && request.to.is_dir() {
        return Err(failed(
            "--replace writes over the file that --to names, and --to names a folder; give the file's \
             name.",
        ));
    }
    let wanted = wanted_name(&request.to, &request.file)?;
    // Without the content the file may still be one that a job was made from, which has its own copy.
    let content = match load_file(&request.file) {
        Ok(content) => Some(content),
        Err(FileProblem::Missing) => None,
        Err(problem) => return Err(failed(problem)),
    };
    let source = std::path::absolute(&request.file).map_err(|_| failed(FileProblem::Missing))?;
    let file_type = match &content {
        Some(content) => Some(recognise(&request.file, content).map_err(failed)?),
        None => None,
    };

    let storage =
        Arc::new(JobStorage::open_observed(&request.data, observer.clone()).map_err(of_storage)?);
    let (translating, engine) = request.translator.step_type(Load {
        requests_at_once: request.requests_at_once,
        units_per_request: request.units_per_request,
    })?;
    let recogniser = request.recogniser();
    let steps = [
        read_document(),
        translating,
        write_document(request.fonts.clone()),
    ];
    let steps = steps
        .into_iter()
        .chain(recogniser.clone().map(|one| recognise_pages(vec![one])))
        .chain(request.finder().map(find_layout));
    let catalog = StepCatalog::new(steps).map_err(failed)?;

    let digest = content.as_deref().map(digest_of);
    let earlier = storage
        .jobs()
        .map_err(of_storage)?
        .into_iter()
        .rev()
        .find(|job| {
            let same_file = match &digest {
                Some(digest) => *digest == job.source_digest,
                None => text_setting_of(job, SOURCE_PATH)
                    .is_some_and(|path| path == source.to_string_lossy()),
            };
            // A job of an older version that this one cannot run would be found again and again.
            let can_run = || {
                Flow::decode(&job.flow).is_ok_and(|flow| flow.problems(&catalog, true).is_empty())
            };
            same_file && is_same_work(job, file_type, request) && can_run()
        });
    let runner = JobRunner::new(storage.clone(), catalog);

    let went_on = earlier.is_some();
    let job = match (earlier, file_type, &content) {
        (Some(job), ..) => job.id,
        (None, Some(file_type), Some(content)) => {
            // A file that cannot be read gets its sentence here, and no job. What pictures say is not known yet.
            let has_pictures = !pages_to_recognise(file_type, content)
                .map_err(failed)?
                .is_empty();
            let recogniser = recogniser.filter(|_| has_pictures);
            if recogniser.is_none() {
                file_type.reader.read(content).map_err(failed)?;
            }
            let (from, into) = request.translator.languages();
            let settings = WritingSettings {
                target_language: into.to_owned(),
                fonts: request.fonts.clone(),
                ..WritingSettings::default()
            };
            file_type.writer.check(&settings).map_err(failed)?;
            let translating = request.translator.step(&request.glossary);
            let finder = request.finder().filter(|_| file_type.pictures.is_some());
            let flow = document_flow(
                file_type,
                &source,
                recogniser.as_deref(),
                finder.as_deref(),
                translating,
            );
            runner
                .create_job(&flow, &request.file, from, into)
                .map_err(of_runner)?
        }
        (None, ..) => return Err(failed(FileProblem::Missing)),
    };

    let options = RunOptions {
        // Whoever names a service says with it that the text may go there.
        allows_sending_off_the_computer: matches!(request.translator, Translator::Service(_)),
        ..RunOptions::default()
    };
    let state = runner.run(&job, options, |_| {}).await.map_err(of_runner)?;
    if state != JobState::Done {
        let record = storage.job(&job).map_err(of_storage)?;
        return Err(not_complete(state, record.as_ref().and_then(why_stopped)));
    }

    let (file, report) = hand_over(&storage, &job, &wanted, request.replace)?;
    Ok(Done {
        file,
        report,
        went_on,
        used: engine.and_then(|engine| used(&engine, &request.translator)),
    })
}

fn used(engine: &ServiceEngine, translator: &Translator) -> Option<String> {
    let Translator::Service(model) = translator else {
        return None;
    };
    let tokens = engine.used();
    (tokens != Tokens::default()).then(|| {
        format!(
            "{} counted {} tokens there and {} back{}.",
            model.service.address.host(),
            tokens.sent,
            tokens.received,
            dollars(&model.service, tokens)
        )
    })
}

/// What to say of a job that is not done. Running the same command again is offered only where it can help:
/// not where the job's own copy of the file or its flow is what is wrong, as neither changes.
fn not_complete(state: JobState, stop: Option<JobStop>) -> NotDone {
    let Some(stop) = stop else {
        return failed("The job isn't complete.");
    };
    match stop.cause {
        StopCause::NeedsAttention
        | StopCause::FlowCannotRun
        | StopCause::FinishedWorkWouldBeRedone => {
            failed(format!("The job isn't complete. {}", stop.why))
        }
        StopCause::MadeByNewerApp => failed(stop.sentence()),
        _ if state == JobState::Paused => NotDone::Paused(format!(
            "{} To resume, run the same command again.",
            stop.sentence()
        )),
        _ => failed(stop.sentence()),
    }
}

/// Whether a job was made to do with the file what is asked for now.
fn is_same_work(job: &JobRecord, file_type: Option<&FileType>, request: &Request) -> bool {
    file_type.is_none_or(|file_type| {
        let finder = request.finder().filter(|_| file_type.pictures.is_some());
        text_setting_of(job, FILE_TYPE).is_some_and(|name| name == file_type.name)
            && text_setting_of(job, LAYOUT_FINDER) == finder.map(|finder| finder.name())
    }) && request.translator.is_the_same_as(job, &request.glossary)
}

/// Writes the file that a finished job has made where it was asked for.
fn hand_over(
    storage: &JobStorage,
    job: &JobId,
    wanted: &Path,
    replace: bool,
) -> Result<(PathBuf, Report), NotDone> {
    let nothing_written = || failed("No file was written.");
    let finished = finished_file(storage, job).map_err(of_storage)?;
    let (path, report) = finished.ok_or_else(nothing_written)?;
    let not_delivered = |error: io::Error| {
        NotDone::Paused(format!(
            "The translation is saved, but the file could not be written ({error}). Run again when \
             that is put right, or give another place with --to."
        ))
    };
    let written = std::fs::read(path).map_err(not_delivered)?;
    let file = storage
        .deliver(&written, wanted, replace, job)
        .map_err(not_delivered)?;
    Ok((file, report))
}

/// The name of the file to write, checked before any work is done.
fn wanted_name(to: &Path, file: &Path) -> Result<PathBuf, NotDone> {
    if to.is_dir() {
        return Ok(to.join(translated_name(file)));
    }
    let folder = to.parent().filter(|folder| !folder.as_os_str().is_empty());
    let ends_as_a_folder = to.as_os_str().to_string_lossy().ends_with(is_separator);
    if ends_as_a_folder || folder.is_some_and(|folder| !folder.is_dir()) {
        return Err(failed(format!(
            "There is no folder to write {} into; make it, or give another place with --to.",
            to.display()
        )));
    }
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    if cfg!(windows) && is_reserved_on_windows(&name) {
        return Err(failed(
            "Windows keeps that name for a device; give another name with --to.",
        ));
    }
    Ok(to.to_path_buf())
}

/// SHA-256, as the storage saves it with a job.
fn digest_of(content: &[u8]) -> String {
    Sha256::digest(content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_it_again_is_offered_only_where_that_can_help() {
        let stop = |cause, why: &str| Some(JobStop::new(cause, why));
        let cases = [
            (
                JobState::Paused,
                stop(StopCause::NoConnection, "No answer."),
                NotDone::Paused(
                    "The job isn't complete. No answer. Check the connection, then resume. To resume, \
                     run the same command again."
                        .into(),
                ),
            ),
            (
                JobState::Failed,
                stop(StopCause::TooManyPartsFailed, "3 of 4 parts failed."),
                NotDone::Failed(
                    "The job isn't complete. 3 of 4 parts failed. Resume to go on from where it \
                     stopped."
                        .into(),
                ),
            ),
            (
                JobState::Paused,
                stop(StopCause::NeedsAttention, "The file is damaged."),
                NotDone::Failed("The job isn't complete. The file is damaged.".into()),
            ),
            (
                JobState::Paused,
                stop(StopCause::FlowCannotRun, "There is no such step."),
                NotDone::Failed("The job isn't complete. There is no such step.".into()),
            ),
            (
                JobState::Paused,
                stop(StopCause::FinishedWorkWouldBeRedone, "Work would be redone."),
                NotDone::Failed("The job isn't complete. Work would be redone.".into()),
            ),
            (
                JobState::Paused,
                stop(StopCause::MadeByNewerApp, "It was made by a newer version."),
                NotDone::Failed(
                    "The job isn't complete. It was made by a newer version. Update the app.".into(),
                ),
            ),
            (
                JobState::Paused,
                None,
                NotDone::Failed("The job isn't complete.".into()),
            ),
        ];

        for (state, stop, told) in cases {
            assert_eq!(not_complete(state, stop), told);
        }
    }

    #[test]
    fn a_document_with_nothing_to_translate_is_not_said_to_be_translated() {
        let done = Done {
            file: "out.md".into(),
            report: Report::default(),
            went_on: false,
            used: None,
        };

        assert_eq!(done.exit_code(), 3);
        assert_eq!(
            lines(&done),
            [
                "No text was found to translate, so nothing is translated. The file at out.md is a copy \
                 of the original."
            ]
        );
    }
}
