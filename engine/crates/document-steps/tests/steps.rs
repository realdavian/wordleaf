//! Reading and writing as steps of a job, run by the real runner with a translating step that does what
//! each test tells it to.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use document_model::{Content, ElementId, ElementKind, MarkedText, Piece};
use document_steps::{
    DOCUMENT, DOCUMENT_TEXT, DocumentText, FILE_TYPE, Outcome, Report, ReportedText, document_text,
    read_document, texts_to_translate, write_document,
};
use flows::{
    DataKind, Flow, FlowStep, IStep, SavedUnit, StepCatalog, StepFailure, StepFuture, StepInfo,
    StepInput, StepResults, StepType, Unit,
};
use jobs::{JobRunner, RunOptions};
use stand_in_translators::StandInTranslator;
use storage::{JobId, JobState, JobStorage, StoredResult};

/// What the fake translating step does with a text.
#[derive(Clone)]
enum Answer {
    Translation(StandInTranslator),
    Bytes(&'static str),
    Skip(&'static str),
}

/// The answers by the text's id. A text not named is translated well.
type Answers = Arc<Mutex<HashMap<String, Answer>>>;

#[derive(Default)]
struct Fake {
    answers: Answers,
    /// Ids of texts that the step does not even list.
    unlisted: Vec<&'static str>,
    /// How many texts it was asked for.
    asked: Arc<Mutex<usize>>,
}

struct Translate {
    answers: Answers,
    unlisted: Vec<&'static str>,
    asked: Arc<Mutex<usize>>,
}

fn document_of(input: &StepInput) -> DocumentText {
    document_text(input).unwrap()
}

impl IStep for Translate {
    fn info(&self) -> StepInfo {
        StepInfo {
            version: "1".into(),
            ..StepInfo::default()
        }
    }

    fn units<'a>(&'a self, input: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async move {
            Ok(texts_to_translate(&document_text(input)?)
                .map(|(element, _)| element.id.0.clone())
                .filter(|id| !self.unlisted.contains(&id.as_str()))
                .map(Unit::new)
                .collect())
        })
    }

    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        None
    }

    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            let document = document_text(input)?;
            for unit in units {
                *self.asked.lock().unwrap() += 1;
                let (_, text) = texts_to_translate(&document)
                    .find(|(element, _)| element.id.0 == *unit)
                    .unwrap();
                let answer = self.answers.lock().unwrap().get(unit).cloned();
                match answer.unwrap_or(Answer::Translation(StandInTranslator::WellBehaved)) {
                    Answer::Translation(translator) => {
                        results.finish_value(unit, &translator.translate(text, 0))?
                    }
                    Answer::Bytes(bytes) => results.finish(unit, bytes)?,
                    Answer::Skip(reason) => results.fail(
                        unit,
                        StepFailure::SkipUnit {
                            reason: reason.into(),
                        },
                    )?,
                }
            }
            Ok(())
        })
    }
}

/// A step between translating and writing, which puts its own words in place of one translation.
struct LookAgain;

impl IStep for LookAgain {
    fn info(&self) -> StepInfo {
        StepInfo {
            version: "1".into(),
            ..StepInfo::default()
        }
    }

    fn units<'a>(&'a self, input: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async move {
            Ok(input
                .unit_keys(&DataKind::TRANSLATED_TEXT)?
                .into_iter()
                .map(Unit::new)
                .collect())
        })
    }

    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        None
    }

    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            for unit in units {
                match input.saved(&DataKind::TRANSLATED_TEXT, unit)? {
                    SavedUnit::Result(data) if unit == "1" => {
                        let mut better: MarkedText = serde_json::from_slice(&data)?;
                        better =
                            vec![Piece::Text(format!("Looked at: {}", better.plain_text()))].into();
                        results.finish_value(unit, &better)?;
                    }
                    SavedUnit::Result(data) => results.finish(unit, data)?,
                    SavedUnit::Skipped { reason } => {
                        results.fail(unit, StepFailure::SkipUnit { reason })?
                    }
                    SavedUnit::File { .. } => {}
                }
            }
            Ok(())
        })
    }
}

