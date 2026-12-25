//! The program as a real process. What needs the models is left out unless it is asked for, because they are not among
//! the files of the repository: make them with `engine/text-models/make_text_models.py`, then
//! `cargo test -p paddleocr -- --include-ignored`.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use file_formats::{FoundLine, FoundPart, LayoutKind};
use serde::Deserialize;

#[derive(Deserialize)]
struct Found {
    lines: Vec<FoundLine>,
}

fn folder() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn page() -> PathBuf {
    folder().join("tests/pictures/page.png")
}

fn run(models: &Path, language: &str, pictures: &[PathBuf]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_recognise-text-paddleocr"))
        .args(["--language", language])
        .arg("--models")
        .arg(models)
        .args(pictures)
        .output()
        .unwrap()
}

#[test]
fn it_lists_its_languages() {
    let listed = Command::new(env!("CARGO_BIN_EXE_recognise-text-paddleocr"))
        .arg("--list-languages")
        .output()
        .unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert!(listed.lines().any(|language| language == "el"));
    assert!(!listed.lines().any(|language| language == "vi"));
}

#[test]
fn an_unknown_language_and_missing_models_are_told_apart() {
    let nowhere = Path::new("no-such-folder");
    assert_eq!(run(nowhere, "vi", &[page()]).status.code(), Some(3));
    let ended = run(nowhere, "en", &[page()]);
    assert_eq!(ended.status.code(), Some(1));
    assert!(ended.stdout.is_empty());
}

#[test]
#[ignore = "needs the models"]
fn it_reads_a_page_that_lay_a_little_crooked() {
    let models = folder().join("../../text-models/files");
    let ended = run(&models, "en", &[page(), page()]);
    let stderr = String::from_utf8_lossy(&ended.stderr);
    assert!(ended.status.success(), "{stderr}");
    let found: Vec<Found> = serde_json::from_slice(&ended.stdout).unwrap();
    assert_eq!(found.len(), 2);

    let lines = &found[0].lines;
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "The harbour in winter",
            "In January 1987 the ice was 12 cm thick, and",
            "no boat left the harbour for three weeks.",
            "冬天的港口，冰厚12厘米。",
            "Harbour office",
        ]
    );
    let (title, side) = (&lines[0], &lines[4]);
    assert_eq!(title.words.len(), 4);
    let harbour = &title.words[1];
    assert_eq!((harbour.start, harbour.length), (4, 7));
    assert!((harbour.left - 0.213).abs() < 0.01, "{harbour:?}");
    assert!((harbour.right - 0.398).abs() < 0.01, "{harbour:?}");
    // It runs up the page: its words begin at the bottom.
    assert!(side.corners[0][1] > 0.9 && side.corners[1][1] < 0.65);
}

#[test]
fn missing_models_for_the_layout_are_an_error() {
    let ended = Command::new(env!("CARGO_BIN_EXE_find-layout-paddleocr"))
        .args(["--models", "no-such-folder"])
        .arg(page())
        .output()
        .unwrap();
    assert_eq!(ended.status.code(), Some(1));
    assert!(ended.stdout.is_empty());
}

#[test]
#[ignore = "needs the models"]
fn it_finds_the_parts_of_a_page() {
    #[derive(Deserialize)]
    struct Found {
        parts: Vec<FoundPart>,
    }
    let ended = Command::new(env!("CARGO_BIN_EXE_find-layout-paddleocr"))
        .arg("--models")
        .arg(folder().join("../../text-models/files"))
        .arg(page())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&ended.stderr);
    assert!(ended.status.success(), "{stderr}");
    let found: Vec<Found> = serde_json::from_slice(&ended.stdout).unwrap();
    let parts = &found[0].parts;
    let has = |kind: LayoutKind| parts.iter().any(|part| part.kind == kind);
    assert!(has(LayoutKind::Title) && has(LayoutKind::Text), "{parts:?}");
    let is_a_part = |part: &FoundPart| part.left < part.right && part.top < part.bottom;
    assert!(parts.iter().all(is_a_part), "{parts:?}");
}
