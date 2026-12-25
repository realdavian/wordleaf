//! What a request holds, how many run side by side, and what happens to them when the provider asks to wait,
//! memory runs short, the app dies or the user pauses.
#![allow(clippy::unwrap_used)]

mod support;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flows::{StepFailure, StopCause};
use jobs::JobEvent;
use storage::{JobState, UnitState};
use support::*;

/// A request as the step saw it.
#[derive(Debug, Clone)]
struct Sent {
    /// Milliseconds since the run began.
    at: u128,
    units: Vec<String>,
    load_reductions: u32,
    /// Requests in flight just after it started, itself included, and just before it ended.
    beside_at_start: usize,
    beside_at_end: usize,
}

type Log = Arc<Mutex<Vec<Sent>>>;

/// How long a request takes, and how it fails. Told the request's first unit, which time that unit leads a
/// request, and how many requests are in flight.
type Plan = dyn Fn(&str, usize, usize, u32) -> (u64, Option<StepFailure>) + Send + Sync + 'static;

/// A step's work that follows `plan` for each request, and notes what it saw.
fn planned(
    log: &Log,
    plan: impl Fn(&str, usize, usize, u32) -> (u64, Option<StepFailure>) + Send + Sync + 'static,
) -> Work {
    let (log, plan): (Log, Arc<Plan>) = (log.clone(), Arc::new(plan));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let times = Arc::new(Mutex::new(HashMap::<String, usize>::new()));
    let start = tokio::time::Instant::now();
    async_work(move |units, input, results| {
        let (log, plan, in_flight, times) =
            (log.clone(), plan.clone(), in_flight.clone(), times.clone());
        async move {
            let beside_at_start = in_flight.fetch_add(1, Ordering::Relaxed) + 1;
            let at = since(start).as_millis();
            let time = {
                let mut times = times.lock().unwrap();
                let time = times.entry(units[0].clone()).or_default();
                *time += 1;
                *time
            };
            let (milliseconds, failure) =
                plan(&units[0], time, beside_at_start, input.load_reductions);
            tokio::time::sleep(Duration::from_millis(milliseconds)).await;
            log.lock().unwrap().push(Sent {
                at,
                units: units.clone(),
                load_reductions: input.load_reductions,
                beside_at_start,
                beside_at_end: in_flight.fetch_sub(1, Ordering::Relaxed),
            });
            for unit in &units {
                match &failure {
                    Some(failure) => results.fail(unit, failure.clone())?,
                    None => results.finish(unit, unit)?,
                }
            }
            Ok(())
        }
    })
}

/// The requests in the order they were sent.
fn sent(log: &Log) -> Vec<Sent> {
    let mut all = log.lock().unwrap().clone();
    all.sort_by_key(|sent| sent.at);
    all
}

/// How many requests were sent at each moment.
fn sent_at_each_moment(log: &Log) -> Vec<(u128, usize)> {
    let mut moments: Vec<(u128, usize)> = Vec::new();
    for request in sent(log) {
        match moments.last_mut() {
            Some((at, count)) if *at == request.at => *count += 1,
            _ => moments.push((request.at, 1)),
        }
    }
    moments
}

fn refused(seconds: u64) -> Option<StepFailure> {
    Some(wait(seconds, "too many requests"))
}

fn short_of_memory() -> Option<StepFailure> {
    Some(StepFailure::ReduceLoad {
        reason: "out of memory".into(),
    })
}

fn job_reductions(harness: &Harness, job: &storage::JobId) -> u32 {
    let record = harness.storage.step_record("translate", job).unwrap();
    record.unwrap().load_reductions
}

#[tokio::test(start_paused = true)]
async fn a_slow_request_does_not_hold_up_the_others() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let log = Log::default();
    let work = planned(&log, |unit, _, _, _| {
        (if unit == "a" { 10_000 } else { 1_000 }, None)
    });
    let step = harness
        .script("translate")
        .units(&TEN[..5])
        .at_once(2)
        .work(work)
        .build();
    let start = tokio::time::Instant::now();

    let state = harness.run(&harness.runner(vec![step]), &job).await;

    assert_eq!(state, JobState::Done);
    let saved = ["b", "c", "d", "e", "a"].map(|unit| format!("translate {unit}"));
    assert_eq!(harness.saved(), saved);
    assert_eq!(since(start).as_secs(), 10);
}

