//! Continuing a job with another model: finished units are kept, the rest are done with the new one, and
//! each unit says what made it.
#![allow(clippy::unwrap_used)]

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use flows::{
    DataKind, Flow, IStep, SettingDeclaration, SettingKind, StepFailure, StepInfo, StepResults,
    StepSettings, StepType, StopCause, Unit,
};
use jobs::{FinishedWork, JobRunner, MadeWith, RunOptions};
use storage::{JobId, JobState, StoredResult, UnitState};
use support::*;

/// A step with a `model` that can change for the rest of the work and a `tone` that cannot.
struct Translate {
    units: Vec<String>,
    per_request: usize,
    /// The unit before which it stops the job, once.
    stop_at: Arc<Mutex<Option<String>>>,
    /// What it does instead of the usual.
    work: Option<Work>,
    answer: Answer,
}

impl Translate {
    fn new() -> Self {
        Self {
            units: strings(&TEN),
            per_request: 1,
            stop_at: Arc::default(),
            work: None,
            answer: answering(|| Ok(())),
        }
    }

    fn stopping_at(self, unit: &str) -> Self {
        *self.stop_at.lock().unwrap() = Some(unit.into());
        self
    }

    fn step_type(self, harness: &Harness) -> StepType {
        let calls = harness.calls.clone();
        StepType::new(
            "translate",
            "Translate",
            "For tests.",
            move |settings: &StepSettings| {
                let model = settings.text("model").unwrap().to_string();
                let (stop_at, maker) = (self.stop_at.clone(), model.clone());
                let usual = work(move |units, _, results| {
                    for unit in units {
                        let stops = stop_at
                            .lock()
                            .unwrap()
                            .take_if(|stop| stop == unit)
                            .is_some();
                        if stops {
                            let cause = StopCause::NoCredit;
                            return Err(StepFailure::StopJob {
                                cause,
                                why: "No credit.".into(),
                            }
                            .into());
                        }
                        results.finish(unit, format!("{unit} by {maker}"))?;
                    }
                    Ok(())
                });
                Ok(Box::new(ScriptedStep {
                    info: StepInfo {
                        version: "1".into(),
                        made_by: format!("engine {model}"),
                        units_per_request: self.per_request,
                        ..StepInfo::default()
                    },
                    name: "translate".into(),
                    units: self.units.iter().map(Unit::new).collect(),
                    calls: calls.clone(),
                    work: self.work.clone().unwrap_or(usual),
                    answer: Some(self.answer.clone()),
                    questions: Questions::default(),
                }) as Box<dyn IStep>)
            },
        )
        .gives([DataKind::TRANSLATED_TEXT])
        .settings([
            SettingDeclaration::new("model", "Model", SettingKind::Text)
                .default_value("A")
                .can_change_for_the_rest(),
            SettingDeclaration::new("tone", "Tone", SettingKind::Text).default_value("plain"),
        ])
    }
}

/// Changes settings of the translating step, as the app does: in the flow the job has saved.
fn change(harness: &Harness, job: &JobId, settings: &[(&str, &str)]) {
    let record = harness.storage.job(job).unwrap().unwrap();
    let mut flow = Flow::decode(&record.flow).unwrap();
    for step in &mut flow.steps {
        if step.id == "translate" {
            let changes = settings
                .iter()
                .map(|(name, value)| (*name, (*value).into()));
            for (name, value) in changes {
                step.settings.insert(name.to_string(), value);
            }
        }
    }
    harness.set_flow(job, &flow);
}

/// A job made as the app makes one.
fn new_job(harness: &Harness, runner: &JobRunner, steps: &[&str]) -> JobId {
    let source = harness.folder.path().join("source.txt");
    std::fs::write(&source, "source").unwrap();
    runner
        .create_job(&harness.flow(steps), &source, "en", "zh")
        .unwrap()
}

fn results(harness: &Harness, job: &JobId) -> Vec<String> {
    let list = harness.list("translate", job);
    harness
        .units("translate", job)
        .iter()
        .map(
            |unit| match harness.storage.stored(&unit.key, &list).unwrap() {
                Some(StoredResult::Result(data)) => String::from_utf8(data).unwrap(),
                _ => "-".into(),
            },
        )
        .collect()
}

fn makers(harness: &Harness, job: &JobId) -> Vec<String> {
    let units = harness.units("translate", job);
    units
        .into_iter()
        .map(|unit| unit.made_by.unwrap_or_else(|| "-".into()))
        .collect()
}

