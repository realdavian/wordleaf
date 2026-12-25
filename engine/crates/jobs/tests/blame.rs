//! The rule for blame: a failure counts against a unit only once real work has gone through after it, and
//! until then the unit is not sent again.
#![allow(clippy::unwrap_used)]

mod support;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flows::{StepFailure, StopCause};
use storage::{JobState, StoredResult, UnitState};
use support::*;
use tokio::time::{Instant, sleep};

const TEN_MINUTES: Duration = Duration::from_secs(600);

/// How long ten minutes of real requests that take too long last: the first `going_through` requests are done,
/// and after them every one fails until ten minutes are over. The small request goes through all the time.
fn slow_for_ten_minutes(going_through: usize) -> Work {
    let until = Instant::now() + TEN_MINUTES;
    let sent = Arc::new(AtomicUsize::new(0));
    async_work(move |units, _, results| {
        let number = sent.fetch_add(1, Ordering::Relaxed);
        async move {
            if number >= going_through && Instant::now() < until {
                sleep(Duration::from_secs(20)).await;
                return Err(no_clear_answer("The request took too long.").into());
            }
            let text = format!("{} sent as number {number}", units[0]);
            results.finish(&units[0], text)
        }
    })
}

#[tokio::test(start_paused = true)]
async fn one_outage_is_one_failure_of_each_unit_however_long_it_lasts() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let step = harness.script("translate").units(&TEN[..6]);
    let runner = harness.runner(vec![step.work(slow_for_ten_minutes(0)).build()]);

    let state = harness.run(&runner, &job).await;

    // Five units, once each, and not one of them is blamed.
    assert_eq!(state, JobState::Paused);
    assert_eq!(
        harness.asked("translate"),
        [["a"], ["b"], ["c"], ["d"], ["e"]]
    );
    assert!(harness.skipped().is_empty());

    sleep(TEN_MINUTES).await;
    harness.forget_calls();
    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Done);
    assert!(harness.skipped().is_empty());
    assert_eq!(harness.saved().len(), 6);
    // What failed goes last, so that the others have their turn.
    assert_eq!(harness.asked("translate")[0], ["f"]);
}

#[tokio::test(start_paused = true)]
async fn a_failed_unit_is_not_sent_again_until_finished_work_has_gone_through_again() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let step = harness.script("translate").units(&["a", "b"]);
    let runner = harness.runner(vec![step.work(slow_for_ten_minutes(1)).build()]);

    let state = harness.run(&runner, &job).await;

    // "a" is done, "b" fails, and "a" done again fails too.
    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.asked("translate"), [["a"], ["b"], ["a"]]);
    let reason = harness.reason(&job);
    assert!(reason.contains("took too long"), "{reason}");

    harness.forget_calls();
    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.asked("translate"), [["a"]]);

    sleep(TEN_MINUTES).await;
    harness.forget_calls();
    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.asked("translate"), [["a"], ["b"]]);
    assert!(harness.skipped().is_empty());
    // What was done again was thrown away.
    assert_eq!(harness.saved(), ["translate a", "translate b"]);
    let kept = harness
        .storage
        .stored("a", &harness.list("translate", &job));
    assert_eq!(
        kept.unwrap(),
        Some(StoredResult::Result(b"a sent as number 0".to_vec()))
    );
}

/// Everything after the first request fails, and the small request goes through. Five units are enough to ask
/// whether real work still does.
#[tokio::test(start_paused = true)]
async fn after_five_failures_in_a_row_a_finished_unit_is_done_again_before_anything_else_is_sent() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let step = harness.script("translate").units(&TEN);
    let runner = harness.runner(vec![step.work(slow_for_ten_minutes(1)).build()]);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.asked("translate").concat().concat(), "abcdefa");
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::KeptFailing);
    let reason = harness.reason(&job);
    assert!(
        reason.contains("Even a part that was finished before does not go through now."),
        "{reason}"
    );
    assert!(harness.skipped().is_empty());

    // While it lasts, the next run meets it with the finished unit alone.
    harness.forget_calls();
    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);
    assert_eq!(harness.asked("translate"), [["a"]]);

    sleep(TEN_MINUTES).await;
    harness.forget_calls();
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
    assert_eq!(harness.asked("translate")[0], ["a"]);
    assert_eq!(harness.saved().len(), 10);
    assert!(harness.skipped().is_empty());
}

