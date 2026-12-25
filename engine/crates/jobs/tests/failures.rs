//! One test or more for each way a step can fail, each causing the fault on purpose.
#![allow(clippy::unwrap_used)]

mod support;

use std::collections::BTreeSet;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flows::{DataKind, JobStop, SavedUnit, StepError, StepFailure, StopCause, UserAction};
use jobs::{JobEvent, RetryPolicy};
use storage::{JobId, JobState};
use support::*;

/// Fails the unit `unit` with what `error` makes, every time, and finishes the others.
fn failing_with(unit: &'static str, error: impl Fn() -> StepError + Send + Sync + 'static) -> Work {
    work(move |units, _, results| {
        if units == [unit] {
            return Err(error());
        }
        units.iter().try_for_each(|unit| results.finish(unit, b""))
    })
}

/// A job whose only step `translate` has these ten units and this work.
async fn run_ten(harness: &Harness, step_work: Work) -> (JobId, JobState) {
    let job = harness.job(&["translate"]);
    let step = harness
        .script("translate")
        .units(&TEN)
        .work(step_work)
        .build();
    let state = harness.run(&harness.runner(vec![step]), &job).await;
    (job, state)
}

#[tokio::test(start_paused = true)]
async fn waits_for_as_long_as_it_was_told_and_tries_again() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let limited = failing(wait(40, "too many requests"), &[("b", 2)]);
    let start = tokio::time::Instant::now();

    let step = harness.script("translate").work(limited).build();
    let state = harness.run(&harness.runner(vec![step]), &job).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.waits(), seconds(&[40, 40]));
    assert!(since(start) >= Duration::from_secs(80) && since(start) < Duration::from_secs(81));
    let announced = JobEvent::Waiting {
        wait: Duration::from_secs(40),
        reason: "too many requests".into(),
    };
    assert!(harness.events().contains(&announced));
    assert!(harness.skipped().is_empty());
    assert_eq!(harness.saved().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn waits_longer_each_time_when_no_waiting_time_is_named() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let limited = failing(wait(0, "too many requests"), &[("a", 3)]);

    let step = harness
        .script("translate")
        .units(&["a"])
        .work(limited)
        .build();
    let state = harness.run(&harness.runner(vec![step]), &job).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.waits(), seconds(&[1, 2, 4]));
}

#[tokio::test(start_paused = true)]
async fn tries_a_temporary_failure_again_after_a_delay_that_grows() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let shaky = failing(no_clear_answer("no answer"), &[("a", 3)]);
    let start = tokio::time::Instant::now();

    let step = harness
        .script("translate")
        .units(&["a"])
        .work(shaky)
        .build();
    let state = harness.run(&harness.runner(vec![step]), &job).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.waits(), seconds(&[1, 2, 4]));
    assert!(since(start) >= Duration::from_secs(7) && since(start) < Duration::from_secs(8));
}

/// What cannot be used is the unit's, however little else is going on.
#[tokio::test(start_paused = true)]
async fn an_unusable_answer_counts_against_its_unit_whatever_else_goes_on() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    // The last three of twenty: nothing else is finished between their tries.
    let bad = [("17", 100), ("18", 100), ("19", 100)];
    let step = harness.script("translate").unit_list(numbered(20));
    let step = step.work(failing(unusable("a number is missing"), &bad));

    let state = harness.run(&harness.runner(vec![step.build()]), &job).await;

    assert_eq!(state, JobState::Done, "{}", harness.reason(&job));
    assert_eq!(harness.skipped_units(), ["17", "18", "19"]);
    let asked = harness.asked("translate").concat();
    assert_eq!(asked.iter().filter(|unit| *unit == "18").count(), 4);
    assert!(harness.skipped()["18"].contains("a number is missing"));
    // An answer did come, so there is nothing to ask the step.
    assert_eq!(harness.questions(), 0);
}

/// Its tries fall between the others, which each take two seconds, so it is given up on long before the end.
#[tokio::test(start_paused = true)]
async fn skips_a_unit_that_keeps_failing_while_others_go_through() {
    let harness = Harness::new();
    let one_bad = async_work(|units, _, results| async move {
        if units[0] == "b" {
            return results.fail("b", no_clear_answer("no answer"));
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
        results.finish(&units[0], b"")
    });

    let (_, state) = run_ten(&harness, one_bad).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.skipped_units(), ["b"]);
    assert!(harness.skipped()["b"].contains("no answer"));
    let asked = harness.asked("translate").concat();
    assert_eq!(asked.iter().filter(|unit| *unit == "b").count(), 4);
    // Given up on while there were others left to do, so that none had to be done again to show anything.
    assert_eq!(asked.last().unwrap(), "j");
    assert_eq!(asked.iter().filter(|unit| *unit != "b").count(), 9);
    assert_eq!(harness.saved().len(), 9);
}

