//! Takes what a step hands back for one request. Each result is saved as it comes, so a request that fails or
//! is stopped half way keeps what it had done.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use flows::{IStepResults, JobIsStopping, StepError, StepFailure, StepResults};
use storage::{JobStorage, StorageError, UnitList};
use tokio::sync::watch;

use crate::JobEvent;
use crate::runner::{Report, Requested};

#[derive(Default)]
pub(crate) struct Outcome {
    pub(crate) finished: HashSet<String>,
    /// Failures, to be acted on when the request has ended.
    pub(crate) failures: HashMap<String, StepFailure>,
    /// Kept here so that a step which ignores the error cannot hide it.
    pub(crate) storage_error: Option<StorageError>,
}

/// A result for a unit that is not in the request, or that already has one.
#[derive(Debug, thiserror::Error)]
#[error("Nothing is awaited for this unit.")]
struct NotAwaited;

/// The storage failed. The error itself is kept for the runner.
#[derive(Debug, thiserror::Error)]
#[error("The result could not be saved.")]
struct NotSaved;

/// What one request still owes, and what it has handed back.
#[derive(Default)]
struct Handover {
    awaited: HashSet<String>,
    outcome: Outcome,
}

struct Shared {
    storage: Arc<JobStorage>,
    list: UnitList,
    report: Report,
    stop: watch::Receiver<Option<Requested>>,
    /// Whether results are saved. Those of a finished unit that is done again are thrown away.
    saves: bool,
    handover: Mutex<Handover>,
}

/// Nothing is taken after it is closed or dropped, even from a task of the step that is still going.
pub(crate) struct Recorder(Arc<Shared>);

impl Recorder {
    pub(crate) fn new(
        storage: Arc<JobStorage>,
        list: UnitList,
        units: &[String],
        report: Report,
        stop: watch::Receiver<Option<Requested>>,
        saves: bool,
    ) -> Self {
        let handover = Handover {
            awaited: units.iter().cloned().collect(),
            outcome: Outcome::default(),
        };
        Self(Arc::new(Shared {
            storage,
            list,
            report,
            stop,
            saves,
            handover: Mutex::new(handover),
        }))
    }

    pub(crate) fn results(&self) -> StepResults {
        StepResults::new(self.0.clone())
    }

    pub(crate) fn close(self) -> Outcome {
        let mut handover = self.0.handover();
        handover.awaited.clear();
        std::mem::take(&mut handover.outcome)
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.0.handover().awaited.clear();
    }
}

impl Shared {
    fn handover(&self) -> MutexGuard<'_, Handover> {
        // A panic while it was held leaves nothing half changed that matters.
        self.handover.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Saves the unit as done with `save`, then tells of it.
    fn finish(
        &self,
        unit: &str,
        save: impl FnOnce() -> Result<(), StorageError>,
    ) -> Result<(), StepError> {
        {
            let mut handover = self.handover();
            if !handover.awaited.contains(unit) {
                return Err(NotAwaited.into());
            }
            if self.saves
                && let Err(error) = save()
            {
                handover.outcome.storage_error = Some(error);
                return Err(NotSaved.into());
            }
            handover.awaited.remove(unit);
            handover.outcome.finished.insert(unit.into());
        }
        if self.saves {
            (self.report)(JobEvent::UnitSaved {
                step: self.list.step.clone(),
                unit: unit.into(),
            });
        }
        // Saved first: a pause must not throw away what is done.
        if self.stop.borrow().is_some() {
            return Err(JobIsStopping.into());
        }
        Ok(())
    }
}

impl IStepResults for Shared {
    fn result(&self, unit: &str, data: &[u8], made_by: Option<&str>) -> Result<(), StepError> {
        self.finish(unit, || {
            self.storage.finish_unit(unit, &self.list, data, made_by)
        })
    }

    fn file(
        &self,
        unit: &str,
        file: &Path,
        name: &str,
        data: &[u8],
        made_by: Option<&str>,
    ) -> Result<(), StepError> {
        if !self.saves {
            // Nobody will want it, and it may be large.
            let _ = std::fs::remove_file(file);
        }
        self.finish(unit, || {
            self.storage
                .finish_unit_with_file(unit, &self.list, file, name, data, made_by)
        })
    }

    fn failure(&self, unit: &str, failure: StepFailure) -> Result<(), StepError> {
        let mut handover = self.handover();
        if !handover.awaited.remove(unit) {
            return Err(NotAwaited.into());
        }
        handover.outcome.failures.insert(unit.into(), failure);
        Ok(())
    }
}
