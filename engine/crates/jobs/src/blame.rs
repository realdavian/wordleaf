//! Whose fault a failure was.
//!
//! **The rule.** A failure counts against a unit only once real work has gone through after it, and until then
//! the unit is not sent again. After four of them it keeps its original, after two if the latest was a refusal.
//!
//! - *Which failures:* those of a unit in a request of its own with nothing beside it. A refusal is an answer
//!   to this very request, so other requests may run beside it.
//! - *Real work has gone through:* a request sent after the failure has finished units that are together at
//!   least as large as the failed one, or as the largest finished one. When nothing else is left to send, or
//!   when five different units have failed in a row, a finished unit is done again for this, and its result is
//!   thrown away. If that fails, the job pauses and nobody is blamed. The next run then begins with it.
//! - *No such proof is needed* for an answer that came and cannot be used, nor in a step that uses no service.
//!
//! **Why it is fair.** Whatever made a healthy unit fail is over before that failure counts, because real work
//! went through, and the unit is not sent before that. So it is given up only after it has met four separate
//! outages by itself, two where it was refused.
//!
//! **Why it ends.** A unit sent by itself is finished, or it fails and waits. Then its count grows, or the job
//! pauses with a reason that the user can act on. While nothing at all is finished there can be no proof: the
//! units then take turns, one at a time, until each has failed four times, and the job ends as failed.

use std::collections::HashMap;
use std::mem;

use flows::{StepFailure, StopCause};
use storage::UnitState;
use tokio::time::Instant;

use crate::request_end::{Ended, Trouble, failures_of};
use crate::runner::Halt;
use crate::step_run::StepRun;
use crate::work_queue::{Line, MemoryRetry, Request, Waiting};

/// A unit that failed by itself. It is not sent again before real work has gone through.
struct Unproven {
    unit: Waiting,
    /// Where it goes back to.
    line: Line,
    /// Requests from this number on were sent after it failed.
    since: u32,
    /// It failed in this run.
    is_new: bool,
}

#[derive(Default)]
pub(crate) struct Blame {
    unproven: Vec<Unproven>,
    /// The units that have failed since one was last finished, with their sizes.
    failed_in_a_row: HashMap<String, u32>,
    /// The size of the step's largest finished unit, whichever run finished it. `None` while there is none.
    largest_finished: Option<u32>,
    /// It has to be shown whether anything goes through: the step was told to wait too often, or an earlier run
    /// did not find it out.
    proof_is_wanted: bool,
    /// The proof ran short of memory: it is tried again with these smaller settings.
    smaller_proof: Option<Request>,
    /// What stops the job if the step now says that its service works.
    failed_proof: Option<Halt>,
    /// A proof failed and the service was indeed down. The next one that fails stops the job.
    has_failed_before: bool,
    /// Units that keep their original, and how many of them this run found.
    given_up: usize,
    given_up_before: usize,
}

impl Blame {
    pub(crate) fn finished(&mut self, size: u32) {
        self.largest_finished = self.largest_finished.max(Some(size));
    }

    pub(crate) fn nothing_is_finished(&self) -> bool {
        self.largest_finished.is_none()
    }

    pub(crate) fn has_unproven(&self) -> bool {
        !self.unproven.is_empty()
    }

    pub(crate) fn has_failures(&self) -> bool {
        !self.failed_in_a_row.is_empty()
    }

    pub(crate) fn failed(&mut self, unit: &Waiting) {
        self.failed_in_a_row.insert(unit.key.clone(), unit.size);
    }

    pub(crate) fn want_proof(&mut self) {
        self.proof_is_wanted = true;
    }

    pub(crate) fn gave_up(&mut self) {
        self.given_up += 1;
    }

    /// What was given up so far was given up by an earlier run. If that run left failures waiting for proof, this
    /// one begins with it: what stopped the job may still be there, and then no other unit has to meet it.
    pub(crate) fn starts_here(&mut self) {
        self.given_up_before = self.given_up;
        self.proof_is_wanted = self.has_unproven() && !self.nothing_is_finished();
    }