#[tokio::test(start_paused = true)]
async fn one_or_two_stubborn_units_at_the_end_do_not_stop_the_job() {
    for stubborn in [vec!["j"], vec!["i", "j"]] {
        let harness = Harness::new();
        let units: Vec<(&str, usize)> = stubborn.iter().map(|unit| (*unit, 100)).collect();

        let (_, state) = run_ten(&harness, failing(no_clear_answer("no answer"), &units)).await;

        assert_eq!(state, JobState::Done);
        assert_eq!(harness.skipped_units(), stubborn);
        assert_eq!(harness.saved().len(), 10 - stubborn.len());
    }
}

/// While the service works, the last unit of a step is treated as any other.
#[tokio::test(start_paused = true)]
async fn the_last_unit_of_a_step_is_given_as_many_tries_as_any_other() {
    for (failures, skipped) in [(3, vec![]), (100, vec!["j".to_string()])] {
        let harness = Harness::new();

        let last = failing(no_clear_answer("500"), &[("j", failures)]);
        let (_, state) = run_ten(&harness, last).await;

        assert_eq!(state, JobState::Done);
        assert_eq!(harness.skipped_units(), skipped);
        assert_eq!(harness.waits(), seconds(&[1, 2, 4]));
    }
}

/// An outage of 30 seconds that begins as the last units are asked for, several requests at once. Requests
/// sent before it began are still out: what they bring says nothing about whether the service is back.
#[tokio::test(start_paused = true)]
async fn an_outage_of_30_seconds_at_the_end_with_several_requests_out_skips_nothing() {
    // "a" to "d" are out from the start, while the fifth request goes through the others one by one.
    for still_answered in [&[][..], &["c", "d"]] {
        let harness = Harness::new();
        let job = harness.job(&["translate"]);
        let start = tokio::time::Instant::now();
        let service = async_work(move |units, _, results| async move {
            let unit = units[0].as_str();
            let time = match unit {
                "a" | "b" => 100,
                "c" | "d" => 120,
                _ => 10,
            };
            tokio::time::sleep(Duration::from_millis(time)).await;
            let at = since(start).as_millis();
            let is_down = (90..30_090).contains(&at);
            if is_down && !(still_answered.contains(&unit) && at < 1_000) {
                return Err(no_clear_answer("503").into());
            }
            results.finish(unit, b"")
        });
        let step = harness.script("translate").units(&TEN).at_once(5);
        let is_down = move || (90..30_090).contains(&since(start).as_millis());
        let step = step.work(service).answers(not_working_while(is_down));
        let runner = harness.runner(vec![step.build()]);

        let state = harness.run(&runner, &job).await;

        assert_eq!(state, JobState::Done, "{}", harness.reason(&job));
        assert!(harness.skipped().is_empty(), "{:?}", harness.skipped());
        assert_eq!(harness.saved().len(), 10);
    }
}

/// The same when every unit that is left has failed once before, while others went through.
#[tokio::test(start_paused = true)]
async fn an_outage_at_the_end_does_not_skip_units_that_had_failed_before() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let start = tokio::time::Instant::now();
    let seen = Arc::new(Mutex::new(BTreeSet::new()));
    // "a" to "d" fail at their first try, the others are done. Then the service is down for 30 seconds.
    let service = async_work(move |units, _, results| {
        let seen = seen.clone();
        async move {
            let unit = units[0].as_str();
            tokio::time::sleep(Duration::from_millis(100)).await;
            let first = seen.lock().unwrap().insert(unit.to_string());
            let is_down = (500..30_500).contains(&since(start).as_millis());
            if is_down || (first && ["a", "b", "c", "d"].contains(&unit)) {
                return results.fail(unit, no_clear_answer("503"));
            }
            results.finish(unit, b"")
        }
    });
    let step = harness.script("translate").units(&TEN).at_once(4);
    let is_down = move || (500..30_500).contains(&since(start).as_millis());
    let step = step.work(service).answers(not_working_while(is_down));
    let runner = harness.runner(vec![step.build()]);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Done, "{}", harness.reason(&job));
    assert!(harness.skipped().is_empty(), "{:?}", harness.skipped());
    assert_eq!(harness.saved().len(), 10);
}

