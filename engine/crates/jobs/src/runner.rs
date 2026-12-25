//! Runs jobs, one at a time.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use flows::{
    DataKind, Flow, FlowError, IEarlierResults, JobStop, SavedUnit, StepCatalog, StepError,
    StepInput, StopCause,
};
use storage::{
    JobId, JobRecord, JobState, JobStorage, StepRecord, StorageError, StoredResult, UnitList,
    UnitState,
};
use tokio::sync::watch;

use crate::prepared_step::PreparedStep;
use crate::step_run::StepRun;
use crate::{FinishedWork, JobEvent, MadeWith, RetryPolicy, fingerprint};

pub(crate) type Report = Arc<dyn Fn(JobEvent) + Send + Sync>;

/// What the user has asked of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Requested {
    Pause,
    Cancel,
}

impl Requested {
    fn ends_as(self) -> (JobState, StopCause) {
        match self {
            Self::Pause => (JobState::Paused, StopCause::PausedByUser),
            Self::Cancel => (JobState::Cancelled, StopCause::CancelledByUser),
        }
    }
}

/// Ends a run of a job before it is complete.
pub(crate) enum Halt {
    Stop { state: JobState, stop: JobStop },
    Storage(JobStop),
    Requested,
}

impl Halt {
    pub(crate) fn paused(cause: StopCause, why: impl Into<String>) -> Self {
        Self::Stop {
            state: JobState::Paused,
            stop: JobStop::new(cause, why),
        }
    }

    pub(crate) fn failed(cause: StopCause, why: impl Into<String>) -> Self {
        Self::Stop {
            state: JobState::Failed,
            stop: JobStop::new(cause, why),
        }
    }

    pub(crate) fn storage(error: &StorageError) -> Self {
        tracing::error!("job stopped: the storage failed");
        let cause = match error {
            StorageError::DiskFull => StopCause::DiskFull,
            _ => StopCause::Unexpected,
        };
        let why = match cause {
            StopCause::DiskFull => cause.usual_why().to_string(),
            _ => error.to_string(),
        };
        Self::Storage(JobStop::new(cause, why))
    }
}

