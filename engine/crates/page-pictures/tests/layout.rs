//! The program that finds the parts of pages, as a real process, and files that go the whole way with it.
#![allow(clippy::panic, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use file_formats::{FoundPart, LayoutKind};
use flows::{StepError, StepFailure};
use page_pictures::{ILayoutFinder, LayoutProgram};
use translate_file::{Done, NotDone, Request, Translator, translate_file};

/// Two pages from a scanner and one with real text.
const SCAN: &[u8] = include_bytes!("../../file-formats/tests/fixtures/made-up-scan.pdf");
const FOUND: [&str; 2] = [
    include_str!("../../file-formats/tests/fixtures/made-up-scan page 1.json"),
    include_str!("../../file-formats/tests/fixtures/made-up-scan page 2.json"),
];
/// Everything on the page is one figure, but for its margins.
const A_FIGURE: &str = r#"{"parts": [
    {"kind": "figure", "sureness": 0.9, "left": 0.1, "top": 0.02, "right": 0.9, "bottom": 0.8}
]}"#;

/// A folder with the program, what it says, and a file.
struct Work(tempfile::TempDir);

impl Work {
    fn new() -> Self {
        let work = Self(tempfile::tempdir().unwrap());
        for program in ["find-layout", "recognise-text"] {
            let stand_in = env!("CARGO_BIN_EXE_stand-in-picture-program");
            std::fs::copy(stand_in, work.program(program)).unwrap();
        }
        for (page, found) in (1..).zip(FOUND) {
            let found: serde_json::Value = serde_json::from_str(found).unwrap();
            work.write(&format!("page {page} part 0.json"), &found[0].to_string());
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

    fn program(&self, name: &str) -> PathBuf {
        self.path(&format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }

    /// The pictures of whole pages for the layout that were asked about, sorted.
    fn asked(&self) -> Vec<String> {
        let asked = std::fs::read_to_string(self.path("asked.txt")).unwrap_or_default();
        let asked = asked.lines().filter(|name| !name.contains("part"));
        let mut asked: Vec<String> = asked.map(str::to_owned).collect();
        asked.sort();
        asked
    }

    async fn find(&self) -> Result<Vec<Vec<FoundPart>>, StepError> {
        let pictures = ["page 1.png", "page 2.png"].map(|name| {
            std::fs::write(self.path(name), b"\x89PNG").unwrap();
            self.path(name)
        });
        LayoutProgram::new(self.program("find-layout"))
            .longest(Duration::from_secs(10))
            .find(&pictures)
            .await
    }

    async fn translate(&self, file: &str, accurately: bool) -> Result<Done, String> {
        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../file-formats/tests/fonts");
        let extension = Path::new(file).extension().unwrap();
        let request = Request {
            file: self.path(file),
            to: self.path("result").with_extension(extension),
            data: self.path("data"),
            translator: Translator::StandIn {
                name: "well-behaved".into(),
                from: "en".into(),
            },
            glossary: Default::default(),
            replace: true,
            requests_at_once: 2,
            units_per_request: 1,
            fonts: Some(fonts),
            text_recogniser: Some(self.program("recognise-text")),
            layout_finder: accurately.then(|| self.program("find-layout")),
        };
        let done = translate_file(&request, Arc::new(|_| Ok(()))).await;
        done.map_err(|problem| match problem {
            NotDone::Paused(why) | NotDone::Failed(why) => why,
        })
    }
}

fn failure(result: Result<Vec<Vec<FoundPart>>, StepError>) -> StepFailure {
    let error = result.unwrap_err();
    error.downcast_ref::<StepFailure>().unwrap().clone()
}

#[tokio::test]
async fn each_picture_gets_its_parts() {
    let work = Work::new();
    work.write("page 1.json", A_FIGURE);
    let found = work.find().await.unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0][0].kind, LayoutKind::Figure);
    assert_eq!(found[1], []);
}

#[tokio::test]
async fn a_missing_program_stops_the_job_and_whatever_else_goes_wrong_concerns_the_page() {
    let work = Work::new();
    for (how, expected) in [
        ("crash", "could not be found"),
        ("talk", "cannot be used"),
        ("leave one out", "Not all of the page"),
    ] {
        work.write("how.txt", how);
        let StepFailure::NoClearAnswer { reason } = failure(work.find().await) else {
            panic!("{how}");
        };
        assert!(reason.contains(expected), "{how}: {reason}");
    }

    std::fs::remove_file(work.program("find-layout")).unwrap();
    let StepFailure::StopJob { why, .. } = failure(work.find().await) else {
        panic!("the job goes on");
    };
    assert!(why.contains("cannot be started"), "{why}");
}

#[tokio::test]
async fn every_page_is_looked_at_once_and_what_was_found_counts() {
    let work = Work::new();
    let fast = work.translate("scan.pdf", false).await.unwrap();
    assert_eq!((fast.report.texts, work.asked()), (8, Vec::new()));

    // A job that was done the fast way is not taken for one that was done accurately.
    work.write("page 3.json", A_FIGURE);
    let accurate = work.translate("scan.pdf", true).await.unwrap();
    assert!(!accurate.went_on);
    assert!(accurate.report.texts < fast.report.texts);
    let reasons: Vec<_> = accurate.report.reported.iter().collect();
    let is_told = |place: &str, reason: &str| {
        reasons
            .iter()
            .any(|told| told.place.starts_with(place) && told.reason.contains(reason))
    };
    assert!(is_told("page 3", "within figures"), "{reasons:?}");
    let pages = ["page 1", "page 2", "page 3"];
    assert_eq!(work.asked(), pages);

    assert!(work.translate("scan.pdf", true).await.unwrap().went_on);
    assert_eq!(work.asked(), pages);
}

#[tokio::test]
async fn a_page_whose_parts_cannot_be_found_is_read_by_rules() {
    let work = Work::new();
    // Both would lose their texts to a figure. "page 3" is only asked about for its parts.
    work.write("page 2.json", A_FIGURE);
    work.write("page 3.json", A_FIGURE);
    work.write("how.txt", "crash at page 3");
    let done = work.translate("scan.pdf", true).await.unwrap();
    let within_figures = |place: &str| {
        done.report
            .reported
            .iter()
            .any(|told| told.place.starts_with(place) && told.reason.contains("within figures"))
    };
    // The page that was looked at together with it loses nothing.
    assert!(within_figures("page 2"), "{:?}", done.report.reported);
    assert!(!within_figures("page 3"), "{:?}", done.report.reported);
}

#[tokio::test]
async fn a_file_without_pages_is_not_looked_at() {
    let work = Work::new();
    work.write("notes.md", "The harbour is deep.\n");
    let done = work.translate("notes.md", true).await.unwrap();
    assert_eq!((done.report.texts, work.asked()), (1, Vec::new()));
}