/// The wait after a passing failure is the failed unit's alone: only being told to wait holds back everyone.
#[tokio::test(start_paused = true)]
async fn one_shaky_unit_holds_back_no_other() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let log = Log::default();
    let shaky = planned(&log, |unit, time, _, _| match unit {
        "a" if time <= 2 => (0, Some(no_clear_answer("no answer"))),
        _ => (1_000, None),
    });
    let step = harness.script("translate").units(&TEN).work(shaky);
    let start = tokio::time::Instant::now();

    let state = harness.run(&harness.runner(vec![step.build()]), &job).await;

    assert_eq!(state, JobState::Done);
    let sent = sent(&log);
    assert_eq!((sent[1].units.concat(), sent[1].at), ("b".into(), 0));
    let order: String = sent.iter().map(|request| request.units.concat()).collect();
    // It comes back to the front of the line one second, and then two, after another was finished.
    assert_eq!(order, "abcadefaghij");
    assert!(harness.waits().is_empty());
    assert_eq!(since(start).as_secs(), 10);
}

#[tokio::test(start_paused = true)]
async fn requests_are_made_of_units_in_order_by_count_size_and_section() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let units = [
        ("a", 3, 0),
        ("b", 3, 0),
        ("c", 3, 0),
        ("d", 10, 0),
        ("e", 1, 0),
        ("f", 1, 1),
        ("g", 1, 1),
        ("h", 1, 1),
        ("i", 1, 1),
        ("j", 1, 2),
    ];
    let step = harness
        .script("translate")
        .listed(&units)
        .per_request(3)
        .size_per_request(6)
        .build();

    harness.run(&harness.runner(vec![step]), &job).await;

    let asked: Vec<String> = harness
        .asked("translate")
        .iter()
        .map(|units| units.concat())
        .collect();
    // `d` is larger than a request may be, so it goes by itself.
    assert_eq!(asked, ["ab", "c", "d", "e", "fgh", "i", "j"]);
}

#[tokio::test(start_paused = true)]
async fn a_request_in_which_some_units_fail_keeps_the_others() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let failed_once = AtomicUsize::new(0);
    let some_fail = work(move |units, _, results| {
        units.iter().try_for_each(|unit| match unit.as_str() {
            "b" if failed_once.fetch_add(1, Ordering::Relaxed) == 0 => {
                results.fail(unit, no_clear_answer("no answer"))
            }
            "d" => results.fail(unit, skip("too long")),
            _ => results.finish(unit, unit),
        })
    });
    let step = harness
        .script("translate")
        .units(&TEN)
        .per_request(5)
        .work(some_fail)
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    let asked: Vec<String> = harness
        .asked("translate")
        .iter()
        .map(|units| units.concat())
        .collect();
    // Refused in company, "d" is asked for alone at once, and again after others went through. Nothing was left by
    // then, so "a" was done again to show that something still goes through.
    assert_eq!(asked, ["abcde", "d", "fghij", "b", "d", "a"]);
    assert_eq!(harness.skipped_units(), ["d"]);
    assert_eq!(harness.saved().len(), 9);
    assert_eq!(harness.waits(), seconds(&[1]));
}

#[tokio::test(start_paused = true)]
async fn as_many_requests_run_side_by_side_as_the_step_takes() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let log = Log::default();
    let step = harness
        .script("translate")
        .units(&TEN)
        .at_once(3)
        .work(planned(&log, |_, _, _, _| (1_000, None)))
        .build();

    harness.run(&harness.runner(vec![step]), &job).await;

    let most = sent(&log).iter().map(|s| s.beside_at_start).max();
    assert_eq!(most, Some(3));
    assert_eq!(
        sent_at_each_moment(&log),
        [(0, 3), (1_000, 3), (2_000, 3), (3_000, 1)]
    );
}

#[tokio::test(start_paused = true)]
async fn after_too_many_requests_none_is_sent_for_the_wait_then_half_as_many_and_slowly_more() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let log = Log::default();
    // The first three are refused, after half the time the others take.
    let limited = planned(&log, |unit, time, _, _| match unit {
        "0" | "1" | "2" if time == 1 => (500, refused(30)),
        _ => (1_000, None),
    });
    let step = harness
        .script("translate")
        .unit_list(numbered(40))
        .at_once(8)
        .work(limited)
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    // One wave of refusals halves once. The number grows by one after as many successes as are allowed.
    assert_eq!(
        sent_at_each_moment(&log),
        [
            (0, 8),
            (30_500, 4),
            (31_500, 5),
            (32_500, 6),
            (33_500, 7),
            (34_500, 8),
            (35_500, 5)
        ]
    );
    assert_eq!(harness.waits(), seconds(&[30]));
    assert_eq!(harness.saved().len(), 40);
    assert!(harness.skipped().is_empty());
}

