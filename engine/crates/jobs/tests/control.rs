//! Pause, resume, cancel, and one job at a time.
#![allow(clippy::unwrap_used)]

mod support;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flows::{StepFailure, StopCause, UserAction};
use jobs::{JobEvent, JobRunner, JobRunnerError, RunOptions};
use storage::{JobId, JobState};
use support::*;

/// The runner that the step is running under.
fn runner_of(controls: &Controls) -> Arc<JobRunner> {
    controls.lock().unwrap().clone().unwrap()
}

/// Finishes units, and on first reaching `unit` pauses or cancels its own job and waits to be dropped.
fn holding(at: &'static str, stop: JobState, controls: &Controls, job: &JobId) -> Work {
    let (controls, job) = (controls.clone(), job.clone());
    let held = Arc::new(AtomicBool::new(false));
    async_work(move |units, _, results| {
        let (controls, job, held) = (controls.clone(), job.clone(), held.clone());
        async move {
            for unit in units {
                if unit == at && !held.swap(true, Ordering::Relaxed) {
                    let runner = runner_of(&controls);
                    if stop == JobState::Paused {
                        runner.pause(&job)?;
                    } else {
                        runner.cancel(&job)?;
                    }
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                }
                results.finish(&unit, &unit)?;
            }
            Ok(())
        }
    })
}

#[tokio::test(start_paused = true)]
async fn pausing_or_cancelling_keeps_what_is_done_and_running_again_continues() {
    for stop in [JobState::Paused, JobState::Cancelled] {
        let harness = Harness::new();
        let job = harness.job(&["read"]);
        let work = holding("c", stop, &harness.controls, &job);
        let step = harness
            .script("read")
            .units(&TEN)
            .per_request(4)
            .work(work)
            .build();
        let runner = harness.runner(vec![step]);
        let start = tokio::time::Instant::now();

        let state = harness.run(&runner, &job).await;

        assert_eq!(state, stop);
        assert_eq!(harness.state(&job), stop);
        let cause = if stop == JobState::Paused {
            StopCause::PausedByUser
        } else {
            StopCause::CancelledByUser
        };
        assert_eq!(harness.stop(&job).unwrap().cause, cause);
        assert_eq!(harness.saved(), ["read a", "read b"]);
        assert!(
            since(start) < Duration::from_secs(1),
            "it did not wait for the step"
        );
        // Being stopped is not held against a unit.
        assert!(
            harness
                .units("read", &job)
                .iter()
                .all(|u| !u.is_suspect && u.deaths == 0)
        );

        harness.forget_calls();
        assert_eq!(harness.run(&runner, &job).await, JobState::Done);
        assert_eq!(harness.asked("read")[0], ["c", "d", "e", "f"]);
        assert_eq!(harness.saved().len(), 10);
    }
}

#[tokio::test(start_paused = true)]
async fn cancelling_wins_over_a_reason_to_pause() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let (controls, id) = (harness.controls.clone(), job.clone());
    let cancels_and_fails = work(move |_, _, _| {
        runner_of(&controls).cancel(&id)?;
        Err(StepFailure::StopJob {
            cause: StopCause::KeyRejected,
            why: "No key.".into(),
        }
        .into())
    });
    let runner = harness.runner(vec![harness.script("read").work(cancels_and_fails).build()]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Cancelled);
}

#[tokio::test(start_paused = true)]
async fn a_pause_asked_for_after_a_cancel_does_not_undo_it() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let (controls, id) = (harness.controls.clone(), job.clone());
    let both = work(move |_, _, _| {
        runner_of(&controls).cancel(&id)?;
        runner_of(&controls).pause(&id)?;
        Ok(())
    });
    let runner = harness.runner(vec![harness.script("read").work(both).build()]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Cancelled);
}

