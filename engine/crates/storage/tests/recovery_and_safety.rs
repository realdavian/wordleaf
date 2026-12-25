//! What a start finds after a death, and what is never damaged.
// This file holds only tests, so its helpers may unwrap as the tests do.
#![allow(clippy::unwrap_used)]

mod support;

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use storage::{JobId, JobState, JobStorage, Observer, StorageError, UnitRecord, UnitState};
use support::{Fault, TestFolder, keys, listed, make_job, step, was_injected};

fn job_with_units(folder: &TestFolder, units: &[&str]) -> JobId {
    let storage = JobStorage::open(&folder.data()).unwrap();
    let id = make_job(&storage, folder).unwrap();
    storage.add_units(&listed(units), &step(&id)).unwrap();
    id
}

/// Opens, puts the given requests in flight together, and drops the storage as a process that dies would.
fn die_with_requests(folder: &TestFolder, requests: &[&[&str]], job: &JobId) {
    let storage = JobStorage::open(&folder.data()).unwrap();
    for (number, units) in (0..).zip(requests) {
        storage
            .start_units(&keys(units), &step(job), number, "{}", "", false)
            .unwrap();
    }
    storage
        .set_state(job, JobState::Running, None, None)
        .unwrap();
}

/// The same with one request.
fn die_while_running(folder: &TestFolder, units: &[&str], job: &JobId) {
    die_with_requests(folder, &[units], job);
}

fn units(storage: &JobStorage, job: &JobId) -> Vec<UnitRecord> {
    storage.units(&step(job)).unwrap()
}

#[test]
fn a_job_still_marked_running_becomes_interrupted() {
    let folder = TestFolder::new();
    let id = job_with_units(&folder, &["a"]);
    die_while_running(&folder, &["a"], &id);

    let storage = JobStorage::open(&folder.data()).unwrap();

    assert_eq!(
        storage.job(&id).unwrap().unwrap().state,
        JobState::Interrupted
    );
    assert_eq!(units(&storage, &id)[0].state, UnitState::Pending);
}

/// Each unit's marks after a death: is it a suspect, does it go by itself from now on, and its count.
fn marks(folder: &TestFolder, job: &JobId) -> Vec<(bool, bool, u32)> {
    let storage = JobStorage::open(&folder.data()).unwrap();
    units(&storage, job)
        .iter()
        .map(|unit| (unit.is_suspect, unit.goes_singly, unit.deaths))
        .collect()
}

#[test]
fn a_death_with_several_requests_in_flight_counts_against_no_unit() {
    let folder = TestFolder::new();
    let id = job_with_units(&folder, &["a", "b", "c", "waiting"]);
    die_with_requests(&folder, &[&["a"], &["b", "c"]], &id);

    assert_eq!(
        marks(&folder, &id),
        [
            (true, false, 0),
            (true, false, 0),
            (true, false, 0),
            (false, false, 0)
        ]
    );
}

#[test]
fn a_request_of_several_units_that_dies_alone_twice_sends_them_one_by_one_from_then_on() {
    let folder = TestFolder::new();
    let id = job_with_units(&folder, &["a", "b"]);
    die_while_running(&folder, &["a", "b"], &id);
    // The app was most likely just closed.
    assert_eq!(marks(&folder, &id), [(true, false, 0), (true, false, 0)]);

    die_while_running(&folder, &["a", "b"], &id);
    assert_eq!(marks(&folder, &id), [(true, true, 0), (true, true, 0)]);
}

#[test]
fn a_death_of_one_unit_alone_in_flight_is_counted() {
    let folder = TestFolder::new();
    let id = job_with_units(&folder, &["a"]);
    die_while_running(&folder, &["a"], &id);
    die_while_running(&folder, &["a"], &id);

    assert_eq!(marks(&folder, &id), [(true, false, 2)]);
}

