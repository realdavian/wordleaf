//! The built tool as a real process, which is really killed.
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};

const TOOL: &str = env!("CARGO_BIN_EXE_translate-file");
const RIPGREP: &str = include_str!("../../file-formats/tests/fixtures/ripgrep-16.0.0-README.md");
const SMALL: &str = "# Head\n\n[To the head](#head), with **bold** words.\n\n- one `code`\n- two\n";

struct Work {
    folder: tempfile::TempDir,
    stand_in: &'static str,
    units_per_request: &'static str,
}

impl Work {
    fn new(document: &str, stand_in: &'static str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("doc.md"), document).unwrap();
        Self {
            folder,
            stand_in,
            units_per_request: "1",
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(TOOL);
        command
            .arg(self.folder.path().join("doc.md"))
            .arg("--to")
            .arg(self.folder.path())
            .arg("--data")
            .arg(self.folder.path().join("data"))
            .args(["--stand-in", self.stand_in])
            .args(["--units-per-request", self.units_per_request]);
        command
    }

    fn run(&self) -> Output {
        self.command().output().unwrap()
    }

    /// Starts it and waits until it stands at the `moment`-th named moment. `None` when it ended first.
    fn start_and_hold(&self, moment: usize) -> Option<Child> {
        let mut child = self
            .command()
            .args(["--stop-at-moment", &moment.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        if lines.any(|line| line.unwrap() == "waiting") {
            return Some(child);
        }
        let mut errors = String::new();
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut errors)
            .unwrap();
        child.wait().unwrap();
        assert_eq!(errors, "", "at moment {moment}");
        None
    }

    /// Kills it at the `moment`-th named moment. False when it came to its end before that.
    fn kill_at(&self, moment: usize) -> bool {
        let Some(mut child) = self.start_and_hold(moment) else {
            return false;
        };
        child.kill().unwrap();
        child.wait().unwrap();
        true
    }

    /// What was written, and every name in the folder but the data folder.
    fn written(&self) -> (Option<Vec<u8>>, Vec<String>) {
        let mut names: Vec<String> = std::fs::read_dir(self.folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != "data")
            .collect();
        names.sort();
        let file: PathBuf = self.folder.path().join("doc.translated.md");
        (std::fs::read(file).ok(), names)
    }
}

/// The exit code, the file that was written if one was, and the names in the folder.
type Ending = (Option<i32>, (Option<Vec<u8>>, Vec<String>));

/// How an undisturbed run ends.
fn reference(document: &str, stand_in: &'static str) -> Ending {
    let work = Work::new(document, stand_in);
    let output = work.run();
    (output.status.code(), work.written())
}

/// Kills a run at this moment, runs it again and checks that it ends as if nothing had happened.
fn ends_the_same_after_a_kill_at(moment: usize, work: &Work, expected: &Ending) -> bool {
    if !work.kill_at(moment) {
        return false;
    }
    let output = work.run();
    let said = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), expected.0, "moment {moment}: {said}");
    assert_eq!(work.written(), expected.1, "moment {moment}");
    true
}

#[test]
fn killed_at_every_named_moment_and_run_again_it_gives_the_same_file() {
    let expected = reference(SMALL, "well-behaved");
    assert_eq!(expected.0, Some(0));

    let moments = (1..)
        .take_while(|&moment| {
            ends_the_same_after_a_kill_at(moment, &Work::new(SMALL, "well-behaved"), &expected)
        })
        .count();

    println!("killed at each of {moments} named moments");
    // Making the job, three steps with their units, and the file itself.
    assert!(moments > 40, "{moments}");
}

#[test]
fn the_fixture_killed_here_and_there_and_run_again_gives_the_same_file() {
    let expected = reference(RIPGREP, "well-behaved");

    let mut kills = 0;
    for moment in [1, 3, 8, 13, 21, 55, 144, 233, 377, 610, 800, 987] {
        let work = Work::new(RIPGREP, "well-behaved");
        kills += usize::from(ends_the_same_after_a_kill_at(moment, &work, &expected));
    }

    println!("the fixture killed at {kills} named moments");
    assert!(kills >= 9, "{kills}");
}

#[test]
fn every_stand_in_killed_half_way_and_run_again_gives_the_same_file() {
    for stand_in in translate_file::STAND_INS {
        let expected = reference(SMALL, stand_in);
        let work = Work::new(SMALL, stand_in);

        assert!(
            ends_the_same_after_a_kill_at(30, &work, &expected),
            "{stand_in}"
        );
    }
}

#[test]
fn started_twice_at_once_the_second_says_so_and_the_first_is_not_disturbed() {
    let work = Work::new(SMALL, "well-behaved");
    let mut first = work.start_and_hold(30).unwrap();

    let second = work.run();

    assert_eq!(second.status.code(), Some(1));
    let said = String::from_utf8_lossy(&second.stdout);
    assert!(said.contains("Another translate-file"), "{said}");
    first.kill().unwrap();
    first.wait().unwrap();
    let third = work.run();
    assert_eq!(third.status.code(), Some(0));
    assert_eq!(work.written(), reference(SMALL, "well-behaved").1);
}

#[test]
fn arguments_that_are_wrong_are_told_apart_from_work_that_failed() {
    let output = Command::new(TOOL).arg("doc.md").output().unwrap();

    assert_eq!(output.status.code(), Some(2));
}