#[tokio::test(start_paused = true)]
async fn each_further_wave_of_refusals_halves_the_number_again_down_to_one() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let log = Log::default();
    let start = tokio::time::Instant::now();
    let limited = planned(&log, move |_, _, _, _| {
        let refusal = (since(start) < Duration::from_secs(50)).then(|| wait(10, "429"));
        (1_000, refusal)
    });
    let step = harness
        .script("translate")
        .units(&TEN[..8])
        .at_once(8)
        .work(limited)
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    assert_eq!(
        sent_at_each_moment(&log),
        [
            (0, 8),
            (11_000, 4),
            (22_000, 2),
            (33_000, 1),
            (44_000, 1),
            (55_000, 1),
            (56_000, 2),
            (57_000, 3),
            (58_000, 2)
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn only_being_told_to_wait_stops_the_number_growing() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let log = Log::default();
    let limited_then_shaky = planned(&log, |unit, time, _, _| match unit {
        "0" if time == 1 => (500, refused(10)),
        "0" => (500, None),
        "4" if time == 1 => (1_000, Some(no_clear_answer("no answer"))),
        _ => (1_000, None),
    });
    let step = harness
        .script("translate")
        .unit_list(numbered(12))
        .at_once(4)
        .work(limited_then_shaky)
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    // The failure at 11.5 s is between the two successes that let a third request run, at 12 s.
    assert_eq!(
        sent_at_each_moment(&log)[..5],
        [(0, 4), (10_500, 2), (11_000, 1), (11_500, 1), (12_000, 2)]
    );
}

#[tokio::test(start_paused = true)]
async fn when_a_request_that_ran_short_of_memory_goes_through_alone_the_job_takes_a_smaller_load() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let log = Log::default();
    // There is room for two requests at a time.
    let cramped = planned(&log, |_, _, beside, _| {
        (1_000, (beside > 2).then(short_of_memory).flatten())
    });
    let step = harness
        .script("translate")
        .unit_list(numbered(40))
        .at_once(8)
        .work(cramped)
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    assert_eq!(harness.saved().len(), 40);
    assert!(harness.skipped().is_empty());
    assert!(harness.waits().is_empty());
    // Halved once for each wave: 8, then 4, then 2.
    assert_eq!(job_reductions(&harness, &job), 2);
    let reductions: Vec<u32> = harness
        .events()
        .iter()
        .filter_map(|event| match event {
            JobEvent::ReducedLoad { reductions, .. } => Some(*reductions),
            _ => None,
        })
        .collect();
    assert_eq!(reductions, [1, 2]);
    // What did not fit was tried again with nothing beside it.
    let all = sent(&log);
    let mut tries = HashMap::<&str, Vec<&Sent>>::new();
    for request in &all {
        tries.entry(&request.units[0]).or_default().push(request);
    }
    for again in tries.values().filter(|tries| tries.len() > 1) {
        assert_eq!((again[1].beside_at_start, again[1].beside_at_end), (1, 1));
        assert_eq!(again.len(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn a_request_too_large_even_alone_gets_smaller_settings_step_by_step_and_then_is_skipped() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let log = Log::default();
    let too_large = planned(&log, |unit, _, _, _| {
        (1_000, (unit == "c").then(short_of_memory).flatten())
    });
    let step = harness
        .script("translate")
        .units(&TEN)
        .at_once(2)
        .work(too_large)
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    let of_c: Vec<u32> = sent(&log)
        .iter()
        .filter(|request| request.units == ["c"])
        .map(|request| request.load_reductions)
        .collect();
    assert_eq!(of_c, [0, 0, 1, 2, 3, 4].repeat(4));
    assert_eq!(harness.skipped_units(), ["c"]);
    assert!(harness.skipped()["c"].contains("out of memory"));
    assert_eq!(harness.saved().len(), 9);
    // The job's speed stays.
    assert_eq!(job_reductions(&harness, &job), 0);
    let others = sent(&log);
    let mut others = others.iter().filter(|request| request.units != ["c"]);
    assert!(others.all(|request| request.load_reductions == 0));
}

#[tokio::test(start_paused = true)]
async fn a_request_that_fits_with_smaller_settings_is_done_and_the_job_keeps_its_speed() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let log = Log::default();
    let large = planned(&log, |unit, _, _, reductions| {
        let short = unit == "a" && reductions < 2;
        (1_000, short.then(short_of_memory).flatten())
    });
    let step = harness.script("translate").work(large).build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    let seen: Vec<(String, u32)> = sent(&log)
        .iter()
        .map(|request| (request.units[0].clone(), request.load_reductions))
        .collect();
    let expected = [("a", 0), ("a", 0), ("a", 1), ("a", 2), ("b", 0), ("c", 0)];
    assert_eq!(seen, expected.map(|(unit, r)| (unit.to_string(), r)));
    assert_eq!(job_reductions(&harness, &job), 0);
    assert!(harness.skipped().is_empty());
}

#[tokio::test(start_paused = true)]
async fn when_nothing_fits_the_job_fails_and_says_why() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let never = work(|_, _, _| Err(short_of_memory().unwrap().into()));
    let step = harness.script("translate").work(never).build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Failed
    );

    assert_eq!(
        harness.stop(&job).unwrap().cause,
        StopCause::TooManyPartsFailed
    );
    assert!(harness.reason(&job).contains("out of memory"));
}