/// How the document is given again.
#[derive(Clone, Copy, PartialEq)]
enum Again {
    /// In two units, as a step that reads it page by page would.
    InTwoUnits,
    /// With a text that is not the one in the file.
    WithAnotherText,
    /// Whole in each of two units, so that every number comes twice.
    TwiceOver,
}

/// A step between reading and translating, which gives the document again.
struct ReadAgain {
    how: Again,
}

impl IStep for ReadAgain {
    fn info(&self) -> StepInfo {
        StepInfo {
            version: "1".into(),
            ..StepInfo::default()
        }
    }

    fn units<'a>(&'a self, _: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        let units: &[&str] = match self.how {
            Again::WithAnotherText => &["1"],
            Again::InTwoUnits | Again::TwiceOver => &["1", "2"],
        };
        Box::pin(async move { Ok(units.iter().map(|&unit| Unit::new(unit)).collect()) })
    }

    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        None
    }

    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            for unit in units {
                let mut document = document_of(input);
                match self.how {
                    Again::WithAnotherText => {
                        let text = vec![Piece::Text("other words".into())].into();
                        document.elements[0].source = Some(Content::Text(text));
                    }
                    Again::InTwoUnits => {
                        let half = document.elements.len() / 2;
                        let second = document.elements.split_off(half);
                        if unit == "2" {
                            document.elements = second;
                        }
                    }
                    Again::TwiceOver => {}
                }
                results.finish_value(unit, &document)?;
            }
            Ok(())
        })
    }
}

fn read_again(kind: &'static str, how: Again) -> StepType {
    StepType::new(kind, kind, "Gives the document again.", move |_| {
        Ok(Box::new(ReadAgain { how }) as Box<dyn IStep>)
    })
    .takes([DOCUMENT_TEXT])
    .gives([DOCUMENT_TEXT])
}

fn catalog(fake: Fake) -> StepCatalog {
    let Fake {
        answers,
        unlisted,
        asked,
    } = fake;
    StepCatalog::new([
        read_document(),
        read_again("in two units", Again::InTwoUnits),
        read_again("with another text", Again::WithAnotherText),
        read_again("twice over", Again::TwiceOver),
        StepType::new(
            "translate",
            "Translate",
            "Does as the test says.",
            move |_| {
                Ok(Box::new(Translate {
                    answers: answers.clone(),
                    unlisted: unlisted.clone(),
                    asked: asked.clone(),
                }) as Box<dyn IStep>)
            },
        )
        .takes([DOCUMENT_TEXT])
        .gives([DataKind::TRANSLATED_TEXT]),
        StepType::new("look again", "Look again", "Changes one text.", |_| {
            Ok(Box::new(LookAgain) as Box<dyn IStep>)
        })
        .takes([DOCUMENT_TEXT, DataKind::TRANSLATED_TEXT])
        .gives([DataKind::TRANSLATED_TEXT]),
        write_document(None),
    ])
    .unwrap()
}

fn flow(between: &[&str]) -> Flow {
    let steps = [
        FlowStep::new("read", "read the document").setting(FILE_TYPE, "Markdown"),
        FlowStep::new("translate", "translate"),
    ]
    .into_iter()
    .chain(between.iter().map(|&kind| FlowStep::new(kind, kind)))
    .chain([FlowStep::new("write", "write the document")]);
    Flow::straight("translate a document", steps)
}

struct Jobs {
    folder: tempfile::TempDir,
    storage: Arc<JobStorage>,
    runner: JobRunner,
}

