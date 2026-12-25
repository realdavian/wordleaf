//! What the runner does when a failure leaves it open whose fault it was: it asks the step whether what it
//! works with is working.
#![allow(clippy::unwrap_used)]

mod support;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use flows::{StepError, StepFailure, StopCause};
use storage::{JobId, JobState, UnitState};
use support::*;
use tokio::time::Instant;

/// Runs a job whose only step `translate` is made by `make` from the script of it.
async fn run(harness: &Harness, make: impl FnOnce(Script) -> Script) -> (JobId, JobState) {
    let job = harness.job(&["translate"]);
    let step = make(harness.script("translate").units(&TEN)).build();
    let state = harness.run(&harness.runner(vec![step]), &job).await;
    (job, state)
}

/// Fails the unit `unit` every time with `failure`, and finishes the others.
fn always(unit: &'static str, failure: StepFailure) -> Work {
    failing(failure, &[(unit, usize::MAX)])
}

/// How long ago `start` was, so that a service can be down for a while.
fn down_for(start: Instant, length: u64) -> impl Fn() -> bool + Send + Sync + Clone + 'static {
    move || start.elapsed() < Duration::from_secs(length)
}

fn times(harness: &Harness, unit: &str) -> usize {
    let asked = harness.asked("translate").concat();
    asked.iter().filter(|asked| *asked == unit).count()
}

#[tokio::test(start_paused = true)]
async fn a_unit_is_given_up_after_four_unclear_failures_while_the_service_works() {
    let harness = Harness::new();

    let (_, state) = run(&harness, |step| {
        step.work(always("j", no_clear_answer("500")))
    })
    .await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.skipped()["j"], "It failed 4 times. 500");
    assert_eq!(times(&harness, "j"), 4);
    assert_eq!(harness.questions(), 4);
    assert_eq!(harness.waits(), seconds(&[1, 2, 4]));
}

#[tokio::test(start_paused = true)]
async fn a_unit_that_failed_beside_another_still_has_all_four_tries_of_its_own() {
    let harness = Harness::new();
    let tries = AtomicUsize::new(0);
    // "b" fails four times: first while "a" is in flight beside it, which can have brought down what serves
    // them both, and then three times by itself.
    let shaky = async_work(move |units, _, results| {
        let unit = units[0].clone();
        let fails = unit == "b" && tries.fetch_add(1, Ordering::Relaxed) < 4;
        async move {
            if unit == "a" {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            if fails {
                return Err(no_clear_answer("500").into());
            }
            results.finish(&unit, b"")
        }
    });

    let (_, state) = run(&harness, |step| step.at_once(2).work(shaky)).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.skipped_units(), [] as [String; 0]);
    assert_eq!(times(&harness, "b"), 5);
}

#[tokio::test(start_paused = true)]
async fn units_that_keep_failing_beside_others_are_tried_one_at_a_time() {
    let harness = Harness::new();
    let shaky = async_work(move |units, _, results| async move {
        tokio::time::sleep(Duration::from_millis(10)).await;
        if ["a", "b"].contains(&units[0].as_str()) {
            return Err(no_clear_answer("500").into());
        }
        results.finish(&units[0], b"")
    });

    let (_, state) = run(&harness, |step| step.at_once(2).work(shaky)).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.skipped_units(), ["a", "b"]);
    // Twice side by side, and then four times alone.
    assert_eq!((times(&harness, "a"), times(&harness, "b")), (6, 6));
}

#[tokio::test(start_paused = true)]
async fn while_nothing_is_finished_the_units_that_fail_take_turns_one_at_a_time() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (in_flight, most_after_the_first) = (now, most.clone());
    let sent = AtomicUsize::new(0);
    let never = async_work(move |_, _, _| {
        let is_later = sent.fetch_add(1, Ordering::Relaxed) >= 2;
        let (in_flight, most) = (in_flight.clone(), most_after_the_first.clone());
        async move {
            let beside = in_flight.fetch_add(1, Ordering::Relaxed);
            if is_later {
                most.fetch_max(beside, Ordering::Relaxed);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            in_flight.fetch_sub(1, Ordering::Relaxed);
            Err(no_clear_answer("500").into())
        }
    });
    let step = harness.script("translate").units(&["a", "b"]);
    let step = step.at_once(2).work(never).build();

    let state = harness.run(&harness.runner(vec![step]), &job).await;

    assert_eq!(state, JobState::Failed);
    let why = "Nothing in the step \"translate\" could be done. For example: 500";
    assert_eq!(harness.reason(&job), why);
    // Once side by side, and then four times alone.
    assert_eq!((times(&harness, "a"), times(&harness, "b")), (5, 5));
    assert_eq!(most.load(Ordering::Relaxed), 0);
    // Nothing is held against them when the job is resumed.
    assert!(harness.skipped().is_empty());
    let units = harness.units("translate", &job);
    let nothing = storage::UnitFailures::default();
    assert!(units.iter().all(|unit| unit.failures == nothing));
    assert!(units.iter().all(|unit| unit.state == UnitState::Pending));
}