#[tokio::test(start_paused = true)]
async fn a_result_handed_over_while_being_paused_is_still_saved() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let (controls, id) = (harness.controls.clone(), job.clone());
    // A step that carries on after the pause, such as a request that was already answered.
    let carries_on = work(move |units, _, results| {
        runner_of(&controls).pause(&id)?;
        for unit in units {
            let _ = results.finish(unit, unit);
        }
        Ok(())
    });
    let step = harness
        .script("read")
        .units(&TEN)
        .per_request(10)
        .work(carries_on)
        .build();

    let state = harness.run(&harness.runner(vec![step]), &job).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.saved().len(), 10);
}

#[tokio::test(start_paused = true)]
async fn what_a_task_of_the_step_hands_over_after_its_request_is_refused() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let kept = Arc::new(Mutex::new(None));
    let keep = kept.clone();
    let keeps_the_results = work(move |units, _, results| {
        *keep.lock().unwrap() = Some(results.clone());
        units.iter().try_for_each(|unit| results.finish(unit, unit))
    });
    let step = harness.script("read").work(keeps_the_results).build();
    harness.run(&harness.runner(vec![step]), &job).await;

    let late = kept.lock().unwrap().take().unwrap();

    assert!(late.finish("c", "changed").is_err());
    assert_eq!(harness.saved().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn pausing_ends_a_wait() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let limited = failing(wait(86_400, "limit"), &[("a", 1)]);
    let runner = harness.runner(vec![harness.script("translate").work(limited).build()]);
    let (handle, id) = (runner.clone(), job.clone());
    let start = tokio::time::Instant::now();

    let state = runner
        .run(&job, RunOptions::default(), move |event| {
            if matches!(event, JobEvent::Waiting { .. }) {
                handle.pause(&id).unwrap();
            }
        })
        .await
        .unwrap();

    assert_eq!(state, JobState::Paused);
    assert!(since(start) < Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn dropping_a_run_pauses_the_job() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let limited = failing(wait(60, "limit"), &[("a", 1)]);
    let step = harness.script("translate").at_once(3).work(limited).build();
    let runner = harness.runner(vec![step]);

    let run = harness.run(&runner, &job);
    assert!(
        tokio::time::timeout(Duration::from_secs(10), run)
            .await
            .is_err()
    );

    assert_eq!(harness.state(&job), JobState::Paused);
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::PausedByUser);
    assert!(
        harness
            .units("translate", &job)
            .iter()
            .all(|u| !u.is_suspect)
    );
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
}

#[tokio::test(start_paused = true)]
async fn dropping_a_run_while_a_step_is_working_releases_its_units() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let endless = async_work(|_, _, _| async {
        std::future::pending::<()>().await;
        Ok(())
    });
    let step = harness.script("translate").at_once(3).work(endless).build();
    let runner = harness.runner(vec![step]);

    let run = harness.run(&runner, &job);
    assert!(
        tokio::time::timeout(Duration::from_secs(10), run)
            .await
            .is_err()
    );

    let units = harness.units("translate", &job);
    assert!(
        units
            .iter()
            .all(|u| u.state == storage::UnitState::Pending && !u.is_suspect)
    );
}