impl Jobs {
    fn new(fake: Fake) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let storage = Arc::new(JobStorage::open(&folder.path().join("data")).unwrap());
        let runner = JobRunner::new(storage.clone(), catalog(fake));
        Self {
            folder,
            storage,
            runner,
        }
    }

    fn source(&self, content: &str) -> PathBuf {
        let source = self.folder.path().join("original.md");
        std::fs::write(&source, content).unwrap();
        source
    }

    fn job(&self, content: &str, between: &[&str]) -> JobId {
        self.job_of(&flow(between), content)
    }

    /// A job with this step between reading and translating.
    fn job_reading_again(&self, content: &str, kind: &str) -> JobId {
        let mut steps = flow(&[]).steps.into_iter();
        let read = steps.next().unwrap();
        let again = FlowStep::new(kind, kind);
        let flow = Flow::straight(
            "translate a document",
            [read, again].into_iter().chain(steps),
        );
        self.job_of(&flow, content)
    }

    fn job_of(&self, flow: &Flow, content: &str) -> JobId {
        self.runner
            .create_job(flow, &self.source(content), "en", "xx")
            .unwrap()
    }

    async fn run(&self, job: &JobId) -> JobState {
        self.runner
            .run(job, RunOptions::default(), |_| {})
            .await
            .unwrap()
    }

    /// The written document and the report, as the job's results have them.
    fn written(&self, job: &JobId) -> (String, Report) {
        let list = self.storage.unit_list("write", job).unwrap().unwrap();
        let Some(StoredResult::File { path, name, data }) =
            self.storage.stored(DOCUMENT, &list).unwrap()
        else {
            panic!("nothing was written");
        };
        assert_eq!(name, "translated.md");
        (
            std::fs::read_to_string(path).unwrap(),
            serde_json::from_slice(&data).unwrap(),
        )
    }
}

/// What the well-behaved translator makes of a word.
fn well(word: &str) -> String {
    let text = vec![Piece::Text(word.into())].into();
    StandInTranslator::WellBehaved
        .translate(&text, 0)
        .plain_text()
}

fn kept(id: &str, place: &str, reason: &str) -> ReportedText {
    ReportedText {
        element: ElementId(id.into()),
        kind: ElementKind::TEXT,
        place: place.into(),
        outcome: Outcome::KeptOriginal,
        reason: reason.into(),
    }
}

#[tokio::test]
async fn a_document_is_read_translated_and_written_and_every_text_not_translated_is_reported() {
    let fake = Fake {
        unlisted: vec!["5"],
        ..Fake::default()
    };
    fake.answers.lock().unwrap().extend([
        (
            "2".to_string(),
            Answer::Skip("The service would not take it."),
        ),
        ("3".to_string(), Answer::Bytes("not a translation")),
        (
            "4".to_string(),
            Answer::Translation(StandInTranslator::DropsMarks),
        ),
    ]);
    let jobs = Jobs::new(fake);
    let job = jobs.job("# one\n\ntwo\n\nthree\n\nfour `code`\n\nfive\n\nsix\n", &[]);

    assert_eq!(jobs.run(&job).await, JobState::Done);

    let (document, report) = jobs.written(&job);
    let (one, six) = (well("one"), well("six"));
    assert_eq!(
        document,
        format!("# {one}\n\ntwo\n\nthree\n\nfour `code`\n\nfive\n\n{six}\n")
    );
    assert_eq!(report.texts, 6);
    assert_eq!(report.kept_original(), 4);
    assert_eq!(
        report.reported,
        [
            kept(
                "2",
                "paragraph 2, under “one”",
                "The service would not take it."
            ),
            kept(
                "3",
                "paragraph 3, under “one”",
                "What was made of it cannot be read as a translation."
            ),
            kept(
                "4",
                "paragraph 4, under “one”",
                "The translation left out the code mark, so the original is kept."
            ),
            kept(
                "5",
                "paragraph 5, under “one”",
                "No translation was made of it."
            ),
        ]
    );
}

#[tokio::test]
async fn trying_the_skipped_texts_again_writes_the_file_anew_with_them() {
    let fake = Fake::default();
    let answers = fake.answers.clone();
    let asked = fake.asked.clone();
    answers
        .lock()
        .unwrap()
        .insert("2".into(), Answer::Skip("Not now."));
    let jobs = Jobs::new(fake);
    let job = jobs.job("one\n\ntwo\n", &[]);
    assert_eq!(jobs.run(&job).await, JobState::Done);
    let one = well("one");
    assert_eq!(jobs.written(&job).0, format!("{one}\n\ntwo\n"));

    answers.lock().unwrap().clear();
    let options = RunOptions {
        trying_skipped_units_again: true,
        ..RunOptions::default()
    };
    let state = jobs.runner.run(&job, options, |_| {}).await.unwrap();

    assert_eq!(state, JobState::Done);
    let (document, report) = jobs.written(&job);
    assert_eq!(document, format!("{one}\n\n{}\n", well("two")));
    assert_eq!(report.reported, []);
    assert_eq!(*asked.lock().unwrap(), 3);
}