/// Were a refusal taken as a sign of life, a job whose service is down would skip its way on.
#[tokio::test(start_paused = true)]
async fn a_refusal_is_no_sign_that_the_service_works() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let start = tokio::time::Instant::now();
    // Units "0" to "4" are refused, one every few seconds. The others get no answer.
    let down = async_work(|units, _, results| async move {
        let unit = units[0].clone();
        match unit.parse::<u64>().unwrap() {
            number if number < 5 => {
                tokio::time::sleep(Duration::from_secs(5 * number + 5)).await;
                results.fail(&unit, skip("Too long."))
            }
            _ => Err(no_clear_answer("503").into()),
        }
    });
    let step = harness
        .script("translate")
        .unit_list(numbered(40))
        .at_once(40);
    let step = step.work(down).answers(not_working_while(|| true));
    let runner = harness.runner(vec![step.build()]);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Paused, "{}", harness.reason(&job));
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::KeptFailing);
    assert_eq!(since(start), Duration::from_secs(31));
    assert!(harness.skipped().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_service_that_stops_answering_half_way_pauses_the_job_and_skips_nothing() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let answered = Arc::new(AtomicUsize::new(0));
    let count = answered.clone();
    let stops_answering = work(move |units, _, results| {
        if count.fetch_add(1, Ordering::Relaxed) >= 40 {
            return Err(no_clear_answer("503").into());
        }
        units.iter().try_for_each(|unit| results.finish(unit, b""))
    });
    let is_down = move || answered.load(Ordering::Relaxed) > 40;
    let step = harness
        .script("translate")
        .unit_list(numbered(300))
        .work(stops_answering)
        .answers(not_working_while(is_down))
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Paused
    );

    assert!(harness.skipped().is_empty());
    assert_eq!(harness.saved().len(), 40);
}

#[tokio::test(start_paused = true)]
async fn a_service_that_is_down_pauses_the_job_after_about_half_a_minute() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let down = async_work(|_, _, _| async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        Err(no_clear_answer("503").into())
    });
    let step = harness
        .script("translate")
        .unit_list(numbered(200))
        .at_once(4);
    let step = step.work(down).answers(not_working_while(|| true));
    let runner = harness.runner(vec![step.build()]);
    let start = tokio::time::Instant::now();

    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);

    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::KeptFailing);
    assert!(harness.skipped().is_empty());
    let took = since(start).as_secs();
    assert!((31..40).contains(&took), "{took}");
    // Nothing new is sent once it is known to be down.
    assert_eq!(harness.asked("translate").len(), 4);
}

#[tokio::test(start_paused = true)]
async fn a_lost_connection_stops_the_job_at_once() {
    use io::ErrorKind::*;
    for kind in [
        NetworkUnreachable,
        ConnectionRefused,
        NotConnected,
        HostUnreachable,
        NetworkDown,
    ] {
        let harness = Harness::new();

        let (job, state) = run_ten(
            &harness,
            failing_with("c", move || io::Error::from(kind).into()),
        )
        .await;

        assert_eq!(state, JobState::Paused, "{kind:?}");
        assert_eq!(harness.stop(&job).unwrap().cause, StopCause::NoConnection);
        assert!(harness.skipped().is_empty() && harness.waits().is_empty());
        assert_eq!(harness.asked("translate").len(), 3);
    }
}

const BROKEN_OFF: [io::ErrorKind; 3] = [
    io::ErrorKind::ConnectionReset,
    io::ErrorKind::ConnectionAborted,
    io::ErrorKind::BrokenPipe,
];

#[tokio::test(start_paused = true)]
async fn a_connection_that_is_broken_off_once_is_tried_again() {
    for kind in BROKEN_OFF {
        let harness = Harness::new();
        let once = AtomicBool::new(true);

        let (_, state) = run_ten(
            &harness,
            work(move |units, _, results| {
                if units == ["c"] && once.swap(false, Ordering::Relaxed) {
                    return Err(io::Error::from(kind).into());
                }
                units.iter().try_for_each(|unit| results.finish(unit, b""))
            }),
        )
        .await;

        assert_eq!(state, JobState::Done, "{kind:?}");
        assert!(harness.skipped().is_empty(), "{kind:?}");
        assert_eq!(harness.waits(), seconds(&[1]), "{kind:?}");
    }
}

/// A helper process that serves every request in flight, and that the unit `b` brings down, breaking off
/// the connection of all of them.
#[tokio::test(start_paused = true)]
async fn a_unit_that_brings_down_what_does_the_work_is_skipped_and_its_neighbours_are_not() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let downfalls = Arc::new(AtomicUsize::new(0));
    let helper = async_work(move |units, _, results| {
        let downfalls = downfalls.clone();
        async move {
            let at_start = downfalls.load(Ordering::Relaxed);
            let brings_down = units[0] == "b";
            tokio::time::sleep(Duration::from_millis(if brings_down { 10 } else { 20 })).await;
            if brings_down {
                downfalls.fetch_add(1, Ordering::Relaxed);
            }
            if downfalls.load(Ordering::Relaxed) != at_start {
                return Err(io::Error::from(io::ErrorKind::ConnectionReset).into());
            }
            results.finish(&units[0], b"")
        }
    });
    let step = harness
        .script("translate")
        .units(&TEN)
        .at_once(10)
        .work(helper);
    let runner = harness.runner(vec![step.build()]);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Done, "{}", harness.reason(&job));
    // Its neighbours lost their connection with it, and are not blamed: only what failed alone is counted.
    let reason = "It failed 4 times. The connection was broken off.";
    let skipped = [("b".to_string(), reason.to_string())];
    assert_eq!(harness.skipped(), skipped.into());
    assert_eq!(harness.saved().len(), 9);
}

