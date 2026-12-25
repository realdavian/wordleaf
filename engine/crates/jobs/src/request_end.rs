//! What to do when a request has ended: count what it settled, and decide for each unit that is left. Whose fault
//! a failure was is settled in `blame`.

use std::time::Duration;

use flows::{StepError, StepFailure, StopCause};
use tokio::time::Instant;

use crate::JobEvent;
use crate::catch_panic::Panicked;
use crate::recorder::{Outcome, Recorder};
use crate::runner::Halt;
use crate::service_check::{Doubt, did_not_fit};
use crate::step_run::StepRun;
use crate::trouble::{is_broken_connection, is_time_out};
use crate::work_queue::{Line, MemoryRetry, Request, Waiting};

/// A request as it comes back.
pub(crate) struct Ended {
    pub(crate) number: u32,
    pub(crate) request: Request,
    pub(crate) recorder: Recorder,
    pub(crate) thrown: Result<Result<(), StepError>, Panicked>,
    /// Whether nothing was in flight when it was sent.
    pub(crate) started_alone: bool,
    /// Units this run had finished when it was sent.
    pub(crate) done_before: usize,
}

/// What a step's run has counted so far.
#[derive(Default)]
pub(crate) struct Counts {
    /// Units finished by this run, not those found finished.
    pub(crate) done_now: usize,
    /// What was last said of a failure that may pass, for telling why the run waits.
    pub(crate) passing_reason: String,
    pub(crate) waits_without_progress: u32,
    /// The number of the first request sent after the job's load was last reduced.
    reduced_from: u32,
}

pub(crate) enum Trouble {
    Known(StepFailure),
    /// Only the name of the error's type: what it says may hold text of the document.
    Unexpected(&'static str),
}

impl Trouble {
    pub(crate) fn unexpected(what: &str) -> String {
        format!("Something unexpected went wrong here ({what}).")
    }
}

pub(crate) struct Failed {
    unit: Waiting,
    pub(crate) trouble: Trouble,
    /// Thrown for several units at once, so any one of them may be the cause.
    is_shared: bool,
}

/// What a request was like, for telling whose fault its failures were.
#[derive(Clone, Copy)]
struct Sent {
    line: Line,
    /// It held several units.
    is_group: bool,
    /// Nothing was in flight beside it at any time.
    was_alone: bool,
    /// Another request has finished a unit since it was sent, so the service works.
    others_finished: bool,
}

/// What one look through a request's failures has added up.
#[derive(Default)]
struct Sorted {
    /// To be tried next, each by itself.
    first: Vec<Waiting>,
    told_to_wait: Vec<Waiting>,
    wait: Duration,
    /// The reason given with the latest request to wait.
    wait_reason: Option<String>,
    /// This request is noted among those that failed in a row, where it counts once however many units it held.
    is_noted: bool,
}

impl StepRun<'_> {
    /// Acts on a request that has ended. A stop that is returned as a value is one that the request asked
    /// for: the others in flight may still end. An error stops everything at once.
    pub(crate) fn request_ended(&mut self, ended: Ended) -> Result<Option<Halt>, Halt> {
        if ended.request.is_proof {
            return self.proof_ended(ended);
        }
        let Ended {
            number,
            request,
            recorder,
            thrown,
            started_alone,
            done_before,
        } = ended;
        let mut outcome = recorder.close();
        if let Some(error) = outcome.storage_error.take() {
            return Err(error.into());
        }
        let sent = Sent {
            line: request.line,
            is_group: request.units.len() > 1,
            was_alone: started_alone && self.next_request == number + 1,
            others_finished: self.counts.done_now > done_before,
        };
        let finished: Vec<u32> = request
            .units
            .iter()
            .filter(|unit| outcome.finished.contains(&unit.key))
            .map(|unit| unit.size)
            .collect();
        self.counts.done_now += finished.len();
        // Trouble with the whole job comes before anything that is written, so that on a full disk the stop is
        // still the one told.
        if let Some(stop) = self.stop_asked_for(&thrown, &outcome)? {
            return Ok(Some(stop));
        }
        // A unit that was handed over is not running any more.
        if finished.len() < request.units.len() {
            self.storage.release_request(number, &self.list)?;
        }
        self.check_stop()?;
        for size in &finished {
            self.blame.finished(*size);
        }
        if !finished.is_empty() {
            // It may have answered what was being asked.
            self.doubt = Doubt::default();
            let together = finished.iter().map(|size| u64::from(*size)).sum();
            self.real_work_went_through(number, together)?;
        }

        let memory_retry = request.memory_retry;
        let (short, failures): (Vec<Failed>, Vec<Failed>) =
            failures_of(request.units, outcome, &thrown)
                .into_iter()
                .partition(|f| matches!(f.trouble, Trouble::Known(StepFailure::ReduceLoad { .. })));
        if !short.is_empty() {
            self.ran_short(short, sent, number, memory_retry)?;
        } else {
            // By itself, with the same settings, it went through: the load was the problem.
            if let Some(retry) = memory_retry
                && retry.smaller_by == 0
                && !finished.is_empty()
            {
                self.reduce_load(&retry)?;
            }
            if failures.is_empty() {
                self.pace.succeeded(number);
            }
        }
        let mut sorted = Sorted::default();
        for failure in failures {
            self.sort_out(failure, sent, &mut sorted)?;
        }
        self.queue.put_first(sorted.first, sent.line);
        // Only being told to wait holds back every new request.
        let Some(reason) = sorted.wait_reason else {
            return Ok(None);
        };
        let is_new_wave =
            self.pace
                .told_to_wait(number, self.next_request, self.requests_at_once());
        // Counted however short the wait, so that a wait of nothing cannot go on for ever.
        if is_new_wave && finished.is_empty() {
            self.counts.waits_without_progress += 1;
        }
        if self.counts.waits_without_progress >= self.policy.waits_without_progress {
            let stop = self.waited_too_often(sorted.told_to_wait, sent, &reason)?;
            if stop.is_some() {
                return Ok(stop);
            }
        } else {
            self.queue.put_first(sorted.told_to_wait, sent.line);
        }
        self.wait_as_told(sorted.wait, &reason);
        Ok(None)
    }