    /// A unit that an earlier run left waiting for proof.
    pub(crate) fn add_from_before(&mut self, unit: Waiting, line: Line) {
        self.unproven.push(Unproven {
            unit,
            line,
            since: 0,
            is_new: false,
        });
    }

    /// The size that real work must have to show something about everything that has failed.
    fn size_to_prove(&self) -> u32 {
        let unproven = self.unproven.iter().map(|failed| failed.unit.size);
        let sizes = unproven.chain(self.failed_in_a_row.values().copied());
        sizes.max().unwrap_or_default()
    }
}

/// How often it has failed, as far as is known: more than once in one outage only while nothing is finished.
fn tries(failed: &Unproven) -> u32 {
    failed.unit.failures.counted + failed.unit.failures.unproven
}

pub(crate) fn nothing_could_be_done(step: &str, example: &str) -> Halt {
    let why = format!("Nothing in the step \"{step}\" could be done. For example: {example}");
    Halt::failed(StopCause::TooManyPartsFailed, why)
}

impl StepRun<'_> {
    /// A unit failed in a request of its own, with nothing beside it or with an answer to that very request.
    pub(crate) fn failed_by_itself(
        &mut self,
        mut unit: Waiting,
        line: Line,
        was_refused: bool,
        reason: String,
    ) -> Result<(), Halt> {
        self.counts.passing_reason.clone_from(&reason);
        unit.singly = true;
        unit.failures.was_refused = was_refused;
        unit.failures.reason = reason;
        if !self.has_service {
            return self.count_against(unit, line);
        }
        unit.failures.unproven += 1;
        self.storage
            .save_failures(&unit.key, &unit.failures, &self.list)?;
        self.blame.failed(&unit);
        self.blame.unproven.push(Unproven {
            line: if was_refused {
                line
            } else {
                self.line_to_run_alone_in(line)
            },
            since: self.next_request,
            is_new: true,
            unit,
        });
        Ok(())
    }

    /// Counts what `unit.failures` says of its latest failure. After enough of them the unit keeps its original,
    /// and until then it waits, longer each time, before it is tried again in a request of its own.
    pub(crate) fn count_against(&mut self, mut unit: Waiting, line: Line) -> Result<(), Halt> {
        unit.singly = true;
        let failures = &mut unit.failures;
        failures.counted += 1;
        failures.unproven = 0;
        let count = failures.counted;
        let limit = if failures.was_refused {
            self.policy.refusals_before_skip
        } else {
            self.policy.failures_before_skip
        };
        if count >= limit {
            let reason = &failures.reason;
            let why = if failures.was_refused {
                reason.clone()
            } else {
                format!("It failed {count} times. {reason}")
            };
            return self.skip(&unit.key, &why);
        }
        self.counts.passing_reason.clone_from(&failures.reason);
        self.storage
            .save_failures(&unit.key, &unit.failures, &self.list)?;
        let until = Instant::now() + self.policy.delay(count);
        self.queue.put_off(vec![unit], until, line);
        Ok(())
    }

    /// The request of this number finished units of this size together. What failed before it was sent, and is
    /// no larger, counts now.
    pub(crate) fn real_work_went_through(&mut self, number: u32, size: u64) -> Result<(), Halt> {
        self.counts.waits_without_progress = 0;
        self.blame.failed_in_a_row.clear();
        self.blame.proof_is_wanted = false;
        self.blame.has_failed_before = false;
        let largest = self.blame.largest_finished.unwrap_or_default();
        self.count_those(|failed| {
            failed.since <= number && size >= u64::from(failed.unit.size.min(largest))
        })
    }

    /// The step's small request was answered. While nothing is finished there is no work to do again, so that
    /// has to be proof enough of a refusal.
    pub(crate) fn small_request_went_through(&mut self) -> Result<(), Halt> {
        if self.blame.nothing_is_finished() {
            self.count_those(|failed| failed.unit.failures.was_refused)?;
        }
        Ok(())
    }

    fn count_those(&mut self, is_proven: impl Fn(&Unproven) -> bool) -> Result<(), Halt> {
        let unproven = mem::take(&mut self.blame.unproven);
        let (proven, others) = unproven.into_iter().partition(is_proven);
        self.blame.unproven = others;
        let proven: Vec<Unproven> = proven;
        for failed in proven {
            self.count_against(failed.unit, failed.line)?;
        }
        Ok(())
    }

    /// Whether nothing more may be sent before real work has gone through.
    pub(crate) fn needs_proof(&self) -> bool {
        let blame = &self.blame;
        let in_a_row = if blame.nothing_is_finished() {
            blame.unproven.iter().filter(|failed| failed.is_new).count()
        } else {
            blame.failed_in_a_row.len()
        };
        blame.proof_is_wanted
            || blame.smaller_proof.is_some()
            || in_a_row >= self.policy.failing_units_in_a_row
            || (self.queue.is_empty() && blame.has_unproven())
    }

    /// A finished unit, to be done again: the smallest that is as large as what failed, or else the largest.
    /// While nothing is finished, the units that failed are given another turn instead.
    pub(crate) fn next_proof(&mut self) -> Result<Option<Request>, Halt> {
        if let Some(smaller) = self.blame.smaller_proof.take() {
            return Ok(Some(smaller));
        }
        if self.blame.nothing_is_finished() {
            return self.take_another_turn().map(|()| None);
        }
        let mut finished = self.storage.units(&self.list)?;
        finished.retain(|unit| unit.state == UnitState::Done);
        let size = self.blame.size_to_prove();
        let large_enough = finished.iter().filter(|unit| unit.size >= size);
        let chosen = large_enough
            .min_by_key(|unit| unit.size)
            .or_else(|| finished.iter().max_by_key(|unit| unit.size));
        let Some(chosen) = chosen else {
            // Not to be expected: what was finished is gone. Then there is nothing to show it with.
            self.blame.largest_finished = None;
            return Ok(None);
        };
        Ok(Some(Request::proof(Waiting {
            key: chosen.key.clone(),
            size: chosen.size,
            section: chosen.section,
            singly: true,
            ..Waiting::default()
        })))
    }

    /// Nothing is finished and nothing else is left to send, or too much has failed in a row.
    fn take_another_turn(&mut self) -> Result<(), Halt> {
        self.blame.proof_is_wanted = false;
        let failed = mem::take(&mut self.blame.unproven);
        let new = failed.iter().filter(|failed| failed.is_new).count();
        if new >= self.policy.failing_units_in_a_row {
            let reason = &self.counts.passing_reason;
            let why = format!(
                "Nothing is finished yet, and {new} parts have failed one after another. {reason}"
            );
            return Err(Halt::paused(StopCause::KeptFailing, why));
        }
        let limit = self.policy.failures_before_skip;
        if failed.iter().all(|failed| tries(failed) >= limit) {
            let example = failed.first().map(|failed| &failed.unit.failures.reason);
            let example = example.map(String::as_str).unwrap_or_default();
            return Err(nothing_could_be_done(&self.list.step, example));
        }
        let now = Instant::now();
        for failed in failed {
            let tries = tries(&failed);
            if tries < limit {
                // Those that failed less often come first, as they wait less long.
                let until = now + self.policy.delay(tries);
                self.queue.put_off(vec![failed.unit], until, failed.line);
            } else {
                self.blame.unproven.push(Unproven {
                    is_new: false,
                    ..failed
                });
            }
        }
        Ok(())
    }

    /// A finished unit was done again. Whether that went through is all that counts: nothing of it is saved.
    pub(crate) fn proof_ended(&mut self, ended: Ended) -> Result<Option<Halt>, Halt> {
        let Ended {
            number,
            request,
            recorder,
            thrown,
            ..
        } = ended;
        let outcome = recorder.close();
        if let Some(stop) = self.stop_asked_for(&thrown, &outcome)? {
            return Ok(Some(stop));
        }
        self.check_stop()?;
        let size = request.size();
        let failure = failures_of(request.units.clone(), outcome, &thrown).pop();
        let (cause, reason) = match failure.map(|failed| failed.trouble) {
            // An answer came, for real work.
            None | Some(Trouble::Known(StepFailure::UnusableAnswer { .. })) => {
                self.real_work_went_through(number, size)?;
                return Ok(None);
            }
            Some(Trouble::Known(StepFailure::WaitAndRetry { wait, reason })) => {
                return Ok(self.told_to_wait_once_more(wait, &reason));
            }
            Some(Trouble::Known(StepFailure::ReduceLoad { reason })) => {
                if request.memory_retry.is_none() {
                    // Only whether it goes through matters, so the smallest settings are next.
                    self.blame.smaller_proof = Some(Request {
                        memory_retry: Some(MemoryRetry {
                            smaller_by: self.policy.load_reductions_before_giving_up,
                            first_sent: number,
                            reason,
                        }),
                        ..request
                    });
                    return Ok(None);
                }
                self.doubt.ask_about_memory(&reason);
                (StopCause::NotEnoughMemory, reason)
            }
            Some(Trouble::Known(StepFailure::SkipUnit { reason })) => {
                (StopCause::NeedsAttention, reason)
            }
            Some(Trouble::Known(failure)) => (StopCause::KeptFailing, failure.to_string()),
            Some(Trouble::Unexpected(what)) => (StopCause::KeptFailing, Trouble::unexpected(what)),
        };
        let why = format!("Even a part that was finished before does not go through now. {reason}");
        let stop = Halt::paused(cause, why);
        if self.blame.has_failed_before {
            return Ok(Some(stop));
        }
        // It may be an outage that passes by itself, which the step can tell.
        self.counts.passing_reason = reason;
        self.blame.failed_proof = Some(stop);
        self.doubt.ask();
        Ok(None)
    }

    /// The step says that its service works. That is the stop for a proof that failed, unless the service was
    /// down in between.
    pub(crate) fn stop_of_a_failed_proof(&mut self, was_down: bool) -> Option<Halt> {
        let stop = self.blame.failed_proof.take()?;
        if was_down {
            self.blame.has_failed_before = true;
            return None;
        }
        Some(stop)
    }

    /// The settings for another try of a request that did not fit: the same with nothing beside it, then smaller
    /// step by step. `None` after the smallest.
    pub(crate) fn smaller(
        &self,
        earlier: Option<&MemoryRetry>,
        number: u32,
        reason: &str,
    ) -> Option<MemoryRetry> {
        let (smaller_by, first_sent) = match earlier {
            None => (0, number),
            Some(retry) => (retry.smaller_by + 1, retry.first_sent),
        };
        (smaller_by <= self.policy.load_reductions_before_giving_up).then(|| MemoryRetry {
            smaller_by,
            first_sent,
            reason: reason.into(),
        })
    }

    /// Too many units keep their original with none finished, which this run has not told yet: a model whose
    /// answers are never usable would otherwise be paid for the whole document. A resume goes on without asking.
    pub(crate) fn stop_as_nothing_is_usable(&self) -> Option<Halt> {
        let most = self.policy.failing_units_in_a_row;
        let blame = &self.blame;
        let is_told = blame.given_up_before >= most || blame.given_up < most;
        let nothing_is_left = self.queue.is_empty() && !blame.has_unproven();
        if !self.has_service || !blame.nothing_is_finished() || is_told || nothing_is_left {
            return None;
        }
        let why = format!(
            "Nothing is finished yet, and {} parts keep their original. {}",
            blame.given_up, self.counts.passing_reason
        );
        Some(Halt::paused(StopCause::KeptFailing, why))
    }

    /// Its own line when the step takes one request at a time anyway, and otherwise the end.
    pub(crate) fn line_to_run_alone_in(&self, line: Line) -> Line {
        if self.step.info.requests_at_once <= 1 {
            line
        } else {
            Line::Suspects
        }
    }
}
