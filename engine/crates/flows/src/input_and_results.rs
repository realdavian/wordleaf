use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{DataKind, StepError, StepFailure};

/// What an earlier step saved for one unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedUnit {
    Result(Vec<u8>),
    /// A file, and the name for people it was handed over with. The name of the file on disk may differ.
    File {
        path: PathBuf,
        name: String,
    },
    /// It could not be done: keep the original, for this reason.
    Skipped {
        reason: String,
    },
}

/// Where a step reads what earlier steps saved. It gives one unit at a time, so that a long document is
/// never held in memory as a whole.
pub trait IEarlierResults: Send + Sync {
    /// Whether an earlier step gives this kind at all.
    fn is_given(&self, kind: &DataKind) -> bool;
    /// The units of the latest earlier step that gives this kind, in order.
    fn unit_keys(&self, kind: &DataKind) -> Result<Vec<String>, StepError>;
    fn saved(&self, kind: &DataKind, unit: &str) -> Result<SavedUnit, StepError>;
}

/// What a step may read.
#[derive(Clone)]
pub struct StepInput {
    /// The job's private copy of the source file.
    pub source_file: PathBuf,
    pub source_language: String,
    pub target_language: String,
    /// For files that are being written. It is emptied when the job is run again.
    pub temporary_folder: PathBuf,
    /// How many times to make the settings smaller for this request: 0 until memory has run short. What has
    /// been found for the whole job, and more for a request that did not fit even by itself.
    pub load_reductions: u32,
    pub earlier: Arc<dyn IEarlierResults>,
}

impl StepInput {
    /// Whether an earlier step gives this kind, for a step that can do without it.
    pub fn is_given(&self, kind: &DataKind) -> bool {
        self.earlier.is_given(kind)
    }

    pub fn unit_keys(&self, kind: &DataKind) -> Result<Vec<String>, StepError> {
        self.earlier.unit_keys(kind)
    }

    pub fn saved(&self, kind: &DataKind, unit: &str) -> Result<SavedUnit, StepError> {
        self.earlier.saved(kind, unit)
    }

    /// An earlier step's result, or `None` when that unit was skipped or is a file.
    pub fn value<Value: DeserializeOwned>(
        &self,
        kind: &DataKind,
        unit: &str,
    ) -> Result<Option<Value>, StepError> {
        match self.saved(kind, unit)? {
            SavedUnit::Result(data) => Ok(Some(serde_json::from_slice(&data)?)),
            SavedUnit::File { .. } | SavedUnit::Skipped { .. } => Ok(None),
        }
    }
}

/// Takes what a step has done. When `result` or `file` returns, the unit is saved.
pub trait IStepResults: Send + Sync {
    fn result(&self, unit: &str, data: &[u8], made_by: Option<&str>) -> Result<(), StepError>;
    fn file(
        &self,
        unit: &str,
        file: &Path,
        name: &str,
        data: &[u8],
        made_by: Option<&str>,
    ) -> Result<(), StepError>;
    fn failure(&self, unit: &str, failure: StepFailure) -> Result<(), StepError>;
}

/// Where a step hands over what it has done. A clone can be given to a task of its own.
///
/// Handing over answers with [`crate::JobIsStopping`] once the job is being paused or cancelled, after
/// saving.
#[derive(Clone)]
pub struct StepResults(Arc<dyn IStepResults>);

impl StepResults {
    pub fn new(results: Arc<dyn IStepResults>) -> Self {
        Self(results)
    }

    pub fn finish(&self, unit: &str, data: impl AsRef<[u8]>) -> Result<(), StepError> {
        self.0.result(unit, data.as_ref(), None)
    }

    /// For a unit that was made by something other than [`crate::StepInfo::made_by`].
    pub fn finish_made_by(
        &self,
        unit: &str,
        data: impl AsRef<[u8]>,
        made_by: &str,
    ) -> Result<(), StepError> {
        self.0.result(unit, data.as_ref(), Some(made_by))
    }

    pub fn finish_value(&self, unit: &str, value: &impl Serialize) -> Result<(), StepError> {
        self.finish(unit, serde_json::to_vec(value)?)
    }

    /// The unit's result is a file, written to [`StepInput::temporary_folder`]. It is moved to the job's
    /// outputs and only appears there complete. `name` is what people call it, not what it is called on
    /// disk.
    pub fn finish_file(&self, unit: &str, file: &Path, name: &str) -> Result<(), StepError> {
        self.0.file(unit, file, name, &[], None)
    }

    /// The same with data about the file, such as a report on it, saved with the unit.
    pub fn finish_file_with(
        &self,
        unit: &str,
        file: &Path,
        name: &str,
        data: impl AsRef<[u8]>,
    ) -> Result<(), StepError> {
        self.0.file(unit, file, name, data.as_ref(), None)
    }

    pub fn fail(&self, unit: &str, failure: StepFailure) -> Result<(), StepError> {
        self.0.failure(unit, failure)
    }
}