#[test]
fn a_request_that_ended_gives_back_its_own_units_only() {
    let folder = TestFolder::new();
    let id = job_with_units(&folder, &["a", "b"]);
    let storage = JobStorage::open(&folder.data()).unwrap();
    for (number, unit) in [(7, "a"), (8, "b")] {
        storage
            .start_units(&keys(&[unit]), &step(&id), number, "{}", "", false)
            .unwrap();
    }

    storage.release_request(7, &step(&id)).unwrap();

    let states: Vec<UnitState> = units(&storage, &id).iter().map(|u| u.state).collect();
    assert_eq!(states, [UnitState::Pending, UnitState::Running]);
}

#[test]
fn a_death_is_counted_once_even_if_the_next_start_dies_while_recovering() {
    let (folder, fault) = (TestFolder::new(), Fault::default());
    let id = job_with_units(&folder, &["a"]);
    die_while_running(&folder, &["a"], &id);
    fault.arm("recovering");
    was_injected(fault.open(&folder).map(drop));
    fault.arm("recovered");
    was_injected(fault.open(&folder).map(drop));

    let storage = JobStorage::open(&folder.data()).unwrap();

    assert_eq!(units(&storage, &id)[0].deaths, 1);
}

#[test]
fn released_units_are_not_blamed() {
    let folder = TestFolder::new();
    let id = job_with_units(&folder, &["a"]);
    let storage = JobStorage::open(&folder.data()).unwrap();
    storage
        .start_units(&keys(&["a"]), &step(&id), 0, "{}", "", false)
        .unwrap();

    storage.release_units(&id).unwrap();

    let unit = &units(&storage, &id)[0];
    assert_eq!(
        (unit.state, unit.deaths, unit.is_suspect),
        (UnitState::Pending, 0, false)
    );
}

#[test]
fn a_second_copy_of_the_app_cannot_open_the_same_jobs() {
    let folder = TestFolder::new();
    let first = JobStorage::open(&folder.data()).unwrap();

    assert!(matches!(
        JobStorage::open(&folder.data()),
        Err(StorageError::AlreadyOpen)
    ));

    drop(first);
    assert!(JobStorage::open(&folder.data()).is_ok());
}

#[test]
fn the_database_settings_are_the_safe_ones() {
    let folder = TestFolder::new();
    let storage = JobStorage::open(&folder.data()).unwrap();

    assert_eq!(storage.pragma("journal_mode").unwrap(), "wal");
    // FULL: every commit is pushed to the disk before it counts, so a power cut undoes no finished unit.
    assert_eq!(storage.pragma("synchronous").unwrap(), "2");
    assert_eq!(storage.pragma("checkpoint_fullfsync").unwrap(), "1");
    assert_eq!(storage.pragma("foreign_keys").unwrap(), "1");
    // What is deleted is written over, so that a deleted job's text does not stay in the file.
    assert_eq!(storage.pragma("secure_delete").unwrap(), "1");
}

