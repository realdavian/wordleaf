//! The runner through its public side.
#![allow(clippy::unwrap_used)]

mod support;

use std::sync::{Arc, Mutex};

use flows::{Connection, DataKind, FlowStep, SavedUnit, StepSettings, StopCause, UserAction};
use jobs::{JobEvent, JobRunnerError, RunOptions};
use storage::{JobId, JobState, StorageError};
use support::*;

#[tokio::test(start_paused = true)]
async fn runs_the_steps_in_order_and_a_later_step_reads_what_an_earlier_one_saved() {
    let harness = Harness::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let remember = seen.clone();
    let types = vec![
        harness
            .script("read")
            .units(&["a", "b"])
            .gives(DataKind::PAGES_WITH_TEXT)
            .build(),
        harness
            .script("write")
            .units(&["all"])
            .takes(DataKind::PAGES_WITH_TEXT)
            .work(work(move |_, input, results| {
                for unit in input.unit_keys(&DataKind::PAGES_WITH_TEXT)? {
                    let SavedUnit::Result(data) = input.saved(&DataKind::PAGES_WITH_TEXT, &unit)?
                    else {
                        continue;
                    };
                    remember.lock().unwrap().push(String::from_utf8(data)?);
                }
                results.finish_value("all", &*remember.lock().unwrap())
            }))
            .build(),
    ];
    let job = harness.job(&["read", "write"]);

    let state = harness.run(&harness.runner(types), &job).await;

    assert_eq!(state, JobState::Done);
    assert_eq!(harness.state(&job), JobState::Done);
    assert_eq!(*seen.lock().unwrap(), ["read a", "read b"]);
    let step = |name: &str, units| JobEvent::StepStarted {
        step: name.into(),
        units,
        settled: 0,
    };
    let saved = |step: &str, unit: &str| JobEvent::UnitSaved {
        step: step.into(),
        unit: unit.into(),
    };
    assert_eq!(
        harness.events(),
        [
            JobEvent::Started,
            step("read", 2),
            saved("read", "a"),
            saved("read", "b"),
            step("write", 1),
            saved("write", "all"),
            JobEvent::Stopped {
                state: JobState::Done,
                stop: None
            },
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_unit_is_reported_as_saved_only_once_it_is_saved() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let stored_at_the_event = Arc::new(Mutex::new(Vec::new()));
    let runner = harness.runner(vec![harness.script("read").build()]);
    let (storage, seen, id) = (
        harness.storage.clone(),
        stored_at_the_event.clone(),
        job.clone(),
    );

    let run = runner.run(&job, RunOptions::default(), move |event| {
        if let JobEvent::UnitSaved { step, unit } = event {
            let list = storage.unit_list(&step, &id).unwrap().unwrap();
            seen.lock()
                .unwrap()
                .push(storage.stored(&unit, &list).unwrap().is_some());
        }
    });
    run.await.unwrap();

    assert_eq!(*stored_at_the_event.lock().unwrap(), [true, true, true]);
}

#[tokio::test(start_paused = true)]
async fn units_may_be_finished_several_at_once_and_in_any_order() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let at_once = async_work(|units, _, results| async move {
        let mut tasks = tokio::task::JoinSet::new();
        for unit in units.into_iter().rev() {
            let results = results.clone();
            tasks.spawn(async move { results.finish(&unit, &unit) });
        }
        while let Some(done) = tasks.join_next().await {
            done??;
        }
        Ok(())
    });
    let step = harness
        .script("read")
        .units(&TEN[..5])
        .per_request(3)
        .work(at_once)
        .build();

    assert_eq!(
        harness.run(&harness.runner(vec![step]), &job).await,
        JobState::Done
    );

    assert_eq!(
        harness.asked("read"),
        [strings(&["a", "b", "c"]), strings(&["d", "e"])]
    );
    assert_eq!(harness.saved().len(), 5);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_done_again_when_a_finished_job_is_run_once_more() {
    let harness = Harness::new();
    let job = harness.job(&["read", "translate"]);
    let runner = harness.runner(vec![
        harness.script("read").build(),
        harness.script("translate").build(),
    ]);
    harness.run(&runner, &job).await;
    harness.forget_calls();

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert!(harness.steps_called().is_empty());
}

fn one_unit_steps(harness: &Harness, newer: &str) -> Vec<flows::StepType> {
    ["read", "translate", "write"]
        .map(|name| {
            let version = if name == newer { "2" } else { "1" };
            harness.script(name).units(&["a"]).version(version).build()
        })
        .into()
}

#[tokio::test(start_paused = true)]
async fn changing_a_steps_setting_redoes_that_step_and_the_later_ones_and_nothing_before() {
    let harness = Harness::new();
    let steps = ["read", "translate", "write"];
    let job = harness.job(&steps);
    let runner = harness.runner(one_unit_steps(&harness, ""));
    harness.run(&runner, &job).await;
    harness.forget_calls();

    let changed = StepSettings::from([("variant", 2.into())]);
    harness.set_flow(&job, &harness.flow_with(&steps, "translate", changed));
    harness.run(&runner, &job).await;

    assert_eq!(harness.steps_called(), ["translate", "write"]);

    // What was saved for the old setting is still there.
    harness.forget_calls();
    harness.set_flow(&job, &harness.flow(&steps));
    harness.run(&runner, &job).await;

    assert!(harness.steps_called().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_new_version_of_a_step_redoes_it_and_the_later_ones() {
    let harness = Harness::new();
    let job = harness.job(&["read", "translate", "write"]);
    harness
        .run(&harness.runner(one_unit_steps(&harness, "")), &job)
        .await;
    harness.forget_calls();

    harness
        .run(&harness.runner(one_unit_steps(&harness, "translate")), &job)
        .await;

    assert_eq!(harness.steps_called(), ["translate", "write"]);
}

#[tokio::test(start_paused = true)]
async fn when_an_earlier_result_changes_the_later_steps_are_done_again() {
    let harness = Harness::new();
    let job = harness.job(&["read", "write"]);
    let once_unreadable = failing(skip("unreadable"), &[("a", 1)]);
    let types = || {
        vec![
            harness
                .script("read")
                .units(&TEN)
                .work(once_unreadable.clone())
                .without_a_service()
                .build(),
            harness.script("write").units(&["all"]).build(),
        ]
    };
    harness.run(&harness.runner(types()), &job).await;
    harness.forget_calls();

    // The skipped unit is tried again.
    harness
        .storage
        .unskip_units(&harness.list("read", &job))
        .unwrap();
    harness.run(&harness.runner(types()), &job).await;

    assert_eq!(harness.steps_called(), ["read", "write"]);
}

#[tokio::test(start_paused = true)]
async fn a_stopped_app_is_resumed_without_doing_finished_units_again() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let stop = flows::StepFailure::StopJob {
        cause: StopCause::NeedsAttention,
        why: "Do it.".into(),
    };
    let runner = harness.runner(vec![
        harness
            .script("read")
            .work(failing(stop, &[("c", 1)]))
            .build(),
    ]);
    harness.run(&runner, &job).await;
    harness.forget_calls();

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);

    assert_eq!(harness.asked("read"), [["c"]]);
}

#[tokio::test(start_paused = true)]
async fn the_steps_run_in_the_order_of_their_connections_and_a_branch_is_not_run() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let mut line = harness.flow(&["write", "read"]);
    line.connections = vec![Connection::new("read", "write")];
    harness.set_flow(&job, &line);
    let runner = harness.runner(vec![
        harness.script("read").units(&["a"]).build(),
        harness.script("write").units(&["a"]).build(),
    ]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Done);
    assert_eq!(harness.steps_called(), ["read", "write"]);

    line.steps.push(FlowStep::new("other", "write"));
    line.connections.push(Connection::new("read", "other"));
    harness.set_flow(&job, &line);

    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);
    assert!(
        harness
            .reason(&job)
            .contains("The flow branches after step 2 (read).")
    );
}