#[tokio::test]
async fn what_a_step_between_translating_and_writing_makes_is_what_gets_written() {
    let fake = Fake::default();
    fake.answers
        .lock()
        .unwrap()
        .insert("2".into(), Answer::Skip("Not now."));
    let jobs = Jobs::new(fake);
    let job = jobs.job("one\n\ntwo\n\nthree\n", &["look again"]);

    assert_eq!(jobs.run(&job).await, JobState::Done);

    let (document, report) = jobs.written(&job);
    assert_eq!(
        document,
        format!("Looked at: {}\n\ntwo\n\n{}\n", well("one"), well("three"))
    );
    assert_eq!(report.reported, [kept("2", "paragraph 2", "Not now.")]);
}

#[tokio::test]
async fn a_document_that_comes_in_several_units_is_translated_and_written_as_one() {
    let content = "# one\n\ntwo\n\nthree\n";
    let whole = Jobs::new(Fake::default());
    let of_whole = whole.job(content, &[]);
    assert_eq!(whole.run(&of_whole).await, JobState::Done);
    let parts = Jobs::new(Fake::default());
    let of_parts = parts.job_reading_again(content, "in two units");

    assert_eq!(parts.run(&of_parts).await, JobState::Done);

    assert_eq!(parts.written(&of_parts), whole.written(&of_whole));
}

#[tokio::test]
async fn elements_that_do_not_fit_the_file_stop_the_job_and_no_file_is_written() {
    let jobs = Jobs::new(Fake::default());
    let job = jobs.job_reading_again("one\n\ntwo\n", "with another text");

    assert_eq!(jobs.run(&job).await, JobState::Paused);

    let record = jobs.storage.job(&job).unwrap().unwrap();
    assert_eq!(
        record.reason.as_deref(),
        Some(&*file_formats::FileProblem::TranslationsDoNotFit.to_string())
    );
    let list = jobs.storage.unit_list("write", &job).unwrap().unwrap();
    let made = jobs.storage.stored(DOCUMENT, &list).unwrap();
    assert!(!matches!(made, Some(StoredResult::File { .. })));
}

