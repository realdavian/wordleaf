//! Saved jobs and units through the public side.
// This file holds only tests, so its helpers may unwrap as the tests do.
#![allow(clippy::unwrap_used)]

mod support;

use storage::{
    JobId, JobState, JobStorage, ListedUnit, StepRecord, StoredResult, UnitFailures, UnitState,
};
use support::{Fault, TestFolder, files_named, keys, list, listed, make_job, step, was_injected};

fn states(storage: &JobStorage, job: &JobId) -> Vec<UnitState> {
    storage
        .units(&step(job))
        .unwrap()
        .into_iter()
        .map(|unit| unit.state)
        .collect()
}

/// A job with these units, waiting.
fn job_with(storage: &JobStorage, folder: &TestFolder, units: &[&str]) -> JobId {
    let job = make_job(storage, folder).unwrap();
    storage.add_units(&listed(units), &step(&job)).unwrap();
    job
}

fn start(storage: &JobStorage, job: &JobId, unit: &str) {
    storage
        .start_units(&keys(&[unit]), &step(job), 0, "{}", "", false)
        .unwrap();
}

/// Writes `text` where a step would and hands it over as the unit's file.
fn finish_file(storage: &JobStorage, job: &JobId, unit: &str, text: &str, name: &str) {
    start(storage, job, unit);
    let written = storage.fresh_temporary_folder(job).unwrap().join("out");
    std::fs::write(&written, text).unwrap();
    storage
        .finish_unit_with_file(unit, &step(job), &written, name, b"", None)
        .unwrap();
}

fn file_of(storage: &JobStorage, job: &JobId, unit: &str) -> (std::path::PathBuf, String) {
    match storage.stored(unit, &step(job)).unwrap() {
        Some(StoredResult::File { path, name, .. }) => (path, name),
        other => panic!("no file saved: {other:?}"),
    }
}

#[test]
fn a_job_keeps_its_own_copy_of_the_source() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();

    let id = make_job(&storage, &folder).unwrap();
    std::fs::remove_file(folder.path().join("paper.txt")).unwrap();

    let job = storage.job(&id).unwrap().unwrap();
    assert_eq!(job.state, JobState::Queued);
    assert_eq!(
        (job.source_language.as_str(), job.target_language.as_str()),
        ("en", "zh")
    );
    assert_eq!(
        std::fs::read(storage.source_file(&job)).unwrap(),
        b"source text"
    );
    assert_eq!(job.source_digest.len(), 64);
    let ids: Vec<JobId> = storage
        .jobs()
        .unwrap()
        .into_iter()
        .map(|job| job.id)
        .collect();
    assert_eq!(ids, [id]);
}

#[test]
fn a_job_says_when_it_was_made_and_where_its_file_went() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = make_job(&storage, &folder).unwrap();
    let made = storage.job(&id).unwrap().unwrap();
    // Some time after this was written, and not in the far future.
    assert!((1_798_000_000..4_000_000_000).contains(&made.made_at));
    assert_eq!(made.output, None);

    let file = folder.path().join("Übersetzung.md");
    storage.set_output(&id, Some(&file)).unwrap();
    assert_eq!(storage.job(&id).unwrap().unwrap().output, Some(file));
    storage.set_output(&id, None).unwrap();
    assert_eq!(storage.job(&id).unwrap().unwrap().output, None);
}

#[test]
fn a_source_that_cannot_be_copied_leaves_no_job_behind() {
    let (folder, fault) = (TestFolder::new(), Fault::default());
    let storage = fault.open(&folder).unwrap();
    fault.arm("writing source copy");

    was_injected(make_job(&storage, &folder));

    assert!(storage.jobs().unwrap().is_empty());
    assert!(folder.job_folders().is_empty());
}

#[test]
fn deleting_a_job_removes_every_file_and_row() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = job_with(&storage, &folder, &["a"]);

    storage.delete_job(&id).unwrap();

    assert!(storage.jobs().unwrap().is_empty());
    assert!(storage.units(&step(&id)).unwrap().is_empty());
    assert!(folder.job_folders().is_empty());
}

