//! Opening the saved jobs, and each job as a whole.

use std::collections::HashSet;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Params, Row, Transaction, params};

use crate::{JobId, JobRecord, JobState, StorageError, database, files, platform};

/// What `PRAGMA synchronous` answers when a commit waits for the disk, and when only a checkpoint does.
const FULL: i64 = 2;
const NORMAL: i64 = 1;

/// Told the named moments of the work, so that a test can stop the process there or make something fail.
pub type Observer = Arc<dyn Fn(&str) -> io::Result<()> + Send + Sync>;

/// The saved jobs in one folder. Only one `JobStorage` can have a folder open at a time.
pub struct JobStorage {
    folder: PathBuf,
    database: Mutex<Connection>,
    observer: Observer,
    /// Held for as long as these jobs are open, and given up by the system if the process dies. Two
    /// processes working on the same jobs would mark each other's work as interrupted and do it twice.
    _lock: File,
}

impl JobStorage {
    /// Opens the jobs in `folder`, making it if needed. Jobs still marked as running are marked as
    /// interrupted.
    pub fn open(folder: &Path) -> Result<Self, StorageError> {
        Self::open_observed(folder, Arc::new(|_| Ok(())))
    }

    /// Opens with an observer of the named moments, for tests.
    pub fn open_observed(folder: &Path, observer: Observer) -> Result<Self, StorageError> {
        observer("opening")?;
        files::make_folder(&folder.join("jobs"))?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(folder.join("lock"))?;
        files::keep_trying(
            platform::waits_for_a_lock(),
            |error| matches!(error, std::fs::TryLockError::WouldBlock),
            || lock.try_lock(),
        )
        .map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => StorageError::AlreadyOpen,
            std::fs::TryLockError::Error(error) => error.into(),
        })?;
        let (database, changed) = database::open(folder, &observer, &database::MIGRATIONS)?;
        let database = Mutex::new(database);
        let storage = Self {
            folder: folder.to_path_buf(),
            database,
            observer,
            _lock: lock,
        };
        storage.recover_unfinished_work()?;
        storage.moment("recovered")?;
        let incomplete: Vec<JobId> = storage
            .lock()
            .prepare("SELECT id FROM job WHERE incomplete")?
            .query_map([], |row| row.get::<_, String>(0).map(JobId::from))?
            .collect::<Result<_, _>>()?;
        for id in incomplete {
            // What cannot be removed now is tried again next time, and does not keep the other jobs shut.
            let _ = storage.remove(&id);
        }
        // This start went well, and needed no change of layout: earlier copies have done their work.
        if !changed {
            database::remove_copies(folder);
        }
        Ok(storage)
    }

    /// What the last run left behind. A unit that was in flight becomes pending again and is marked as a
    /// suspect. A death is held against units only if a single request was in flight: against its unit if it
    /// had only one. The units of a larger one go together once more, last and with nothing beside them, as the
    /// app was most likely just closed. When that ends in a death too, they go one to a request.
    pub fn recover_unfinished_work(&self) -> Result<(), StorageError> {
        self.write(|transaction| {
            let requests: i64 = transaction.query_row(
                "SELECT COUNT(*) FROM
                     (SELECT DISTINCT job_id, step_id, fingerprint, request FROM unit WHERE state = 'running')",
                [],
                |row| row.get(0),
            )?;
            transaction.execute(
                "UPDATE unit SET state = 'pending', suspect = 1, deaths = deaths + (?1 AND only_unit),
                     singly = singly OR (?1 AND NOT only_unit AND suspect), request = NULL, only_unit = 0
                 WHERE state = 'running'",
                [requests == 1],
            )?;
            transaction.execute(
                "UPDATE job SET state = ?1, stop_cause = NULL, reason = NULL WHERE state = ?2",
                [JobState::Interrupted.word(), JobState::Running.word()],
            )?;
            Ok(self.moment("recovering")?)
        })
    }

    /// Saves a new job with its own copy of the source file.
    pub fn create_job(
        &self,
        flow: &[u8],
        source: &Path,
        source_language: &str,
        target_language: &str,
    ) -> Result<JobId, StorageError> {
        let id = JobId::from(self.random_name()?);
        let name = files::source_name(source);
        let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
        let made_at = since_1970.map_or(0, |time| i64::try_from(time.as_secs()).unwrap_or(0));
        self.execute(
            "INSERT INTO job (id, state, flow, source_name, source_digest, source_language, target_language,
                 made_at, incomplete) VALUES (?1, ?2, ?3, ?4, '', ?5, ?6, ?7, 1)",
            params![
                id.as_str(),
                JobState::Queued.word(),
                flow,
                name,
                source_language,
                target_language,
                made_at
            ],
        )?;
        let copied = (|| {
            files::make_folder(&self.job_folder(&id))?;
            let destination = self.job_folder(&id).join(&name);
            let (digest, _) =
                files::copy(source, &destination, || self.moment("writing source copy"))?;
            self.execute(
                "UPDATE job SET source_digest = ?1, incomplete = 0 WHERE id = ?2",
                [&digest, id.as_str()],
            )?;
            Ok(())
        })();
        if let Err(error) = copied {
            // What cannot be cleared away now is cleared at the next start.
            let _ = self.remove(&id);
            return Err(error);
        }
        Ok(id)
    }

    pub fn job(&self, id: &JobId) -> Result<Option<JobRecord>, StorageError> {
        let database = self.lock();
        let job = database
            .query_row(
                "SELECT * FROM job WHERE id = ?1 AND NOT incomplete",
                [id.as_str()],
                record,
            )
            .optional()?;
        Ok(job)
    }

    /// Every job, oldest first.
    pub fn jobs(&self) -> Result<Vec<JobRecord>, StorageError> {
        let database = self.lock();
        let mut statement =
            database.prepare("SELECT * FROM job WHERE NOT incomplete ORDER BY rowid")?;
        let jobs = statement.query_map([], record)?.collect::<Result<_, _>>()?;
        Ok(jobs)
    }

    /// Removes the job and every file it made. Do not call it for a job that is running.
    ///
    /// If a file cannot be removed, because another program has it open, the job is gone from the list all
    /// the same, the error is returned and the rest is removed at the next start.
    pub fn delete_job(&self, id: &JobId) -> Result<(), StorageError> {
        if self.job(id)?.is_none() {
            return Err(StorageError::NoSuchJob);
        }
        self.execute("UPDATE job SET incomplete = 1 WHERE id = ?1", [id.as_str()])?;
        self.remove(id)
    }

    fn remove(&self, id: &JobId) -> Result<(), StorageError> {
        self.moment("removing job")?;
        match std::fs::remove_dir_all(self.job_folder(id)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        self.execute("DELETE FROM job WHERE id = ?1", [id.as_str()])?;
        // The log still holds what was written over: empty it, so that nothing of the job is left.
        self.lock()
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// Changes the flow of a job. Saved results stay; the next run works out which still count.
    pub fn set_flow(&self, job: &JobId, flow: &[u8]) -> Result<(), StorageError> {
        self.execute(
            "UPDATE job SET flow = ?1 WHERE id = ?2",
            params![flow, job.as_str()],
        )?;
        Ok(())
    }

    pub fn set_state(
        &self,
        job: &JobId,
        state: JobState,
        stop_cause: Option<&str>,
        reason: Option<&str>,
    ) -> Result<(), StorageError> {
        self.execute(
            "UPDATE job SET state = ?1, stop_cause = ?2, reason = ?3 WHERE id = ?4",
            params![state.word(), stop_cause, reason, job.as_str()],
        )?;
        Ok(())
    }

    /// Notes where the finished file was put for the user, or that it is nowhere.
    pub fn set_output(&self, job: &JobId, file: Option<&Path>) -> Result<(), StorageError> {
        self.execute(
            "UPDATE job SET output = ?1 WHERE id = ?2",
            params![file.map(Path::to_string_lossy), job.as_str()],
        )?;
        Ok(())
    }

    pub fn source_file(&self, job: &JobRecord) -> PathBuf {
        self.job_folder(&job.id).join(&job.source_name)
    }

    /// An empty folder for files that are being written. What an earlier run left is removed, except what
    /// another program still has open, which is tried again next time. Its name is not pushed to the disk:
    /// what is in it need not survive a power cut.
    pub fn fresh_temporary_folder(&self, job: &JobId) -> Result<PathBuf, StorageError> {
        let all = self.job_folder(job).join("temporary");
        let _ = std::fs::remove_dir_all(&all);
        let fresh = all.join(self.random_name()?);
        platform::create_private_folders(&fresh)?;
        Ok(fresh)
    }

    /// Removes every folder among the job's outputs that no unit names: what a death left of a file that was
    /// being written, or of one that was never saved as a unit's.
    pub fn remove_unnamed_outputs(&self, job: &JobId) -> Result<(), StorageError> {
        let named: HashSet<String> = self
            .lock()
            .prepare("SELECT file_folder FROM unit WHERE job_id = ?1 AND file_folder IS NOT NULL")?
            .query_map([job.as_str()], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let Ok(folders) = std::fs::read_dir(self.job_folder(job).join("outputs")) else {
            return Ok(());
        };
        for folder in folders.flatten() {
            if !named.contains(folder.file_name().to_string_lossy().as_ref()) {
                // What another program still has open is tried again at the next run.
                let _ = std::fs::remove_dir_all(folder.path());
            }
        }
        Ok(())
    }

    pub(crate) fn job_folder(&self, id: &JobId) -> PathBuf {
        self.folder.join("jobs").join(id.as_str())
    }

    /// 32 random hexadecimal digits, from SQLite's random numbers.
    pub(crate) fn random_name(&self) -> Result<String, StorageError> {
        let name = self
            .lock()
            .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?;
        Ok(name)
    }

    pub(crate) fn moment(&self, name: &str) -> io::Result<()> {
        (self.observer)(name)
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        // A panic elsewhere leaves nothing half done here: an unfinished transaction is rolled back.
        self.database.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `work` in one transaction: all of it or none. Every change to the database goes through here,
    /// and is on the disk before it counts, unless it is made with [`Self::write_without_waiting`].
    pub(crate) fn write<T>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        self.commit(&mut self.lock(), work)
    }

    /// The same without waiting for the disk, for the note that work has started while other work is in
    /// flight. It survives the process dying; a power cut may lose it. The next change that does wait takes it
    /// along.
    pub(crate) fn write_without_waiting<T>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        let mut database = self.lock();
        let usual = synchronous(&database)?;
        database.pragma_update(None, "synchronous", usual.min(NORMAL))?;
        let done = self.commit(&mut database, work);
        database.pragma_update(None, "synchronous", usual)?;
        done
    }

    fn commit<T>(
        &self,
        database: &mut Connection,
        work: impl FnOnce(&Transaction<'_>) -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        let transaction = database.transaction()?;
        let done = work(&transaction)?;
        self.moment("writing")?;
        // Asked of the database itself, so that tests hold each kind of change to its setting.
        if synchronous(&transaction)? == FULL {
            self.moment("committing to disk")?;
        }
        transaction.commit()?;
        Ok(done)
    }

    /// The same for one statement. Returns how many rows it changed.
    pub(crate) fn execute(
        &self,
        statement: &str,
        values: impl Params,
    ) -> Result<usize, StorageError> {
        self.write(|transaction| Ok(transaction.execute(statement, values)?))
    }

    /// For tests that make thousands of jobs: from here on nothing waits for the disk, so a power cut could
    /// damage what is saved.
    #[cfg(any(test, feature = "test-support"))]
    pub fn stop_waiting_for_the_disk(&self) -> Result<(), StorageError> {
        let database = self.lock();
        database.pragma_update(None, "synchronous", 0)?;
        database.pragma_update(None, "checkpoint_fullfsync", false)?;
        Ok(())
    }

    /// For tests: the value of one of SQLite's settings or checks.
    pub fn pragma(&self, name: &str) -> Result<String, StorageError> {
        let value = self
            .lock()
            .query_row(&format!("PRAGMA {name}"), [], |row| {
                row.get::<_, rusqlite::types::Value>(0)
            })?;
        Ok(match value {
            rusqlite::types::Value::Text(text) => text,
            rusqlite::types::Value::Integer(number) => number.to_string(),
            other => format!("{other:?}"),
        })
    }

    /// For tests: lets the database grow by no more than this, so that it answers as a full disk does.
    pub fn limit_database_size(&self, spare_bytes: Option<i64>) -> Result<(), StorageError> {
        let database = self.lock();
        let mut pages = 1_000_000_000;
        if let Some(spare) = spare_bytes {
            let used: i64 = database.query_row("PRAGMA page_count", [], |row| row.get(0))?;
            let size: i64 = database.query_row("PRAGMA page_size", [], |row| row.get(0))?;
            pages = used + spare / size;
        }
        database.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))?;
        Ok(())
    }
}

