//! A new kind of step with a new kind of data, using nothing but what is public: the base does not change.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use flows::{
    DataKind, Flow, FlowStep, IStep, SettingDeclaration, SettingKind, StepCatalog, StepFuture,
    StepInfo, StepInput, StepResults, StepType, Unit,
};
use jobs::{JobRunner, RunOptions};
use storage::{JobState, JobStorage, StoredResult};

const WORD_COUNTS: DataKind = DataKind::from_static("word counts");

fn info() -> StepInfo {
    StepInfo {
        version: "1".into(),
        ..StepInfo::default()
    }
}

struct CountWords;

impl IStep for CountWords {
    fn info(&self) -> StepInfo {
        info()
    }

    fn units<'a>(&'a self, _: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async { Ok(vec![Unit::new("document")]) })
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
        Box::pin(async move {
            let text = std::fs::read_to_string(&input.source_file)?;
            results.finish_value("document", &text.split_whitespace().count())
        })
    }
}

struct WriteReport {
    title: String,
}

impl IStep for WriteReport {
    fn info(&self) -> StepInfo {
        info()
    }

    fn units<'a>(&'a self, _: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async { Ok(vec![Unit::new("report")]) })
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
        Box::pin(async move {
            let count: usize = input.value(&WORD_COUNTS, "document")?.unwrap_or_default();
            let file = input.temporary_folder.join("report.txt");
            std::fs::write(&file, format!("{}: {count}", self.title))?;
            let name = format!("{}.txt", self.title);
            results.finish_file_with("report", &file, &name, "a note on the file")
        })
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_kind_of_step_with_a_new_kind_of_data_runs_in_a_flow() {
    let folder = tempfile::tempdir().unwrap();
    let storage = Arc::new(JobStorage::open(&folder.path().join("data")).unwrap());
    let source = folder.path().join("source.txt");
    std::fs::write(&source, "one two three").unwrap();

    let catalog = StepCatalog::new([
        StepType::new(
            "count words",
            "Count words",
            "Counts the words of the source file.",
            |_| Ok(Box::new(CountWords) as Box<dyn IStep>),
        )
        .takes([DataKind::SOURCE_FILE])
        .gives([WORD_COUNTS]),
        StepType::new(
            "write report",
            "Write a report",
            "Writes the count to a file.",
            |settings| {
                let title = settings.text("title").unwrap_or_default().into();
                Ok(Box::new(WriteReport { title }) as Box<dyn IStep>)
            },
        )
        .takes([WORD_COUNTS])
        .gives([DataKind::OUTPUT_FILE])
        .settings([SettingDeclaration::new("title", "Title", SettingKind::Text).required()]),
    ])
    .unwrap();
    let flow = Flow::straight(
        "count",
        [
            FlowStep::new("count", "count words"),
            FlowStep::new("report", "write report").setting("title", "Words: all"),
        ],
    );
    assert_eq!(flow.problems(&catalog, false), [""; 0]);
    let job = storage
        .create_job(&flow.encode().unwrap(), &source, "en", "zh")
        .unwrap();

    let runner = JobRunner::new(storage.clone(), catalog);
    let state = runner
        .run(&job, RunOptions::default(), |_| {})
        .await
        .unwrap();

    assert_eq!(state, JobState::Done);
    let list = storage.unit_list("report", &job).unwrap().unwrap();
    let Some(StoredResult::File { path, name, data }) = storage.stored("report", &list).unwrap()
    else {
        panic!("no output file");
    };
    assert_eq!(data, b"a note on the file");
    assert_eq!(name, "Words: all.txt");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "Words: all: 3");
}