#[test]
fn a_job_that_cannot_be_removed_now_is_hidden_and_removed_at_the_next_start() {
    let (folder, fault) = (TestFolder::new(), Fault::default());
    let storage = fault.open(&folder).unwrap();
    let id = make_job(&storage, &folder).unwrap();
    // As on Windows when another program has one of its files open.
    fault.arm_with("removing job", std::io::ErrorKind::PermissionDenied);

    assert!(storage.delete_job(&id).is_err());

    assert!(storage.jobs().unwrap().is_empty());
    assert_eq!(folder.job_folders().len(), 1);
    drop(storage);
    JobStorage::open(&folder.data()).unwrap();
    assert!(folder.job_folders().is_empty());
}

#[test]
fn a_job_whose_making_or_deleting_was_cut_short_is_removed_at_the_next_start() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let half_made = make_job(&storage, &folder).unwrap();
    let whole = make_job(&storage, &folder).unwrap();
    drop(storage);
    folder
        .database()
        .execute(
            "UPDATE job SET incomplete = 1 WHERE id = ?1",
            [half_made.to_string()],
        )
        .unwrap();

    let reopened = JobStorage::open(&folder.data()).unwrap();

    let ids: Vec<JobId> = reopened
        .jobs()
        .unwrap()
        .into_iter()
        .map(|job| job.id)
        .collect();
    assert_eq!(ids, std::slice::from_ref(&whole));
    assert_eq!(folder.job_folders(), [whole.to_string()]);
}

#[test]
fn finished_units_and_their_results_are_there_after_reopening() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = job_with(&storage, &folder, &["b", "a"]);
    start(&storage, &id, "b");
    storage.finish_unit("b", &step(&id), b"B", None).unwrap();
    drop(storage);

    let reopened = JobStorage::open(&folder.data()).unwrap();

    let units = reopened.units(&step(&id)).unwrap();
    assert_eq!(
        units
            .iter()
            .map(|unit| unit.key.as_str())
            .collect::<Vec<_>>(),
        ["b", "a"]
    );
    assert_eq!(
        states(&reopened, &id),
        [UnitState::Done, UnitState::Pending]
    );
    assert_eq!(
        reopened.stored("b", &step(&id)).unwrap(),
        Some(StoredResult::Result(b"B".to_vec()))
    );
    assert_eq!(reopened.stored("a", &step(&id)).unwrap(), None);
}

#[test]
fn a_unit_is_never_marked_finished_without_its_result() {
    let (folder, fault) = (TestFolder::new(), Fault::default());
    let storage = fault.open(&folder).unwrap();
    let id = job_with(&storage, &folder, &["a"]);
    start(&storage, &id, "a");
    fault.arm("saving unit");

    was_injected(storage.finish_unit("a", &step(&id), b"A", None));

    assert_eq!(states(&storage, &id), [UnitState::Running]);
    assert_eq!(storage.stored("a", &step(&id)).unwrap(), None);
}

#[test]
fn the_database_itself_refuses_a_finished_unit_without_a_result() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    job_with(&storage, &folder, &["a"]);
    drop(storage);

    let refused = folder
        .database()
        .execute("UPDATE unit SET state = 'done'", []);

    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("CHECK constraint failed")
    );
}

#[test]
fn the_first_saved_result_of_a_unit_stands() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = job_with(&storage, &folder, &["a"]);
    start(&storage, &id, "a");
    storage
        .finish_unit("a", &step(&id), b"first", None)
        .unwrap();

    assert!(
        storage
            .finish_unit("a", &step(&id), b"second", None)
            .is_err()
    );

    assert_eq!(
        storage.stored("a", &step(&id)).unwrap(),
        Some(StoredResult::Result(b"first".to_vec()))
    );
}

#[test]
fn the_digest_of_a_step_changes_with_its_results_only() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = make_job(&storage, &folder).unwrap();
    for (fingerprint, result) in [("f1", "same"), ("f2", "same"), ("f3", "other")] {
        let list = list(&id, fingerprint);
        storage.add_units(&listed(&["a"]), &list).unwrap();
        storage
            .start_units(&keys(&["a"]), &list, 0, "{}", "", false)
            .unwrap();
        storage
            .finish_unit("a", &list, result.as_bytes(), None)
            .unwrap();
    }
    let digests: Vec<String> = ["f1", "f2", "f3"]
        .iter()
        .map(|f| storage.digest(&list(&id, f)).unwrap())
        .collect();

    assert_eq!(digests[0], digests[1]);
    assert_ne!(digests[0], digests[2]);
}

