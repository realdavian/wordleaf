//! The units of each step, and their results.

use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Row, Transaction, params};
use sha2::{Digest, Sha256};

use crate::{
    JobId, JobStorage, ListedUnit, MakerShare, StepRecord, StorageError, StoredResult,
    UnitFailures, UnitList, UnitRecord, UnitState, files,
};

const ONE_UNIT: &str = "job_id = ?1 AND step_id = ?2 AND fingerprint = ?3 AND key = ?4";
const ONE_LIST: &str = "job_id = ?1 AND step_id = ?2 AND fingerprint = ?3";
/// What a running unit gives up when it stops running.
const NOT_IN_A_REQUEST: &str = "request = NULL, only_unit = 0";
const NOTHING_HELD_AGAINST_IT: &str =
    "deaths = 0, failures = 0, unproven_failures = 0, was_refused = 0, failure_reason = ''";

/// What a finished unit leaves behind.
struct Finished<'a> {
    result: Option<&'a [u8]>,
    /// Folder, name on disk, name for people and size.
    file: Option<(&'a str, &'a str, &'a str, i64)>,
    digest: &'a str,
}

impl JobStorage {
    /// The units that count now for a step of a job: those of its latest run. `None` before it has run.
    pub fn unit_list(&self, step: &str, job: &JobId) -> Result<Option<UnitList>, StorageError> {
        Ok(self.step_record(step, job)?.map(|record| UnitList {
            job: job.clone(),
            step: step.into(),
            fingerprint: record.fingerprint,
        }))
    }

    pub fn step_record(&self, step: &str, job: &JobId) -> Result<Option<StepRecord>, StorageError> {
        let database = self.lock();
        let record = database
            .query_row(
                "SELECT * FROM step WHERE job_id = ?1 AND step_id = ?2",
                [job.as_str(), step],
                |row| {
                    Ok(StepRecord {
                        fingerprint: row.get("fingerprint")?,
                        generation: row.get("generation")?,
                        load_reductions: row.get("load_reductions")?,
                        changeable_settings: row.get("changeable_settings")?,
                    })
                },
            )
            .optional()?;
        Ok(record)
    }