#[derive(Debug, thiserror::Error)]
#[error("could not write the page")]
struct PageNotWritten(#[source] io::Error);

#[tokio::test(start_paused = true)]
async fn a_full_disk_met_by_a_step_itself_stops_the_job_at_once() {
    use io::ErrorKind::*;
    let errors: [fn() -> StepError; 4] = [
        || io::Error::from(StorageFull).into(),
        || io::Error::from(QuotaExceeded).into(),
        || io::Error::other(io::Error::from(StorageFull)).into(),
        || PageNotWritten(io::Error::from(StorageFull)).into(),
    ];
    for error in errors {
        let harness = Harness::new();
        let job = harness.job(&["write"]);
        let step = harness
            .script("write")
            .units(&TEN)
            .work(work(move |_, _, _| Err(error())))
            .build();

        assert_eq!(
            harness.run(&harness.runner(vec![step]), &job).await,
            JobState::Paused
        );

        assert_eq!(harness.stop(&job).unwrap().cause, StopCause::DiskFull);
        assert!(harness.skipped().is_empty());
        assert_eq!(harness.asked("write").len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_request_that_timed_out_is_a_temporary_failure_of_its_unit() {
    let timed_out: [fn() -> Work; 2] = [
        || failing_with("c", || io::Error::from(io::ErrorKind::TimedOut).into()),
        || {
            async_work(|units, _, results| async move {
                if units == ["c"] {
                    let never = std::future::pending::<()>();
                    tokio::time::timeout(Duration::from_secs(60), never).await?;
                }
                units.iter().try_for_each(|unit| results.finish(unit, b""))
            })
        },
    ];
    for step_work in timed_out {
        let harness = Harness::new();

        let (_, state) = run_ten(&harness, step_work()).await;

        assert_eq!(state, JobState::Done);
        assert_eq!(harness.skipped_units(), ["c"]);
        assert!(harness.skipped()["c"].contains("The request took too long."));
        assert_eq!(
            harness
                .asked("translate")
                .iter()
                .filter(|units| *units == &["c"])
                .count(),
            4
        );
    }
}

#[derive(Debug, thiserror::Error)]
#[error("the words of the document")]
struct Odd;

#[tokio::test(start_paused = true)]
async fn an_unknown_error_on_every_unit_skips_none_while_the_service_is_not_working() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let broken = Arc::new(AtomicBool::new(true));
    let is_broken = broken.clone();
    let sometimes = work(move |units, _, results| {
        if is_broken.load(Ordering::Relaxed) {
            return Err(Odd.into());
        }
        units.iter().try_for_each(|unit| results.finish(unit, b""))
    });
    let is_broken = broken.clone();
    let step = harness
        .script("translate")
        .unit_list(numbered(300))
        .work(sometimes)
        .answers(not_working_while(move || is_broken.load(Ordering::Relaxed)))
        .build();
    let runner = harness.runner(vec![step]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);

    assert!(harness.skipped().is_empty());
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::KeptFailing);
    broken.store(false, Ordering::Relaxed);
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
    assert_eq!(harness.saved().len(), 300);
}

#[tokio::test(start_paused = true)]
async fn pauses_without_skipping_anything_when_nothing_goes_through() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let why = "The provider cannot be reached.";
    let offline = work(move |_, _, _| Err(no_clear_answer(why).into()));
    let also = answering(move || Err(no_clear_answer(why).into()));
    let step = harness
        .script("translate")
        .units(&TEN)
        .per_request(2)
        .work(offline)
        .answers(also)
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Paused
    );

    assert!(harness.skipped().is_empty());
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::KeptFailing);
    assert!(harness.reason(&job).contains(why));
    assert_eq!(harness.waits(), seconds(&[1, 2, 4, 8, 16]));
}

#[tokio::test(start_paused = true)]
async fn gives_up_waiting_when_nothing_ever_goes_through() {
    for told in [5, 0] {
        let harness = Harness::new();
        let job = harness.job(&["translate"]);
        let always = work(move |_, _, _| Err(wait(told, "daily limit").into()));
        let step = harness.script("translate").work(always).build();

        assert_eq!(
            harness.run(&harness.runner(vec![step]), &job).await,
            JobState::Paused
        );

        assert_eq!(harness.asked("translate").len(), 30);
        assert_eq!(harness.stop(&job).unwrap().cause, StopCause::ProviderLimit);
        assert!(harness.reason(&job).contains("daily limit"));
    }
}

