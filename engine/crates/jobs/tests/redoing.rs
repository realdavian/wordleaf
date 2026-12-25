//! Finished work is never done again without being asked: how a job is made, what its saved results are
//! reused for, and the stop before costly work would be repeated.
#![allow(clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use flows::{
    Flow, FlowStep, IStep, SettingDeclaration, SettingKind, StepError, StepFailure, StepInfo,
    StepResults, StepSettings, StepType, StopCause, Unit, UserAction,
};
use jobs::{JobRunnerError, RunOptions};
use storage::{JobId, JobState, UnitState};
use support::*;

/// A step of three units with the given settings.
fn declaring(harness: &Harness, settings: Vec<SettingDeclaration>) -> StepType {
    let calls = harness.calls.clone();
    StepType::new("translate", "Translate", "For tests.", move |_| {
        Ok(Box::new(ScriptedStep {
            info: StepInfo {
                version: "1".into(),
                ..StepInfo::default()
            },
            name: "translate".into(),
            units: ["a", "b", "c"].map(Unit::new).into(),
            calls: calls.clone(),
            work: finishing("translate"),
            answer: Some(answering(|| Ok(()))),
            questions: Questions::default(),
        }) as Box<dyn IStep>)
    })
    .settings(settings)
}

fn text(name: &str, default: &str) -> SettingDeclaration {
    SettingDeclaration::new(name, name, SettingKind::Text).default_value(default)
}

fn source(harness: &Harness) -> std::path::PathBuf {
    let source = harness.folder.path().join("source.txt");
    std::fs::write(&source, "source").unwrap();
    source
}

fn saved_settings(harness: &Harness, job: &JobId) -> StepSettings {
    let record = harness.storage.job(job).unwrap().unwrap();
    Flow::decode(&record.flow).unwrap().steps[0]
        .settings
        .clone()
}

#[tokio::test(start_paused = true)]
async fn a_new_job_is_checked_and_saved_with_every_setting_written_out() {
    let harness = Harness::new();
    let settings = vec![
        text("model", "A").can_change_for_the_rest(),
        text("tone", "plain"),
        SettingDeclaration::new("terms", "Terms", SettingKind::Text),
    ];
    let runner = harness.runner(vec![declaring(&harness, settings)]);
    let flow = harness.flow_with(
        &["translate"],
        "translate",
        StepSettings::from([("model", "B".into())]),
    );

    let job = runner
        .create_job(&flow, &source(&harness), "en", "zh")
        .unwrap();

    // What has a default is written out; what has none stays out.
    assert_eq!(
        saved_settings(&harness, &job),
        StepSettings::from([("model", "B".into()), ("tone", "plain".into())])
    );

    let unknown = Flow::straight("test", [FlowStep::new("x", "no such step")]);
    let refused = runner.create_job(&unknown, &source(&harness), "en", "zh");

    assert!(
        matches!(&refused, Err(JobRunnerError::FlowCannotRun(why)) if why.contains("no such step")),
        "{refused:?}"
    );
    assert_eq!(harness.storage.jobs().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_later_setting_or_another_default_changes_nothing_for_a_saved_job() {
    let harness = Harness::new();
    let runner = harness.runner(vec![declaring(&harness, vec![text("tone", "plain")])]);
    let job = runner
        .create_job(&harness.flow(&["translate"]), &source(&harness), "en", "zh")
        .unwrap();
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
    harness.forget_calls();

    // The next version of the app.
    let later = vec![
        text("tone", "formal"),
        text("glossary", "none, as before"),
        text("model", "A").can_change_for_the_rest(),
    ];
    let runner = harness.runner(vec![declaring(&harness, later)]);
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert!(harness.steps_called().is_empty());
}

/// A runner for a job of one step `translate` of ten units, whose redoing is costly.
fn costly(harness: &Harness, version: &str) -> std::sync::Arc<jobs::JobRunner> {
    let step = harness
        .script("translate")
        .units(&TEN)
        .version(version)
        .costly()
        .build();
    harness.runner(vec![step])
}

fn allowing() -> RunOptions {
    RunOptions {
        redoing_costly_work: true,
        ..RunOptions::default()
    }
}

#[tokio::test(start_paused = true)]
async fn costly_finished_work_is_not_done_again_without_being_asked() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    harness.run(&costly(&harness, "1"), &job).await;
    let list = harness.list("translate", &job);
    harness.forget_calls();

    let state = harness.run(&costly(&harness, "2"), &job).await;

    assert_eq!(state, JobState::Paused);
    let stop = harness.stop(&job).unwrap();
    assert_eq!(stop.cause, StopCause::FinishedWorkWouldBeRedone);
    assert_eq!(stop.action(), UserAction::AllowRedoing);
    assert_eq!(
        stop.why,
        "The step \"translate\" would do 10 finished parts again."
    );
    assert!(harness.steps_called().is_empty());
    // The finished work is where it was.
    assert_eq!(harness.list("translate", &job), list);

    // Back at the old version there is nothing to ask about.
    assert_eq!(
        harness.run(&costly(&harness, "1"), &job).await,
        JobState::Done
    );
    assert!(harness.steps_called().is_empty());

    let state = harness
        .run_with(&costly(&harness, "2"), &job, allowing())
        .await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.asked("translate").concat(), TEN);
}

