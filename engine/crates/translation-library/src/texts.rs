//! How each text of a document stands, from what is saved of it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use document_steps::{DocumentText, Outcome as Told, Report, Translated};
use storage::{JobId, JobStorage, StorageError, StoredResult, UnitRecord, UnitState};

use crate::answers::{Outcome, Progress, ReportedText, TextState};
use crate::document_job::{READ, TRANSLATE_TEXTS, finished_file};
use crate::sheets::Layout;

/// What is found out once about the texts of a job and does not change.
#[derive(Default)]
struct FoundOut {
    /// Which reading of the document the layout is of.
    read: String,
    layout: Arc<Layout>,
    /// Which list of translations the rest is about.
    translated: String,
    /// The finished texts that were looked at, and the doubts about some of them.
    looked_at: HashSet<String>,
    doubts: HashMap<String, String>,
}

/// How many texts there are, and how they stand.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) texts: usize,
    pub(crate) settled: usize,
    pub(crate) kept_original: usize,
    pub(crate) worth_checking: usize,
}

pub(crate) struct Texts {
    storage: Arc<JobStorage>,
    found_out: Mutex<HashMap<JobId, FoundOut>>,
}

impl Texts {
    pub(crate) fn new(storage: Arc<JobStorage>) -> Self {
        Self {
            storage,
            found_out: Mutex::default(),
        }
    }

    pub(crate) fn forget(&self, job: &JobId) {
        self.found_out().remove(job);
    }

    pub(crate) fn counts(&self, job: &JobId, is_done: bool) -> Result<Counts, StorageError> {
        if is_done && let Some((_, report)) = finished_file(&self.storage, job)? {
            return Ok(Counts {
                texts: report.texts,
                settled: report.texts,
                kept_original: report.kept_original(),
                worth_checking: report.reported.len() - report.kept_original(),
            });
        }
        let (units, doubts) = self.translated(job)?;
        let count = |state| units.iter().filter(|unit| unit.state == state).count();
        let skipped = count(UnitState::Skipped);
        // Before the first translation the texts are known from the reading of the document.
        let texts = if units.is_empty() {
            self.layout(job)?.units.len()
        } else {
            units.len()
        };
        Ok(Counts {
            texts,
            settled: count(UnitState::Done) + skipped,
            kept_original: skipped,
            worth_checking: doubts.len(),
        })
    }

    pub(crate) fn progress(&self, job: &JobId, is_done: bool) -> Result<Progress, StorageError> {
        let layout = self.layout(job)?;
        let (units, doubts) = self.translated(job)?;
        let mut states: HashMap<&str, TextState> = units
            .iter()
            .map(|unit| {
                let state = match unit.state {
                    UnitState::Pending => TextState::Waiting,
                    UnitState::Running => TextState::Working,
                    UnitState::Skipped => TextState::KeptOriginal,
                    UnitState::Done if doubts.contains_key(&unit.key) => TextState::WorthChecking,
                    UnitState::Done => TextState::Done,
                };
                (unit.key.as_str(), state)
            })
            .collect();
        let report = self.report_of_file(job, is_done)?;
        for text in report.iter().flat_map(|report| &report.reported) {
            let state = match text.outcome {
                Told::KeptOriginal => TextState::KeptOriginal,
                Told::LostFormatting | Told::WorthChecking => TextState::WorthChecking,
            };
            states.insert(&text.element.0, state);
        }
        Ok(Progress {
            sheets: layout.sheets.clone(),
            states: layout
                .units
                .iter()
                .map(|unit| {
                    states
                        .get(unit.as_str())
                        .copied()
                        .unwrap_or(TextState::Waiting)
                })
                .collect(),
        })
    }