async fn stopped_after_four(harness: &Harness) -> (Arc<JobRunner>, JobId) {
    let step = Translate::new().stopping_at("e").step_type(harness);
    let runner = harness.runner(vec![step]);
    let job = new_job(harness, &runner, &["translate"]);
    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);
    harness.forget_calls();
    (runner, job)
}

fn redoing() -> RunOptions {
    RunOptions {
        redoing_with_new_settings: true,
        ..RunOptions::default()
    }
}

fn model(name: &str) -> StepSettings {
    StepSettings::from([("model", name.into())])
}

#[tokio::test(start_paused = true)]
async fn finished_units_are_kept_and_the_others_are_done_with_the_new_model() {
    let harness = Harness::new();
    let (runner, job) = stopped_after_four(&harness).await;

    change(&harness, &job, &[("model", "B")]);
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert_eq!(harness.asked("translate").concat(), TEN[4..]);
    let by = |number: usize| if number < 4 { "A" } else { "B" };
    let expected: Vec<String> = TEN
        .iter()
        .enumerate()
        .map(|(n, unit)| format!("{unit} by {}", by(n)))
        .collect();
    assert_eq!(results(&harness, &job), expected);
    let expected: Vec<String> = (0..10).map(|n| format!("engine {}", by(n))).collect();
    assert_eq!(makers(&harness, &job), expected);
}

/// Work on a blocking thread goes on after a pause, and may hand over what it made while the same unit is
/// being done again with another model.
#[tokio::test(start_paused = true)]
async fn a_result_that_comes_late_is_not_saved_as_the_new_models() {
    let harness = Harness::new();
    let left_behind: Arc<Mutex<Option<StepResults>>> = Arc::default();
    let saved_late: Arc<Mutex<Vec<bool>>> = Arc::default();
    let job_to_pause: Arc<Mutex<Option<JobId>>> = Arc::default();
    let (left, saved, controls, id, storage) = (
        left_behind.clone(),
        saved_late.clone(),
        harness.controls.clone(),
        job_to_pause.clone(),
        harness.storage.clone(),
    );
    let slow = async_work(move |units, _, results| {
        let (left, saved, controls, id, storage) = (
            left.clone(),
            saved.clone(),
            controls.clone(),
            id.clone(),
            storage.clone(),
        );
        async move {
            let unit = &units[0];
            let job = id.lock().unwrap().clone().unwrap();
            let old = left.lock().unwrap().clone();
            if let Some(old) = old {
                // The work of the first run is done only now, while the second run does the same unit.
                if unit == "a" {
                    // It may answer with an error even when it saved: the pause it saw has not gone.
                    let _ = old.finish(unit, "a by A, late");
                    let list = storage.unit_list("translate", &job)?.unwrap();
                    let stored = storage.stored(unit, &list)?;
                    saved.lock().unwrap().push(stored.is_some());
                }
                results.finish(unit, format!("{unit} by B"))?;
            } else {
                *left.lock().unwrap() = Some(results);
                let runner = controls.lock().unwrap().clone().unwrap();
                runner.pause(&job)?;
                std::future::pending::<()>().await;
            }
            Ok(())
        }
    });
    let step = Translate {
        units: strings(&["a", "b"]),
        work: Some(slow),
        ..Translate::new()
    };
    let runner = harness.runner(vec![step.step_type(&harness)]);
    let job = new_job(&harness, &runner, &["translate"]);
    *job_to_pause.lock().unwrap() = Some(job.clone());
    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);

    change(&harness, &job, &[("model", "B")]);
    let state = harness.run(&runner, &job).await;

    assert_eq!(*saved_late.lock().unwrap(), [false]);
    assert_eq!(state, JobState::Done);
    assert_eq!(results(&harness, &job), ["a by B", "b by B"]);
    assert_eq!(makers(&harness, &job), ["engine B", "engine B"]);
}

#[tokio::test(start_paused = true)]
async fn the_caller_can_ask_before_continuing_what_made_the_finished_units() {
    let harness = Harness::new();
    let (runner, job) = stopped_after_four(&harness).await;

    let work = runner.finished_work(&job).unwrap();
    assert_eq!(
        work.iter()
            .map(FinishedWork::settings_differ)
            .collect::<Vec<_>>(),
        [false]
    );

    change(&harness, &job, &[("model", "B")]);
    let work = runner.finished_work(&job).unwrap();

    let expected = FinishedWork {
        step: "translate".into(),
        settings_now: model("B"),
        shares: vec![MadeWith {
            settings: model("A"),
            made_by: "engine A".into(),
            units: 4,
        }],
        redoing_is_costly: false,
    };
    assert_eq!(work, [expected]);
    assert!(work[0].settings_differ());
    // Asking changes nothing and runs nothing.
    assert!(harness.steps_called().is_empty());

    harness.run(&runner, &job).await;
    let shares = &runner.finished_work(&job).unwrap()[0].shares;
    assert_eq!(
        shares.iter().map(|share| share.units).collect::<Vec<_>>(),
        [4, 6]
    );
}