#[tokio::test(start_paused = true)]
async fn a_change_that_redoes_an_earlier_step_stops_before_the_costly_one() {
    let harness = Harness::new();
    let job = harness.job(&["read", "translate"]);
    let types = |read: &str| {
        let read = harness.script("read").version(read).build();
        let translate = harness.script("translate").units(&["x"]).costly().build();
        vec![read, translate]
    };
    let once_unreadable = harness
        .script("read")
        .work(failing(skip("unreadable"), &[("a", 1)]))
        .without_a_service()
        .build();
    let translate = harness.script("translate").units(&["x"]).costly().build();
    harness
        .run(&harness.runner(vec![once_unreadable, translate]), &job)
        .await;
    // The unit that was skipped is tried again, so what the next step was given changes.
    harness
        .storage
        .unskip_units(&harness.list("read", &job))
        .unwrap();
    harness.forget_calls();

    let state = harness.run(&harness.runner(types("1")), &job).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(harness.steps_called(), ["read"]);
    assert_eq!(
        harness.stop(&job).unwrap().why,
        "The step \"translate\" would do 1 finished part again."
    );
}

#[tokio::test(start_paused = true)]
async fn asking_for_new_settings_does_not_by_itself_redo_costly_work() {
    let harness = Harness::new();
    let step = |harness: &Harness| {
        let settings = vec![text("model", "A").can_change_for_the_rest()];
        let calls = harness.calls.clone();
        StepType::new("translate", "Translate", "For tests.", move |_| {
            Ok(Box::new(ScriptedStep {
                info: StepInfo {
                    version: "1".into(),
                    redoing_is_costly: true,
                    ..StepInfo::default()
                },
                name: "translate".into(),
                units: ["a", "b", "c"].map(Unit::new).into(),
                calls: calls.clone(),
                work: finishing("translate"),
                answer: Some(answering(|| Ok(()))),
                questions: Questions::default(),
            }) as Box<dyn IStep>)
        })
        .settings(settings)
    };
    let runner = harness.runner(vec![step(&harness)]);
    let job = runner
        .create_job(&harness.flow(&["translate"]), &source(&harness), "en", "zh")
        .unwrap();
    harness.run(&runner, &job).await;
    let changed = StepSettings::from([("model", "B".into())]);
    harness.set_flow(
        &job,
        &harness.flow_with(&["translate"], "translate", changed),
    );
    harness.forget_calls();
    assert!(runner.finished_work(&job).unwrap()[0].redoing_is_costly);
    let new_settings = RunOptions {
        redoing_with_new_settings: true,
        ..RunOptions::default()
    };

    let state = harness.run_with(&runner, &job, new_settings).await;

    assert_eq!(state, JobState::Paused);
    assert_eq!(
        harness.stop(&job).unwrap().why,
        "The step \"Translate\" would do 3 finished parts again."
    );
    // Nothing was marked to be done again: a run that does not ask for it keeps the finished work.
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
    assert!(harness.steps_called().is_empty());

    let both = RunOptions {
        redoing_costly_work: true,
        ..new_settings
    };
    harness.run_with(&runner, &job, both).await;
    assert_eq!(harness.asked("translate").len(), 3);
}

