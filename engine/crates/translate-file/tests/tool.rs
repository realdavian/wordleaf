//! The whole flow through the tool's library, with faults made to happen at named moments.
#![allow(clippy::unwrap_used)]

#[path = "../../file-formats/tests/support/small_files.rs"]
mod small_files;
#[path = "../../file-formats/tests/support/small_powerpoint_files.rs"]
#[allow(dead_code)]
mod small_powerpoint_files;
#[path = "../../file-formats/tests/support/small_word_files.rs"]
#[allow(dead_code)]
mod small_word_files;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use file_formats::{FileProblem, file_types};
use flows::Flow;
use storage::{JobStorage, Observer, UnitState};
use translate_file::{Done, NotDone, Request, STAND_INS, Translator, lines, translate_file};

use small_files::SMALL;

const RIPGREP: &str = include_str!("../../file-formats/tests/fixtures/ripgrep-16.0.0-README.md");
const THREE: &str = "one **two**\n\nthree\n\nfour [five](u)\n";

struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn file(&self, name: &str, content: &[u8]) -> PathBuf {
        let file = self.path(name);
        std::fs::write(&file, content).unwrap();
        file
    }

    /// A request for `file`, to be put beside it.
    fn request(&self, file: &Path, stand_in: &str) -> Request {
        Request {
            file: file.to_path_buf(),
            to: file.parent().unwrap().to_path_buf(),
            data: self.path("data"),
            translator: Translator::StandIn {
                name: stand_in.into(),
                from: "en".into(),
            },
            glossary: Default::default(),
            replace: false,
            requests_at_once: 4,
            units_per_request: 1,
            fonts: None,
            text_recogniser: None,
            layout_finder: None,
        }
    }

    fn jobs(&self) -> usize {
        JobStorage::open(&self.path("data"))
            .unwrap()
            .jobs()
            .unwrap()
            .len()
    }

    /// The names of what is in the folder, without the data folder.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.0.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != "data")
            .collect();
        names.sort();
        names
    }
}

fn quiet() -> Observer {
    Arc::new(|_| Ok(()))
}

fn run_observed(request: &Request, observer: Observer) -> Result<Done, NotDone> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(translate_file(request, observer))
}

fn run(request: &Request) -> Result<Done, NotDone> {
    run_observed(request, quiet())
}

fn done(request: &Request) -> Done {
    run(request).unwrap_or_else(|not_done| panic!("{not_done:?}"))
}

fn texts_of(content: &[u8]) -> usize {
    file_types()[0].reader.read(content).unwrap().len()
}

/// Fails with this kind of error the `time`-th time the moment comes.
fn failing_at(moment: &'static str, time: usize, kind: io::ErrorKind) -> Observer {
    let seen = AtomicUsize::new(0);
    Arc::new(move |at| {
        if at == moment && seen.fetch_add(1, Ordering::Relaxed) + 1 == time {
            return Err(io::Error::from(kind));
        }
        Ok(())
    })
}

