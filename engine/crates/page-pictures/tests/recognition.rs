//! The program that reads pictures, as a real process, and a scanned file that goes the whole way with it.
#![allow(clippy::panic, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use file_formats::FoundLine;
use flows::{StepError, StepFailure};
use page_pictures::{ITextRecogniser, RecognitionProgram};
use translate_file::{Done, NotDone, Request, Translator, translate_file};

const SCAN: &[u8] = include_bytes!("../../file-formats/tests/fixtures/made-up-scan.pdf");
const FOUND: [&str; 2] = [
    include_str!("../../file-formats/tests/fixtures/made-up-scan page 1.json"),
    include_str!("../../file-formats/tests/fixtures/made-up-scan page 2.json"),
];
const NOT_READ: &str = "The page is a picture, and its words could not be read.";

/// A folder with the program, what it says, and a scanned file.
struct Work(tempfile::TempDir);

impl Work {
    fn new() -> Self {
        let work = Self(tempfile::tempdir().unwrap());
        std::fs::copy(
            env!("CARGO_BIN_EXE_stand-in-picture-program"),
            work.program(),
        )
        .unwrap();
        for (page, found) in (1..).zip(FOUND) {
            // One picture's part of what the real program said.
            let found = found
                .trim()
                .strip_prefix('[')
                .unwrap()
                .strip_suffix(']')
                .unwrap();
            work.write(&format!("page {page} part 0.json"), found);
        }
        std::fs::write(work.path("scan.pdf"), SCAN).unwrap();
        work
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.path(name), text).unwrap();
    }

    fn program(&self) -> PathBuf {
        self.path(&format!("recognise-text{}", std::env::consts::EXE_SUFFIX))
    }

    /// The pictures that the program was asked about, sorted.
    fn asked(&self) -> Vec<String> {
        let asked = std::fs::read_to_string(self.path("asked.txt")).unwrap_or_default();
        let mut asked: Vec<String> = asked.lines().map(str::to_owned).collect();
        asked.sort();
        asked
    }

    async fn recognise(&self, language: &str) -> Result<Vec<Vec<FoundLine>>, StepError> {
        let pictures = ["page 1 part 0.png", "page 1 part 1.png"].map(|name| {
            std::fs::write(self.path(name), b"\x89PNG").unwrap();
            self.path(name)
        });
        RecognitionProgram::new(self.program())
            .longest(Duration::from_secs(10))
            .recognise(&pictures, language)
            .await
    }

    async fn translate(&self, language: &str) -> Result<Done, String> {
        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../file-formats/tests/fonts");
        let request = Request {
            file: self.path("scan.pdf"),
            to: self.path("result.pdf"),
            data: self.path("data"),
            translator: Translator::StandIn {
                name: "well-behaved".into(),
                from: language.into(),
            },
            glossary: Default::default(),
            replace: true,
            requests_at_once: 2,
            units_per_request: 1,
            fonts: Some(fonts),
            text_recogniser: Some(self.program()),
            layout_finder: None,
        };
        let done = translate_file(&request, Arc::new(|_| Ok(()))).await;
        done.map_err(|problem| match problem {
            NotDone::Paused(why) | NotDone::Failed(why) => why,
        })
    }
}

/// What is reported, but for letters that the small fonts of the tests do not have.
fn told(done: &Done) -> Vec<(&str, &str)> {
    let texts = done.report.reported.iter();
    texts
        .map(|text| (text.place.as_str(), text.reason.as_str()))
        .filter(|(_, reason)| !reason.contains("no font"))
        .collect()
}

fn failure(result: Result<Vec<Vec<FoundLine>>, StepError>) -> StepFailure {
    let error = result.unwrap_err();
    error.downcast_ref::<StepFailure>().unwrap().clone()
}

#[tokio::test]
async fn each_picture_gets_its_lines() {
    let found = Work::new().recognise("en").await.unwrap();

    assert_eq!(found.len(), 2);
    assert_eq!(found[0][0].text, "The harbour in winter");
    assert_eq!(found[1], []);
}