#[tokio::test(start_paused = true)]
async fn keeps_the_original_of_a_unit_that_cannot_be_done_and_says_why() {
    let harness = Harness::new();
    let job = harness.job(&["read", "write"]);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let remember = seen.clone();
    let types = vec![
        harness
            .script("read")
            .units(&TEN)
            .gives(DataKind::PAGES_WITH_TEXT)
            .work(failing(skip("The page is damaged."), &[("c", 1)]))
            .without_a_service()
            .build(),
        harness
            .script("write")
            .units(&["all"])
            .takes(DataKind::PAGES_WITH_TEXT)
            .work(work(move |_, input, results| {
                remember
                    .lock()
                    .unwrap()
                    .push(input.saved(&DataKind::PAGES_WITH_TEXT, "c")?);
                results.finish("all", b"")
            }))
            .build(),
    ];

    assert_eq!(
        harness.run(&harness.runner(types), &job).await,
        JobState::Done
    );

    assert_eq!(harness.skipped()["c"], "The page is damaged.");
    assert_eq!(harness.skipped().len(), 1);
    assert_eq!(
        *seen.lock().unwrap(),
        [SavedUnit::Skipped {
            reason: "The page is damaged.".into()
        }]
    );
    assert_eq!(harness.asked("read").len(), 10);
}

#[tokio::test(start_paused = true)]
async fn finds_the_one_bad_unit_of_a_batch_by_running_its_units_alone() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let one_bad = work(|units, _, results| {
        if units.contains(&"c".to_string()) {
            return Err(skip("bad").into());
        }
        units.iter().try_for_each(|unit| results.finish(unit, unit))
    });
    let step = harness
        .script("translate")
        .units(&TEN)
        .per_request(5)
        .work(one_bad)
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    assert_eq!(harness.skipped_units(), ["c"]);
    assert_eq!(harness.saved().len(), 9);
}

#[tokio::test(start_paused = true)]
async fn a_failure_shared_by_a_batch_skips_none_of_its_units_and_they_are_tried_alone() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    // One batch keeps failing as a whole while the others go through: no unit of it is to blame.
    let shaky = work(|units, _, results| {
        if units.len() > 1 && units.contains(&"a".to_string()) {
            return Err(no_clear_answer("timed out").into());
        }
        units.iter().try_for_each(|unit| results.finish(unit, unit))
    });
    let step = harness
        .script("translate")
        .units(&TEN)
        .per_request(5)
        .work(shaky)
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    assert!(harness.skipped().is_empty());
    assert_eq!(harness.saved().len(), 10);
}

#[tokio::test(start_paused = true)]
async fn stops_the_job_even_when_the_step_had_handed_over_every_unit() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let and_then = work(|units, _, results| {
        units
            .iter()
            .try_for_each(|unit| results.finish(unit, b""))?;
        Err(StepFailure::StopJob {
            cause: StopCause::KeyRejected,
            why: "The key has run out.".into(),
        }
        .into())
    });
    let step = harness.script("translate").work(and_then).build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Paused
    );

    assert_eq!(harness.saved(), ["translate a"]);
}

#[tokio::test(start_paused = true)]
async fn stops_the_job_and_says_what_to_do() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let why = "The provider refused your key.";
    let keyless = StepFailure::StopJob {
        cause: StopCause::KeyRejected,
        why: why.into(),
    };
    let step = harness
        .script("translate")
        .work(failing(keyless, &[("b", 1)]))
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Paused
    );

    let stop = harness.stop(&job).unwrap();
    assert_eq!(stop, JobStop::new(StopCause::KeyRejected, why));
    assert_eq!(stop.action(), UserAction::CheckKey);
    assert_eq!(
        stop.sentence(),
        "The job isn't complete. The provider refused your key. Check the key, then resume."
    );
    assert_eq!(harness.saved(), ["translate a"]);
    let last = JobEvent::Stopped {
        state: JobState::Paused,
        stop: Some(stop),
    };
    assert_eq!(harness.events().last(), Some(&last));
}

#[tokio::test(start_paused = true)]
async fn an_unknown_error_counts_like_any_that_leaves_it_open_whose_fault_it_was() {
    let harness = Harness::new();

    let (_, state) = run_ten(&harness, failing_with("b", || Odd.into())).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(
        harness
            .asked("translate")
            .iter()
            .filter(|units| *units == &["b"])
            .count(),
        4
    );
    assert!(
        harness.skipped()["b"].contains("Odd"),
        "{}",
        harness.skipped()["b"]
    );
    // What an unknown error says may hold text of the document.
    assert!(!harness.skipped()["b"].contains("the words"));
    assert_eq!(harness.saved().len(), 9);
}

