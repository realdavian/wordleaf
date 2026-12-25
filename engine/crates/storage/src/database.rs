//! Opening the database and changing its layout.

use std::fs::File;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension};

use crate::{Observer, StorageError, files, platform};

/// The numbered changes to the database, applied in order and each in one transaction. Never change one
/// that has shipped: add the next number.
pub(crate) const MIGRATIONS: [&str; 3] = [
    "
    CREATE TABLE job (
        id TEXT PRIMARY KEY NOT NULL,
        state TEXT NOT NULL,
        stop_cause TEXT,
        reason TEXT,
        flow BLOB NOT NULL,
        source_name TEXT NOT NULL,
        source_digest TEXT NOT NULL,
        source_language TEXT NOT NULL,
        target_language TEXT NOT NULL,
        -- Set while the job is being made or removed; such a job is cleared away at start.
        incomplete INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    ",
    "
    -- How each step stands after its latest run: which list of units counts, and more.
    CREATE TABLE step (
        job_id TEXT NOT NULL REFERENCES job(id) ON DELETE CASCADE,
        step_id TEXT NOT NULL,
        fingerprint TEXT NOT NULL,
        generation INTEGER NOT NULL DEFAULT 0,
        load_reductions INTEGER NOT NULL DEFAULT 0,
        changeable_settings TEXT NOT NULL,
        PRIMARY KEY (job_id, step_id)
    ) STRICT;
    CREATE TABLE unit (
        job_id TEXT NOT NULL REFERENCES job(id) ON DELETE CASCADE,
        step_id TEXT NOT NULL,
        fingerprint TEXT NOT NULL,
        key TEXT NOT NULL,
        position INTEGER NOT NULL,
        -- As the step counts it, and which section it is in: what requests are made from.
        size INTEGER NOT NULL,
        section INTEGER NOT NULL,
        state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'running', 'done', 'skipped')),
        -- While it is running: the number of the request it is in, and whether that request has no other
        -- unit, so that a death with only this request in flight is this unit's.
        request INTEGER,
        only_unit INTEGER NOT NULL DEFAULT 0,
        -- Was in flight when the app stopped: it goes last, with nothing beside it.
        suspect INTEGER NOT NULL DEFAULT 0,
        -- Was a suspect in a request of several units that was alone in flight when the app stopped again.
        singly INTEGER NOT NULL DEFAULT 0,
        deaths INTEGER NOT NULL DEFAULT 0,
        -- Failures that were its own; how often it has failed since, with nothing yet to show whose fault that
        -- was; and what is known of the latest.
        failures INTEGER NOT NULL DEFAULT 0,
        unproven_failures INTEGER NOT NULL DEFAULT 0,
        was_refused INTEGER NOT NULL DEFAULT 0,
        failure_reason TEXT NOT NULL DEFAULT '',
        skip_reason TEXT,
        file_folder TEXT,
        file_name TEXT,
        -- What people call the file.
        file_title TEXT,
        file_size INTEGER,
        digest TEXT,
        made_by TEXT,
        -- The settings that could change for the rest of the work, as they were for this unit.
        made_with TEXT,
        -- Last, because it can be large: SQLite reads through it to reach any column behind it.
        result BLOB,
        PRIMARY KEY (job_id, step_id, fingerprint, key),
        -- A unit is never finished without its result.
        CHECK (state <> 'done' OR (digest IS NOT NULL AND (result IS NOT NULL OR file_name IS NOT NULL)))
    ) STRICT;
    CREATE INDEX unit_in_order ON unit(job_id, step_id, fingerprint, position);
    -- The few units in flight, so that a request's end does not look through the whole step.
    CREATE INDEX unit_running ON unit(job_id, step_id, fingerprint, request) WHERE state = 'running';
    ",
    "
    -- When it was made, in seconds since 1970, or 0 where that is not known; and where the finished file went.
    ALTER TABLE job ADD COLUMN made_at INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE job ADD COLUMN output TEXT;
    ",
];

/// What the copy made before a change of layout is called, followed by the number of the first change.
const COPY: &str = "app.db.before-migration-";
/// And while it is being made.
const UNFINISHED_COPY: &str = "app.db.unfinished-backup";

/// Opens the database in `folder`, making or updating it with `migrations`, and says whether it changed its
/// layout. A damaged one, or one from a newer version of the app, is left as it is.
pub(crate) fn open(
    folder: &Path,
    observer: &Observer,
    migrations: &[&str],
) -> Result<(Connection, bool), StorageError> {
    let mut database = platform::open_database(&folder.join("app.db"))?;
    // Both only read, and come before anything that would write.
    let version: i64 = database.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let version = usize::try_from(version).map_err(|_| StorageError::Damaged)?;
    if version > migrations.len() {
        return Err(StorageError::MadeByNewerVersion);
    }
    let check: String = database.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if check != "ok" {
        return Err(StorageError::Damaged);
    }
    database.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
    // A commit is pushed to the disk before it counts, so that a power cut undoes no finished unit. Only the
    // note that work has started while other work is in flight does without (`write_without_waiting`).
    database.pragma_update(None, "synchronous", "FULL")?;
    // Without it a power cut during a checkpoint can damage the database on macOS.
    database.pragma_update(None, "checkpoint_fullfsync", true)?;
    // What is deleted is written over, so that the text of a deleted job does not stay in the file.
    database.pragma_update_and_check(None, "secure_delete", true, |_| Ok(()))?;

    let changes = version < migrations.len();
    if version > 0 && changes {
        back_up(&database, &folder.join(format!("{COPY}{}", version + 1)))?;
    }
    // Off while the layout changes: making a table anew would otherwise delete the rows that point at it.
    database.pragma_update(None, "foreign_keys", false)?;
    for (number, migration) in (1_i64..).zip(migrations).skip(version) {
        let transaction = database.transaction()?;
        transaction.execute_batch(migration)?;
        observer(&format!("migrating {number}"))?;
        let points_nowhere = transaction
            .query_row("PRAGMA foreign_key_check", [], |_| Ok(()))
            .optional()?
            .is_some();
        if points_nowhere {
            let why = format!("change {number} of its layout would leave rows that point nowhere");
            return Err(StorageError::Database(why));
        }
        transaction.pragma_update(None, "user_version", number)?;
        transaction.commit()?;
    }
    database.pragma_update(None, "foreign_keys", true)?;
    Ok((database, changes))
}