    /// These units were told to wait again and again, and nothing was finished meanwhile. By now only one request
    /// is sent at a time, so it is asked whether real work goes through at all: if it does, it is about them. While
    /// nothing is finished that cannot be asked, and the job pauses. Others then have their turn first.
    fn waited_too_often(
        &mut self,
        units: Vec<Waiting>,
        sent: Sent,
        reason: &str,
    ) -> Result<Option<Halt>, Halt> {
        let times = self.counts.waits_without_progress;
        for mut unit in units {
            if sent.is_group {
                unit.singly = true;
                self.storage
                    .mark_as_suspect(&unit.key, unit.singly, &self.list)?;
                self.queue.put_first(vec![unit], sent.line);
            } else {
                let reason = format!("It was told to wait {times} times in a row. {reason}");
                self.failed_by_itself(unit, sent.line, true, reason)?;
            }
        }
        if !self.has_service || self.blame.nothing_is_finished() {
            return Ok(Some(Halt::paused(StopCause::ProviderLimit, reason)));
        }
        self.blame.want_proof();
        Ok(None)
    }

    /// The stop that a request asked for, by what it threw or said of a unit. Honoured even when every unit
    /// had been handed over before. A full disk is no such request: nothing more could be saved.
    pub(crate) fn stop_asked_for(
        &self,
        thrown: &Result<Result<(), StepError>, Panicked>,
        outcome: &Outcome,
    ) -> Result<Option<Halt>, Halt> {
        if let Ok(Err(error)) = thrown
            && let Some(stop) = self.trouble_with_the_whole_job(error)?
        {
            return Ok(Some(stop));
        }
        let asked = outcome.failures.values().find_map(|failure| match failure {
            StepFailure::StopJob { cause, why } => Some(Halt::paused(*cause, why.clone())),
            _ => None,
        });
        Ok(asked)
    }

    /// A stop that the error stands for, which the requests in flight may end before. A full disk and a
    /// storage that fails stop everything at once, as an error.
    pub(crate) fn trouble_with_the_whole_job(
        &self,
        error: &StepError,
    ) -> Result<Option<Halt>, Halt> {
        match self.check_for_whole_job_trouble(error) {
            Ok(()) => Ok(None),
            Err(Halt::Stop { state, stop }) if stop.cause != StopCause::DiskFull => {
                Ok(Some(Halt::Stop { state, stop }))
            }
            Err(halt) => Err(halt),
        }
    }