#[test]
fn a_file_result_appears_only_complete_and_is_noticed_when_it_goes_missing() {
    let (folder, fault) = (TestFolder::new(), Fault::default());
    let storage = fault.open(&folder).unwrap();
    let id = job_with(&storage, &folder, &["a"]);
    start(&storage, &id, "a");
    let written = storage.fresh_temporary_folder(&id).unwrap().join("out.pdf");
    std::fs::write(&written, "pages").unwrap();
    fault.arm("writing output file");

    was_injected(storage.finish_unit_with_file("a", &step(&id), &written, "out.pdf", b"", None));
    assert_eq!(storage.stored("a", &step(&id)).unwrap(), None);
    assert_eq!(
        files_named(&folder.data(), "out.pdf"),
        std::slice::from_ref(&written)
    );

    fault.disarm();
    storage
        .finish_unit_with_file("a", &step(&id), &written, "out.pdf", b"", None)
        .unwrap();

    let (file, _) = file_of(&storage, &id, "a");
    assert_eq!(std::fs::read(&file).unwrap(), b"pages");
    assert_eq!(
        storage.reset_units_with_missing_files(&step(&id)).unwrap(),
        0
    );

    std::fs::write(&file, "cut").unwrap();
    assert_eq!(
        storage.reset_units_with_missing_files(&step(&id)).unwrap(),
        1
    );
    assert_eq!(states(&storage, &id), [UnitState::Pending]);

    finish_file(&storage, &id, "a", "pages", "out.pdf");
    std::fs::remove_file(file_of(&storage, &id, "a").0).unwrap();
    assert_eq!(
        storage.reset_units_with_missing_files(&step(&id)).unwrap(),
        1
    );
}

#[test]
fn a_file_result_keeps_the_data_handed_over_with_it_and_counts_it_as_part_of_the_result() {
    let (folder, fault) = (TestFolder::new(), Fault::default());
    let storage = fault.open(&folder).unwrap();
    let digests: Vec<String> = [&b"two parts kept"[..], b"none kept", b""]
        .into_iter()
        .map(|data| {
            let id = job_with(&storage, &folder, &["a"]);
            start(&storage, &id, "a");
            let written = storage.fresh_temporary_folder(&id).unwrap().join("out");
            std::fs::write(&written, "pages").unwrap();
            storage
                .finish_unit_with_file("a", &step(&id), &written, "out.md", data, None)
                .unwrap();

            let Some(StoredResult::File {
                path, data: kept, ..
            }) = storage.stored("a", &step(&id)).unwrap()
            else {
                panic!("no file saved");
            };
            assert_eq!(std::fs::read(path).unwrap(), b"pages");
            assert_eq!(kept, data);
            storage.digest(&step(&id)).unwrap()
        })
        .collect();

    // The same file with other data about it is another result.
    assert_ne!(digests[0], digests[1]);
    assert_ne!(digests[1], digests[2]);
}

#[test]
fn every_output_folder_that_no_unit_names_is_removed() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = job_with(&storage, &folder, &["a"]);
    // A name that looks like a half-written file, though it is a finished one.
    finish_file(&storage, &id, "a", "kept", "report.writing");
    let outputs = folder.data().join("jobs").join(id.as_str()).join("outputs");
    // What a death leaves behind: a file half written, and a complete one that was never saved.
    let left = [
        outputs.join("0123").join("report.pdf.writing"),
        outputs.join("4567").join("report.pdf"),
    ];
    for file in &left {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "left").unwrap();
    }

    storage.remove_unnamed_outputs(&id).unwrap();

    for file in &left {
        assert!(!file.parent().unwrap().exists(), "{}", file.display());
    }
    assert_eq!(
        std::fs::read_to_string(file_of(&storage, &id, "a").0).unwrap(),
        "kept"
    );
    // A job that has written nothing yet has nothing to remove.
    let other = make_job(&storage, &folder).unwrap();
    storage.remove_unnamed_outputs(&other).unwrap();
}

#[test]
fn units_that_name_their_files_alike_keep_their_own() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    // Names that differ only in case are one name on Windows and on the Mac.
    let id = job_with(&storage, &folder, &["a", "b", "c"]);
    finish_file(&storage, &id, "a", "a", "page.png");
    finish_file(&storage, &id, "b", "b", "page.png");
    finish_file(&storage, &id, "c", "c", "PAGE.png");

    for unit in ["a", "b", "c"] {
        assert_eq!(
            std::fs::read(file_of(&storage, &id, unit).0).unwrap(),
            unit.as_bytes()
        );
    }
}