fn synchronous(database: &Connection) -> rusqlite::Result<i64> {
    database
        .prepare_cached("PRAGMA synchronous")?
        .query_row([], |row| row.get(0))
}

fn record(row: &Row<'_>) -> rusqlite::Result<JobRecord> {
    Ok(JobRecord {
        id: JobId::from(row.get::<_, String>("id")?),
        state: JobState::from_word(&row.get::<_, String>("state")?)
            .unwrap_or(JobState::Interrupted),
        stop_cause: row.get("stop_cause")?,
        reason: row.get("reason")?,
        flow: row.get("flow")?,
        source_name: row.get("source_name")?,
        source_digest: row.get("source_digest")?,
        source_language: row.get("source_language")?,
        target_language: row.get("target_language")?,
        made_at: row.get("made_at")?,
        output: row.get::<_, Option<String>>("output")?.map(PathBuf::from),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn once_it_no_longer_waits_for_the_disk_a_note_written_without_waiting_leaves_it_so() {
        let folder = tempfile::tempdir().unwrap();
        let storage = JobStorage::open(folder.path()).unwrap();
        storage.stop_waiting_for_the_disk().unwrap();

        storage.write_without_waiting(|_| Ok(())).unwrap();

        assert_eq!(storage.pragma("synchronous").unwrap(), "0");
    }
}
