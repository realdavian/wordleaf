//! One step of one job: forms requests from the waiting units and keeps as many in flight as are allowed. How
//! each ends is sorted out in `request_end`.

use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;

use flows::{IStep, StepError, StepFailure, StepInput, StopCause, Unit};
use futures_util::StreamExt;
use futures_util::future::OptionFuture;
use futures_util::stream::FuturesUnordered;
use storage::{JobState, JobStorage, ListedUnit, StepRecord, StorageError, UnitList, UnitState};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::blame::{Blame, nothing_could_be_done};
use crate::catch_panic::{Panicked, catching_panic};
use crate::pace::Pace;
use crate::prepared_step::PreparedStep;
use crate::recorder::Recorder;
use crate::request_end::{Counts, Ended};
use crate::runner::{Halt, Report, Requested};
use crate::service_check::Doubt;
use crate::trouble::whole_job_trouble;
use crate::work_queue::{Limits, Line, Request, Waiting, WorkQueue};
use crate::{JobEvent, RetryPolicy};

pub(crate) struct StepRun<'a> {
    pub(crate) storage: &'a Arc<JobStorage>,
    pub(crate) policy: &'a RetryPolicy,
    pub(crate) report: &'a Report,
    stop: watch::Receiver<Option<Requested>>,
    pub(crate) step: &'a PreparedStep<'a>,
    pub(crate) list: UnitList,
    /// What each request gets. Its `load_reductions` are the job's.
    pub(crate) input: StepInput,
    pub(crate) queue: WorkQueue,
    pub(crate) pace: Pace,
    pub(crate) counts: Counts,
    pub(crate) blame: Blame,
    pub(crate) doubt: Doubt,
    /// Whether the step works with something that can fail by itself: a service, a helper or a model.
    pub(crate) has_service: bool,
    /// The number the next request gets.
    pub(crate) next_request: u32,
}

impl<'a> StepRun<'a> {
    pub(crate) fn new(
        storage: &'a Arc<JobStorage>,
        policy: &'a RetryPolicy,
        report: &'a Report,
        stop: watch::Receiver<Option<Requested>>,
        step: &'a PreparedStep<'a>,
        list: UnitList,
        input: StepInput,
    ) -> Self {
        let has_service = step.step.check_service(&input).is_some();
        Self {
            storage,
            policy,
            report,
            stop,
            step,
            list,
            has_service,
            input,
            queue: WorkQueue::default(),
            pace: Pace::new(step.info.requests_at_once),
            counts: Counts::default(),
            blame: Blame::default(),
            doubt: Doubt::default(),
            next_request: 0,
        }
    }

    pub(crate) async fn run(mut self, record: &StepRecord) -> Result<(), Halt> {
        let run = match self.send_requests(record).await {
            Ok(()) => self.check_complete(),
            halted => halted,
        };
        // A step of which nothing could be done leaves its units waiting, with nothing held against them, so that
        // resuming the job tries them all again.
        let failed = matches!(
            run,
            Err(Halt::Stop {
                state: JobState::Failed,
                ..
            })
        );
        if failed && self.storage.unskip_units(&self.list).is_err() {
            tracing::error!("the skipped units of a failed step could not be put back");
        }
        run
    }

    /// A step is complete only when the storage says so. Anything else is a fault of the runner, and going on
    /// would leave a gap in the result. A step of which nothing at all could be done has failed.
    fn check_complete(&self) -> Result<(), Halt> {
        let units = self.storage.units(&self.list)?;
        let is_settled = |state| matches!(state, UnitState::Done | UnitState::Skipped);
        let step = &self.list.step;
        if !units.iter().all(|unit| is_settled(unit.state)) {
            let why = format!("The step \"{step}\" ended with parts still waiting.");
            return Err(Halt::paused(StopCause::Unexpected, why));
        }
        if !units.is_empty() && units.iter().all(|unit| unit.state == UnitState::Skipped) {
            let example = units.iter().find_map(|unit| unit.skip_reason.as_deref());
            return Err(nothing_could_be_done(step, example.unwrap_or_default()));
        }
        Ok(())
    }