#[tokio::test]
async fn a_language_that_it_does_not_know_and_a_missing_program_stop_the_job() {
    let work = Work::new();
    let StepFailure::StopJob { why, .. } = failure(work.recognise("tlh").await) else {
        panic!("the job goes on");
    };
    assert!(
        why.contains("cannot be read in the language \"tlh\""),
        "{why}"
    );

    std::fs::remove_file(work.program()).unwrap();
    let StepFailure::StopJob { why, .. } = failure(work.recognise("en").await) else {
        panic!("the job goes on");
    };
    assert!(why.contains("cannot be started"), "{why}");
}

#[test]
fn it_says_which_languages_it_reads() {
    let work = Work::new();
    // It does not say, so it is tried.
    assert!(RecognitionProgram::new(work.program()).reads("tlh"));

    work.write("languages.txt", "en\nzh-Hans\n");
    let program = RecognitionProgram::new(work.program());
    assert!(program.reads("en-GB") && program.reads("zh-Hant"));
    assert!(!program.reads("tlh"));
}

#[tokio::test]
async fn whatever_else_goes_wrong_concerns_the_page() {
    let work = Work::new();
    for (how, expected) in [
        ("crash", "could not be read"),
        ("talk", "cannot be used"),
        ("leave one out", "Not all of the page"),
    ] {
        work.write("how.txt", how);
        let StepFailure::NoClearAnswer { reason } = failure(work.recognise("en").await) else {
            panic!("{how}");
        };
        assert!(reason.contains(expected), "{how}: {reason}");
    }
}

#[tokio::test]
async fn a_program_that_hangs_is_ended() {
    let work = Work::new();
    work.write("how.txt", "hang");
    std::fs::write(work.path("page 1 part 0.png"), b"\x89PNG").unwrap();

    let program = RecognitionProgram::new(work.program()).longest(Duration::from_millis(200));
    let result = program
        .recognise(&[work.path("page 1 part 0.png")], "en")
        .await;

    let StepFailure::NoClearAnswer { reason } = failure(result) else {
        panic!("another failure");
    };
    assert!(reason.contains("took too long"), "{reason}");
}

#[tokio::test]
async fn a_scanned_file_is_recognised_translated_and_written_and_no_page_is_read_twice() {
    let work = Work::new();

    let done = work.translate("en").await.unwrap();
    assert_eq!((done.report.texts, told(&done)), (8, Vec::new()));
    assert!(std::fs::read(done.file).unwrap().starts_with(b"%PDF"));
    // Page 3 has real text.
    let pages = ["page 1 part 0", "page 2 part 0"];
    assert_eq!(work.asked(), pages);

    let done = work.translate("en").await.unwrap();
    assert!(done.went_on);
    assert_eq!(work.asked(), pages);
}

#[tokio::test]
async fn a_page_that_cannot_be_read_costs_that_page_and_is_told() {
    let work = Work::new();
    work.write("how.txt", "crash at page 2");

    let done = work.translate("en").await.unwrap();

    assert_eq!(told(&done), [("page 2", NOT_READ)]);
}

#[tokio::test]
async fn a_language_that_cannot_be_read_stops_the_job_with_the_reason() {
    let problem = Work::new().translate("tlh").await.unwrap_err();
    assert!(
        problem.contains("cannot be read in the language \"tlh\""),
        "{problem}"
    );
}

#[tokio::test]
async fn a_line_that_was_not_seen_is_looked_at_by_itself() {
    let work = Work::new();
    let found: serde_json::Value = serde_json::from_str(FOUND[0]).unwrap();
    let mut page = found[0].clone();
    let missing = page["lines"].as_array_mut().unwrap().remove(2);
    work.write("page 1 part 0.json", &page.to_string());
    let line = serde_json::json!({"lines": [{
        "text": missing["text"],
        "sureness": 1,
        "corners": [[0.03, 0.35], [0.97, 0.35], [0.97, 0.65], [0.03, 0.65]],
        "words": [],
    }]});
    work.write("page 1 part 1.json", &line.to_string());

    let done = work.translate("en").await.unwrap();

    assert_eq!((done.report.texts, told(&done)), (8, Vec::new()));
    assert_eq!(
        work.asked(),
        ["page 1 part 0", "page 1 part 1", "page 2 part 0"]
    );
}