    /// The units of a request that did not have enough memory. They are tried again as one request with
    /// nothing beside it, then with smaller settings of their own, step by step, then each by itself. One that
    /// does not fit even so has failed, and the step is asked whether even a small request still fits.
    fn ran_short(
        &mut self,
        short: Vec<Failed>,
        sent: Sent,
        number: u32,
        earlier: Option<MemoryRetry>,
    ) -> Result<(), Halt> {
        let reason = short
            .iter()
            .find_map(|f| match &f.trouble {
                Trouble::Known(StepFailure::ReduceLoad { reason }) => Some(reason.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let units = short.into_iter().map(|f| f.unit);
        let request = |units, memory_retry| Request {
            units,
            line: sent.line,
            memory_retry,
            is_proof: false,
        };
        let smaller = self.smaller(earlier.as_ref(), number, &reason);
        if smaller.is_some() {
            self.queue.retry(request(units.collect(), smaller));
        } else if sent.is_group {
            for unit in units {
                self.queue.retry(request(vec![unit], earlier.clone()));
            }
        } else {
            for unit in units {
                self.failed_by_itself(unit, sent.line, false, did_not_fit(&reason))?;
            }
            if self.has_service {
                self.doubt.ask_about_memory(&reason);
            }
        }
        Ok(())
    }

    /// Reduces the load for the rest of the job, once for each wave of requests that ran short.
    fn reduce_load(&mut self, retry: &MemoryRetry) -> Result<(), Halt> {
        if retry.first_sent < self.counts.reduced_from
            || self.input.load_reductions >= self.policy.load_reductions_before_giving_up
        {
            return Ok(());
        }
        self.input.load_reductions += 1;
        self.counts.reduced_from = self.next_request;
        let reductions = self.input.load_reductions;
        self.storage
            .set_load_reductions(reductions, &self.list.step, &self.list.job)?;
        (self.report)(JobEvent::ReducedLoad {
            reductions,
            reason: retry.reason.clone(),
        });
        Ok(())
    }

    /// Decides what happens to one unit that failed.
    fn sort_out(&mut self, failure: Failed, sent: Sent, sorted: &mut Sorted) -> Result<(), Halt> {
        let Failed {
            mut unit,
            trouble,
            is_shared,
        } = failure;
        match trouble {
            // Both are acted on before any unit is looked at here.
            Trouble::Known(StepFailure::StopJob { .. } | StepFailure::ReduceLoad { .. }) => {}
            // The step's own judgement, with no service that could have been the matter.
            Trouble::Known(StepFailure::SkipUnit { reason }) if !self.has_service && !is_shared => {
                self.skip(&unit.key, &reason)?;
            }
            Trouble::Known(StepFailure::SkipUnit { .. }) if sent.is_group => {
                unit.singly = true;
                sorted.first.push(unit);
            }
            Trouble::Known(StepFailure::SkipUnit { reason }) => {
                self.failed_by_itself(unit, sent.line, true, reason)?;
                self.ask_unless_answered(sent);
            }
            Trouble::Known(StepFailure::WaitAndRetry { wait, reason }) => {
                sorted.wait = sorted.wait.max(wait);
                sorted.wait_reason = Some(reason);
                sorted.told_to_wait.push(unit);
            }
            // An answer came, so there is nothing to ask and no proof to wait for.
            Trouble::Known(StepFailure::UnusableAnswer { reason }) => {
                if is_shared {
                    self.counts.passing_reason = reason;
                    unit.singly = true;
                    let until = Instant::now() + self.policy.delay(1);
                    self.queue.put_off(vec![unit], until, sent.line);
                } else {
                    unit.failures.was_refused = false;
                    unit.failures.reason = reason;
                    self.count_against(unit, sent.line)?;
                }
            }
            Trouble::Known(StepFailure::NoClearAnswer { reason }) => {
                self.unclear(unit, reason, sent, sorted)?;
            }
            Trouble::Unexpected(what) => {
                let step = &self.list.step;
                tracing::error!(%step, unit = %unit.key, what, "a unit failed unexpectedly");
                self.unclear(unit, Trouble::unexpected(what), sent, sorted)?;
            }
        }
        Ok(())
    }

    /// Nothing says whose fault this was.
    fn unclear(
        &mut self,
        mut unit: Waiting,
        reason: String,
        sent: Sent,
        sorted: &mut Sorted,
    ) -> Result<(), Halt> {
        // Without a service, what runs beside a request cannot have brought it down.
        let was_alone = sent.was_alone || !self.has_service;
        if was_alone && !sent.is_group {
            self.failed_by_itself(unit, sent.line, false, reason)?;
            self.ask_unless_answered(sent);
            return Ok(());
        }
        self.counts.passing_reason = reason;
        let mut line = sent.line;
        if was_alone {
            unit.singly = true;
        } else if unit.failed_beside_others {
            // Twice is enough: the next failure is surely its own, or its request's.
            line = self.line_to_run_alone_in(line);
        } else {
            unit.failed_beside_others = true;
        }
        if self.has_service {
            // Should the job stop before it is found out, the next run must not begin with the same again.
            self.storage
                .mark_as_suspect(&unit.key, unit.singly, &self.list)?;
            if !std::mem::replace(&mut sorted.is_noted, true) {
                self.blame.failed(&unit);
            }
            self.ask_unless_answered(sent);
        }
        let until = Instant::now() + self.policy.delay(1);
        self.queue.put_off(vec![unit], until, line);
        Ok(())
    }

    /// Asks the step whether its service works, unless another request has shown it since this one was sent.
    fn ask_unless_answered(&mut self, sent: Sent) {
        if self.has_service && !sent.others_finished {
            self.doubt.ask();
        }
    }

    /// Notes what became of a request that ended while the job was stopping. What it finished is saved; what
    /// failed in it, with nothing to say why, goes last in the next run, as it may be what stopped this one.
    /// Returns whether the storage still works.
    pub(crate) fn ended_at_a_stop(&self, ended: Ended) -> bool {
        let outcome = ended.recorder.close();
        if outcome.storage_error.is_some() {
            return false;
        }
        let met_a_stop = !matches!(self.stop_asked_for(&ended.thrown, &outcome), Ok(None));
        if ended.request.is_proof || !self.has_service || met_a_stop {
            return true;
        }
        failures_of(ended.request.units, outcome, &ended.thrown)
            .into_iter()
            .filter(|failed| {
                matches!(
                    failed.trouble,
                    Trouble::Unexpected(_) | Trouble::Known(StepFailure::NoClearAnswer { .. })
                )
            })
            .all(|failed| {
                let unit = &failed.unit;
                self.storage
                    .mark_as_suspect(&unit.key, unit.singly, &self.list)
                    .is_ok()
            })
    }

    /// Lets the unit keep its original.
    pub(crate) fn skip(&mut self, unit: &str, reason: &str) -> Result<(), Halt> {
        self.storage.skip_unit(unit, &self.list, reason)?;
        self.blame.gave_up();
        self.counts.passing_reason = reason.into();
        (self.report)(JobEvent::UnitSkipped {
            step: self.list.step.clone(),
            unit: unit.into(),
            reason: reason.into(),
        });
        Ok(())
    }
}

/// The units of a request that are not settled, each with what went wrong with it.
pub(crate) fn failures_of(
    units: Vec<Waiting>,
    mut outcome: Outcome,
    thrown: &Result<Result<(), StepError>, Panicked>,
) -> Vec<Failed> {
    let mut failures = Vec::new();
    let mut unsettled = Vec::new();
    for unit in units {
        if let Some(failure) = outcome.failures.remove(&unit.key) {
            failures.push(Failed {
                unit,
                trouble: Trouble::Known(failure),
                is_shared: false,
            });
        } else if !outcome.finished.contains(&unit.key) {
            unsettled.push(unit);
        }
    }
    let is_shared = !matches!(thrown, Ok(Ok(()))) && unsettled.len() > 1;
    let trouble = || match thrown {
        Ok(Ok(())) => Trouble::Unexpected("no result"),
        Ok(Err(error)) => match error.downcast_ref::<StepFailure>() {
            Some(failure) => Trouble::Known(failure.clone()),
            None if is_time_out(error.error()) => {
                let reason = "The request took too long.".into();
                Trouble::Known(StepFailure::NoClearAnswer { reason })
            }
            None if is_broken_connection(error.error()) => {
                let reason = "The connection was broken off.".into();
                Trouble::Known(StepFailure::NoClearAnswer { reason })
            }
            None => Trouble::Unexpected(error.kind_name()),
        },
        Err(Panicked) => Trouble::Unexpected("panic"),
    };
    failures.extend(unsettled.into_iter().map(|unit| Failed {
        unit,
        trouble: trouble(),
        is_shared,
    }));
    failures
}