    /// Returning with requests still in flight drops them.
    async fn send_requests(&mut self, record: &StepRecord) -> Result<(), Halt> {
        self.load(record).await?;
        let mut in_flight = FuturesUnordered::new();
        let mut question = None;
        let mut one_runs_alone = false;
        loop {
            // Lets whoever wants to stop the run have its turn, even when the step never waits.
            tokio::task::yield_now().await;
            self.check_stop()?;
            if let Some(stop) = self.stop_as_nothing_is_usable() {
                self.let_the_others_end(in_flight).await;
                return Err(stop);
            }
            let now = Instant::now();
            self.queue.end_waits(now);
            let hold = self.pace.held_until(now);
            // When the step is to be asked, if there is something to ask about.
            let ask_at = (question.is_none() && self.doubt.is_open())
                .then(|| self.doubt.ask_from.max(hold).map_or(now, |at| at.max(now)));
            if ask_at == Some(now) {
                question = Some(Box::pin(self.ask()));
            }
            let starts_idle = in_flight.is_empty();
            while !one_runs_alone
                && !self.doubt.is_open()
                && let Some(request) = self.take_request(in_flight.len(), now)?
            {
                one_runs_alone = request.runs_alone();
                // What starts with nothing in flight is noted on the disk before any of it begins, so that
                // work which takes the computer down is found. One wait, at the last of them, does it.
                let is_last = one_runs_alone || !self.may_send(in_flight.len() + 1, now);
                let flushes = starts_idle && is_last;
                let alone = in_flight.is_empty();
                let settings = &record.changeable_settings;
                in_flight.push(self.send(request, settings, flushes, alone)?);
            }
            let has_work = !self.queue.is_empty() || self.blame.has_unproven();
            if in_flight.is_empty() && !has_work && !self.doubt.is_open() {
                return Ok(());
            }
            // What may open the way without a request or a question ending: the time to ask, a hold running
            // out, or a unit's wait being over.
            let wake_at = if self.doubt.is_open() {
                ask_at.filter(|at| *at > now)
            } else {
                hold.or_else(|| self.queue.next_wait_over())
                    .filter(|_| has_work)
            };
            // A hold was told of when it began. A unit's own wait matters once there is nothing else to do.
            if in_flight.is_empty()
                && hold.is_none()
                && let Some(until) = wake_at
            {
                (self.report)(JobEvent::Waiting {
                    wait: until - now,
                    reason: self.counts.passing_reason.clone(),
                });
            }
            tokio::select! {
                // In this order, so that what happens at one moment is always taken the same way.
                biased;
                Some(ended) = in_flight.next() => {
                    one_runs_alone = false;
                    if let Some(stop) = self.request_ended(ended)? {
                        self.let_the_others_end(in_flight).await;
                        return Err(stop);
                    }
                }
                Some(answer) = OptionFuture::from(question.as_mut()) => {
                    question = None;
                    if let Some(stop) = self.answered(answer)? {
                        self.let_the_others_end(in_flight).await;
                        return Err(stop);
                    }
                }
                () = sleep_until(wake_at.unwrap_or(now)), if wake_at.is_some() => {}
                else => {}
            }
            // A finished unit may have answered what was being asked.
            if !self.doubt.is_open() {
                question = None;
            }
        }
    }

    /// Starts nothing new, and lets the requests in flight end, for as long as the policy says: what they
    /// hand over is saved, and what they do not is left for the next run. Pausing or cancelling drops them as
    /// ever, and so does a result that cannot be saved.
    async fn let_the_others_end(&self, mut others: FuturesUnordered<impl Future<Output = Ended>>) {
        let ending = async {
            while let Some(ended) = others.next().await {
                if !self.ended_at_a_stop(ended) {
                    break;
                }
            }
        };
        let longest = self.policy.longest_wait_for_others_at_a_stop;
        if tokio::time::timeout(longest, ending).await.is_err() {
            tracing::warn!("requests were still in flight a minute after the job had to stop");
        }
    }

    /// Whether a request may be sent at `now`, with this many in flight.
    fn may_send(&self, in_flight: usize, now: Instant) -> bool {
        !self.queue.is_empty()
            && !self.needs_proof()
            && self.pace.held_until(now).is_none()
            && (in_flight == 0 || !self.queue.next_runs_alone())
            && in_flight < self.requests_at_once()
    }

    /// The next request, if one may be sent.
    fn take_request(&mut self, in_flight: usize, now: Instant) -> Result<Option<Request>, Halt> {
        if self.needs_proof() {
            let may_be_sent = in_flight == 0 && self.pace.held_until(now).is_none();
            return if may_be_sent {
                self.next_proof()
            } else {
                Ok(None)
            };
        }
        if !self.may_send(in_flight, now) {
            return Ok(None);
        }
        Ok(self.queue.next(Limits {
            units: self.step.info.units_per_request.max(1),
            size: self.step.info.size_per_request,
        }))
    }

    pub(crate) fn requests_at_once(&self) -> usize {
        // Until something is finished, only what runs alone shows anything.
        if self.blame.nothing_is_finished() && self.blame.has_failures() {
            return 1;
        }
        let allowed_by_memory = self
            .policy
            .requests_at_once(self.step.info.requests_at_once, self.input.load_reductions);
        self.pace.at_once(allowed_by_memory)
    }