/// A request that failed beside others counts once, however many units it held: one failed group is no reason
/// to hold back the rest.
#[tokio::test(start_paused = true)]
async fn a_failed_group_counts_once_among_failures_in_a_row() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let (start, sent) = (Instant::now(), Arc::new(Mutex::new(Vec::new())));
    let log = sent.clone();
    let service = async_work(move |units, _, results| {
        let first = units[0].clone();
        let at = since(start).as_millis();
        log.lock().unwrap().push((first.clone(), at));
        async move {
            // The first group is done after 10 ms. The third takes its place and fails, beside the second.
            let is_quick = first == "0" || first == "20";
            sleep(Duration::from_millis(if is_quick { 10 } else { 1_000 })).await;
            if first == "20" && at == 10 {
                return Err(no_clear_answer("504").into());
            }
            units.iter().try_for_each(|unit| results.finish(unit, b""))
        }
    });
    let step = harness.script("translate").unit_list(numbered(60));
    let step = step.per_request(10).at_once(2).work(service);
    let runner = harness.runner(vec![step.build()]);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Done);
    let sent = sent.lock().unwrap();
    let expected = [("0", 0), ("10", 0), ("20", 10), ("30", 20)];
    assert_eq!(sent[..4], expected.map(|(unit, at)| (unit.to_string(), at)));
}

/// The proof itself may meet an outage. When that is over it is tried once more, and nobody is blamed for it.
#[tokio::test(start_paused = true)]
async fn an_outage_met_while_a_finished_unit_is_done_again_is_waited_out() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let start = Instant::now();
    let is_down = move || (1..20).contains(&since(start).as_secs());
    let service = async_work(move |units, _, results| async move {
        if is_down() {
            return Err(no_clear_answer("502").into());
        }
        // "b" fails by itself, as the service goes down.
        if units[0] == "b" && since(start).as_secs() == 0 {
            sleep(Duration::from_secs(1)).await;
            return Err(no_clear_answer("The connection was closed.").into());
        }
        results.finish(&units[0], b"")
    });
    let step = harness.script("translate").units(&["a", "b"]).work(service);
    let mut asked_first = Some(());
    let asked_first = Arc::new(Mutex::new(asked_first.take()));
    // The first question is answered from before the outage.
    let answer = answering(move || {
        if asked_first.lock().unwrap().take().is_none() && is_down() {
            return Err(no_clear_answer("502").into());
        }
        Ok(())
    });
    let runner = harness.runner(vec![step.answers(answer).build()]);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Done, "{}", harness.reason(&job));
    // "a" is done again in the outage, and again after it, which counts one failure of "b".
    assert_eq!(harness.asked("translate").concat().concat(), "abaab");
    assert!(harness.skipped().is_empty());
}

/// How a finished unit is done again when memory is short: as before, then at once with the smallest settings.
#[tokio::test(start_paused = true)]
async fn a_finished_unit_that_does_not_fit_any_more_is_done_again_with_the_smallest_settings() {
    for fits_when_small in [true, false] {
        let harness = Harness::new();
        let job = harness.job(&["translate"]);
        let log = Arc::new(Mutex::new(Vec::new()));
        let (sent, first) = (log.clone(), AtomicUsize::new(0));
        let short = work(move |units, input, results| {
            let is_first = first.fetch_add(1, Ordering::Relaxed) == 0;
            sent.lock()
                .unwrap()
                .push((units[0].clone(), input.load_reductions));
            if units[0] == "b" && first.load(Ordering::Relaxed) < 4 {
                return Err(no_clear_answer("500").into());
            }
            if is_first || (fits_when_small && (units[0] == "b" || input.load_reductions == 4)) {
                return results.finish(&units[0], b"");
            }
            Err(StepFailure::ReduceLoad {
                reason: "out of memory".into(),
            }
            .into())
        });
        let step = harness.script("translate").units(&["a", "b"]).work(short);
        let runner = harness.runner(vec![step.build()]);

        let state = harness.run(&runner, &job).await;

        let sent = log.lock().unwrap().clone();
        let again = [("a", 0), ("b", 0), ("a", 0), ("a", 4)].map(|(unit, n)| (unit.to_string(), n));
        assert_eq!(sent[..4], again);
        if fits_when_small {
            assert_eq!(state, JobState::Done, "{}", harness.reason(&job));
            assert_eq!(sent[4..], [("b".to_string(), 0)]);
        } else {
            assert_eq!(state, JobState::Paused);
            let cause = harness.stop(&job).unwrap().cause;
            assert_eq!(cause, StopCause::NotEnoughMemory);
        }
        assert!(harness.skipped().is_empty());
        // The speed of the job stays as it was.
        let record = harness.storage.step_record("translate", &job).unwrap();
        assert_eq!(record.unwrap().load_reductions, 0);
    }
}