fn user_version(folder: &TestFolder) -> i64 {
    folder
        .database()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

fn tables(folder: &TestFolder) -> Vec<String> {
    let database = folder.database();
    let mut statement = database
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn a_database_from_a_newer_version_is_refused_and_left_as_it_was() {
    let folder = TestFolder::new();
    drop(JobStorage::open(&folder.data()).unwrap());
    folder
        .database()
        .pragma_update(None, "user_version", 99)
        .unwrap();

    let refused = JobStorage::open(&folder.data());

    assert!(matches!(refused, Err(StorageError::MadeByNewerVersion)));
    assert_eq!(user_version(&folder), 99);
}

#[test]
fn a_damaged_database_is_reported_and_not_replaced() {
    let folder = TestFolder::new();
    std::fs::create_dir_all(folder.data()).unwrap();
    let garbage = "this is no database ".repeat(500);
    std::fs::write(folder.data().join("app.db"), &garbage).unwrap();

    let refused = JobStorage::open(&folder.data());

    assert!(
        matches!(refused, Err(StorageError::Damaged)),
        "{:?}",
        refused.err()
    );
    assert_eq!(
        std::fs::read(folder.data().join("app.db")).unwrap(),
        garbage.as_bytes()
    );
}

#[test]
fn migrations_are_numbered_in_order() {
    let folder = TestFolder::new();

    drop(JobStorage::open(&folder.data()).unwrap());

    assert_eq!(user_version(&folder), 3);
    assert_eq!(tables(&folder), ["job", "step", "unit"]);
}

#[test]
fn a_database_is_copied_before_it_is_migrated_and_the_copy_goes_after_the_next_good_start() {
    let (folder, fault) = (TestFolder::new(), Fault::default());
    let copy = folder.data().join("app.db.before-migration-2");
    fault.arm("migrating 2");
    was_injected(fault.open(&folder).map(drop));
    // A new database has nothing to lose.
    assert!(!copy.exists());
    // Something to lose, saved at the first layout.
    folder
        .database()
        .execute(
            "INSERT INTO job (id, state, flow, source_name, source_digest, source_language, target_language)
             VALUES ('kept', 'done', x'', 'a', 'b', 'en', 'zh')",
            [],
        )
        .unwrap();
    fault.disarm();

    drop(fault.open(&folder).unwrap());

    let copied = rusqlite::Connection::open(&copy).unwrap();
    let row: (String, i64) = copied
        .query_row(
            "SELECT id, (SELECT user_version FROM pragma_user_version) FROM job",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(row, ("kept".into(), 1));
    drop(copied);

    // The next start that goes well has no further use for it.
    drop(fault.open(&folder).unwrap());
    assert!(!copy.exists());
}

/// The note that work has started does not wait for the disk, unless it is asked to. Everything that finishes something does: a commit that waits takes all before it to the disk too.
#[test]
fn only_the_note_of_work_beside_other_work_does_not_wait_for_the_disk() {
    let folder = TestFolder::new();
    let id = job_with_units(&folder, &["a", "b", "c", "d"]);
    let moments = Arc::new(Mutex::new(Vec::new()));
    let fails = Arc::new(AtomicBool::new(false));
    let (seen, fail) = (moments.clone(), fails.clone());
    let observer: Observer = Arc::new(move |moment| {
        seen.lock().unwrap().push(moment.to_string());
        if moment == "writing" && fail.swap(false, Ordering::Relaxed) {
            return Err(io::Error::other("injected by the test"));
        }
        Ok(())
    });
    let storage = JobStorage::open_observed(&folder.data(), observer).unwrap();
    let waits_for_the_disk = |change: &dyn Fn() -> Result<(), StorageError>| {
        moments.lock().unwrap().clear();
        change().unwrap();
        let moments = moments.lock().unwrap();
        assert!(moments.iter().any(|moment| moment == "writing"));
        moments.iter().any(|moment| moment == "committing to disk")
    };
    let start =
        |unit, flushes| storage.start_units(&keys(&[unit]), &step(&id), 0, "{}", "", flushes);

    // Asked to flush, the note waits, and takes all earlier ones to the disk with it.
    assert!(waits_for_the_disk(&|| start("d", true)));
    assert!(!waits_for_the_disk(&|| start("a", false)));
    assert!(waits_for_the_disk(&|| storage.finish_unit(
        "a",
        &step(&id),
        b"r",
        None
    )));
    assert!(!waits_for_the_disk(&|| start("b", false)));
    assert!(waits_for_the_disk(&|| storage.skip_unit(
        "b",
        &step(&id),
        "why"
    )));
    assert!(waits_for_the_disk(
        &|| storage.release_request(0, &step(&id))
    ));
    assert!(waits_for_the_disk(&|| storage.release_units(&id)));
    assert!(waits_for_the_disk(&|| storage.set_state(
        &id,
        JobState::Done,
        None,
        None
    )));
    assert!(waits_for_the_disk(
        &|| storage.set_load_reductions(1, "read", &id)
    ));
    assert_eq!(storage.pragma("synchronous").unwrap(), "2");

    // A start that fails leaves the setting as it was for what comes next.
    fails.store(true, Ordering::Relaxed);
    assert!(start("c", false).is_err());
    assert_eq!(storage.pragma("synchronous").unwrap(), "2");
    assert!(waits_for_the_disk(&|| storage.delete_job(&id)));
}

#[test]
fn a_migration_that_fails_half_way_leaves_nothing_of_itself() {
    let (folder, fault) = (TestFolder::new(), Fault::default());
    fault.arm("migrating 1");
    was_injected(fault.open(&folder).map(drop));

    assert!(tables(&folder).is_empty());
    assert_eq!(user_version(&folder), 0);
    fault.disarm();
    assert!(fault.open(&folder).unwrap().jobs().unwrap().is_empty());
}

#[test]
fn a_full_disk_is_said_to_be_full_and_damages_nothing() {
    let folder = TestFolder::new();
    let id = job_with_units(&folder, &["a"]);
    let storage = JobStorage::open(&folder.data()).unwrap();
    storage
        .start_units(&keys(&["a"]), &step(&id), 0, "{}", "", false)
        .unwrap();
    // SQLite answers a database that may not grow just as it answers a full disk.
    storage.limit_database_size(Some(16_000)).unwrap();
    let large = vec![0; 1_000_000];

    let refused = storage.finish_unit("a", &step(&id), &large, None);

    assert!(
        matches!(refused, Err(StorageError::DiskFull)),
        "{refused:?}"
    );
    assert_eq!(storage.pragma("integrity_check").unwrap(), "ok");
    assert_eq!(storage.stored("a", &step(&id)).unwrap(), None);
    storage.limit_database_size(None).unwrap();
    storage.finish_unit("a", &step(&id), &large, None).unwrap();
    assert_eq!(units(&storage, &id)[0].state, UnitState::Done);
}

#[test]
fn on_a_disk_too_full_for_any_write_every_write_says_so_and_changes_nothing() {
    let (folder, fault) = (TestFolder::new(), Fault::default());
    let id = job_with_units(&folder, &["a", "b"]);
    let storage = fault.open(&folder).unwrap();
    storage
        .start_units(&keys(&["a"]), &step(&id), 0, "{}", "", false)
        .unwrap();
    fault.arm_with("writing", io::ErrorKind::StorageFull);

    let refused = [
        storage.finish_unit("a", &step(&id), b"", None),
        storage.skip_unit("a", &step(&id), "r"),
        storage.start_units(&keys(&["b"]), &step(&id), 1, "{}", "", false),
        storage.release_request(0, &step(&id)),
        storage.release_units(&id),
        storage.set_state(&id, JobState::Paused, None, None),
        storage.set_load_reductions(1, "read", &id),
        storage.delete_job(&id),
    ];

    for refused in refused {
        assert!(
            matches!(refused, Err(StorageError::DiskFull)),
            "{refused:?}"
        );
    }
    assert!(matches!(
        make_job(&storage, &folder),
        Err(StorageError::DiskFull)
    ));
    let states: Vec<UnitState> = units(&storage, &id).iter().map(|u| u.state).collect();
    assert_eq!(states, [UnitState::Running, UnitState::Pending]);
    assert_eq!(storage.jobs().unwrap().len(), 1);
}

#[test]
fn a_full_disk_while_copying_a_file_is_said_to_be_full() {
    for kind in [io::ErrorKind::StorageFull, io::ErrorKind::QuotaExceeded] {
        let (folder, fault) = (TestFolder::new(), Fault::default());
        let storage = fault.open(&folder).unwrap();
        fault.arm_with("writing source copy", kind);

        let refused = make_job(&storage, &folder);

        assert!(
            matches!(refused, Err(StorageError::DiskFull)),
            "{refused:?}"
        );
    }
}