    /// Records the attempt, and returns the work, which starts when first polled.
    fn send(
        &mut self,
        request: Request,
        made_with: &str,
        flushes: bool,
        started_alone: bool,
    ) -> Result<impl Future<Output = Ended> + use<'a>, Halt> {
        let number = self.next_request;
        self.next_request += 1;
        let keys = request.keys();
        // Saved before the work starts, so that a unit which ends the process is known. A finished unit that is
        // done again stays finished whatever happens.
        if !request.is_proof {
            self.storage.start_units(
                &keys,
                &self.list,
                number,
                made_with,
                &self.step.info.made_by,
                flushes,
            )?;
        }
        let recorder = Recorder::new(
            self.storage.clone(),
            self.list.clone(),
            &keys,
            self.report.clone(),
            self.stop.clone(),
            !request.is_proof,
        );
        let results = recorder.results();
        let mut input = self.input.clone();
        if let Some(retry) = &request.memory_retry {
            input.load_reductions += retry.smaller_by;
        }
        let prepared: &'a PreparedStep<'a> = self.step;
        let step: &'a dyn IStep = prepared.step.as_ref();
        let done_before = self.counts.done_now;
        Ok(async move {
            let work = async { step.perform(&keys, &input, &results).await };
            let thrown = catching_panic(work).await;
            Ended {
                number,
                request,
                recorder,
                thrown,
                started_alone,
                done_before,
            }
        })
    }

    pub(crate) fn check_stop(&self) -> Result<(), Halt> {
        match *self.stop.borrow() {
            Some(_) => Err(Halt::Requested),
            None => Ok(()),
        }
    }

    /// Finds out what there is to do.
    async fn load(&mut self, record: &StepRecord) -> Result<(), Halt> {
        if self.storage.units(&self.list)?.is_empty() {
            let units = self.list_units().await?;
            let names: HashSet<&str> = units.iter().map(|unit| unit.key.as_str()).collect();
            if names.len() != units.len() {
                let step = &self.list.step;
                let why = format!("The step \"{step}\" named the same unit twice.");
                return Err(Halt::paused(StopCause::Unexpected, why));
            }
            let listed: Vec<ListedUnit> = units
                .into_iter()
                .map(|unit| ListedUnit {
                    key: unit.key,
                    size: unit.size,
                    section: unit.section,
                })
                .collect();
            self.storage.add_units(&listed, &self.list)?;
        }
        self.storage
            .save_step_record(record, &self.list.step, &self.list.job)?;
        self.storage
            .forget_attempts_made_with_other_settings(&record.changeable_settings, &self.list)?;
        self.storage.reset_units_with_missing_files(&self.list)?;
        let units = self.storage.units(&self.list)?;

        let is_settled = |state| matches!(state, UnitState::Done | UnitState::Skipped);
        (self.report)(JobEvent::StepStarted {
            step: self.list.step.clone(),
            units: units.len(),
            settled: units.iter().filter(|unit| is_settled(unit.state)).count(),
        });

        let mut suspects = Vec::new();
        for unit in units {
            match unit.state {
                UnitState::Pending | UnitState::Running => {}
                UnitState::Done => {
                    self.blame.finished(unit.size);
                    continue;
                }
                UnitState::Skipped => {
                    self.blame.gave_up();
                    continue;
                }
            }
            if unit.deaths >= self.policy.deaths_before_skip {
                let reason = format!("The app stopped {} times while working on it.", unit.deaths);
                self.skip(&unit.key, &reason)?;
                continue;
            }
            let waits_for_proof = self.has_service && unit.failures.unproven > 0;
            let has_failed = unit.failures.counted + unit.failures.unproven > 0;
            let waiting = Waiting {
                key: unit.key,
                size: unit.size,
                section: unit.section,
                // One with a death or a failure of its own is tried by itself, so that another is counted.
                singly: unit.goes_singly || unit.deaths > 0 || has_failed,
                failures: unit.failures,
                failed_beside_others: false,
            };
            if waits_for_proof {
                let line = self.line_to_run_alone_in(Line::Ordinary);
                self.blame.add_from_before(waiting, line);
            } else if unit.is_suspect {
                suspects.push((unit.deaths, waiting));
            } else {
                self.queue.add(waiting, Line::Ordinary);
            }
        }
        // Suspects last, so that everything else is done before one of them can stop the app again.
        suspects.sort_by_key(|(deaths, _)| *deaths);
        for (_, unit) in suspects {
            self.queue.add(unit, Line::Suspects);
        }
        self.blame.starts_here();
        Ok(())
    }

    /// Asked once, and once more after an unexpected error.
    async fn list_units(&self) -> Result<Vec<Unit>, Halt> {
        let mut what = "";
        for _ in 0..2 {
            let listing = async { self.step.step.units(&self.input).await };
            match catching_panic(listing).await {
                Ok(Ok(units)) => return Ok(units),
                Ok(Err(error)) => {
                    self.check_for_whole_job_trouble(&error)?;
                    self.check_stop()?;
                    what = error.kind_name();
                }
                Err(Panicked) => what = "panic",
            }
        }
        let step = &self.list.step;
        tracing::error!(%step, what, "a step could not list its units");
        let why = format!("The step \"{step}\" could not start ({what}).");
        Err(Halt::paused(StopCause::Unexpected, why))
    }

    pub(crate) fn check_for_whole_job_trouble(&self, error: &StepError) -> Result<(), Halt> {
        if let Some(error) = error.downcast_ref::<StorageError>() {
            return Err(Halt::storage(error));
        }
        match error.downcast_ref::<StepFailure>() {
            Some(StepFailure::StopJob { cause, why }) => Err(Halt::paused(*cause, why.clone())),
            Some(_) => Ok(()),
            None => match whole_job_trouble(error.error()) {
                Some(cause) => Err(Halt::paused(cause, cause.usual_why())),
                None => Ok(()),
            },
        }
    }
}