#[test]
fn a_name_for_people_is_kept_and_the_file_gets_a_name_every_system_takes() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = job_with(&storage, &folder, &["a"]);
    let title = "CON: \"Results\" 2024/25?.pdf";

    finish_file(&storage, &id, "a", "x", title);

    let (path, name) = file_of(&storage, &id, "a");
    assert_eq!(name, title);
    assert_eq!(path.file_name().unwrap(), "CON_ _Results_ 2024_25_.pdf");
    assert_eq!(std::fs::read(path).unwrap(), b"x");
}

#[test]
fn a_file_name_that_points_elsewhere_stays_inside_the_jobs_outputs() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    for name in ["../escape", "a/b", "a\\b", "", ".."] {
        let id = job_with(&storage, &folder, &["a"]);

        finish_file(&storage, &id, "a", "x", name);

        let (path, _) = file_of(&storage, &id, "a");
        let outputs = folder
            .data()
            .join("jobs")
            .join(id.to_string())
            .join("outputs");
        assert_eq!(path.parent().unwrap().parent().unwrap(), outputs, "{name}");
        assert_eq!(std::fs::read(path).unwrap(), b"x");
    }
}

#[test]
fn a_job_works_in_a_folder_with_a_path_longer_than_windows_allows_by_itself() {
    let folder = TestFolder::new();
    let mut data = folder.data();
    for _ in 0..7 {
        data.push("a folder with a long name for people");
    }
    assert!(data.as_os_str().len() > 260);
    let storage = JobStorage::open(&data).unwrap();
    let id = job_with(&storage, &folder, &["a"]);
    finish_file(
        &storage,
        &id,
        "a",
        "x",
        &format!("{}.pdf", "long title ".repeat(30)),
    );
    drop(storage);

    let reopened = JobStorage::open(&data).unwrap();

    let (path, _) = file_of(&reopened, &id, "a");
    assert_eq!(std::fs::read(path).unwrap(), b"x");
    reopened.delete_job(&id).unwrap();
}

#[test]
fn only_unfinished_units_tried_with_other_settings_start_again() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = job_with(&storage, &folder, &["done", "skipped", "same", "new"]);
    for (unit, with) in [("done", "A"), ("skipped", "A"), ("same", "B")] {
        storage
            .start_units(
                &keys(&[unit]),
                &step(&id),
                0,
                with,
                &format!("engine {with}"),
                false,
            )
            .unwrap();
    }
    storage.finish_unit("done", &step(&id), b"", None).unwrap();
    storage.skip_unit("skipped", &step(&id), "r").unwrap();
    storage.skip_unit("same", &step(&id), "r").unwrap();

    assert_eq!(
        storage
            .forget_attempts_made_with_other_settings("B", &step(&id))
            .unwrap(),
        1
    );

    assert_eq!(
        states(&storage, &id),
        [
            UnitState::Done,
            UnitState::Pending,
            UnitState::Skipped,
            UnitState::Pending
        ]
    );
    let made: Vec<Option<String>> = storage
        .units(&step(&id))
        .unwrap()
        .into_iter()
        .map(|unit| unit.made_by)
        .collect();
    assert_eq!(
        made,
        [Some("engine A".into()), None, Some("engine B".into()), None]
    );
    let shares = storage.finished_by_maker(&step(&id)).unwrap();
    assert_eq!(
        shares.iter().map(|share| share.units).collect::<Vec<_>>(),
        [1]
    );
}

#[test]
fn what_is_held_against_a_unit_is_kept_until_it_is_done_or_tried_anew() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = job_with(&storage, &folder, &["a", "b", "c", "d"]);
    let list = step(&id);
    let held = UnitFailures {
        counted: 2,
        unproven: 1,
        was_refused: true,
        reason: "400".into(),
    };
    for unit in ["a", "b", "c"] {
        start(&storage, &id, unit);
        storage.save_failures(unit, &held, &list).unwrap();
    }
    storage.release_units(&id).unwrap();
    drop(storage);

    let storage = JobStorage::open(&folder.data()).unwrap();
    let failures = || {
        let units = storage.units(&list).unwrap().into_iter();
        units.map(|unit| unit.failures).collect::<Vec<_>>()
    };
    let nothing = UnitFailures::default();
    assert_eq!(
        failures(),
        [held.clone(), held.clone(), held.clone(), nothing.clone()]
    );

    start(&storage, &id, "a");
    storage.finish_unit("a", &list, b"", None).unwrap();
    assert_eq!(failures()[..2], [nothing.clone(), held]);

    // One that is skipped, and one that waits.
    storage.skip_unit("b", &list, "400").unwrap();
    storage.unskip_units(&list).unwrap();
    assert_eq!(failures(), vec![nothing; 4]);
}

