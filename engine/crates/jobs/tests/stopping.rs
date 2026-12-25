//! What becomes of the requests in flight when a step asks for the whole job to stop. Cloud answers are paid
//! for, so they may still end, for at most a minute.
#![allow(clippy::unwrap_used)]

mod support;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use flows::{JobStop, StepError, StepFailure, StopCause};
use jobs::JobEvent;
use storage::{JobState, UnitState};
use support::*;

/// How "a" asks for the job to stop, a second in.
#[derive(Clone, Copy)]
enum Asks {
    ByError,
    ForItsUnit,
}

fn no_credit() -> StepFailure {
    StepFailure::StopJob {
        cause: StopCause::NoCredit,
        why: "No credit.".into(),
    }
}

/// "a" asks to stop after 1 s. "b" is done after 10 s. "c" never ends.
fn three_at_once(asks: Asks) -> Work {
    async_work(move |units, _, results| async move {
        match units[0].as_str() {
            "a" => {
                tokio::time::sleep(Duration::from_secs(1)).await;
                match asks {
                    Asks::ByError => Err(no_credit().into()),
                    Asks::ForItsUnit => results.fail("a", no_credit()),
                }
            }
            "c" => {
                std::future::pending::<()>().await;
                Ok(())
            }
            unit => {
                tokio::time::sleep(Duration::from_secs(10)).await;
                results.finish(unit, unit)
            }
        }
    })
}

/// A job of ten units, three at once.
fn job_with(harness: &Harness, step_work: Work) -> (storage::JobId, Arc<jobs::JobRunner>) {
    let job = harness.job(&["translate"]);
    let step = harness.script("translate").units(&TEN).at_once(3);
    (job, harness.runner(vec![step.work(step_work).build()]))
}

#[tokio::test(start_paused = true)]
async fn what_is_in_flight_may_end_for_a_minute_and_nothing_new_starts() {
    for asks in [Asks::ByError, Asks::ForItsUnit] {
        let harness = Harness::new();
        let (job, runner) = job_with(&harness, three_at_once(asks));
        let start = tokio::time::Instant::now();

        let state = harness.run(&runner, &job).await;

        assert_eq!(state, JobState::Paused);
        let stop = JobStop::new(StopCause::NoCredit, "No credit.");
        assert_eq!(harness.stop(&job), Some(stop));
        // "b" ended after the stop was asked for, and is kept. "c" was given up on a minute after it.
        assert_eq!(harness.saved(), ["translate b"]);
        assert_eq!(since(start).as_secs(), 61);
        assert_eq!(harness.asked("translate").concat(), ["a", "b", "c"]);
        let units = harness.units("translate", &job);
        let done = units.iter().filter(|u| u.state == UnitState::Done);
        assert_eq!(done.count(), 1);
        assert!(units.iter().all(|u| u.state != UnitState::Running));
    }
}

#[tokio::test(start_paused = true)]
async fn pausing_or_cancelling_drops_at_once_what_a_stop_was_waiting_for() {
    for (cancels, ends_as) in [(false, JobState::Paused), (true, JobState::Cancelled)] {
        let harness = Harness::new();
        let (job, runner) = job_with(&harness, three_at_once(Asks::ByError));
        let start = tokio::time::Instant::now();

        let (state, ()) = tokio::join!(harness.run(&runner, &job), async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if cancels {
                runner.cancel(&job).unwrap();
            } else {
                runner.pause(&job).unwrap();
            }
        });

        assert_eq!(state, ends_as);
        assert_eq!(since(start).as_secs(), 5);
        assert!(harness.saved().is_empty());
    }
}

/// A full disk, whether the storage finds it as a result is saved or the step meets it, leaves nothing to
/// wait for.
#[tokio::test(start_paused = true)]
async fn a_full_disk_drops_everything_at_once() {
    let full = Arc::new(AtomicBool::new(false));
    let is_full = full.clone();
    let harness = Harness::observed(Arc::new(move |moment| {
        if moment == "writing" && is_full.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        Ok(())
    }));
    // The disk is full by the time "b" hands over, while the stop waits for it.
    let filling = async_work(move |units, input, results| {
        let (full, usual) = (full.clone(), three_at_once(Asks::ByError));
        async move {
            if units[0] == "a" {
                full.store(true, Ordering::Relaxed);
            }
            usual(units, input, results).await
        }
    });
    let (job, runner) = job_with(&harness, filling);
    let start = tokio::time::Instant::now();

    harness.run(&runner, &job).await;

    assert_eq!(since(start).as_secs(), 10);
    let told = harness.events().pop();
    let stop = Some(JobStop::new(StopCause::NoCredit, "No credit."));
    let paused = JobState::Paused;
    assert_eq!(
        told,
        Some(JobEvent::Stopped {
            state: paused,
            stop
        })
    );

    let harness = Harness::new();
    let met_by_the_step = async_work(move |units, input, results| {
        let usual = three_at_once(Asks::ByError);
        async move {
            if units[0] == "a" {
                tokio::time::sleep(Duration::from_secs(1)).await;
                return Err(StepError::from(io::Error::from(io::ErrorKind::StorageFull)));
            }
            usual(units, input, results).await
        }
    });
    let (job, runner) = job_with(&harness, met_by_the_step);
    let start = tokio::time::Instant::now();

    harness.run(&runner, &job).await;

    assert_eq!(since(start).as_secs(), 1);
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::DiskFull);
}