/// Removes the copies made before earlier changes of layout.
pub(crate) fn remove_copies(folder: &Path) {
    let Ok(files) = std::fs::read_dir(folder) else {
        return;
    };
    for file in files.flatten() {
        let name = file.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(COPY) || name == UNFINISHED_COPY {
            // What cannot be removed now is removed at a later start.
            let _ = std::fs::remove_file(file.path());
        }
    }
}

fn back_up(database: &Connection, file: &Path) -> Result<(), StorageError> {
    let unfinished = file.with_file_name(UNFINISHED_COPY);
    // A leftover of a backup that was cut short: SQLite will not write over it.
    match std::fs::remove_file(&unfinished) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    let target = platform::path_for_sqlite(&unfinished);
    database.execute("VACUUM INTO ?1", [target.to_string_lossy()])?;
    File::options().write(true).open(&unfinished)?.sync_all()?;
    files::rename(&unfinished, file, &files::WAITS_FOR_A_FILE_IN_USE)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn quiet() -> Observer {
        Arc::new(|_| Ok(()))
    }

    /// A database of the present layout with a job, a step of it and a unit of that.
    fn with_rows(folder: &Path) {
        let (database, _) = open(folder, &quiet(), &MIGRATIONS).unwrap();
        database
            .execute_batch(
                "INSERT INTO job (id, state, flow, source_name, source_digest, source_language, target_language)
                     VALUES ('j', 'done', x'', 'a', 'b', 'en', 'zh');
                 INSERT INTO step (job_id, step_id, fingerprint, changeable_settings)
                     VALUES ('j', 's', 'f', '{}');
                 INSERT INTO unit (job_id, step_id, fingerprint, key, position, size, section)
                     VALUES ('j', 's', 'f', 'k', 0, 0, 0);",
            )
            .unwrap();
    }

    fn rows(database: &Connection) -> [i64; 3] {
        ["job", "step", "unit"].map(|table| {
            let count = format!("SELECT COUNT(*) FROM {table}");
            database.query_row(&count, [], |row| row.get(0)).unwrap()
        })
    }

    #[test]
    fn a_change_may_make_the_job_table_anew_and_every_row_stays() {
        // As SQLite has a table changed: the new one under another name, filled, then renamed.
        let anew = "
            CREATE TABLE rebuilt (
                id TEXT PRIMARY KEY NOT NULL, state TEXT NOT NULL, stop_cause TEXT, reason TEXT,
                flow BLOB NOT NULL, source_name TEXT NOT NULL, source_digest TEXT NOT NULL,
                source_language TEXT NOT NULL, target_language TEXT NOT NULL,
                incomplete INTEGER NOT NULL DEFAULT 0, made_at INTEGER NOT NULL DEFAULT 0, output TEXT,
                note TEXT
            ) STRICT;
            INSERT INTO rebuilt SELECT *, NULL FROM job;
            DROP TABLE job;
            ALTER TABLE rebuilt RENAME TO job;";
        let folder = tempfile::tempdir().unwrap();
        with_rows(folder.path());
        let changes = [MIGRATIONS[0], MIGRATIONS[1], MIGRATIONS[2], anew];

        let (database, changed) = open(folder.path(), &quiet(), &changes).unwrap();

        assert!(changed);
        assert_eq!(rows(&database), [1, 1, 1]);
        // The references hold again, to the new table.
        database.execute("DELETE FROM job", []).unwrap();
        assert_eq!(rows(&database), [0, 0, 0]);
    }

    #[test]
    fn a_change_that_leaves_rows_pointing_nowhere_is_undone() {
        let folder = tempfile::tempdir().unwrap();
        with_rows(folder.path());
        let changes = [
            MIGRATIONS[0],
            MIGRATIONS[1],
            MIGRATIONS[2],
            "DELETE FROM job;",
        ];

        let refused = open(folder.path(), &quiet(), &changes);

        assert!(
            matches!(&refused, Err(StorageError::Database(why)) if why.contains("point nowhere")),
            "{:?}",
            refused.err()
        );
        let (database, changed) = open(folder.path(), &quiet(), &MIGRATIONS).unwrap();
        assert!(!changed);
        assert_eq!(rows(&database), [1, 1, 1]);
    }
}