#[test]
fn a_unit_marked_as_suspect_stays_so_until_it_is_done() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = job_with(&storage, &folder, &["a", "b"]);
    let list = step(&id);
    let marks = || {
        let units = storage.units(&list).unwrap().into_iter();
        units
            .map(|unit| (unit.is_suspect, unit.goes_singly))
            .collect::<Vec<_>>()
    };

    storage.mark_as_suspect("a", true, &list).unwrap();
    storage.mark_as_suspect("b", false, &list).unwrap();
    assert_eq!(marks(), [(true, true), (true, false)]);
    // Marked again in company, it still goes in a request of its own.
    storage.mark_as_suspect("a", false, &list).unwrap();
    assert_eq!(marks()[0], (true, true));

    start(&storage, &id, "a");
    storage.finish_unit("a", &list, b"", None).unwrap();
    assert_eq!(marks(), [(false, false), (true, false)]);
}

#[test]
fn the_units_that_count_for_a_step_are_those_of_its_latest_run() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = make_job(&storage, &folder).unwrap();
    assert_eq!(storage.unit_list("read", &id).unwrap(), None);

    let mut record = StepRecord {
        fingerprint: "f1".into(),
        generation: 0,
        load_reductions: 0,
        changeable_settings: "{}".into(),
    };
    storage.save_step_record(&record, "read", &id).unwrap();
    record.fingerprint = "f2".into();
    storage.save_step_record(&record, "read", &id).unwrap();
    storage.set_load_reductions(3, "read", &id).unwrap();
    storage
        .increase_generation(&keys(&["read", "never run"]), &id)
        .unwrap();

    assert_eq!(
        storage.unit_list("read", &id).unwrap().unwrap().fingerprint,
        "f2"
    );
    let saved = storage.step_record("read", &id).unwrap().unwrap();
    assert_eq!((saved.load_reductions, saved.generation), (3, 1));
}

#[test]
fn a_units_size_and_section_are_kept() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = make_job(&storage, &folder).unwrap();
    let unit = ListedUnit {
        key: "a".into(),
        size: 1200,
        section: 3,
    };
    storage.add_units(&[unit], &step(&id)).unwrap();
    drop(storage);

    let saved = JobStorage::open(&folder.data())
        .unwrap()
        .units(&step(&id))
        .unwrap();

    assert_eq!((saved[0].size, saved[0].section), (1200, 3));
}

#[test]
fn skipped_units_can_be_put_back_to_be_tried_again_and_keep_their_reason() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = job_with(&storage, &folder, &["done", "skipped"]);
    start(&storage, &id, "done");
    storage.finish_unit("done", &step(&id), b"", None).unwrap();
    storage
        .skip_unit("skipped", &step(&id), "too long")
        .unwrap();

    storage.unskip_units(&step(&id)).unwrap();

    assert_eq!(states(&storage, &id), [UnitState::Done, UnitState::Pending]);
    let unit = &storage.units(&step(&id)).unwrap()[1];
    assert_eq!(unit.skip_reason.as_deref(), Some("too long"));
}

/// What another try was made of is remembered until it is done, so that it can be skipped again rather than
/// leave a finished job unfinished.
#[test]
fn nothing_of_a_deleted_jobs_text_stays_in_the_database_files() {
    const WORDS: &str = "words-of-the-document";
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = job_with(&storage, &folder, &["a", "b"]);
    start(&storage, &id, "a");
    // Large enough to spill over into pages of its own.
    let text = WORDS.repeat(2_000);
    storage
        .finish_unit("a", &step(&id), text.as_bytes(), None)
        .unwrap();
    storage.skip_unit("b", &step(&id), WORDS).unwrap();
    let holds_the_words = |name: &str| {
        let bytes = std::fs::read(folder.data().join(name)).unwrap_or_default();
        bytes
            .windows(WORDS.len())
            .any(|part| part == WORDS.as_bytes())
    };
    assert!(holds_the_words("app.db-wal"));

    storage.delete_job(&id).unwrap();

    assert!(!holds_the_words("app.db") && !holds_the_words("app.db-wal"));
    let log = std::fs::metadata(folder.data().join("app.db-wal")).unwrap();
    assert_eq!(log.len(), 0);
}