#[tokio::test(start_paused = true)]
async fn nothing_is_asked_when_another_unit_was_finished_since_the_request_was_sent() {
    let harness = Harness::new();
    let first = AtomicUsize::new(0);
    let shaky = async_work(move |units, _, results| {
        let fails = units[0] == "a" && first.fetch_add(1, Ordering::Relaxed) == 0;
        async move {
            let time = if units[0] == "a" { 100 } else { 30 };
            tokio::time::sleep(Duration::from_millis(time)).await;
            if fails {
                return Err(no_clear_answer("500").into());
            }
            results.finish(&units[0], b"")
        }
    });

    let (_, state) = run(&harness, |step| step.at_once(2).work(shaky)).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.saved().len(), 10);
    assert_eq!(harness.questions(), 0);
}

#[tokio::test(start_paused = true)]
async fn while_the_service_is_not_working_nothing_is_blamed_and_nothing_new_is_sent() {
    let harness = Harness::new();
    let is_down = down_for(Instant::now(), 10);
    let down = is_down.clone();
    let service = work(move |units, _, results| {
        if down() {
            return Err(no_clear_answer("503").into());
        }
        results.finish(&units[0], b"")
    });

    let (_, state) = run(&harness, |step| {
        step.work(service).answers(not_working_while(is_down))
    })
    .await;

    assert_eq!(state, JobState::Done);
    assert!(harness.skipped().is_empty());
    // Only the request that found out, and each unit once when it was back.
    assert_eq!(harness.asked("translate").len(), 11);
    // Asked at 0, 1, 3, 7 and 15 seconds.
    assert_eq!(harness.questions(), 5);
}

#[tokio::test(start_paused = true)]
async fn a_service_that_stays_down_pauses_the_job_after_about_half_a_minute() {
    let harness = Harness::new();
    let offline = work(|_, _, _| Err(no_clear_answer("503").into()));
    let start = Instant::now();

    let (job, state) = run(&harness, |step| {
        step.work(offline).answers(not_working_while(|| true))
    })
    .await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::KeptFailing);
    let why = "It does not answer the small request.";
    assert!(
        harness.reason(&job).contains(why),
        "{}",
        harness.reason(&job)
    );
    assert_eq!(since(start), Duration::from_secs(31));
    assert_eq!(harness.waits(), seconds(&[1, 2, 4, 8, 16]));
    assert_eq!(harness.asked("translate").len(), 1);
    assert_eq!(harness.questions(), 6);
    assert!(harness.skipped().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_question_that_is_not_answered_in_time_counts_as_not_working() {
    let harness = Harness::new();
    let offline = work(|_, _, _| Err(no_clear_answer("503").into()));
    let silent: Answer = Arc::new(|| Box::pin(std::future::pending()));
    let start = Instant::now();

    let (job, state) = run(&harness, |step| step.work(offline).answers(silent)).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::KeptFailing);
    assert_eq!(since(start), Duration::from_secs(6 * 30 + 31));
    assert!(harness.skipped().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_service_that_says_it_is_not_ready_is_waited_for() {
    let harness = Harness::new();
    let is_down = down_for(Instant::now(), 20);
    let down = is_down.clone();
    let service = work(move |units, _, results| {
        if down() {
            return Err(no_clear_answer("The connection was closed.").into());
        }
        results.finish(&units[0], b"")
    });
    let loading = answering(move || {
        if is_down() {
            return Err(wait(5, "The model is loading.").into());
        }
        Ok(())
    });

    let (_, state) = run(&harness, |step| step.work(service).answers(loading)).await;

    assert_eq!(state, JobState::Done);
    assert!(harness.skipped().is_empty());
    assert_eq!(harness.waits(), seconds(&[5, 5, 5, 5, 1]));
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_the_job_cannot_go_on_stops_it() {
    let harness = Harness::new();
    let shaky = always("a", no_clear_answer("500"));
    let refused = answering(|| {
        Err(StepFailure::StopJob {
            cause: StopCause::KeyRejected,
            why: "The key has run out.".into(),
        }
        .into())
    });

    let (job, state) = run(&harness, |step| step.work(shaky).answers(refused)).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::KeyRejected);
    assert!(harness.skipped().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_the_question_finds_refused_stops_the_job() {
    let harness = Harness::new();
    let shaky = always("a", no_clear_answer("500"));
    let gone = answering(|| Err(io::Error::from(io::ErrorKind::ConnectionRefused).into()));

    let (job, state) = run(&harness, |step| step.work(shaky).answers(gone)).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::NoConnection);
}

#[tokio::test(start_paused = true)]
async fn pausing_drops_the_question() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let offline = work(|_, _, _| Err(no_clear_answer("503").into()));
    let silent: Answer = Arc::new(|| Box::pin(std::future::pending()));
    let step = harness.script("translate").work(offline).answers(silent);
    let runner = harness.runner(vec![step.build()]);
    let start = Instant::now();

    let (state, ()) = tokio::join!(harness.run(&runner, &job), async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        runner.pause(&job).unwrap();
    });

    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::PausedByUser);
    assert_eq!(since(start), Duration::from_secs(5));
}