#[tokio::test(start_paused = true)]
async fn a_flow_with_problems_does_not_start_and_says_all_of_them() {
    let harness = Harness::new();
    let job = harness.job(&["sparkle", "write"]);
    let runner = harness.runner(vec![
        harness
            .script("write")
            .takes(DataKind::TRANSLATED_TEXT)
            .build(),
    ]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);

    let reason = harness.reason(&job);
    assert!(reason.contains("no step called \"sparkle\""), "{reason}");
    assert!(reason.contains("needs translated text"), "{reason}");
    assert_eq!(harness.stop(&job).unwrap().cause, StopCause::FlowCannotRun);
    assert!(harness.steps_called().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_step_that_sends_data_off_the_computer_runs_only_when_that_is_allowed() {
    let harness = Harness::new();
    let job = harness.job(&["translate"]);
    let runner = harness.runner(vec![harness.script("translate").sends("the text").build()]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);
    assert!(harness.steps_called().is_empty());
    assert!(harness.reason(&job).contains("off this computer"));

    let allowed = RunOptions {
        allows_sending_off_the_computer: true,
        ..RunOptions::default()
    };
    assert_eq!(
        harness.run_with(&runner, &job, allowed).await,
        JobState::Done
    );
}

#[tokio::test(start_paused = true)]
async fn a_flow_from_a_newer_version_is_not_run() {
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    harness
        .storage
        .set_flow(&job, br#"{"formatVersion": 9}"#)
        .unwrap();
    let runner = harness.runner(vec![harness.script("read").build()]);

    assert_eq!(harness.run(&runner, &job).await, JobState::Paused);

    assert!(harness.reason(&job).contains("newer version"));
    assert_eq!(harness.stop(&job).unwrap().action(), UserAction::UpdateApp);
}

#[tokio::test(start_paused = true)]
async fn a_job_that_does_not_exist_is_refused() {
    let harness = Harness::new();
    let runner = harness.runner(vec![]);

    let refused = runner
        .run(&JobId::from("none"), RunOptions::default(), |_| {})
        .await;

    assert!(matches!(
        refused,
        Err(JobRunnerError::Storage(StorageError::NoSuchJob))
    ));
}

#[tokio::test(start_paused = true)]
async fn a_run_can_be_handed_to_another_thread() {
    fn needs_send<T: Send>(value: T) -> T {
        value
    }
    let harness = Harness::new();
    let job = harness.job(&["read"]);
    let runner = harness.runner(vec![harness.script("read").build()]);

    let state = needs_send(runner.run(&job, RunOptions::default(), |_| {}))
        .await
        .unwrap();

    assert_eq!(state, JobState::Done);
}
