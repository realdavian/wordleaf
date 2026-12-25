//! What the runner reports, and why a saved job stands stopped.

use std::time::Duration;

use flows::{JobStop, StopCause};
use storage::{JobRecord, JobState};

/// What the runner reports. Events are sent after what they report has been saved, and are only hints: the
/// saved job is the truth.
#[derive(Debug, Clone, PartialEq)]
pub enum JobEvent {
    Started,
    /// `settled` is how many units were already finished or skipped.
    StepStarted {
        step: String,
        units: usize,
        settled: usize,
    },
    UnitSaved {
        step: String,
        unit: String,
    },
    /// The unit keeps its original.
    UnitSkipped {
        step: String,
        unit: String,
        reason: String,
    },
    Waiting {
        wait: Duration,
        reason: String,
    },
    ReducedLoad {
        reductions: u32,
        reason: String,
    },
    /// The last event of a run. `stop` is `None` when the job is done.
    Stopped {
        state: JobState,
        stop: Option<JobStop>,
    },
}

/// Why the job stands stopped before it is complete, and what to do. `None` when it is done, running or
/// waiting to run.
pub fn why_stopped(job: &JobRecord) -> Option<JobStop> {
    let usual = match job.state {
        JobState::Done | JobState::Queued | JobState::Running => return None,
        JobState::Interrupted => StopCause::AppStopped,
        JobState::Paused => StopCause::PausedByUser,
        JobState::Cancelled => StopCause::CancelledByUser,
        JobState::Failed => StopCause::TooManyPartsFailed,
    };
    let cause = job
        .stop_cause
        .as_deref()
        .and_then(StopCause::from_name)
        .unwrap_or(usual);
    let why = job
        .reason
        .clone()
        .unwrap_or_else(|| cause.usual_why().into());
    Some(JobStop::new(cause, why))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(state: JobState, cause: Option<&str>) -> JobRecord {
        JobRecord {
            id: "job".into(),
            state,
            stop_cause: cause.map(Into::into),
            reason: None,
            flow: Vec::new(),
            source_name: "source".into(),
            source_digest: String::new(),
            source_language: "en".into(),
            target_language: "zh".into(),
            made_at: 0,
            output: None,
        }
    }

    #[test]
    fn only_a_stopped_job_has_a_reason_and_an_unsaved_cause_is_told_from_the_state() {
        for state in [JobState::Done, JobState::Queued, JobState::Running] {
            assert_eq!(why_stopped(&job(state, None)), None);
        }
        let cause = |state, cause| why_stopped(&job(state, cause)).map(|stop| stop.cause);
        assert_eq!(
            cause(JobState::Interrupted, None),
            Some(StopCause::AppStopped)
        );
        assert_eq!(
            cause(JobState::Failed, None),
            Some(StopCause::TooManyPartsFailed)
        );
        assert_eq!(
            cause(JobState::Paused, Some("diskFull")),
            Some(StopCause::DiskFull)
        );
        // A cause that a later version added.
        assert_eq!(
            cause(JobState::Paused, Some("new")),
            Some(StopCause::PausedByUser)
        );
    }
}