fn trying_skipped_again() -> RunOptions {
    RunOptions {
        trying_skipped_units_again: true,
        ..RunOptions::default()
    }
}

#[tokio::test(start_paused = true)]
async fn the_skipped_units_of_a_done_job_can_be_tried_again() {
    let harness = Harness::new();
    let job = harness.job(&["translate", "write"]);
    // "c" cannot be done the first time, "f" not the first three times.
    let shaky = failing(skip("Too long."), &[("c", 1), ("f", 3)]);
    let translate = harness.script("translate").units(&TEN).work(shaky);
    let translate = translate.without_a_service().build();
    let write = harness.script("write").units(&["all"]).build();
    let runner = harness.runner(vec![translate, write]);
    let skipped = || {
        let units = harness.units("translate", &job);
        let skipped = units.into_iter().filter(|u| u.state == UnitState::Skipped);
        skipped.map(|unit| unit.key).collect::<Vec<_>>()
    };
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
    assert_eq!(skipped(), ["c", "f"]);

    // Run again without asking for it, a done job does nothing.
    harness.forget_calls();
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
    assert!(harness.steps_called().is_empty());

    let state = harness
        .run_with(&runner, &job, trying_skipped_again())
        .await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.asked("translate"), [["c"], ["f"]]);
    assert_eq!(skipped(), ["f"]);
    // What follows was made without "c", so it is made again.
    assert_eq!(harness.asked("write"), [["all"]]);

    // Skipped once more, nothing has changed, and nothing follows.
    harness.forget_calls();
    harness
        .run_with(&runner, &job, trying_skipped_again())
        .await;
    assert_eq!(harness.steps_called(), ["translate"]);
}

#[tokio::test(start_paused = true)]
async fn trying_skipped_units_again_asks_before_costly_work_that_follows() {
    let harness = Harness::new();
    let job = harness.job(&["read", "translate"]);
    let shaky = failing(skip("Unreadable."), &[("c", 1)]);
    let read = harness.script("read").units(&TEN).work(shaky);
    let read = read.without_a_service().build();
    let translate = harness.script("translate").units(&TEN).costly().build();
    let runner = harness.runner(vec![read, translate]);
    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
    harness.forget_calls();

    let state = harness
        .run_with(&runner, &job, trying_skipped_again())
        .await;

    assert_eq!(state, JobState::Paused);
    let cause = harness.stop(&job).unwrap().cause;
    assert_eq!(cause, StopCause::FinishedWorkWouldBeRedone);
    assert_eq!(harness.asked("read"), [["c"]]);
    assert!(harness.asked("translate").is_empty());

    assert_eq!(
        harness.run_with(&runner, &job, allowing()).await,
        JobState::Done
    );
    assert_eq!(harness.asked("translate").concat(), TEN);
}

/// How the skipped units fail when they are tried again.
#[derive(Debug, Clone, Copy)]
enum Fails {
    Skipped,
    InPassing,
    ForMemory,
    Unknown,
    ForTheWholeJob,
    ToldToWait,
}

impl Fails {
    fn of_the_unit(self, unit: &str, results: &StepResults) -> Result<(), StepError> {
        let reason = format!("{self:?}");
        match self {
            Self::Skipped => results.fail(unit, skip(&reason)),
            Self::InPassing => results.fail(unit, no_clear_answer(&reason)),
            Self::ForMemory => results.fail(unit, StepFailure::ReduceLoad { reason }),
            Self::Unknown => Err(std::io::Error::other(reason).into()),
            Self::ForTheWholeJob => Err(StepFailure::StopJob {
                cause: StopCause::NoCredit,
                why: reason,
            }
            .into()),
            Self::ToldToWait => results.fail(unit, wait(1, &reason)),
        }
    }
}