#[tokio::test(start_paused = true)]
async fn a_unit_that_the_step_said_nothing_about_is_an_unknown_error() {
    let harness = Harness::new();
    let forgetful = work(|units, _, results| {
        units
            .iter()
            .filter(|unit| *unit != "b")
            .try_for_each(|unit| results.finish(unit, unit))
    });

    let (_, state) = run_ten(&harness, forgetful).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.skipped_units(), ["b"]);
}

#[tokio::test(start_paused = true)]
async fn a_panic_inside_a_step_is_an_unknown_error_of_that_unit() {
    let harness = Harness::new();
    let panics = work(|units, _, results| {
        assert!(units != ["b"], "the words of the document");
        units.iter().try_for_each(|unit| results.finish(unit, unit))
    });

    let (_, state) = run_ten(&harness, panics).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(
        harness
            .asked("translate")
            .iter()
            .filter(|units| *units == &["b"])
            .count(),
        4
    );
    assert!(harness.skipped()["b"].contains("panic"));
    assert!(!harness.skipped()["b"].contains("the words"));
    assert_eq!(harness.saved().len(), 9);
}

#[tokio::test(start_paused = true)]
async fn a_panic_in_a_batch_keeps_what_was_done_and_runs_the_rest_alone() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let panics_after_a_wait = async_work(|units, _, results| async move {
        for unit in &units {
            tokio::time::sleep(Duration::from_millis(1)).await;
            assert!(unit != "c", "bad unit");
            results.finish(unit, unit)?;
        }
        Ok(())
    });
    let step = harness
        .script("translate")
        .units(&TEN)
        .per_request(5)
        .work(panics_after_a_wait)
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    // Those without a result go to the back and run alone; "c" has its four tries there. As nothing else is left,
    // "a" is done again after each to show that something still goes through.
    let asked = harness.asked("translate");
    assert_eq!(
        asked,
        [
            vec!["a", "b", "c", "d", "e"],
            vec!["f", "g", "h", "i", "j"],
            vec!["c"],
            vec!["d"],
            vec!["e"],
            vec!["c"],
            vec!["a"],
            vec!["c"],
            vec!["a"],
            vec!["c"],
            vec!["a"],
        ]
    );
    assert_eq!(harness.skipped_units(), ["c"]);
    assert_eq!(harness.saved().len(), 9);
}

#[tokio::test(start_paused = true)]
async fn a_step_that_panics_while_listing_its_units_stops_the_job() {
    struct NoList;
    impl flows::IStep for NoList {
        fn info(&self) -> flows::StepInfo {
            flows::StepInfo {
                version: "1".into(),
                ..flows::StepInfo::default()
            }
        }
        fn units<'a>(&'a self, _: &'a flows::StepInput) -> flows::StepFuture<'a, Vec<flows::Unit>> {
            panic!("the words of the document")
        }
        fn perform<'a>(
            &'a self,
            _: &'a [String],
            _: &'a flows::StepInput,
            _: &'a flows::StepResults,
        ) -> flows::StepFuture<'a, ()> {
            Box::pin(async { Ok(()) })
        }
        fn check_service<'a>(
            &'a self,
            _: &'a flows::StepInput,
        ) -> Option<flows::StepFuture<'a, ()>> {
            None
        }
    }
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let step = flows::StepType::new("read", "read", "Cannot list.", |_| {
        Ok(Box::new(NoList) as Box<dyn flows::IStep>)
    });

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Paused
    );

    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::Unexpected);
    assert!(!harness.reason(&job).contains("the words"));
}

#[tokio::test(start_paused = true)]
async fn a_step_in_which_anything_was_done_ends_as_done_however_many_keep_their_original() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let nine: Vec<(&str, usize)> = TEN[..9].iter().map(|unit| (*unit, 1)).collect();
    let step = harness.script("translate").units(&TEN);
    let step = step.work(failing(skip("bad"), &nine)).without_a_service();
    let runner = harness.runner(vec![step.build()]);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Done, "{}", harness.reason(&job));
    assert_eq!(runner.kept_original(&job).unwrap(), 9);
}

#[tokio::test(start_paused = true)]
async fn a_step_in_which_nothing_could_be_done_fails_with_the_reason() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let all: Vec<(&str, usize)> = TEN.iter().map(|unit| (*unit, 1)).collect();
    let step = harness.script("translate").units(&TEN);
    let step = step.work(failing(skip("Unreadable."), &all));
    let runner = harness.runner(vec![step.without_a_service().build()]);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Failed);
    let why = "Nothing in the step \"translate\" could be done. For example: Unreadable.";
    assert_eq!(
        harness.stop(&job),
        Some(JobStop::new(StopCause::TooManyPartsFailed, why))
    );
    // Resuming tries them all again, and this time they go through.
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
    assert_eq!(runner.kept_original(&job).unwrap(), 0);
}