    pub fn save_step_record(
        &self,
        record: &StepRecord,
        step: &str,
        job: &JobId,
    ) -> Result<(), StorageError> {
        self.execute(
            "INSERT OR REPLACE INTO step
                 (job_id, step_id, fingerprint, generation, load_reductions, changeable_settings)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                job.as_str(),
                step,
                record.fingerprint,
                record.generation,
                record.load_reductions,
                record.changeable_settings,
            ],
        )?;
        Ok(())
    }

    pub fn set_load_reductions(
        &self,
        count: u32,
        step: &str,
        job: &JobId,
    ) -> Result<(), StorageError> {
        self.execute(
            "UPDATE step SET load_reductions = ?1 WHERE job_id = ?2 AND step_id = ?3",
            params![count, job.as_str(), step],
        )?;
        Ok(())
    }

    /// Makes the work of these steps count as not done, all or none, without destroying what was saved.
    pub fn increase_generation(&self, steps: &[String], job: &JobId) -> Result<(), StorageError> {
        self.write(|transaction| {
            for step in steps {
                transaction.execute(
                    "UPDATE step SET generation = generation + 1 WHERE job_id = ?1 AND step_id = ?2",
                    [job.as_str(), step],
                )?;
            }
            Ok(())
        })
    }

    /// The step's units in order, without their results.
    pub fn units(&self, list: &UnitList) -> Result<Vec<UnitRecord>, StorageError> {
        let database = self.lock();
        let mut statement = database.prepare_cached(&format!(
            "SELECT key, size, section, state, suspect, singly, deaths, failures, unproven_failures,
                 was_refused, failure_reason, skip_reason, made_by FROM unit
             WHERE {ONE_LIST} ORDER BY position"
        ))?;
        let units = statement
            .query_map([list.job.as_str(), &list.step, &list.fingerprint], |row| {
                Ok(UnitRecord {
                    key: row.get("key")?,
                    size: row.get("size")?,
                    section: row.get("section")?,
                    state: state_of(row)?,
                    is_suspect: row.get("suspect")?,
                    goes_singly: row.get("singly")?,
                    deaths: row.get("deaths")?,
                    failures: UnitFailures {
                        counted: row.get("failures")?,
                        unproven: row.get("unproven_failures")?,
                        was_refused: row.get("was_refused")?,
                        reason: row.get("failure_reason")?,
                    },
                    skip_reason: row.get("skip_reason")?,
                    made_by: row.get("made_by")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(units)
    }

    /// Saves the list of a step's units, all or none.
    pub fn add_units(&self, units: &[ListedUnit], list: &UnitList) -> Result<(), StorageError> {
        self.write(|transaction| {
            let mut insert = transaction.prepare(
                "INSERT INTO unit (job_id, step_id, fingerprint, key, position, size, section)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (position, unit) in (0_i64..).zip(units) {
                insert.execute(params![
                    list.job.as_str(),
                    list.step,
                    list.fingerprint,
                    unit.key,
                    position,
                    unit.size,
                    unit.section
                ])?;
            }
            Ok(())
        })
    }

    /// Records an attempt before the work starts: these units are in flight together, as the request of this
    /// number. With `flushes`, this note and all before it are on the disk before this returns, so that they
    /// survive work which takes the whole computer down.
    pub fn start_units(
        &self,
        keys: &[String],
        list: &UnitList,
        request: u32,
        made_with: &str,
        made_by: &str,
        flushes: bool,
    ) -> Result<(), StorageError> {
        let note = |transaction: &Transaction<'_>| {
            let mut start = transaction.prepare_cached(&format!(
                "UPDATE unit SET state = 'running', request = ?5, only_unit = ?6, made_with = ?7,
                     made_by = ?8
                 WHERE {ONE_UNIT} AND state = 'pending'"
            ))?;
            let only_unit = keys.len() == 1;
            for key in keys {
                start.execute(params![
                    list.job.as_str(),
                    list.step,
                    list.fingerprint,
                    key,
                    request,
                    only_unit,
                    made_with,
                    made_by
                ])?;
            }
            Ok(())
        };
        if flushes {
            self.write(note)?;
        } else {
            self.write_without_waiting(note)?;
        }
        Ok(self.moment("units started")?)
    }

    /// A request has ended: its units that are still running wait again, and nothing is counted against them.
    pub fn release_request(&self, request: u32, list: &UnitList) -> Result<(), StorageError> {
        self.write(|transaction| {
            transaction
                .prepare_cached(&format!(
                    "UPDATE unit SET state = 'pending', {NOT_IN_A_REQUEST}
                     WHERE {ONE_LIST} AND state = 'running' AND request = ?4"
                ))?
                .execute(params![
                    list.job.as_str(),
                    list.step,
                    list.fingerprint,
                    request
                ])?;
            Ok(())
        })
    }

    /// The same for every unit of a job that is still running: a run has ended.
    pub fn release_units(&self, job: &JobId) -> Result<(), StorageError> {
        self.write(|transaction| {
            transaction.execute(
                &format!(
                    "UPDATE unit SET state = 'pending', {NOT_IN_A_REQUEST}
                     WHERE state = 'running' AND job_id = ?1"
                ),
                [job.as_str()],
            )?;
            Ok(())
        })
    }

    /// Saves what is held against a unit that is not done.
    pub fn save_failures(
        &self,
        key: &str,
        failures: &UnitFailures,
        list: &UnitList,
    ) -> Result<(), StorageError> {
        self.execute(
            &format!(
                "UPDATE unit SET failures = ?5, unproven_failures = ?6, was_refused = ?7, failure_reason = ?8
                 WHERE {ONE_UNIT}"
            ),
            params![
                list.job.as_str(),
                list.step,
                list.fingerprint,
                key,
                failures.counted,
                failures.unproven,
                failures.was_refused,
                failures.reason,
            ],
        )?;
        Ok(())
    }

    /// From the next run on, this unit goes last with nothing beside it, as one does that was in flight when
    /// the app stopped, and with `singly` in a request of its own.
    pub fn mark_as_suspect(
        &self,
        key: &str,
        singly: bool,
        list: &UnitList,
    ) -> Result<(), StorageError> {
        self.execute(
            &format!("UPDATE unit SET suspect = 1, singly = singly OR ?5 WHERE {ONE_UNIT}"),
            params![list.job.as_str(), list.step, list.fingerprint, key, singly],
        )?;
        Ok(())
    }

    /// Saves a running unit's result and marks it done, in one transaction.
    pub fn finish_unit(
        &self,
        key: &str,
        list: &UnitList,
        result: &[u8],
        made_by: Option<&str>,
    ) -> Result<(), StorageError> {
        let digest = files::digest_of(result);
        self.finish(
            key,
            list,
            Finished {
                result: Some(result),
                file: None,
                digest: &digest,
            },
            made_by,
        )
    }

    /// The same for a result that is a file: it is put among the job's outputs first, complete. `title` is
    /// what people call it; its name on disk is made from that. `data` is about the file, such as a report
    /// on it, and may be empty.
    pub fn finish_unit_with_file(
        &self,
        key: &str,
        list: &UnitList,
        written: &Path,
        title: &str,
        data: &[u8],
        made_by: Option<&str>,
    ) -> Result<(), StorageError> {
        // A folder of its own each time, so that no file is ever written over another.
        let folder = self.random_name()?;
        let outputs = self.job_folder(&list.job).join("outputs").join(&folder);
        files::make_folder(&outputs)?;
        let name = files::safe_file_name(title);
        let (digest, size) = files::copy(written, &outputs.join(&name), || {
            self.moment("writing output file")
        })?;
        // It is in the temporary folder, which is emptied later if this cannot remove it now.
        let _ = std::fs::remove_file(written);
        self.moment("output file renamed")?;
        // No disk holds a file whose size does not fit.
        let size = i64::try_from(size).unwrap_or(i64::MAX);
        let file = Some((folder.as_str(), name.as_str(), title, size));
        let digest = if data.is_empty() {
            digest
        } else {
            files::digest_of(format!("{digest} {}", files::digest_of(data)).as_bytes())
        };
        self.finish(
            key,
            list,
            Finished {
                result: (!data.is_empty()).then_some(data),
                file,
                digest: &digest,
            },
            made_by,
        )
    }

    fn finish(
        &self,
        key: &str,
        list: &UnitList,
        finished: Finished<'_>,
        made_by: Option<&str>,
    ) -> Result<(), StorageError> {
        let (folder, name, title, size) = match finished.file {
            Some((folder, name, title, size)) => {
                (Some(folder), Some(name), Some(title), Some(size))
            }
            None => (None, None, None, None),
        };
        self.write(|transaction| {
            let changed = transaction
                .prepare_cached(&format!(
                    "UPDATE unit SET state = 'done', {NOT_IN_A_REQUEST}, {NOTHING_HELD_AGAINST_IT}, suspect = 0, singly = 0,
                         skip_reason = NULL, result = ?5, file_folder = ?6, file_name = ?7, file_title = ?8, file_size = ?9, digest = ?10,
                         made_by = COALESCE(?11, made_by)
                     WHERE {ONE_UNIT} AND state = 'running'"
                ))?
                .execute(params![
                    list.job.as_str(),
                    list.step,
                    list.fingerprint,
                    key,
                    finished.result,
                    folder,
                    name,
                    title,
                    size,
                    finished.digest,
                    made_by,
                ])?;
            if changed != 1 {
                return Err(StorageError::NotRunning);
            }
            Ok(self.moment("saving unit")?)
        })?;
        Ok(self.moment("unit saved")?)
    }

    /// Keeps the original of a unit that is not done.
    pub fn skip_unit(&self, key: &str, list: &UnitList, reason: &str) -> Result<(), StorageError> {
        self.write(|transaction| {
            transaction.execute(
                &format!(
                    "UPDATE unit SET state = 'skipped', {NOT_IN_A_REQUEST}, skip_reason = ?5
                     WHERE {ONE_UNIT} AND state <> 'done'"
                ),
                params![list.job.as_str(), list.step, list.fingerprint, key, reason],
            )?;
            Ok(())
        })
    }

    /// Lets the skipped units of a step be tried again. Nothing is held any longer against any of its units
    /// that is not done. The reason they were skipped stays with them until they are done.
    pub fn unskip_units(&self, list: &UnitList) -> Result<(), StorageError> {
        self.write(|transaction| {
            transaction.execute(
                &format!(
                    "UPDATE unit SET state = 'pending', {NOTHING_HELD_AGAINST_IT}
                     WHERE {ONE_LIST} AND state IN ('pending', 'skipped')"
                ),
                [list.job.as_str(), &list.step, &list.fingerprint],
            )?;
            Ok(())
        })
    }

    /// Units that are not finished and were last tried with other settings start again, with nothing counted
    /// against them: another model is not to blame for what the old one did. Returns how many.
    pub fn forget_attempts_made_with_other_settings(
        &self,
        made_with: &str,
        list: &UnitList,
    ) -> Result<usize, StorageError> {
        let changed = self.execute(
            &format!(
                "UPDATE unit SET state = 'pending', skip_reason = NULL, {NOTHING_HELD_AGAINST_IT}, singly = 0,
                     made_with = NULL, made_by = NULL
                 WHERE {ONE_LIST} AND state IN ('pending', 'skipped') AND made_with <> ?4"
            ),
            params![list.job.as_str(), list.step, list.fingerprint, made_with],
        )?;
        Ok(changed)
    }

    /// How many finished units each settings and maker made, in the order of their first unit.
    pub fn finished_by_maker(&self, list: &UnitList) -> Result<Vec<MakerShare>, StorageError> {
        let database = self.lock();
        let mut statement = database.prepare(&format!(
            "SELECT made_with, made_by, COUNT(*) AS units FROM unit WHERE {ONE_LIST} AND state = 'done'
             GROUP BY made_with, made_by ORDER BY MIN(position)"
        ))?;
        let shares = statement
            .query_map([list.job.as_str(), &list.step, &list.fingerprint], |row| {
                Ok(MakerShare {
                    made_with: row
                        .get::<_, Option<String>>("made_with")?
                        .unwrap_or_else(|| "{}".into()),
                    made_by: row.get::<_, Option<String>>("made_by")?.unwrap_or_default(),
                    units: usize::try_from(row.get::<_, i64>("units")?).unwrap_or_default(),
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(shares)
    }

    /// A finished unit whose file is gone, or has another size, is to be done again. Returns how many.
    pub fn reset_units_with_missing_files(&self, list: &UnitList) -> Result<usize, StorageError> {
        let files: Vec<(String, PathBuf, i64)> = {
            let database = self.lock();
            let mut statement = database.prepare(&format!(
                "SELECT key, file_folder, file_name, file_size FROM unit
                 WHERE {ONE_LIST} AND file_name IS NOT NULL"
            ))?;
            statement
                .query_map([list.job.as_str(), &list.step, &list.fingerprint], |row| {
                    let path = self.output_file(&list.job, row)?;
                    Ok((row.get("key")?, path, row.get("file_size")?))
                })?
                .collect::<Result<_, _>>()?
        };
        let missing: Vec<&String> = files
            .iter()
            .filter(|(_, path, size)| {
                std::fs::metadata(path)
                    .map_or(true, |found| i64::try_from(found.len()) != Ok(*size))
            })
            .map(|(key, ..)| key)
            .collect();
        self.write(|transaction| {
            for key in &missing {
                transaction.execute(
                    &format!(
                        "UPDATE unit SET state = 'pending', result = NULL, file_folder = NULL,
                             file_name = NULL, file_title = NULL, file_size = NULL, digest = NULL
                         WHERE {ONE_UNIT}"
                    ),
                    [list.job.as_str(), &list.step, &list.fingerprint, key],
                )?;
            }
            Ok(())
        })?;
        Ok(missing.len())
    }

    /// What is saved for a unit, or `None` while there is nothing.
    pub fn stored(&self, key: &str, list: &UnitList) -> Result<Option<StoredResult>, StorageError> {
        let database = self.lock();
        let stored = database
            .prepare_cached(&format!(
                "SELECT state, result, file_folder, file_name, file_title, skip_reason FROM unit
                 WHERE {ONE_UNIT}"
            ))?
            .query_row(
                [list.job.as_str(), &list.step, &list.fingerprint, key],
                |row| {
                    Ok(match state_of(row)? {
                        UnitState::Done if row.get::<_, Option<String>>("file_name")?.is_some() => {
                            Some(StoredResult::File {
                                path: self.output_file(&list.job, row)?,
                                name: row.get("file_title")?,
                                data: row.get::<_, Option<Vec<u8>>>("result")?.unwrap_or_default(),
                            })
                        }
                        UnitState::Done => Some(StoredResult::Result(row.get("result")?)),
                        UnitState::Skipped => Some(StoredResult::Skipped {
                            reason: row
                                .get::<_, Option<String>>("skip_reason")?
                                .unwrap_or_default(),
                        }),
                        UnitState::Pending | UnitState::Running => None,
                    })
                },
            )
            .optional()?;
        Ok(stored.flatten())
    }

    /// Changes when any unit's result, or which units were skipped, changes. Results are not loaded.
    pub fn digest(&self, list: &UnitList) -> Result<String, StorageError> {
        let database = self.lock();
        let mut statement = database.prepare(&format!(
            "SELECT key, state, digest FROM unit WHERE {ONE_LIST} ORDER BY position"
        ))?;
        let mut rows = statement.query([list.job.as_str(), &list.step, &list.fingerprint])?;
        let mut hash = Sha256::new();
        while let Some(row) = rows.next()? {
            for part in [
                row.get(0)?,
                row.get(1)?,
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            ] {
                // The zero byte keeps one part from running into the next.
                hash.update(part.as_bytes());
                hash.update([0]);
            }
        }
        Ok(files::hexadecimal(&hash.finalize()))
    }

    fn output_file(&self, job: &JobId, row: &Row<'_>) -> rusqlite::Result<PathBuf> {
        let folder: String = row.get("file_folder")?;
        let name: String = row.get("file_name")?;
        Ok(self.job_folder(job).join("outputs").join(folder).join(name))
    }
}

fn state_of(row: &Row<'_>) -> rusqlite::Result<UnitState> {
    Ok(UnitState::from_word(&row.get::<_, String>("state")?))
}