/// A done job of 40 units, of which the `bad` ones were skipped. `fails` then says how they fail.
struct DoneButFor {
    harness: Harness,
    job: JobId,
    runner: Arc<jobs::JobRunner>,
    fails: Arc<Mutex<Fails>>,
    bad: Vec<String>,
}

impl DoneButFor {
    async fn units(bad: usize) -> Self {
        let harness = Harness::new();
        let job = harness.job(&["translate"]);
        let mut bad: Vec<String> = (0..bad)
            .map(|number| (number * 6 + 3).to_string())
            .collect();
        bad.sort();
        let fails = Arc::new(Mutex::new(Fails::Skipped));
        let (how, which) = (fails.clone(), bad.clone());
        let step_work = work(move |units, _, results| {
            let how = *how.lock().unwrap();
            // A limit holds for every request.
            if which.contains(&units[0]) || matches!(how, Fails::ToldToWait) {
                return how.of_the_unit(&units[0], results);
            }
            results.finish(&units[0], b"")
        });
        let step = harness.script("translate").unit_list(numbered(40));
        let runner = harness.runner(vec![step.work(step_work).build()]);
        assert_eq!(harness.run(&runner, &job).await, JobState::Done);
        harness.forget_calls();
        Self {
            harness,
            job,
            runner,
            fails,
            bad,
        }
    }

    async fn run(&self, fails: Fails, options: RunOptions) -> JobState {
        *self.fails.lock().unwrap() = fails;
        self.harness
            .run_with(&self.runner, &self.job, options)
            .await
    }

    /// The job is done, with the bad units skipped for `reason`. Of the others only the first was asked for
    /// again, to show that something still goes through, and its result is as it was.
    fn assert_done_without_them(&self, state: JobState, reason: &str) {
        assert_eq!(state, JobState::Done, "{}", self.harness.reason(&self.job));
        let units = self.harness.units("translate", &self.job);
        let done = units.iter().filter(|u| u.state == UnitState::Done);
        assert_eq!(done.count(), 40 - self.bad.len());
        let skipped: BTreeMap<String, String> = units
            .into_iter()
            .filter(|unit| unit.state == UnitState::Skipped)
            .map(|unit| (unit.key, unit.skip_reason.unwrap()))
            .collect();
        assert_eq!(skipped.keys().cloned().collect::<Vec<_>>(), self.bad);
        assert!(
            skipped.values().all(|why| why.contains(reason)),
            "{skipped:?}"
        );
        let asked = self.harness.asked("translate").concat();
        assert!(
            asked
                .iter()
                .all(|unit| self.bad.contains(unit) || unit == "0"),
            "{asked:?}"
        );
    }
}

/// Trying again must not cost the user a finished job.
#[tokio::test(start_paused = true)]
async fn units_that_fail_again_are_skipped_again_and_the_job_stays_done() {
    for (fails, reason) in [
        (Fails::InPassing, "InPassing"),
        (Fails::ForMemory, "did not fit"),
        (Fails::Unknown, "unexpected"),
    ] {
        for bad in [1, 6] {
            let done = DoneButFor::units(bad).await;

            let state = done.run(fails, trying_skipped_again()).await;

            done.assert_done_without_them(state, reason);
        }
    }
}

/// The next run goes on with the try, and is as careful of the finished job, though it did not ask for it.
#[tokio::test(start_paused = true)]
async fn trouble_with_the_whole_job_stops_the_try_and_the_next_run_goes_on() {
    for (stop, cause) in [
        (Fails::ForTheWholeJob, StopCause::NoCredit),
        (Fails::ToldToWait, StopCause::ProviderLimit),
    ] {
        for (fails, reason) in [
            (Fails::InPassing, "InPassing"),
            (Fails::ForMemory, "did not fit"),
        ] {
            let done = DoneButFor::units(6).await;
            assert_eq!(
                done.run(stop, trying_skipped_again()).await,
                JobState::Paused
            );
            assert_eq!(done.harness.stop(&done.job).unwrap().cause, cause);

            let state = done.run(fails, RunOptions::default()).await;

            done.assert_done_without_them(state, reason);
        }
    }
}