#[tokio::test(start_paused = true)]
async fn resuming_a_failed_job_retries_only_the_step_that_failed_so_earlier_and_finished_work_stays()
 {
    let harness = Harness::new();
    let job = harness.job(&["read", "translate"]);
    let all: Vec<(&str, usize)> = TEN.iter().map(|unit| (*unit, 1)).collect();
    // "c" could not be read, which the job accepted; reading it again would now succeed.
    let runner = harness.runner(vec![
        harness
            .script("read")
            .units(&TEN)
            .work(failing(skip("bad"), &[("c", 1)]))
            .without_a_service()
            .build(),
        harness
            .script("translate")
            .units(&TEN)
            .work(failing(skip("bad"), &all))
            .without_a_service()
            .build(),
    ]);
    assert_eq!(harness.run(&runner, &job).await, JobState::Failed);
    harness.forget_calls();

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    // Had "c" been read again, what "read" gives would have changed, and all of "translate" with it.
    assert!(harness.asked("read").is_empty());
    assert_eq!(harness.asked("translate").concat(), TEN);
}

#[tokio::test(start_paused = true)]
async fn a_step_whose_only_unit_fails_stops_the_job() {
    let harness = Harness::new();
    let job = harness.job(&["write"]);
    let step = harness
        .script("write")
        .units(&["all"])
        .work(failing(skip("no"), &[("all", 1)]))
        .without_a_service()
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Failed
    );
}

#[tokio::test(start_paused = true)]
async fn a_unit_that_ran_alone_at_three_deaths_is_skipped_and_at_two_is_not() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let list = harness.saved_list("read", &job, &TEN).await;
    for unit in ["b", "b", "b", "d", "d"] {
        harness.die(&list, &[unit]);
    }
    let runner = harness.runner(vec![harness.script("read").units(&TEN).build()]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert_eq!(harness.skipped_units(), ["b"]);
    assert_eq!(
        harness.skipped()["b"],
        "The app stopped 3 times while working on it."
    );
    assert!(!harness.asked("read").contains(&strings(&["b"])));
    assert!(harness.asked("read").contains(&strings(&["d"])));
}

#[tokio::test(start_paused = true)]
async fn a_death_while_several_ran_counts_against_none_of_them() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let list = harness.saved_list("read", &job, &TEN).await;
    for _ in 0..10 {
        harness.die(&list, &["b", "c"]);
    }
    let runner = harness.runner(vec![harness.script("read").units(&TEN).build()]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert!(harness.skipped().is_empty());
    assert_eq!(
        harness
            .units("read", &job)
            .iter()
            .map(|unit| unit.deaths)
            .sum::<u32>(),
        0
    );
}

#[tokio::test(start_paused = true)]
async fn how_many_deaths_it_takes_is_part_of_the_policy() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let list = harness.saved_list("read", &job, &TEN).await;
    harness.die(&list, &["b"]);
    let policy = RetryPolicy {
        deaths_before_skip: 1,
        ..RetryPolicy::default()
    };
    let runner = harness.runner_with(vec![harness.script("read").units(&TEN).build()], policy);

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert_eq!(harness.skipped_units(), ["b"]);
}