fn short_of_memory() -> StepFailure {
    StepFailure::ReduceLoad {
        reason: "out of memory".into(),
    }
}

/// A request that holds `c` does not fit, whatever its settings.
fn c_is_too_large() -> Work {
    work(|units, _, results| {
        if units.contains(&"c".to_string()) {
            return Err(short_of_memory().into());
        }
        units.iter().try_for_each(|unit| results.finish(unit, b""))
    })
}

#[tokio::test(start_paused = true)]
async fn what_does_not_fit_even_alone_is_skipped_when_the_small_request_still_fits() {
    let harness = Harness::new();

    let (_, state) = run(&harness, |step| step.per_request(4).work(c_is_too_large())).await;

    assert_eq!(state, JobState::Done);
    // Its neighbours in the request are tried alone first, and are done.
    assert_eq!(harness.skipped_units(), ["c"]);
    assert_eq!(harness.saved().len(), 9);
    // Asked with the smallest settings, after each of its four tries.
    let question = ("translate".to_string(), 4);
    assert_eq!(*harness.questions.lock().unwrap(), vec![question; 4]);
}

#[tokio::test(start_paused = true)]
async fn what_does_not_fit_even_alone_stops_the_job_when_the_small_request_does_not_fit_either() {
    let harness = Harness::new();
    let nothing_fits = answering(|| Err(short_of_memory().into()));

    let (job, state) = run(&harness, |step| {
        step.work(c_is_too_large()).answers(nothing_fits)
    })
    .await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(
        harness.stop(&job).unwrap().cause,
        StopCause::NotEnoughMemory
    );
    assert!(harness.reason(&job).contains("out of memory"));
    assert!(harness.skipped().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_step_that_refuses_even_its_own_small_request_stops_the_job_with_the_reason() {
    let harness = Harness::new();
    let refused = work(|_, _, _| Err(skip("400, no model of that name.").into()));
    let also = answering(|| Err(skip("400, no model of that name.").into()));

    let (job, state) = run(&harness, |step| step.work(refused).answers(also)).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::NeedsAttention);
    assert!(harness.reason(&job).contains("no model of that name"));
    assert_eq!(harness.asked("translate").len(), 1);
    // The unit was not to blame: it waits again.
    let units = harness.units("translate", &job);
    assert!(units.iter().all(|unit| unit.state == UnitState::Pending));
}

#[tokio::test(start_paused = true)]
async fn a_refused_unit_is_given_up_the_second_time_and_the_service_is_asked_about_each_time() {
    for bad in ["a", "c", "j"] {
        let harness = Harness::new();

        let (_, state) = run(&harness, |step| step.work(always(bad, skip("Too long.")))).await;

        assert_eq!(state, JobState::Done);
        assert_eq!(harness.skipped_units(), [bad]);
        assert_eq!(harness.skipped()[bad], "Too long.");
        assert_eq!((times(&harness, bad), harness.questions()), (2, 2), "{bad}");
    }
}

#[derive(Debug, thiserror::Error)]
#[error("the words of the document")]
struct Odd;

#[tokio::test(start_paused = true)]
async fn five_units_that_fail_with_none_finished_pause_the_job_and_none_is_skipped() {
    for is_down in [false, true] {
        let harness = Harness::new();
        let broken = work(|_, _, _| Err(StepError::from(Odd)));

        let (job, state) = run(&harness, |step| {
            step.work(broken)
                .answers(not_working_while(move || is_down))
        })
        .await;

        let reason = harness.reason(&job);
        assert!(!reason.contains("the words"), "{reason}");
        assert_eq!(state, JobState::Paused);
        assert_eq!(harness.stop(&job).unwrap().cause, StopCause::KeptFailing);
        assert!(harness.skipped().is_empty());
        if is_down {
            assert_eq!(harness.asked("translate").len(), 1);
        } else {
            assert!(reason.contains("5 parts have failed"), "{reason}");
            assert!(reason.contains("Odd"), "{reason}");
            assert_eq!(harness.asked("translate").concat(), TEN[..5]);
        }
    }
}