/// Counts how often each moment comes.
fn counting(moment: &'static str) -> (Observer, Arc<AtomicUsize>) {
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    let observer = Arc::new(move |at: &str| {
        if at == moment {
            count.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    });
    (observer, seen)
}

#[test]
fn each_stand_in_translates_the_fixture_and_the_small_files() {
    for stand_in in STAND_INS {
        let folder = Folder::new();
        for (number, document) in std::iter::once(&RIPGREP).chain(SMALL).enumerate() {
            let file = folder.file(&format!("{number}.md"), document.as_bytes());
            let mut request = folder.request(&file, stand_in);
            request.units_per_request = 64;
            let loses_marks = [
                "drops-marks",
                "doubles-marks",
                "swaps-marks",
                "invents-marks",
                "says-nothing",
            ];
            let result = match run(&request) {
                Ok(done) => done,
                // The job runner fails a job in which no text at all could be translated, as it can be in a
                // small file when a translator goes on losing marks.
                Err(NotDone::Failed(why)) if loses_marks.contains(&stand_in) => {
                    assert!(
                        why.contains("could be done") && why.contains("mark"),
                        "{why}"
                    );
                    assert!(!folder.path(&format!("{number}.translated.md")).exists());
                    continue;
                }
                Err(not_done) => panic!("{stand_in} {number}: {not_done:?}"),
            };

            assert_eq!(result.file, folder.path(&format!("{number}.translated.md")));
            let written = std::fs::read(&result.file).unwrap();
            let kept = result.report.kept_original();
            assert_eq!(
                texts_of(&written),
                texts_of(document.as_bytes()),
                "{stand_in} {number}"
            );
            match stand_in {
                "unchanged" => assert_eq!(written, document.as_bytes(), "{number}"),
                // Only what no translator is asked for may be left.
                "well-behaved" => {
                    let reported = &result.report.reported;
                    let other = reported
                        .iter()
                        .find(|text| !text.reason.contains("not translated yet"));
                    assert_eq!(other, None, "{number}");
                }
                "says-nothing" => {
                    assert_eq!(written, document.as_bytes(), "{number}");
                    assert_eq!(kept, result.report.texts, "{number}");
                }
                _ => {}
            }
            assert_eq!(result.exit_code(), if kept == 0 { 0 } else { 3 });
        }
    }
}

#[test]
fn one_request_at_a_time_and_sixty_four_make_the_same_file_and_report() {
    for stand_in in ["well-behaved", "adds-line-breaks"] {
        let results: Vec<(Vec<u8>, Done)> = [1, 64]
            .into_iter()
            .map(|at_once| {
                let folder = Folder::new();
                let file = folder.file("a.md", RIPGREP.as_bytes());
                let mut request = folder.request(&file, stand_in);
                request.requests_at_once = at_once;
                let result = done(&request);
                (std::fs::read(&result.file).unwrap(), result)
            })
            .collect();

        assert_eq!(results[0].0, results[1].0, "{stand_in}");
        assert_eq!(results[0].1.report, results[1].1.report, "{stand_in}");
    }
}

#[test]
fn no_file_is_written_over_and_a_finished_job_is_not_done_again() {
    let folder = Folder::new();
    let file = folder.file("notes.md", THREE.as_bytes());
    folder.file("notes.translated.md", b"mine");
    let request = folder.request(&file, "well-behaved");

    let first = done(&request);

    assert_eq!(first.file, folder.path("notes.translated-2.md"));
    assert!(!first.went_on);
    let (observer, saved) = counting("saving unit");
    let second = run_observed(&request, observer).unwrap();
    // The same file is there already, so there is no other copy, and nothing was translated again.
    assert_eq!(second.file, first.file);
    assert!(second.went_on);
    assert_eq!(saved.load(Ordering::Relaxed), 0);
    assert_eq!(folder.jobs(), 1);
    assert_eq!(
        folder.names(),
        ["notes.md", "notes.translated-2.md", "notes.translated.md"]
    );

    // Named as the place to write to, the original stays as it is.
    let mut onto_original = request.clone();
    onto_original.to = file.clone();
    let third = done(&onto_original);
    assert_eq!(third.file, folder.path("notes-2.md"));
    assert_eq!(std::fs::read(&file).unwrap(), THREE.as_bytes());
    assert_eq!(
        std::fs::read(folder.path("notes.translated.md")).unwrap(),
        b"mine"
    );
}

#[test]
fn told_to_replace_it_writes_over_the_named_file() {
    let folder = Folder::new();
    let file = folder.file("notes.md", THREE.as_bytes());
    let mut request = folder.request(&file, "well-behaved");
    request.to = folder.file("old.md", b"old");
    request.replace = true;

    let result = done(&request);

    assert_eq!(result.file, folder.path("old.md"));
    assert_eq!(texts_of(&std::fs::read(result.file).unwrap()), 3);
    assert_eq!(folder.names(), ["notes.md", "old.md"]);
}

#[test]
fn replacing_is_refused_for_a_folder_which_names_no_file() {
    let folder = Folder::new();
    let file = folder.file("notes.md", THREE.as_bytes());
    folder.file("notes.translated.md", b"mine");
    let mut request = folder.request(&file, "well-behaved");
    request.replace = true;

    let refused = run(&request).unwrap_err();

    assert_eq!(
        refused,
        NotDone::Failed(
            "--replace writes over the file that --to names, and --to names a folder; give the file's \
             name."
                .into()
        )
    );
    assert_eq!(
        std::fs::read(folder.path("notes.translated.md")).unwrap(),
        b"mine"
    );
    assert!(!folder.path("data").exists());
}

#[test]
fn a_job_that_an_older_version_made_and_this_one_cannot_run_is_left_for_a_new_one() {
    let folder = Folder::new();
    let file = folder.file("notes.md", THREE.as_bytes());
    let request = folder.request(&file, "well-behaved");
    let first = done(&request);
    let storage = JobStorage::open(&folder.path("data")).unwrap();
    let job = storage.jobs().unwrap().remove(0);
    let mut flow = Flow::decode(&job.flow).unwrap();
    flow.steps[1].type_name = "translate as it was done before".into();
    storage.set_flow(&job.id, &flow.encode().unwrap()).unwrap();
    drop(storage);

    let second = done(&request);

    assert!(!second.went_on);
    assert_eq!(second.file, first.file);
    assert_eq!(folder.jobs(), 2);
}

#[test]
fn the_original_changed_while_it_is_translated_does_not_reach_the_job() {
    let folder = Folder::new();
    let file = folder.file("notes.md", THREE.as_bytes());
    let request = folder.request(&file, "unchanged");
    let changed = Mutex::new(file.clone());
    let observer: Observer = Arc::new(move |moment| {
        if moment == "unit saved" {
            std::fs::write(&*changed.lock().unwrap(), "quite another text\n")?;
        }
        Ok(())
    });

    let result = run_observed(&request, observer).unwrap();

    assert_eq!(std::fs::read(&result.file).unwrap(), THREE.as_bytes());
    // Run again, it is another file, with a job of its own.
    let again = done(&request);
    assert!(!again.went_on);
    assert_eq!(std::fs::read(again.file).unwrap(), b"quite another text\n");
    assert_eq!(folder.jobs(), 2);
}

#[test]
fn a_job_stopped_by_a_full_disk_goes_on_though_the_original_is_gone_or_elsewhere() {
    for moved in [false, true] {
        let folder = Folder::new();
        let file = folder.file("notes.md", THREE.as_bytes());
        let mut request = folder.request(&file, "unchanged");
        let stopped = run_observed(
            &request,
            failing_at("saving unit", 3, io::ErrorKind::StorageFull),
        );
        let Err(NotDone::Paused(why)) = stopped else {
            panic!("{stopped:?}");
        };
        assert_eq!(
            why,
            "The job isn't complete. The disk is full. Free some space, then resume. To resume, run \
             the same command again."
        );

        if moved {
            std::fs::rename(&file, folder.path("moved.md")).unwrap();
            request.file = folder.path("moved.md");
        } else {
            std::fs::remove_file(&file).unwrap();
        }
        let result = done(&request);

        assert!(result.went_on, "{moved}");
        assert_eq!(std::fs::read(result.file).unwrap(), THREE.as_bytes());
        assert_eq!(folder.jobs(), 1);
    }
}

#[test]
fn with_no_room_for_the_file_the_translation_is_kept_and_written_by_the_next_run() {
    let folder = Folder::new();
    let file = folder.file("notes.md", THREE.as_bytes());
    let request = folder.request(&file, "well-behaved");

    let stopped = run_observed(
        &request,
        failing_at("writing translated file", 1, io::ErrorKind::StorageFull),
    );

    let Err(NotDone::Paused(why)) = &stopped else {
        panic!("{stopped:?}");
    };
    assert!(
        why.starts_with("The translation is saved, but the file could not be written"),
        "{why}"
    );
    assert_eq!(stopped.unwrap_err().exit_code(), 4);
    // Neither a half-written file nor what it was written into is left.
    assert_eq!(folder.names(), ["notes.md"]);

    let (observer, saved) = counting("saving unit");
    let result = run_observed(&request, observer).unwrap();
    assert_eq!(saved.load(Ordering::Relaxed), 0);
    assert_eq!(folder.names(), ["notes.md", "notes.translated.md"]);
    assert_eq!(texts_of(&std::fs::read(result.file).unwrap()), 3);
}

#[cfg(unix)]
#[test]
fn with_no_right_to_write_there_the_next_run_can_write_it_elsewhere() {
    use std::os::unix::fs::PermissionsExt;

    let folder = Folder::new();
    let file = folder.file("notes.md", THREE.as_bytes());
    let locked = folder.path("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();
    let mut request = folder.request(&file, "unchanged");
    request.to = locked.clone();

    let stopped = run(&request);

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
    let Err(NotDone::Paused(why)) = stopped else {
        panic!("{stopped:?}");
    };
    assert!(why.contains("--to"), "{why}");
    request.to = folder.path("notes.copy.md");
    let result = done(&request);
    assert!(result.went_on);
    assert_eq!(std::fs::read(result.file).unwrap(), THREE.as_bytes());
}

#[test]
fn names_with_spaces_and_other_letters_and_windows_line_ends_stay() {
    let folder = Folder::new();
    let inside = folder.path("Über die Flüsse 报告");
    std::fs::create_dir(&inside).unwrap();
    let file = inside.join("my notes ünï.MD");
    std::fs::write(&file, "# Head\r\n\r\ntwo\r\nlines\r\n").unwrap();

    let result = done(&folder.request(&file, "well-behaved"));

    assert_eq!(result.file, inside.join("my notes ünï.translated.MD"));
    let written = std::fs::read_to_string(&result.file).unwrap();
    assert_eq!(written.matches("\r\n").count(), 3, "{written:?}");
    assert!(!written.contains("Head"), "{written:?}");
}

#[test]
fn a_file_or_place_that_cannot_be_used_is_said_in_one_sentence_and_makes_no_job() {
    let folder = Folder::new();
    let good = folder.file("good.md", b"one\n");
    let cases = [
        (folder.path("gone.md"), FileProblem::Missing.to_string()),
        (folder.file("empty.md", b""), FileProblem::Empty.to_string()),
        (
            folder.file("picture.md", b"\x89PNG\r\n\x1a\n\0\0"),
            FileProblem::NotText.to_string(),
        ),
        (
            folder.file("code.md", b"```\nonly code\n```\n"),
            FileProblem::NothingToTranslate.to_string(),
        ),
        (
            folder.file("a.pages", b"one\n"),
            FileProblem::UnknownType.to_string(),
        ),
    ];
    for (file, sentence) in cases {
        let failed = run(&folder.request(&file, "unchanged"));

        assert_eq!(failed, Err(NotDone::Failed(sentence)), "{file:?}");
    }
    // A name that ends like a folder's is not taken for a file's.
    for to in [
        folder.path("no such folder").join("out.md"),
        folder.path("no such folder").join(""),
    ] {
        let mut request = folder.request(&good, "unchanged");
        request.to = to;
        let Err(NotDone::Failed(why)) = run(&request) else {
            panic!("written into no folder");
        };
        assert!(why.starts_with("There is no folder"), "{why}");
    }
    let mut request = folder.request(&good, "quietly");
    request.translator = Translator::StandIn {
        name: "quietly".into(),
        from: "en".into(),
    };
    let Err(NotDone::Failed(why)) = run(&request) else {
        panic!("no such stand-in");
    };
    assert!(why.contains("well-behaved"), "{why}");
    assert_eq!(folder.jobs(), 0);
}

#[test]
fn a_data_folder_that_is_in_use_is_left_alone() {
    let folder = Folder::new();
    let file = folder.file("notes.md", THREE.as_bytes());
    let other = JobStorage::open(&folder.path("data")).unwrap();

    let failed = run(&folder.request(&file, "unchanged"));

    drop(other);
    let Err(NotDone::Failed(why)) = failed else {
        panic!("{failed:?}");
    };
    assert!(why.contains("Another translate-file"), "{why}");
}

#[test]
fn another_stand_in_is_other_work() {
    let folder = Folder::new();
    let file = folder.file("notes.md", THREE.as_bytes());
    done(&folder.request(&file, "unchanged"));

    let other = done(&folder.request(&file, "well-behaved"));

    assert!(!other.went_on);
    assert_eq!(other.file, folder.path("notes.translated-2.md"));
    assert_eq!(folder.jobs(), 2);
}

#[test]
fn the_end_is_told_in_lines_with_every_reported_text() {
    let folder = Folder::new();
    let file = folder.file("notes.md", b"# Head\n\none `code`\n\ntwo **bold**\n");

    let result = done(&folder.request(&file, "drops-marks"));

    let told = lines(&result);
    assert_eq!(told.len(), result.report.reported.len() + 1, "{told:?}");
    assert!(
        told[0].starts_with("text 2, paragraph 2, under “Head”: kept its original. "),
        "{told:?}"
    );
    let end = told.last().unwrap();
    assert!(end.starts_with("Translated "), "{end}");
    assert!(
        end.ends_with(&format!("The file is at {}", result.file.display())),
        "{end}"
    );
}

#[test]
fn words_that_are_not_translated_are_told_and_the_exit_code_says_so() {
    let folder = Folder::new();
    let menu = "<p align=\"center\">\nThese words are for you.\n</p>\n\nMore words here.\n";
    let file = folder.file("menu.md", menu.as_bytes());

    let result = done(&folder.request(&file, "well-behaved"));

    assert_eq!(result.exit_code(), 3);
    let told = lines(&result);
    assert_eq!(
        told[0],
        "HTML block 1, paragraph 1: kept its original. Its words are in a block of HTML, which is not \
         translated yet."
    );
    assert!(
        told[1].starts_with("Translated 1 of 2 texts, 1 kept their original."),
        "{told:?}"
    );

    // A file that is all such words gets its copy and its report, with nothing to ask a translator for.
    let only = b"<p>These words.</p>\n";
    let file = folder.file("only.md", only);

    let result = done(&folder.request(&file, "well-behaved"));

    assert_eq!(std::fs::read(&result.file).unwrap(), only);
    let report = &result.report;
    assert_eq!((report.texts, report.kept_original()), (1, 1));
    assert_eq!(result.exit_code(), 3);
}

#[test]
fn a_translation_that_lost_a_link_is_not_saved_and_the_text_can_be_tried_again() {
    let folder = Folder::new();
    let document = "See [the docs](d.md) now.\n\nTwo **words** here.\n\nPlain words.\n";
    let file = folder.file("a.md", document.as_bytes());

    let result = done(&folder.request(&file, "drops-marks"));

    let storage = JobStorage::open(&folder.path("data")).unwrap();
    let job = storage.jobs().unwrap()[0].id.clone();
    let list = storage.unit_list("translate", &job).unwrap().unwrap();
    let units: Vec<(bool, Option<String>)> = storage
        .units(&list)
        .unwrap()
        .into_iter()
        .map(|unit| (unit.state == UnitState::Skipped, unit.skip_reason))
        .collect();
    let lost_link = "The translation left out the link mark or broke it, so the original is kept.";
    // Losing bold is no reason to do without a translation.
    assert_eq!(
        units,
        [(true, Some(lost_link.into())), (false, None), (false, None)]
    );
    let reasons: Vec<&str> = result
        .report
        .reported
        .iter()
        .map(|text| text.reason.as_str())
        .collect();
    assert_eq!(
        reasons,
        [lost_link, "Translated, but the bold could not be kept."]
    );
    assert_eq!(result.exit_code(), 3);
}

#[test]
fn a_word_file_comes_out_as_a_word_file_also_when_the_job_was_stopped_in_between() {
    use small_word_files::{body, paragraph, part, run as words, word_file};
    let folder = Folder::new();
    let texts = ["One cat", "Two cats", "Three cats"].map(|text| paragraph(&words(text)));
    let header = paragraph(&words("All cats"));
    let content = word_file(&texts.concat(), &[("header1", "w:hdr", &header)]);
    let file = folder.file("Cats.docx", &content);
    let request = folder.request(&file, "well-behaved");
    let full = failing_at("saving unit", 3, io::ErrorKind::StorageFull);
    let stopped = run_observed(&request, full);
    assert!(matches!(stopped, Err(NotDone::Paused(_))), "{stopped:?}");

    let result = done(&request);

    assert!(result.went_on);
    assert_eq!(result.file.extension().unwrap(), "docx");
    let written = std::fs::read(&result.file).unwrap();
    assert_eq!(body(&written).matches("<w:p>").count(), 3);
    assert!(!body(&written).contains("cat"));
    assert!(!part(&written, "header1").contains("cat"));
    assert_eq!(std::fs::read(&file).unwrap(), content);
}

#[test]
fn a_presentation_comes_out_as_a_presentation_also_when_the_job_was_stopped_in_between() {
    use small_powerpoint_files::{paragraph, part, powerpoint_file, run as words, text_box};
    let folder = Folder::new();
    let slides = ["One cat", "Two cats", "Three cats"].map(|text| {
        text_box("", &paragraph(&words(text)))
            + &text_box(r#"type="ftr""#, &paragraph(&words("All cats")))
    });
    let content = powerpoint_file(&slides.each_ref().map(String::as_str), &[]);
    let file = folder.file("Cats.pptx", &content);
    let request = folder.request(&file, "well-behaved");
    let full = failing_at("saving unit", 3, io::ErrorKind::StorageFull);
    let stopped = run_observed(&request, full);
    assert!(matches!(stopped, Err(NotDone::Paused(_))), "{stopped:?}");

    let result = done(&request);

    assert!(result.went_on);
    assert_eq!(result.file.extension().unwrap(), "pptx");
    let written = std::fs::read(&result.file).unwrap();
    for number in 1..=3 {
        let slide = part(&written, &format!("slides/slide{number}"));
        assert_eq!(slide.matches("<a:p>").count(), 2);
        assert!(!slide.contains("cat"), "{slide}");
    }
    assert_eq!(std::fs::read(&file).unwrap(), content);
}
