//! When a failure leaves it open whose fault it was, the step is asked whether what it works with is working.
//! While it is not, nothing new is sent. "Working" means only that others may go on: whose fault the failure
//! was is settled by real work (see `blame`).

use std::future::Future;
use std::time::Duration;

use flows::{StepError, StepFailure, StopCause};
use tokio::time::{Instant, timeout};

use crate::JobEvent;
use crate::catch_panic::{Panicked, catching_panic};
use crate::runner::Halt;
use crate::step_run::StepRun;

/// What is not known about the service, if anything.
#[derive(Default)]
pub(crate) struct Doubt {
    /// There is something to ask about, and nothing new is sent meanwhile.
    is_open: bool,
    /// Something did not fit even by itself with the smallest settings: the question is asked with those.
    memory: Option<String>,
    /// It was found not to be working since the doubt began.
    was_down: bool,
    /// Answers in a row that it is not working.
    not_working: u32,
    /// Not to be asked before this.
    pub(crate) ask_from: Option<Instant>,
}

impl Doubt {
    pub(crate) fn is_open(&self) -> bool {
        self.is_open
    }

    pub(crate) fn ask(&mut self) {
        self.is_open = true;
    }

    pub(crate) fn ask_about_memory(&mut self, reason: &str) {
        self.is_open = true;
        self.memory = Some(reason.into());
    }
}

/// The step's answer or its panic, and `None` when nothing came in time.
pub(crate) type Answer = Option<Result<Result<(), StepError>, Panicked>>;

pub(crate) fn did_not_fit(reason: &str) -> String {
    format!("Even by itself, with smaller settings, it did not fit. {reason}")
}

impl<'a> StepRun<'a> {
    /// The question, which is asked when first polled and dropped like any request.
    pub(crate) fn ask(&self) -> impl Future<Output = Answer> + use<'a> {
        let step = self.step.step.as_ref();
        let mut input = self.input.clone();
        if self.doubt.memory.is_some() {
            input.load_reductions += self.policy.load_reductions_before_giving_up;
        }
        let limit = self.policy.longest_wait_for_service_answer;
        async move {
            let asked = catching_panic(async {
                match step.check_service(&input) {
                    Some(answer) => answer.await,
                    None => Ok(()),
                }
            });
            timeout(limit, asked).await.ok()
        }
    }

    /// Acts on the answer. A stop that is returned as a value lets the requests in flight end first.
    pub(crate) fn answered(&mut self, answer: Answer) -> Result<Option<Halt>, Halt> {
        let error = match &answer {
            Some(Ok(Ok(()))) => return self.works(),
            Some(Ok(Err(error))) => Some(error),
            Some(Err(Panicked)) | None => None,
        };
        if let Some(error) = error
            && let Some(stop) = self.trouble_with_the_whole_job(error)?
        {
            return Ok(Some(stop));
        }
        Ok(
            match error.and_then(|error| error.downcast_ref::<StepFailure>()) {
                // An answer came.
                Some(StepFailure::UnusableAnswer { .. }) => return self.works(),
                Some(StepFailure::SkipUnit { reason }) => {
                    let why =
                        format!("Even a small request of the step's own is refused. {reason}");
                    Some(Halt::paused(StopCause::NeedsAttention, why))
                }
                Some(StepFailure::WaitAndRetry { wait, reason }) => {
                    self.doubt.was_down = true;
                    let stop = self.told_to_wait_once_more(*wait, reason);
                    self.doubt.ask_from = self.pace.held_until(Instant::now());
                    stop
                }
                failure => match &self.doubt.memory {
                    Some(reason) => {
                        let why = did_not_fit(reason);
                        Some(Halt::paused(StopCause::NotEnoughMemory, why))
                    }
                    None => {
                        let why = match failure {
                            Some(failure) => failure.to_string(),
                            None if answer.is_none() => "It does not answer.".into(),
                            None => self.counts.passing_reason.clone(),
                        };
                        self.not_working(why)
                    }
                },
            },
        )
    }

    fn works(&mut self) -> Result<Option<Halt>, Halt> {
        let was_down = self.doubt.was_down;
        self.doubt = Doubt::default();
        if let Some(stop) = self.stop_of_a_failed_proof(was_down) {
            return Ok(Some(stop));
        }
        self.small_request_went_through()?;
        Ok(None)
    }

    fn not_working(&mut self, why: String) -> Option<Halt> {
        self.doubt.was_down = true;
        self.doubt.not_working += 1;
        if self.doubt.not_working >= self.policy.not_working_answers_before_pause {
            return Some(Halt::paused(StopCause::KeptFailing, why));
        }
        self.counts.passing_reason = why;
        let delay = self.policy.delay(self.doubt.not_working);
        self.doubt.ask_from = Some(Instant::now() + delay);
        None
    }

    /// The service itself said so, to a request that shows nothing about any one unit. Too often with nothing
    /// finished, and the job pauses.
    pub(crate) fn told_to_wait_once_more(&mut self, told: Duration, reason: &str) -> Option<Halt> {
        self.counts.waits_without_progress += 1;
        if self.counts.waits_without_progress >= self.policy.waits_without_progress {
            return Some(Halt::paused(StopCause::ProviderLimit, reason));
        }
        self.wait_as_told(told, reason);
        None
    }

    /// Holds back new requests for as long as was told, and says so.
    pub(crate) fn wait_as_told(&mut self, told: Duration, reason: &str) {
        // No time named: the growing delay.
        let wait = if told.is_zero() {
            self.policy.delay(self.counts.waits_without_progress)
        } else {
            self.policy.wait(told)
        };
        if self.pace.hold(wait) {
            let reason = reason.into();
            (self.report)(JobEvent::Waiting { wait, reason });
        }
    }
}