/// A finished unit that made a file leaves nothing behind when it is done again.
#[tokio::test(start_paused = true)]
async fn a_file_made_by_doing_a_finished_unit_again_is_thrown_away() {
    let harness = Harness::new();
    let job = harness.job(&["draw"]);
    let made = Arc::new(Mutex::new(Vec::new()));
    let (written, tries) = (made.clone(), AtomicUsize::new(0));
    let draws = work(move |units, input, results| {
        let number = tries.fetch_add(1, Ordering::Relaxed);
        if units[0] == "b" && number == 1 {
            return Err(no_clear_answer("500").into());
        }
        let file = input.temporary_folder.join(format!("{number}.png"));
        std::fs::write(&file, format!("{number}"))?;
        written.lock().unwrap().push(file.clone());
        results.finish_file(&units[0], &file, "page.png")
    });
    let step = harness.script("draw").units(&["a", "b"]).work(draws);
    let runner = harness.runner(vec![step.build()]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert_eq!(harness.asked("draw").concat().concat(), "abab");
    let made = made.lock().unwrap();
    assert_eq!(made.len(), 3);
    assert!(made.iter().all(|file| !file.exists()));
    let kept = harness.storage.stored("a", &harness.list("draw", &job));
    let Some(StoredResult::File { path, .. }) = kept.unwrap() else {
        panic!("no file is kept");
    };
    assert_eq!(std::fs::read(path).unwrap(), b"0");
}

/// A limit that holds for one unit only, alone or in a group, is that unit's fault once real work goes through.
#[tokio::test(start_paused = true)]
async fn a_unit_that_is_told_to_wait_for_ever_keeps_its_original_while_others_go_through() {
    for per_request in [1, 5] {
        let harness = Harness::new();
        let job = harness.job(&["translate"]);
        let limited = work(|units, _, results| {
            if units.contains(&"c".to_string()) {
                return Err(wait(0, "429").into());
            }
            units.iter().try_for_each(|unit| results.finish(unit, b""))
        });
        let step = harness.script("translate").units(&TEN).work(limited);
        let step = step.per_request(per_request);
        let runner = harness.runner(vec![step.build()]);

        let state = harness.run(&runner, &job).await;

        if per_request == 5 {
            // Its group is the first, and nothing is finished yet: that may be anything, so the job pauses.
            assert_eq!(state, JobState::Paused);
            assert_eq!(harness.stop(&job).unwrap().cause, StopCause::ProviderLimit);
            assert_eq!(harness.run(&runner, &job).await, JobState::Done);
        } else {
            assert_eq!(state, JobState::Done);
        }
        assert_eq!(harness.saved().len(), 9);
        let why = "It was told to wait 30 times in a row. 429";
        assert_eq!(harness.skipped(), [("c".into(), why.into())].into());
    }
}

/// A service that tells every request to wait stops the job each time, and in the end the job has failed: it
/// does not begin anew for ever.
#[tokio::test(start_paused = true)]
async fn a_job_that_is_only_ever_told_to_wait_comes_to_an_end() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let limited = work(|_, _, _| Err(wait(0, "429").into()));
    let step = harness.script("translate").units(&["a"]).work(limited);
    let runner = harness.runner(vec![step.build()]);

    let mut states = Vec::new();
    while states.last() != Some(&JobState::Failed) && states.len() < 10 {
        states.push(harness.run(&runner, &job).await);
    }

    let paused = JobState::Paused;
    assert_eq!(states, [paused, paused, paused, paused, JobState::Failed]);
    assert!(harness.reason(&job).contains("429"));
    // Resumed after that, it is tried anew.
    harness.forget_calls();
    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);
    assert_eq!(harness.asked("translate").len(), 30);
}