impl From<StorageError> for Halt {
    fn from(error: StorageError) -> Self {
        Self::storage(&error)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct RunOptions {
    pub allows_sending_off_the_computer: bool,
    /// When settings that can change for the rest of the work have changed, do finished units again with
    /// the new ones. Without it they are kept.
    pub redoing_with_new_settings: bool,
    /// Do finished work again even where the step says that doing so is costly. Without it the run stops
    /// there and says how many units it would do again.
    pub redoing_costly_work: bool,
    /// Try again the units that were skipped and kept their original, perhaps after a change of model.
    /// Later steps are then done again where their input has changed; for costly ones that needs
    /// `redoing_costly_work`, as ever.
    pub trying_skipped_units_again: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum JobRunnerError {
    #[error("The job is running.")]
    JobIsRunning,
    #[error("{0}")]
    FlowCannotRun(String),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

/// Runs jobs, one at a time. A job runs its flow from the first unit that is not saved.
pub struct JobRunner {
    storage: Arc<JobStorage>,
    catalog: StepCatalog,
    policy: RetryPolicy,
    turn: tokio::sync::Mutex<()>,
    /// The runs that are going on or waiting for their turn.
    runs: Mutex<HashMap<JobId, watch::Sender<Option<Requested>>>>,
}

/// Takes a run off the list when it ends. When the run is dropped before that, the job is left paused.
struct Listed<'a> {
    runner: &'a JobRunner,
    job: &'a JobId,
    has_ended: bool,
}

impl Drop for Listed<'_> {
    fn drop(&mut self) {
        let mut runs = self.runner.runs();
        let requested = runs.get(self.job).and_then(|run| *run.borrow());
        if !self.has_ended {
            self.runner
                .save_end_on_request(self.job, requested.unwrap_or(Requested::Pause));
        }
        runs.remove(self.job);
    }
}

impl JobRunner {
    pub fn new(storage: Arc<JobStorage>, catalog: StepCatalog) -> Self {
        Self {
            storage,
            catalog,
            policy: RetryPolicy::default(),
            turn: tokio::sync::Mutex::new(()),
            runs: Mutex::default(),
        }
    }

    pub fn with_policy(mut self, policy: RetryPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Makes a job with its own copy of the source file. The flow is checked, and saved with every setting
    /// written out, so that a later version of the app finds the job as it was made. To change a saved job,
    /// change its saved flow rather than making a new one.
    pub fn create_job(
        &self,
        flow: &Flow,
        source: &Path,
        source_language: &str,
        target_language: &str,
    ) -> Result<JobId, JobRunnerError> {
        // Whether something may leave the computer is asked when the job is run.
        let problems = flow.problems(&self.catalog, true);
        if !problems.is_empty() {
            return Err(JobRunnerError::FlowCannotRun(problems.join("\n")));
        }
        let mut written = flow.clone();
        for step in &mut written.steps {
            if let Some(kind) = self.catalog.get(&step.type_name) {
                step.settings = kind.completed(&step.settings);
            }
        }
        let written = written
            .encode()
            .map_err(|_| JobRunnerError::FlowCannotRun("The flow could not be written.".into()))?;
        Ok(self
            .storage
            .create_job(&written, source, source_language, target_language)?)
    }

    /// Runs the job and returns the state it ends in: done, paused, failed or cancelled. Why it stopped is
    /// saved with the job ([`crate::why_stopped`]). Running a job that is done does only what a changed flow
    /// calls for. Dropping the returned future pauses the job.
    pub async fn run(
        &self,
        job: &JobId,
        options: RunOptions,
        on_event: impl Fn(JobEvent) + Send + Sync + 'static,
    ) -> Result<JobState, JobRunnerError> {
        let (sender, mut stop) = watch::channel(None);
        {
            let mut runs = self.runs();
            if runs.contains_key(job) {
                return Err(JobRunnerError::JobIsRunning);
            }
            self.record(job)?;
            runs.insert(job.clone(), sender);
        }
        let mut listed = Listed {
            runner: self,
            job,
            has_ended: false,
        };
        let report: Report = Arc::new(on_event);
        let mut stop_of_the_steps = stop.clone();

        let work = async {
            let _turn = self.turn.lock().await;
            self.run_flow(job, options, &report, &mut stop_of_the_steps)
                .await
        };
        // Stopping drops the work, at whatever it is waiting for.
        let outcome = tokio::select! {
            biased;
            _ = requested(&mut stop) => Err(Halt::Requested),
            outcome = work => outcome,
        };

        let requested = *stop.borrow();
        let (state, why) = match (outcome, requested) {
            (Ok(()), Some(Requested::Cancel)) => self.end_on_request(job, Requested::Cancel),
            (Ok(()), _) => (JobState::Done, None),
            (Err(Halt::Storage(why)), _) => (
                requested.map_or(JobState::Paused, |r| r.ends_as().0),
                Some(why),
            ),
            (Err(_), Some(requested)) => self.end_on_request(job, requested),
            (Err(Halt::Stop { state, stop }), None) => (state, Some(stop)),
            // Only a request ends a run this way.
            (Err(Halt::Requested), None) => self.end_on_request(job, Requested::Pause),
        };
        self.save_end(job, state, why.as_ref());
        listed.has_ended = true;
        drop(listed);
        report(JobEvent::Stopped { state, stop: why });
        Ok(state)
    }

    /// What made the finished units of each step whose settings can change for the rest of the work. It only
    /// looks: nothing is changed or decided.
    pub fn finished_work(&self, job: &JobId) -> Result<Vec<FinishedWork>, JobRunnerError> {
        let record = self.record(job)?;
        let Ok(flow) = Flow::decode(&record.flow) else {
            return Ok(Vec::new());
        };
        let Some(line) = flow.line() else {
            return Ok(Vec::new());
        };
        let mut fingerprint = input_fingerprint(&record);
        let mut previous_results = String::new();
        let mut work = Vec::new();
        for flow_step in line {
            let Some(kind) = self.catalog.get(&flow_step.type_name) else {
                break;
            };
            let Ok(prepared) = PreparedStep::new(flow_step, kind) else {
                break;
            };
            let saved = self.storage.step_record(&flow_step.id, job)?;
            let generation = saved.as_ref().map_or(0, |saved| saved.generation);
            fingerprint = prepared.fingerprint(&fingerprint, &previous_results, generation);
            // The units that would count if the job were run now.
            let list = UnitList {
                job: job.clone(),
                step: flow_step.id.clone(),
                fingerprint: fingerprint.clone(),
            };
            previous_results = self.storage.digest(&list)?;
            if saved.is_none() || !prepared.has_changeable_settings() {
                continue;
            }
            let mut shares = Vec::new();
            for made in self.storage.finished_by_maker(&list)? {
                let settings =
                    serde_json::from_str(&made.made_with).map_err(|_| StorageError::Damaged)?;
                shares.push(MadeWith {
                    settings,
                    made_by: made.made_by,
                    units: made.units,
                });
            }
            work.push(FinishedWork {
                redoing_is_costly: prepared.info.redoing_is_costly,
                step: flow_step.id.clone(),
                settings_now: prepared.changeable,
                shares,
            });
        }
        Ok(work)
    }

    /// How many units of the job keep their original, as its steps last stood: a job is done with them.
    pub fn kept_original(&self, job: &JobId) -> Result<usize, JobRunnerError> {
        let record = self.record(job)?;
        let Ok(flow) = Flow::decode(&record.flow) else {
            return Ok(0);
        };
        let mut kept = 0;
        for step in &flow.steps {
            if let Some(list) = self.storage.unit_list(&step.id, job)? {
                let units = self.storage.units(&list)?;
                let skipped = units.iter().filter(|unit| unit.state == UnitState::Skipped);
                kept += skipped.count();
            }
        }
        Ok(kept)
    }

    /// Stops new work. What is saved stays, and running the job again goes on from there. A job that is
    /// neither queued nor running stays as it is.
    pub fn pause(&self, job: &JobId) -> Result<(), JobRunnerError> {
        self.stop(job, Requested::Pause)
    }

    pub fn cancel(&self, job: &JobId) -> Result<(), JobRunnerError> {
        self.stop(job, Requested::Cancel)
    }

    /// Removes a job that is not running, with every file it made.
    pub fn delete(&self, job: &JobId) -> Result<(), JobRunnerError> {
        let runs = self.runs();
        if runs.contains_key(job) {
            return Err(JobRunnerError::JobIsRunning);
        }
        Ok(self.storage.delete_job(job)?)
    }

    fn stop(&self, job: &JobId, requested: Requested) -> Result<(), JobRunnerError> {
        // Held to the end, so that no run starts in between.
        let runs = self.runs();
        if let Some(run) = runs.get(job) {
            // Cancelling is not undone by pausing.
            run.send_if_modified(|now| {
                let changes = *now != Some(Requested::Cancel) && *now != Some(requested);
                if changes {
                    *now = Some(requested);
                }
                changes
            });
        } else {
            let now = self.record(job)?.state;
            let changes = match requested {
                // Only a job that still has something to do can be paused.
                Requested::Pause => matches!(now, JobState::Queued | JobState::Running),
                Requested::Cancel => now != JobState::Done,
            };
            if changes {
                let (state, cause) = requested.ends_as();
                self.storage
                    .set_state(job, state, Some(cause.name()), Some(cause.usual_why()))?;
            }
        }
        Ok(())
    }

    fn runs(&self) -> MutexGuard<'_, HashMap<JobId, watch::Sender<Option<Requested>>>> {
        // The map is only ever changed by one whole insert or removal.
        self.runs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record(&self, job: &JobId) -> Result<JobRecord, StorageError> {
        self.storage.job(job)?.ok_or(StorageError::NoSuchJob)
    }

    async fn run_flow(
        &self,
        job: &JobId,
        options: RunOptions,
        report: &Report,
        stop: &mut watch::Receiver<Option<Requested>>,
    ) -> Result<(), Halt> {
        let record = self.record(job)?;
        self.storage.release_units(job)?;
        self.storage.remove_unnamed_outputs(job)?;
        let temporary_folder = self.storage.fresh_temporary_folder(job)?;

        let flow = Flow::decode(&record.flow).map_err(|error| {
            let cause = match error {
                FlowError::NewerVersion(_) => StopCause::MadeByNewerApp,
                _ => StopCause::FlowCannotRun,
            };
            Halt::paused(cause, error.to_string())
        })?;
        let cannot_run = |why: String| Halt::paused(StopCause::FlowCannotRun, why);
        let problems = flow.problems(&self.catalog, options.allows_sending_off_the_computer);
        if !problems.is_empty() {
            return Err(cannot_run(problems.join("\n")));
        }

        if options.redoing_with_new_settings {
            self.ask_for_new_work(job, &flow, options)?;
        }

        self.storage.set_state(job, JobState::Running, None, None)?;
        report(JobEvent::Started);
        let mut fingerprint = input_fingerprint(&record);
        let mut previous_results = String::new();
        let mut given: BTreeMap<DataKind, UnitList> = BTreeMap::new();

        // The check above has made sure that there is one line, and that every step can be set up.
        let line = flow
            .line()
            .ok_or_else(|| cannot_run("The steps are not in one line.".into()))?;
        for flow_step in line {
            if stop.borrow().is_some() {
                return Err(Halt::Requested);
            }
            let kind = self
                .catalog
                .get(&flow_step.type_name)
                .ok_or_else(|| cannot_run(StopCause::FlowCannotRun.usual_why().into()))?;
            let prepared = PreparedStep::new(flow_step, kind)
                .map_err(|error| cannot_run(error.to_string()))?;
            let saved = self.storage.step_record(&flow_step.id, job)?;
            let generation = saved.as_ref().map_or(0, |saved| saved.generation);
            fingerprint = prepared.fingerprint(&fingerprint, &previous_results, generation);
            let list = UnitList {
                job: job.clone(),
                step: flow_step.id.clone(),
                fingerprint: fingerprint.clone(),
            };
            if let Some(saved) = &saved
                && saved.fingerprint != fingerprint
                && prepared.info.redoing_is_costly
                && !options.redoing_costly_work
            {
                let before = UnitList {
                    fingerprint: saved.fingerprint.clone(),
                    ..list.clone()
                };
                // What is saved under the new fingerprint already, as after a change back, is not redone.
                let again = self
                    .finished_units(&before)?
                    .saturating_sub(self.finished_units(&list)?);
                if again > 0 {
                    return Err(would_redo(&prepared.kind.title, again));
                }
            }
            if options.trying_skipped_units_again {
                self.storage.unskip_units(&list)?;
            }
            // Less memory is asked for only as long as the settings that called for it are in use.
            let load_reductions = saved
                .filter(|saved| saved.changeable_settings == prepared.changeable_written)
                .map_or(0, |saved| saved.load_reductions);
            let step_record = StepRecord {
                fingerprint: fingerprint.clone(),
                generation,
                load_reductions,
                changeable_settings: prepared.changeable_written.clone(),
            };
            let input = StepInput {
                source_file: self.storage.source_file(&record),
                source_language: record.source_language.clone(),
                target_language: record.target_language.clone(),
                temporary_folder: temporary_folder.clone(),
                load_reductions,
                earlier: Arc::new(Earlier {
                    storage: self.storage.clone(),
                    given: given.clone(),
                }),
            };
            StepRun::new(
                &self.storage,
                &self.policy,
                report,
                stop.clone(),
                &prepared,
                list.clone(),
                input,
            )
            .run(&step_record)
            .await?;
            for kind in &prepared.kind.gives {
                given.insert(kind.clone(), list.clone());
            }
            previous_results = self.storage.digest(&list)?;
        }
        Ok(())
    }

    /// Marks the finished work of steps whose settings have changed to be done again, unless that is costly
    /// and was not allowed: then nothing is marked at all.
    fn ask_for_new_work(&self, job: &JobId, flow: &Flow, options: RunOptions) -> Result<(), Halt> {
        let work = self.finished_work(job).map_err(|error| match error {
            JobRunnerError::Storage(error) => Halt::storage(&error),
            JobRunnerError::JobIsRunning | JobRunnerError::FlowCannotRun(_) => Halt::Requested,
        })?;
        let changed: Vec<FinishedWork> = work
            .into_iter()
            .filter(FinishedWork::settings_differ)
            .collect();
        if !options.redoing_costly_work
            && let Some(costly) = changed.iter().find(|work| work.redoing_is_costly)
        {
            let title = flow
                .steps
                .iter()
                .find(|step| step.id == costly.step)
                .and_then(|step| self.catalog.get(&step.type_name))
                .map_or(costly.step.as_str(), |kind| kind.title.as_str());
            let units = costly.shares.iter().map(|share| share.units).sum();
            return Err(would_redo(title, units));
        }
        let steps: Vec<String> = changed.into_iter().map(|work| work.step).collect();
        Ok(self.storage.increase_generation(&steps, job)?)
    }

    fn finished_units(&self, list: &UnitList) -> Result<usize, StorageError> {
        let units = self.storage.units(list)?;
        Ok(units.iter().filter(|u| u.state == UnitState::Done).count())
    }

    /// The state a job takes on because the user asked. A finished job stays finished.
    fn end_on_request(&self, job: &JobId, requested: Requested) -> (JobState, Option<JobStop>) {
        if matches!(self.record(job), Ok(record) if record.state == JobState::Done) {
            return (JobState::Done, None);
        }
        let (state, cause) = requested.ends_as();
        (state, Some(JobStop::new(cause, cause.usual_why())))
    }

    fn save_end_on_request(&self, job: &JobId, requested: Requested) {
        let (state, why) = self.end_on_request(job, requested);
        self.save_end(job, state, why.as_ref());
    }

    fn save_end(&self, job: &JobId, state: JobState, why: Option<&JobStop>) {
        // On a full disk even this can fail. The job then stays marked as running, and the next start marks
        // it as interrupted: it can be resumed either way.
        let saved = self.storage.release_units(job).and_then(|()| {
            let cause = why.map(|stop| stop.cause.name());
            self.storage
                .set_state(job, state, cause, why.map(|stop| stop.why.as_str()))
        });
        if saved.is_err() {
            tracing::error!("the state of a job could not be saved");
        }
    }
}

fn would_redo(step: &str, units: usize) -> Halt {
    let parts = if units == 1 { "part" } else { "parts" };
    let why = format!("The step \"{step}\" would do {units} finished {parts} again.");
    Halt::paused(StopCause::FinishedWorkWouldBeRedone, why)
}

/// Waits until the user asks for the run to stop.
async fn requested(stop: &mut watch::Receiver<Option<Requested>>) {
    // The sender lives as long as the run is listed; without it nothing can ask.
    if stop.wait_for(Option::is_some).await.is_err() {
        std::future::pending::<()>().await;
    }
}

fn input_fingerprint(job: &JobRecord) -> String {
    fingerprint::of_input(
        &job.source_digest,
        &job.source_language,
        &job.target_language,
    )
}

/// An earlier step's unit was asked for that it does not have.
#[derive(Debug, thiserror::Error)]
#[error("There is no such input.")]
struct NoSuchInput;

/// What the steps before have saved.
struct Earlier {
    storage: Arc<JobStorage>,
    /// Looked up by kind alone: two branches that give the same kind of data will need to say which.
    given: BTreeMap<DataKind, UnitList>,
}

impl IEarlierResults for Earlier {
    fn is_given(&self, kind: &DataKind) -> bool {
        self.given.contains_key(kind)
    }

    fn unit_keys(&self, kind: &DataKind) -> Result<Vec<String>, StepError> {
        let list = self.given.get(kind).ok_or(NoSuchInput)?;
        Ok(self
            .storage
            .units(list)?
            .into_iter()
            .map(|unit| unit.key)
            .collect())
    }

    fn saved(&self, kind: &DataKind, unit: &str) -> Result<SavedUnit, StepError> {
        let list = self.given.get(kind).ok_or(NoSuchInput)?;
        Ok(match self.storage.stored(unit, list)?.ok_or(NoSuchInput)? {
            StoredResult::Result(data) => SavedUnit::Result(data),
            StoredResult::File { path, name, .. } => SavedUnit::File { path, name },
            StoredResult::Skipped { reason } => SavedUnit::Skipped { reason },
        })
    }
}