#[tokio::test(start_paused = true)]
async fn everything_can_be_redone_with_the_new_model() {
    let harness = Harness::new();
    let (runner, job) = stopped_after_four(&harness).await;
    change(&harness, &job, &[("model", "B")]);

    let state = harness.run_with(&runner, &job, redoing()).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.asked("translate").concat(), TEN);
    assert_eq!(makers(&harness, &job), vec!["engine B"; 10]);

    // Asked for again, there is nothing with other settings left to redo.
    harness.forget_calls();
    harness.run_with(&runner, &job, redoing()).await;
    assert!(harness.steps_called().is_empty());
}

#[tokio::test(start_paused = true)]
async fn any_other_change_of_settings_redoes_everything_as_before() {
    let harness = Harness::new();
    let (runner, job) = stopped_after_four(&harness).await;

    change(&harness, &job, &[("model", "B"), ("tone", "formal")]);
    // Nothing made so far will be kept, so there is nothing to warn about.
    assert!(runner.finished_work(&job).unwrap()[0].shares.is_empty());
    harness.run(&runner, &job).await;

    assert_eq!(harness.asked("translate").concat(), TEN);
}

#[tokio::test(start_paused = true)]
async fn a_finished_job_stays_as_it_is_when_only_the_model_changes() {
    let harness = Harness::new();
    let runner = harness.runner(vec![
        Translate::new().step_type(&harness),
        harness.script("write").units(&["all"]).build(),
    ]);
    let job = new_job(&harness, &runner, &["translate", "write"]);
    harness.run(&runner, &job).await;
    harness.forget_calls();

    change(&harness, &job, &[("model", "B")]);
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert!(harness.steps_called().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_skipped_unit_is_tried_with_the_new_model_and_the_steps_after_it_are_redone() {
    let harness = Harness::new();
    let all_but_c = Translate {
        work: Some(failing(skip("too hard"), &[("c", 100)])),
        ..Translate::new()
    };
    let write = || harness.script("write").units(&["all"]).build();
    let runner = harness.runner(vec![all_but_c.step_type(&harness), write()]);
    let job = new_job(&harness, &runner, &["translate", "write"]);
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
    harness.forget_calls();

    change(&harness, &job, &[("model", "B")]);
    let runner = harness.runner(vec![Translate::new().step_type(&harness), write()]);
    harness.run(&runner, &job).await;

    assert_eq!(harness.asked("translate"), [["c"]]);
    assert_eq!(harness.asked("write"), [["all"]]);
    assert_eq!(makers(&harness, &job)[2], "engine B");
}

/// Six units of forty that model A could not do are tried with model B, which fails on them in other ways.
#[tokio::test(start_paused = true)]
async fn units_that_the_new_model_cannot_do_either_leave_the_job_done() {
    let bad = ["3", "9", "15", "21", "27", "33"];
    let kinds: [fn(&str) -> StepFailure; 2] = [
        |reason| no_clear_answer(reason),
        |reason| StepFailure::ReduceLoad {
            reason: reason.into(),
        },
    ];
    for kind in kinds {
        let harness = Harness::new();
        let step = |failure: StepFailure| {
            let translate = Translate {
                units: numbered(40),
                work: Some(failing(failure, &bad.map(|unit| (unit, 100)))),
                ..Translate::new()
            };
            translate.step_type(&harness)
        };
        let runner = harness.runner(vec![step(skip("A cannot"))]);
        let job = new_job(&harness, &runner, &["translate"]);
        assert_eq!(harness.run(&runner, &job).await, JobState::Done);

        change(&harness, &job, &[("model", "B")]);
        let runner = harness.runner(vec![step(kind("B cannot"))]);
        let state = harness.run(&runner, &job).await;

        assert_eq!(state, JobState::Done, "{}", harness.reason(&job));
        let units = harness.units("translate", &job);
        let skipped = units.iter().filter(|u| u.state == UnitState::Skipped);
        let reasons: Vec<&str> = skipped.map(|u| u.skip_reason.as_deref().unwrap()).collect();
        assert_eq!(reasons.len(), bad.len());
        assert!(reasons.iter().all(|why| why.contains("B cannot")));
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_model_with_no_room_even_for_a_small_request_stops_the_job() {
    let harness = Harness::new();
    let forty = |work: Work, answer: Answer| Translate {
        units: numbered(40),
        work: Some(work),
        answer,
        ..Translate::new()
    };
    let before = work(|units, _, results| match units[0].as_str() {
        "3" | "9" | "15" => results.fail(&units[0], skip("A cannot")),
        "20" => Err(StepFailure::StopJob {
            cause: StopCause::NoCredit,
            why: "No credit.".into(),
        }
        .into()),
        unit => results.finish(unit, b""),
    });
    let before = forty(before, answering(|| Ok(())));
    let runner = harness.runner(vec![before.step_type(&harness)]);
    let job = new_job(&harness, &runner, &["translate"]);
    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);

    change(&harness, &job, &[("model", "B")]);
    let no_room = || {
        let reason = "B has no room".into();
        StepFailure::ReduceLoad { reason }
    };
    let after = work(move |units, _, results| results.fail(&units[0], no_room()));
    let after = forty(after, answering(move || Err(no_room().into())));
    let runner = harness.runner(vec![after.step_type(&harness)]);
    let state = harness.run(&runner, &job).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(
        harness.stop(&job).unwrap().cause,
        StopCause::NotEnoughMemory
    );
}

#[tokio::test(start_paused = true)]
async fn the_deaths_of_the_old_model_are_not_held_against_the_new_one() {
    let harness = Harness::new();
    let (runner, job) = stopped_after_four(&harness).await;
    let list = harness.list("translate", &job);
    for _ in 0..3 {
        harness
            .storage
            .start_units(
                &strings(&["f"]),
                &list,
                0,
                r#"{"model":"A"}"#,
                "engine A",
                false,
            )
            .unwrap();
        harness
            .storage
            .set_state(&job, JobState::Running, None, None)
            .unwrap();
        harness.storage.recover_unfinished_work().unwrap();
    }

    change(&harness, &job, &[("model", "B")]);
    harness.run(&runner, &job).await;

    assert!(harness.skipped().is_empty());
    assert!(harness.asked("translate").contains(&strings(&["f"])));
}

#[tokio::test(start_paused = true)]
async fn a_new_model_does_not_start_with_the_smaller_load_the_old_one_needed() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let asked = AtomicUsize::new(0);
    // It does not fit beside anything, then does by itself, so the job takes a smaller load. Then it stops.
    let hungry = work(
        move |units, _, results| match asked.fetch_add(1, Ordering::Relaxed) {
            0 => Err(StepFailure::ReduceLoad {
                reason: "memory".into(),
            }
            .into()),
            1 => units.iter().try_for_each(|unit| results.finish(unit, b"")),
            _ => Err(StepFailure::StopJob {
                cause: StopCause::NeedsAttention,
                why: "stop".into(),
            }
            .into()),
        },
    );
    let step = Translate {
        per_request: 8,
        work: Some(hungry),
        ..Translate::new()
    };
    harness
        .run(&harness.runner(vec![step.step_type(&harness)]), &job)
        .await;
    let record = harness.storage.step_record("translate", &job).unwrap();
    assert_eq!(record.unwrap().load_reductions, 1);

    change(&harness, &job, &[("model", "B")]);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let remember = seen.clone();
    let look = work(move |units, input, results| {
        remember.lock().unwrap().push(input.load_reductions);
        units.iter().try_for_each(|unit| results.finish(unit, b""))
    });
    let step = Translate {
        per_request: 8,
        work: Some(look),
        ..Translate::new()
    };
    harness
        .run(&harness.runner(vec![step.step_type(&harness)]), &job)
        .await;

    assert_eq!(seen.lock().unwrap().first(), Some(&0));
}

#[tokio::test(start_paused = true)]
async fn a_step_can_say_who_made_a_single_unit() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let two = work(|units, _, results| {
        units.iter().try_for_each(|unit| match unit.as_str() {
            "b" => results.finish_made_by(unit, b"", "larger"),
            _ => results.finish(unit, b""),
        })
    });
    let step = Translate {
        units: strings(&["a", "b"]),
        work: Some(two),
        ..Translate::new()
    };

    harness
        .run(&harness.runner(vec![step.step_type(&harness)]), &job)
        .await;

    assert_eq!(makers(&harness, &job), ["engine A", "larger"]);
}
