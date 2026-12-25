//! The built tool with a model of the user's own, at a service on this computer.
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use stand_in_translators::{Reaction, StandInService, in_capitals};

const DOCUMENT: &str =
    "# Head\n\n[To the head](#head), with **bold** words.\n\n- one `code`\n- two\n";

/// Runs the tool with this key, and gives its exit code and what it said.
fn run(folder: &Path, service: &str, key: Option<&str>) -> (Option<i32>, String) {
    run_with(folder, service, key, None)
}

fn run_with(
    folder: &Path,
    service: &str,
    key: Option<&str>,
    glossary: Option<&str>,
) -> (Option<i32>, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_translate-file"));
    command
        .arg(folder.join("doc.md"))
        .arg("--to")
        .arg(folder)
        .arg("--data")
        .arg(folder.join("data"))
        .args(["--service", service, "--service-model", "m", "--into", "sv"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    if key.is_some() {
        command.arg("--key-from-input");
    }
    if let Some(glossary) = glossary {
        let file = folder.join("glossary.txt");
        std::fs::write(&file, glossary).unwrap();
        command.arg("--glossary").arg(file);
    }
    let mut child = command.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(key.unwrap_or_default().as_bytes()).unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    (output.status.code(), said)
}

fn folder() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("doc.md"), DOCUMENT).unwrap();
    folder
}

/// Whether any file under `folder` holds these bytes.
fn holds(folder: &Path, bytes: &[u8]) -> bool {
    std::fs::read_dir(folder).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        if path.is_dir() {
            return holds(&path, bytes);
        }
        let content = std::fs::read(&path).unwrap();
        content.windows(bytes.len()).any(|part| part == bytes)
    })
}

#[test]
fn a_refused_key_pauses_the_job_and_the_right_one_goes_on_with_it() {
    let folder = folder();
    let service = StandInService::start(|asked| match asked.key.as_deref() {
        Some("sk-right") => Reaction::Says(in_capitals(asked.prompt())),
        _ => Reaction::Sends(
            401,
            "",
            r#"{"error":{"message":"Authentication Fails"}}"#.into(),
        ),
    })
    .unwrap();

    let (code, said) = run(folder.path(), &service.address(), Some("sk-wrong\n"));
    assert_eq!(code, Some(4), "{said}");
    assert!(
        said.contains("refused the key. Check the key, then resume."),
        "{said}"
    );
    // Two go side by side on this computer.
    assert_eq!(service.asked().len(), 2, "nothing more is sent");

    let (code, said) = run(folder.path(), &service.address(), Some("sk-right\n"));
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("Went on from the job started earlier."),
        "{said}"
    );
    assert!(said.contains("tokens there and"), "{said}");
    let written = std::fs::read_to_string(folder.path().join("doc.translated.md")).unwrap();
    assert!(
        written.contains("with **BOLD** words".to_uppercase().as_str()),
        "{written}"
    );
    assert!(!holds(folder.path(), b"sk-right") && !holds(folder.path(), b"sk-wrong"));
}

#[test]
fn what_cannot_work_is_said_before_anything_is_sent() {
    let folder = folder();
    for (service, key, expected) in [
        ("api.example.com", None, "not the address of a service"),
        ("http://api.example.com", None, "not secure"),
        ("https://api.example.com", Some(" "), "is not a key"),
    ] {
        let (code, said) = run(folder.path(), service, key);
        assert_eq!(code, Some(1), "{service}: {said}");
        assert!(said.contains(expected), "{service}: {said}");
    }
}

#[test]
fn naming_a_service_elsewhere_is_the_permission_to_send_there() {
    let folder = folder();

    let (code, said) = run(folder.path(), "https://nothing.invalid", Some("sk-1"));

    assert_eq!(code, Some(4), "{said}");
    assert!(
        said.contains("The text of the file goes to nothing.invalid"),
        "{said}"
    );
    assert!(
        said.contains("nothing.invalid cannot be reached."),
        "{said}"
    );
}

#[test]
fn a_program_that_is_not_running_pauses_the_job() {
    let folder = folder();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();

    let (code, said) = run(folder.path(), &format!("http://localhost:{port}/v1"), None);

    assert_eq!(code, Some(4), "{said}");
    assert!(
        said.contains("Is the program with the model running?"),
        "{said}"
    );
}

#[test]
fn a_glossary_goes_with_the_text_and_another_one_starts_anew() {
    let folder = folder();
    let service =
        StandInService::start(|asked| Reaction::Says(in_capitals(asked.prompt()))).unwrap();
    let run = |glossary| run_with(folder.path(), &service.address(), None, Some(glossary));

    let (code, said) = run("bold = djärv\nwords = WORDS\nabsent = borta\n");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains(
            "worth checking. The glossary has \"djärv\" for \"bold\", and it is not there."
        ),
        "{said}"
    );
    assert!(
        said.contains("Translated 4 of 4 texts, 1 worth checking."),
        "{said}"
    );
    let asked = service.asked();
    let with = |term: &str| asked.iter().filter(|a| a.prompt().contains(term)).count();
    assert_eq!((with("- bold = djärv"), with("borta")), (2, 0));

    let (_, said) = run("bold = djärv\nwords = WORDS\nabsent = borta\n");
    assert!(said.contains("Went on from the job"), "{said}");
    assert_eq!(service.asked().len(), asked.len());

    let (code, said) = run("bold = BOLD");
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("Went on") && !said.contains("worth checking"));

    let (code, said) = run("= djärv");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("Line 1 of the glossary"), "{said}");
}