#[tokio::test]
async fn texts_with_one_number_stop_the_job_before_anything_is_translated() {
    let fake = Fake::default();
    let asked = fake.asked.clone();
    let jobs = Jobs::new(fake);
    let job = jobs.job_reading_again("one\n\ntwo\n", "twice over");

    assert_eq!(jobs.run(&job).await, JobState::Paused);

    let record = jobs.storage.job(&job).unwrap().unwrap();
    assert_eq!(
        record.reason.as_deref(),
        Some(
            "Two texts of the document have the same number, so it cannot be told which translation \
             belongs where."
        )
    );
    assert_eq!(*asked.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_file_that_cannot_be_read_stops_the_job_before_anything_is_translated() {
    let fake = Fake::default();
    let asked = fake.asked.clone();
    let jobs = Jobs::new(fake);
    let job = jobs.job("\u{0}\u{1}\u{2}PNG", &[]);

    assert_eq!(jobs.run(&job).await, JobState::Paused);

    let record = jobs.storage.job(&job).unwrap().unwrap();
    assert_eq!(
        record.reason.as_deref(),
        Some(&*file_formats::FileProblem::NotText.to_string())
    );
    assert_eq!(*asked.lock().unwrap(), 0);
}

#[tokio::test]
async fn the_job_works_from_its_own_copy_which_goes_when_the_job_is_deleted() {
    let jobs = Jobs::new(Fake::default());
    let job = jobs.job("one\n", &[]);
    std::fs::remove_file(jobs.folder.path().join("original.md")).unwrap();

    assert_eq!(jobs.run(&job).await, JobState::Done);
    assert_eq!(jobs.written(&job).0, format!("{}\n", well("one")));

    let record = jobs.storage.job(&job).unwrap().unwrap();
    let copy = jobs.storage.source_file(&record);
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "one\n");
    jobs.runner.delete(&job).unwrap();
    assert!(!copy.exists());
}

fn version_of(file_type: Option<&str>) -> String {
    let mut settings = flows::StepSettings::default();
    if let Some(name) = file_type {
        settings.insert(FILE_TYPE.into(), name.into());
    }
    read_document().step(&settings).unwrap().info().version
}

#[test]
fn the_reading_steps_version_holds_the_version_of_the_reader_that_reads() {
    // Saved texts are matched to the file by their ids, so a reader that numbers them otherwise reads again.
    // Named in the settings, only that type's reader counts; else any reader may be the one.
    let reader = file_formats::file_types()[0].reader.version();
    assert_eq!(
        version_of(Some("Markdown")),
        format!("1; Markdown {reader}")
    );
    let all: Vec<String> = file_formats::file_types()
        .iter()
        .map(|file_type| format!("{} {}", file_type.name, file_type.reader.version()))
        .collect();
    assert_eq!(version_of(None), format!("1; {}", all.join(", ")));
}

#[test]
fn a_type_of_file_that_there_is_not_is_refused_when_the_flow_is_checked() {
    let mut flow = flow(&[]);
    flow.steps[0]
        .settings
        .insert(FILE_TYPE.into(), "Papyrus".into());

    let problems = flow.problems(&catalog(Fake::default()), false);

    assert_eq!(
        problems,
        ["Step 1 (read the document): there is no file type called \"Papyrus\"."]
    );
}

#[test]
fn only_texts_that_are_to_be_translated_are_listed() {
    let file_type = &file_formats::file_types()[0];
    let mut elements = file_type.reader.read(b"one\n\ntwo\n").unwrap();
    elements[0].policy = document_model::Policy::KeepAsIs;
    let document = DocumentText {
        file_type: file_type.name.into(),
        elements,
    };

    let listed: Vec<(&ElementId, &MarkedText)> = texts_to_translate(&document)
        .map(|(element, text)| (&element.id, text))
        .collect();

    let Some(Content::Text(second)) = &document.elements[1].source else {
        panic!("not a text");
    };
    assert_eq!(listed, [(&document.elements[1].id, second)]);
}

#[tokio::test]
async fn words_that_no_translator_is_asked_for_are_counted_and_reported() {
    let fake = Fake::default();
    let asked = fake.asked.clone();
    let jobs = Jobs::new(fake);
    let content = "<div>\nthese words\n</div>\n";
    let job = jobs.job(content, &[]);

    assert_eq!(jobs.run(&job).await, JobState::Done);

    let (document, report) = jobs.written(&job);
    assert_eq!(document, content);
    assert_eq!(report.texts, 1);
    assert!(!report.is_complete());
    assert_eq!(
        report.reported,
        [ReportedText {
            kind: ElementKind::new("HTML block"),
            ..kept(
                "1",
                "paragraph 1",
                "Its words are in a block of HTML, which is not translated yet."
            )
        }]
    );
    assert_eq!(*asked.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_doubtful_translation_is_written_and_reported() {
    let fake = Fake::default();
    fake.answers.lock().unwrap().extend([
        (
            "1".to_string(),
            Answer::Bytes(r#"{"text":[{"text":"eins"}],"doubts":["No 5.","No 6."]}"#),
        ),
        (
            "2".to_string(),
            Answer::Bytes(r#"{"text":[{"text":"zwei"}],"doubts":["No 7."]}"#),
        ),
    ]);
    let jobs = Jobs::new(fake);
    let job = jobs.job("one\n\n**two**\n\nthree\n", &[]);

    assert_eq!(jobs.run(&job).await, JobState::Done);

    let (document, report) = jobs.written(&job);
    assert_eq!(document, format!("eins\n\nzwei\n\n{}\n", well("three")));
    assert!(report.is_complete());
    assert_eq!(report.count(Outcome::WorthChecking), 2);
    assert_eq!(report.reported[0].reason, "No 5. No 6.");
    // It has lost the bold too.
    let second = &report.reported[1].reason;
    assert!(
        second.starts_with("No 7. ") && second.len() > 10,
        "{second}"
    );
}