#[tokio::test(start_paused = true)]
async fn runs_one_job_at_a_time() {
    let harness = Harness::new();
    let jobs = [harness.job(&["read"]), harness.job(&["read"])];
    let now = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let (running, highest) = (now.clone(), most.clone());
    let slow = async_work(move |units, _, results| {
        let (now, most) = (running.clone(), highest.clone());
        async move {
            most.fetch_max(now.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
            tokio::time::sleep(Duration::from_secs(5)).await;
            units
                .iter()
                .try_for_each(|unit| results.finish(unit, b""))?;
            now.fetch_sub(1, Ordering::Relaxed);
            Ok(())
        }
    });
    let runner = harness.runner(vec![
        harness.script("read").per_request(3).work(slow).build(),
    ]);

    let states = tokio::join!(
        harness.run(&runner, &jobs[0]),
        harness.run(&runner, &jobs[1])
    );

    assert_eq!(states, (JobState::Done, JobState::Done));
    assert_eq!(most.load(Ordering::Relaxed), 1);
}

#[tokio::test(start_paused = true)]
async fn a_job_that_waits_for_its_turn_can_be_cancelled() {
    let harness = Harness::new();
    let jobs = [harness.job(&["read"]), harness.job(&["read"])];
    let (controls, second) = (harness.controls.clone(), jobs[1].clone());
    let cancels_the_other = async_work(move |units, _, results| {
        let (controls, second) = (controls.clone(), second.clone());
        async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            runner_of(&controls).cancel(&second)?;
            tokio::time::sleep(Duration::from_secs(5)).await;
            units.iter().try_for_each(|unit| results.finish(unit, b""))
        }
    });
    let step = harness
        .script("read")
        .per_request(3)
        .work(cancels_the_other)
        .build();
    let runner = harness.runner(vec![step]);

    let states = tokio::join!(
        harness.run(&runner, &jobs[0]),
        harness.run(&runner, &jobs[1])
    );

    assert_eq!(states, (JobState::Done, JobState::Cancelled));
    assert_eq!(harness.asked("read").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_running_job_cannot_be_started_again_or_deleted() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let refusals = Arc::new(Mutex::new(Vec::new()));
    let (controls, id, seen) = (harness.controls.clone(), job.clone(), refusals.clone());
    let meddles = async_work(move |units, _, results| {
        let (controls, id, seen) = (controls.clone(), id.clone(), seen.clone());
        async move {
            let runner = runner_of(&controls);
            let again = runner.run(&id, RunOptions::default(), |_| {}).await;
            let deleted = runner.delete(&id);
            seen.lock().unwrap().extend([
                matches!(again, Err(JobRunnerError::JobIsRunning)),
                matches!(deleted, Err(JobRunnerError::JobIsRunning)),
            ]);
            units.iter().try_for_each(|unit| results.finish(unit, b""))
        }
    });
    let step = harness.script("read").units(&["a"]).work(meddles).build();
    let runner = harness.runner(vec![step]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert_eq!(*refusals.lock().unwrap(), [true, true]);
    runner.delete(&job).unwrap();
    assert!(harness.storage.jobs().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_job_says_why_it_stands_stopped_and_a_finished_one_says_nothing() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    assert_eq!(harness.stop(&job), None);

    harness
        .storage
        .set_state(&job, JobState::Running, None, None)
        .unwrap();
    harness.storage.recover_unfinished_work().unwrap();

    let stop = harness.stop(&job).unwrap();
    assert_eq!(
        (stop.cause, stop.action()),
        (StopCause::AppStopped, UserAction::Resume)
    );
    let runner = harness.runner(vec![harness.script("read").build()]);
    harness.run(&runner, &job).await;
    assert_eq!(harness.stop(&job), None);
}

#[tokio::test(start_paused = true)]
async fn a_job_that_is_not_running_can_be_paused_or_cancelled() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let runner = harness.runner(vec![harness.script("read").build()]);

    runner.cancel(&job).unwrap();

    assert_eq!(harness.state(&job), JobState::Cancelled);
    assert_eq!(
        harness.stop(&job).unwrap().cause,
        StopCause::CancelledByUser
    );

    harness.run(&runner, &job).await;
    runner.pause(&job).unwrap();
    assert_eq!(
        harness.state(&job),
        JobState::Done,
        "a finished job stays finished"
    );

    let missing = runner.pause(&JobId::from("none"));
    assert!(missing.is_err());
}

#[tokio::test(start_paused = true)]
async fn pausing_a_job_that_is_neither_queued_nor_running_changes_nothing() {
    let harness = Harness::new();
    let runner = harness.runner(vec![harness.script("read").build()]);
    let states = [
        JobState::Paused,
        JobState::Failed,
        JobState::Cancelled,
        JobState::Done,
        JobState::Interrupted,
    ];
    for state in states {
        let job = harness.job(&["read"]);
        harness
            .storage
            .set_state(&job, state, Some("keyRejected"), Some("No key."))
            .unwrap();

        runner.pause(&job).unwrap();

        assert_eq!(harness.state(&job), state);
        assert_eq!(harness.reason(&job), "No key.");
    }
    let queued = harness.job(&["read"]);

    runner.pause(&queued).unwrap();

    assert_eq!(harness.state(&queued), JobState::Paused);
}