#[tokio::test(start_paused = true)]
async fn units_that_were_running_at_a_death_go_last_and_run_alone() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let list = harness.saved_list("read", &job, &TEN).await;
    harness.die(&list, &["b", "c"]);
    harness.die(&list, &["b", "c"]);
    harness.die(&list, &["a"]);
    let runner = harness.runner(vec![
        harness.script("read").units(&TEN).per_request(4).build(),
    ]);

    harness.run(&runner, &job).await;

    // Those with a death of their own go after those without.
    assert_eq!(
        harness.asked("read"),
        [
            vec!["d", "e", "f", "g"],
            vec!["h", "i", "j"],
            vec!["b"],
            vec!["c"],
            vec!["a"]
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn resuming_a_failed_job_also_tries_a_unit_that_was_skipped_for_the_deaths() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let list = harness.saved_list("read", &job, &["a"]).await;
    for _ in 0..3 {
        harness.die(&list, &["a"]);
    }
    let runner = harness.runner(vec![harness.script("read").units(&["a"]).build()]);
    assert_eq!(harness.run(&runner, &job).await, JobState::Failed);

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert_eq!(harness.saved(), ["read a"]);
}

/// A disk on which, once `full` is set, not even the smallest write succeeds.
fn filling_disk() -> (Arc<AtomicBool>, Harness) {
    let full = Arc::new(AtomicBool::new(false));
    let is_full = full.clone();
    let harness = Harness::observed(Arc::new(move |moment| {
        if moment == "writing" && is_full.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        Ok(())
    }));
    (full, harness)
}

/// What the run said last, when it stopped paused.
fn told_as_it_paused(harness: &Harness) -> Option<JobStop> {
    match harness.events().pop() {
        Some(JobEvent::Stopped {
            state: JobState::Paused,
            stop,
        }) => stop,
        other => panic!("the run did not end paused: {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_full_disk_pauses_the_job_and_nothing_is_damaged() {
    let (full, harness) = filling_disk();
    let job = harness.job(&["read"]);
    let (fill, first_time) = (full.clone(), AtomicBool::new(true));
    let fills = work(move |units, _, results| {
        for unit in units {
            // The disk fills after the first unit.
            if unit == "b" && first_time.swap(false, Ordering::Relaxed) {
                fill.store(true, Ordering::Relaxed);
            }
            // A step that ignores the error does not hide it from the runner.
            let _ = results.finish(unit, unit);
        }
        Ok(())
    });
    let runner = harness.runner(vec![harness.script("read").work(fills).build()]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);

    let disk_full = JobStop::new(StopCause::DiskFull, "The disk is full.");
    assert_eq!(told_as_it_paused(&harness), Some(disk_full));
    assert_eq!(harness.saved(), ["read a"]);
    assert_eq!(harness.storage.pragma("integrity_check").unwrap(), "ok");
    // Not even the stop could be saved. The next start calls such a job interrupted.
    assert_eq!(harness.state(&job), JobState::Running);

    full.store(false, Ordering::Relaxed);
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
}

#[tokio::test(start_paused = true)]
async fn a_stop_that_cannot_be_saved_on_a_full_disk_is_still_the_one_told() {
    let (full, harness) = filling_disk();
    let job = harness.job(&["translate"]);
    let refused = JobStop::new(StopCause::KeyRejected, "The provider refused the key.");
    let (fill, stop) = (full.clone(), refused.clone());
    let keyless = work(move |_, _, _| {
        fill.store(true, Ordering::Relaxed);
        let (cause, why) = (stop.cause, stop.why.clone());
        Err(StepFailure::StopJob { cause, why }.into())
    });
    let runner = harness.runner(vec![harness.script("translate").work(keyless).build()]);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(told_as_it_paused(&harness), Some(refused));
}

#[tokio::test(start_paused = true)]
async fn an_outage_after_a_resume_does_not_skip_the_one_unit_that_is_left() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let stop = StepFailure::StopJob {
        cause: StopCause::NeedsAttention,
        why: "stop".into(),
    };
    let step = harness
        .script("translate")
        .units(&TEN)
        .work(failing(stop, &[("j", 1)]))
        .build();
    harness.run(&harness.runner(vec![step]), &job).await;
    let offline = work(|_, _, _| Err(no_clear_answer("503").into()));
    let step = harness
        .script("translate")
        .units(&TEN)
        .work(offline)
        .answers(not_working_while(|| true))
        .build();

    let state = harness.run(&harness.runner(vec![step]), &job).await;

    // Nine units are done, but not by this run: they say nothing about what is wrong now.
    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::KeptFailing);
    assert!(harness.skipped().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_units_of_a_failed_step_wait_again_and_keep_why_they_were_skipped() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let all: Vec<(&str, usize)> = TEN.iter().map(|unit| (*unit, 1)).collect();
    let damaged = failing(skip("damaged"), &all);
    let step = harness
        .script("translate")
        .units(&TEN)
        .work(damaged)
        .without_a_service()
        .build();
    let runner = harness.runner(vec![step]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Failed);

    let units = harness.units("translate", &job);
    let skipped: Vec<_> = units
        .iter()
        .filter_map(|unit| Some((unit.key.as_str(), unit.state, unit.skip_reason.as_deref()?)))
        .collect();
    let pending = storage::UnitState::Pending;
    let expected: Vec<_> = TEN.iter().map(|unit| (*unit, pending, "damaged")).collect();
    assert_eq!(skipped, expected);

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
    assert!(harness.units("translate", &job)[0].skip_reason.is_none());
}

/// The second guard, should the loop ever end with units still waiting: the step does not count as complete.
/// Here a unit is made to wait again behind the runner's back.
#[tokio::test(start_paused = true)]
async fn a_step_is_not_complete_while_a_unit_of_it_is_neither_done_nor_skipped() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let (storage, id) = (harness.storage.clone(), job.clone());
    let meddling = work(move |units, _, results| {
        let unit = &units[0];
        if unit == "a" {
            return results.fail(unit, skip("Not this one."));
        }
        if unit == "j" {
            storage.unskip_units(&storage.unit_list("translate", &id)?.unwrap())?;
        }
        results.finish(unit, b"")
    });
    let step = harness.script("translate").units(&TEN).work(meddling);
    let runner = harness.runner(vec![step.without_a_service().build()]);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Paused);
    let why = "The step \"translate\" ended with parts still waiting.";
    assert_eq!(
        harness.stop(&job),
        Some(JobStop::new(StopCause::Unexpected, why))
    );
}