    /// What there is to tell about single texts, in the order of the document.
    pub(crate) fn report(
        &self,
        job: &JobId,
        is_done: bool,
    ) -> Result<Vec<ReportedText>, StorageError> {
        if let Some(report) = self.report_of_file(job, is_done)? {
            let told = report.reported.into_iter().map(|text| ReportedText {
                place: text.place,
                outcome: text.outcome.into(),
                reason: text.reason,
            });
            return Ok(told.collect());
        }
        let layout = self.layout(job)?;
        let (units, doubts) = self.translated(job)?;
        let skipped: HashMap<&str, &str> = units
            .iter()
            .filter(|unit| unit.state == UnitState::Skipped)
            .map(|unit| {
                (
                    unit.key.as_str(),
                    unit.skip_reason.as_deref().unwrap_or_default(),
                )
            })
            .collect();
        let told = layout
            .units
            .iter()
            .zip(&layout.places)
            .filter_map(|(unit, place)| {
                let kept = skipped.get(unit.as_str());
                let (outcome, reason) = match (kept, doubts.get(unit)) {
                    (Some(reason), _) => (Outcome::KeptOriginal, (*reason).to_owned()),
                    (None, Some(doubt)) => (Outcome::WorthChecking, doubt.clone()),
                    (None, None) => return None,
                };
                Some(ReportedText {
                    place: place.clone(),
                    outcome,
                    reason,
                })
            });
        Ok(told.collect())
    }

    fn report_of_file(&self, job: &JobId, is_done: bool) -> Result<Option<Report>, StorageError> {
        if !is_done {
            return Ok(None);
        }
        Ok(finished_file(&self.storage, job)?.map(|(_, report)| report))
    }

    /// Empty until the document has been read.
    fn layout(&self, job: &JobId) -> Result<Arc<Layout>, StorageError> {
        let Some(list) = self.storage.unit_list(READ, job)? else {
            return Ok(Arc::default());
        };
        if let Some(known) = self.found_out().get(job)
            && known.read == list.fingerprint
        {
            return Ok(known.layout.clone());
        }
        let mut document: Option<DocumentText> = None;
        for unit in self.storage.units(&list)? {
            let Some(StoredResult::Result(part)) = self.storage.stored(&unit.key, &list)? else {
                return Ok(Arc::default());
            };
            let part: DocumentText =
                serde_json::from_slice(&part).map_err(|_| StorageError::Damaged)?;
            match &mut document {
                Some(document) => document.elements.extend(part.elements),
                None => document = Some(part),
            }
        }
        let Some(document) = document else {
            return Ok(Arc::default());
        };
        let layout = Arc::new(Layout::of(&document));
        let mut found_out = self.found_out();
        let known = found_out.entry(job.clone()).or_default();
        known.read = list.fingerprint;
        known.layout = layout.clone();
        Ok(layout)
    }

    /// The units of the translating step, and the doubts about those that are finished.
    fn translated(
        &self,
        job: &JobId,
    ) -> Result<(Vec<UnitRecord>, HashMap<String, String>), StorageError> {
        let Some(list) = self.storage.unit_list(TRANSLATE_TEXTS, job)? else {
            return Ok(Default::default());
        };
        let units = self.storage.units(&list)?;
        let mut found_out = self.found_out();
        let known = found_out.entry(job.clone()).or_default();
        if known.translated != list.fingerprint {
            known.translated = list.fingerprint.clone();
            known.looked_at.clear();
            known.doubts.clear();
        }
        for unit in units.iter().filter(|unit| unit.state == UnitState::Done) {
            if known.looked_at.contains(&unit.key) {
                continue;
            }
            if let Some(StoredResult::Result(data)) = self.storage.stored(&unit.key, &list)?
                && let Ok(Translated::Doubtful { doubts, .. }) = serde_json::from_slice(&data)
            {
                known.doubts.insert(unit.key.clone(), doubts.join(" "));
            }
            known.looked_at.insert(unit.key.clone());
        }
        Ok((units, known.doubts.clone()))
    }

    fn found_out(&self) -> MutexGuard<'_, HashMap<JobId, FoundOut>> {
        self.found_out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}