/// Another program may have taken the memory: the units are not to blame, and are not left out for good.
#[tokio::test(start_paused = true)]
async fn memory_that_is_short_for_everyone_pauses_the_job_and_leaves_no_unit_out() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let never = work(|_, _, _| Err(short_of_memory().unwrap().into()));
    let nor_a_small_one = answering(|| Err(short_of_memory().unwrap().into()));
    let step = harness.script("translate").units(&TEN).work(never);
    let step = step.answers(nor_a_small_one).build();

    let state = harness.run(&harness.runner(vec![step]), &job).await;

    assert_eq!(state, JobState::Paused);
    let stop = harness.stop(&job).unwrap();
    assert_eq!(stop.cause, StopCause::NotEnoughMemory);
    assert!(stop.why.contains("out of memory"), "{}", stop.why);
    assert!(harness.skipped().is_empty());
    let units = harness.units("translate", &job);
    assert!(units.iter().all(|unit| unit.state == UnitState::Pending));
}

/// The same for the last three units of a resumed step: though nothing else is left, they are not let go.
#[tokio::test(start_paused = true)]
async fn the_last_units_of_a_step_are_not_let_go_when_memory_is_short() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let resumed = Arc::new(AtomicUsize::new(0));
    let is_resumed = resumed.clone();
    let step_work = work(move |units, _, results| {
        if !["17", "18", "19"].contains(&units[0].as_str()) {
            return results.finish(&units[0], b"");
        }
        if is_resumed.load(Ordering::Relaxed) == 0 {
            let cause = StopCause::NoCredit;
            let why = "No credit.".into();
            return Err(StepFailure::StopJob { cause, why }.into());
        }
        Err(short_of_memory().unwrap().into())
    });
    let step = harness.script("translate").unit_list(numbered(20));
    let nor_a_small_one = answering(|| Err(short_of_memory().unwrap().into()));
    let step = step.work(step_work).answers(nor_a_small_one);
    let runner = harness.runner(vec![step.build()]);
    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);
    resumed.store(1, Ordering::Relaxed);

    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Paused);
    let cause = harness.stop(&job).unwrap().cause;
    assert_eq!(cause, StopCause::NotEnoughMemory);
}

#[tokio::test(start_paused = true)]
async fn units_that_never_fit_are_skipped_while_others_are_done_in_between() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let large = work(|units, _, results| {
        if ["3", "13", "14", "23"].contains(&units[0].as_str()) {
            return Err(short_of_memory().unwrap().into());
        }
        results.finish(&units[0], b"")
    });
    // "13" and "14" make two in a row, and no more.
    let step = harness.script("translate").unit_list(numbered(30));
    let runner = harness.runner(vec![step.work(large).build()]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert_eq!(harness.skipped_units(), ["13", "14", "23", "3"]);
}