/// A model whose answers can never be used would be paid for the whole document.
#[tokio::test(start_paused = true)]
async fn five_units_given_up_with_none_finished_pause_the_job_once() {
    for is_better_then in [true, false] {
        let harness = Harness::new();
        let job = harness.job(&["translate"]);
        let is_better = Arc::new(AtomicBool::new(false));
        let better = is_better.clone();
        let nonsense = work(move |units, _, results| {
            if better.load(Ordering::Relaxed) {
                return results.finish(&units[0], b"");
            }
            results.fail(&units[0], unusable("Not a translation."))
        });
        let step = harness.script("translate").units(&TEN).work(nonsense);
        let runner = harness.runner(vec![step.build()]);

        let state = harness.run(&runner, &job).await;

        assert_eq!(state, JobState::Paused);
        let stop = harness.stop(&job).unwrap();
        assert_eq!(stop.cause, StopCause::KeptFailing);
        let why = "Nothing is finished yet, and 5 parts keep their original.";
        assert!(stop.why.contains(why), "{}", stop.why);
        assert!(stop.why.contains("Not a translation."), "{}", stop.why);
        assert_eq!(harness.skipped_units(), TEN[..5]);

        // The user has been told, and goes on.
        is_better.store(is_better_then, Ordering::Relaxed);
        let state = harness.run(&runner, &job).await;
        if is_better_then {
            assert_eq!(state, JobState::Done);
            assert_eq!(harness.saved().len(), 5);
        } else {
            assert_eq!(state, JobState::Failed);
        }
    }
}

/// Four in flight lose the service, which stays down. The next run cannot know which of them did it, so all
/// others go first, and then the four one at a time.
#[tokio::test(start_paused = true)]
async fn what_was_in_flight_when_the_service_went_down_goes_last_and_alone_in_the_next_run() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let (is_down, beside) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let alone = Arc::new(Mutex::new(HashSet::new()));
    let (down, seen_alone) = (is_down.clone(), alone.clone());
    let service = async_work(move |units, _, results| {
        let (down, beside, alone) = (down.clone(), beside.clone(), seen_alone.clone());
        async move {
            beside.fetch_add(1, Ordering::Relaxed);
            sleep(Duration::from_millis(5)).await;
            if beside.load(Ordering::Relaxed) == 1 {
                alone.lock().unwrap().insert(units[0].clone());
            }
            sleep(Duration::from_millis(5)).await;
            beside.fetch_sub(1, Ordering::Relaxed);
            if units[0] == "a" && down.load(Ordering::Relaxed) == 0 {
                down.store(1, Ordering::Relaxed);
            }
            if down.load(Ordering::Relaxed) == 1 {
                return Err(no_clear_answer("The connection was closed.").into());
            }
            results.finish(&units[0], b"")
        }
    });
    let down = is_down.clone();
    let answer = not_working_while(move || down.load(Ordering::Relaxed) == 1);
    let step = harness.script("translate").units(&TEN).at_once(4);
    let runner = harness.runner(vec![step.work(service).answers(answer).build()]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);
    assert!(harness.saved().is_empty() && harness.skipped().is_empty());
    is_down.store(2, Ordering::Relaxed);
    harness.forget_calls();
    alone.lock().unwrap().clear();
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert_eq!(harness.asked("translate").concat().concat(), "efghijabcd");
    let alone = alone.lock().unwrap();
    assert!(TEN[..4].iter().all(|unit| alone.contains(*unit)));
}

/// A connection that is refused says nothing about any unit, so the next run goes on as before.
#[tokio::test(start_paused = true)]
async fn a_service_that_is_not_there_marks_no_unit() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let refused = async_work(|_, _, _| async {
        sleep(Duration::from_millis(5)).await;
        Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into())
    });
    let step = harness.script("translate").units(&TEN).at_once(4);
    let runner = harness.runner(vec![step.work(refused).build()]);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::NoConnection);
    let units = harness.units("translate", &job);
    assert!(units.iter().all(|unit| unit.state == UnitState::Pending));
    assert!(units.iter().all(|unit| !unit.is_suspect));
}

/// What was counted in one run still counts in the next, and what had failed there waits for work that has
/// gone through.
#[tokio::test(start_paused = true)]
async fn failures_are_remembered_when_the_job_is_paused() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let step = harness.script("translate").units(&["a", "b"]);
    let step = step.work(failing(no_clear_answer("500"), &[("b", 100)]));
    let runner = harness.runner(vec![step.build()]);

    // Paused in the wait after each failure.
    let mut runs = 0;
    while harness.skipped().is_empty() && runs < 10 {
        runs += 1;
        tokio::select! {
            _ = harness.run(&runner, &job) => {}
            () = async {
                sleep(Duration::from_millis(500)).await;
                runner.pause(&job).unwrap();
                std::future::pending::<()>().await;
            } => {}
        }
    }

    assert_eq!(harness.skipped()["b"], "It failed 4 times. 500");
    assert_eq!(runs, 4);
    let asked = harness.asked("translate").concat();
    assert_eq!(asked.iter().filter(|unit| *unit == "b").count(), 4);
}
