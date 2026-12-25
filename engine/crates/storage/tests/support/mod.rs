//! Shared by the storage tests.
#![allow(dead_code)]

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use storage::{JobId, JobStorage, ListedUnit, Observer, StorageError, UnitList};

/// A folder of its own for one test, removed afterwards.
pub struct TestFolder(tempfile::TempDir);

impl TestFolder {
    pub fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }

    pub fn data(&self) -> PathBuf {
        self.0.path().join("data")
    }

    pub fn file(&self, name: &str, text: &str) -> PathBuf {
        let file = self.0.path().join(name);
        std::fs::write(&file, text).unwrap();
        file
    }

    /// The database seen from beside the storage, as another program would see it.
    pub fn database(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.data().join("app.db")).unwrap()
    }

    pub fn job_folders(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.data().join("jobs"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

/// Fails at the named moment, for as long as it is armed.
#[derive(Clone, Default)]
pub struct Fault(Arc<Mutex<Option<(String, io::ErrorKind)>>>);

pub const INJECTED: &str = "injected by the test";

impl Fault {
    pub fn arm(&self, moment: &str) {
        self.arm_with(moment, io::ErrorKind::Other);
    }

    pub fn arm_with(&self, moment: &str, kind: io::ErrorKind) {
        *self.0.lock().unwrap() = Some((moment.into(), kind));
    }

    pub fn disarm(&self) {
        *self.0.lock().unwrap() = None;
    }

    pub fn observer(&self) -> Observer {
        let armed = self.0.clone();
        Arc::new(move |moment| match &*armed.lock().unwrap() {
            Some((at, kind)) if at == moment => Err(io::Error::new(*kind, INJECTED)),
            _ => Ok(()),
        })
    }

    pub fn open(&self, folder: &TestFolder) -> Result<JobStorage, StorageError> {
        JobStorage::open_observed(&folder.data(), self.observer())
    }
}

pub fn was_injected<T: std::fmt::Debug>(result: Result<T, StorageError>) {
    match result {
        Err(StorageError::Io(error)) if error.to_string() == INJECTED => {}
        other => panic!("expected the injected fault, got {other:?}"),
    }
}

/// A job with a small source file, ready to take units.
pub fn make_job(storage: &JobStorage, folder: &TestFolder) -> Result<JobId, StorageError> {
    storage.create_job(b"{}", &folder.file("paper.txt", "source text"), "en", "zh")
}

pub fn list(job: &JobId, fingerprint: &str) -> UnitList {
    UnitList {
        job: job.clone(),
        step: "read".into(),
        fingerprint: fingerprint.into(),
    }
}

pub fn step(job: &JobId) -> UnitList {
    list(job, "f1")
}

/// The files under `root` with this name, anywhere.
pub fn files_named(root: &Path, name: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_named(&path, name));
        } else if path.file_name().is_some_and(|file| file == name) {
            found.push(path);
        }
    }
    found
}

pub fn keys(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| key.to_string()).collect()
}

/// Units as a step lists them, none of any particular size or section.
pub fn listed(keys: &[&str]) -> Vec<ListedUnit> {
    keys.iter()
        .map(|key| ListedUnit {
            key: key.to_string(),
            size: 0,
            section: 0,
        })
        .collect()
}