#[tokio::test(start_paused = true)]
async fn suspects_run_last_and_one_request_at_a_time() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let list = harness.saved_list("translate", &job, &TEN[..6]).await;
    // Two requests were in flight, so neither unit is counted.
    for _ in 0..5 {
        harness.die_with_requests(&list, &[&["b"], &["c"]]);
    }
    let log = Log::default();
    let step = harness
        .script("translate")
        .units(&TEN[..6])
        .at_once(3)
        .work(planned(&log, |_, _, _, _| (1_000, None)))
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    // `b` and `c` are sent after everything else has ended, and one after the other.
    assert_eq!(
        sent_at_each_moment(&log),
        [(0, 3), (1_000, 1), (2_000, 1), (3_000, 1)]
    );
    let order: Vec<String> = sent(&log).iter().map(|r| r.units.concat()).collect();
    assert_eq!(order, ["a", "d", "e", "f", "b", "c"]);
    assert!(harness.skipped().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_group_that_died_alone_goes_last_and_after_a_second_death_unit_by_unit() {
    for (deaths, expected) in [(1, vec!["aef", "bcd"]), (2, vec!["aef", "b", "c", "d"])] {
        let harness = Harness::new();
        let job = harness.job(&["translate"]);
        let list = harness.saved_list("translate", &job, &TEN[..6]).await;
        for _ in 0..deaths {
            harness.die(&list, &["b", "c", "d"]);
        }
        let step = harness
            .script("translate")
            .units(&TEN[..6])
            .per_request(3)
            .build();

        harness.run(&harness.runner(vec![step]), &job).await;

        let asked: Vec<String> = harness
            .asked("translate")
            .iter()
            .map(|units| units.concat())
            .collect();
        assert_eq!(asked, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn pausing_drops_every_request_in_flight() {
    /// Counts the futures that were dropped before they finished.
    struct Dropped(Arc<AtomicUsize>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let (controls, id) = (harness.controls.clone(), job.clone());
    let (started, dropped) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (starts, drops) = (started.clone(), dropped.clone());
    let endless = async_work(move |_, _, _| {
        let (controls, id, starts) = (controls.clone(), id.clone(), starts.clone());
        let drops = Dropped(drops.clone());
        async move {
            let _drops = drops;
            if starts.fetch_add(1, Ordering::Relaxed) == 2 {
                let runner = controls.lock().unwrap().clone().unwrap();
                runner.pause(&id)?;
            }
            std::future::pending::<()>().await;
            Ok(())
        }
    });
    let step = harness
        .script("translate")
        .units(&TEN)
        .at_once(3)
        .work(endless)
        .build();

    let state = harness.run(&harness.runner(vec![step]), &job).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(started.load(Ordering::Relaxed), 3);
    assert_eq!(dropped.load(Ordering::Relaxed), 3);
    assert!(
        harness
            .units("translate", &job)
            .iter()
            .all(|unit| unit.state == UnitState::Pending && !unit.is_suspect)
    );
}

/// A hold can run out between any two instructions. Waits of up to 20 microseconds on the real clock make that
/// happen at every place where the runner looks at it; a run once ended there, with units still waiting.
#[tokio::test]
async fn a_wait_that_runs_out_at_any_moment_leaves_no_unit_behind() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let asked_before = Mutex::new(HashSet::new());
    let limited = work(move |units, _, results| {
        let unit = &units[0];
        if asked_before.lock().unwrap().insert(unit.clone()) {
            let steps: u64 = unit.parse::<u64>().unwrap() % 200 + 1;
            let wait = Duration::from_nanos(100 * steps);
            let reason = "too many requests".into();
            return Err(StepFailure::WaitAndRetry { wait, reason }.into());
        }
        results.finish(unit, unit)
    });
    let step = harness
        .script("translate")
        .unit_list(numbered(500))
        .work(limited)
        .build();

    let state = harness.run(&harness.runner(vec![step]), &job).await;

    assert_eq!(state, JobState::Done);
    let units = harness.units("translate", &job);
    let done = units.iter().filter(|unit| unit.state == UnitState::Done);
    assert_eq!(done.count(), 500);
}

/// A unit that takes the whole computer down is found only if the note that it started survives. So what
/// starts when nothing is in flight is on the disk before its work begins: one wait, after the last of the
/// requests that start together.
#[tokio::test(start_paused = true)]
async fn the_note_that_work_started_is_waited_for_when_nothing_else_is_in_flight() {
    let mut last_of_the_first_four = vec![false; 10];
    last_of_the_first_four[3] = true;
    for (at_once, units, waited_for) in [
        (1, 3, vec![true; 3]),
        (4, 1, vec![true]),
        (4, 10, last_of_the_first_four),
    ] {
        let moments = Arc::new(Mutex::new(Vec::new()));
        let seen = moments.clone();
        let harness = Harness::observed(Arc::new(move |moment| {
            seen.lock().unwrap().push(moment.to_string());
            Ok(())
        }));
        let job = harness.job(&["translate"]);
        let step = harness.script("translate").units(&TEN[..units]);
        let runner = harness.runner(vec![step.at_once(at_once).build()]);

        harness.run(&runner, &job).await;

        let moments = moments.lock().unwrap();
        let starts = moments.windows(2).filter(|pair| pair[1] == "units started");
        let waited: Vec<bool> = starts.map(|pair| pair[0] == "committing to disk").collect();
        assert_eq!(waited, waited_for, "{units} units, {at_once} at once");
    }
}
