//! The engine with a helper process of its own, which answers, dies, breaks off, hangs or cannot start.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::Duration;

use flows::{StepError, StepFailure, StopCause};
use translation::{Answer, Ended, HelperEngine, ITranslationEngine, Refused};

fn helper(arguments: &[&str]) -> HelperEngine {
    let arguments = arguments.iter().map(ToString::to_string);
    HelperEngine::new(env!("CARGO_BIN_EXE_stand-in-helper"), arguments, "stand-in")
}

type Answers = Vec<(usize, Result<Answer, Refused>)>;

async fn ask(engine: &HelperEngine, texts: &[&str]) -> (Answers, Result<(), StepError>) {
    let prompts: Vec<String> = texts.iter().map(ToString::to_string).collect();
    let mut answers = Vec::new();
    let mut deliver = |number, answer| {
        answers.push((number, answer));
        Ok(())
    };
    let result = engine.answer(&prompts, &mut deliver).await;
    (answers, result)
}

fn failure(result: Result<(), StepError>) -> StepFailure {
    let error = result.unwrap_err();
    error.downcast_ref::<StepFailure>().unwrap().clone()
}

fn good(text: &str) -> Result<Answer, Refused> {
    Ok(Answer {
        text: text.into(),
        ended: Ended::Finished,
    })
}

#[tokio::test]
async fn one_helper_answers_batch_after_batch_in_any_order() {
    let engine = helper(&["well"]);

    let (answers, result) = ask(
        &engine,
        &["one\u{2028}line", "two\nlines", "this is too long"],
    )
    .await;
    result.unwrap();
    assert_eq!(answers[0].0, 2);
    assert!(matches!(&answers[0].1, Err(Refused(why)) if why.contains("40000 tokens")));
    assert_eq!(answers[1], (1, good("TWO\nLINES")));
    assert_eq!(answers[2], (0, good("ONE\u{2028}LINE")));

    let (answers, result) = ask(&engine, &["again"]).await;
    result.unwrap();
    assert_eq!(answers, [(0, good("AGAIN"))]);
}

#[tokio::test]
async fn a_helper_that_runs_out_of_memory_says_so_and_what_it_had_done_is_kept() {
    let folder = tempfile::tempdir().unwrap();
    let mark = folder.path().join("died");
    let engine = helper(&["dies-once", mark.to_str().unwrap()]);

    let (answers, result) = ask(&engine, &["a", "b"]).await;
    assert_eq!(answers, [(1, good("B"))]);
    assert!(matches!(failure(result), StepFailure::ReduceLoad { .. }));

    // Another one takes its place.
    let (answers, result) = ask(&engine, &["a", "b"]).await;
    result.unwrap();
    assert_eq!(answers.len(), 2);
}

#[tokio::test]
async fn a_helper_that_breaks_off_gives_no_clear_answer() {
    let (answers, result) = ask(&helper(&["breaks-off"]), &["a", "b"]).await;

    assert_eq!(answers.len(), 1);
    assert!(matches!(failure(result), StepFailure::NoClearAnswer { .. }));
}

#[tokio::test]
async fn what_cannot_start_stops_the_job_with_the_reason() {
    let nowhere = HelperEngine::new("/no/such/program", [], "none");
    for (engine, why) in [
        (helper(&["no-model"]), "config.json"),
        (nowhere, "cannot be started"),
    ] {
        let (_, result) = ask(&engine, &["a"]).await;

        let StepFailure::StopJob { cause, why: told } = failure(result) else {
            panic!("the job goes on");
        };
        assert_eq!(cause, StopCause::NeedsAttention);
        assert!(told.contains(why), "{told}");
    }
}

#[tokio::test]
async fn work_that_is_dropped_leaves_nothing_for_the_next() {
    let engine = helper(&["hangs"]);
    for text in ["a", "b"] {
        let prompts = [text.to_string()];
        let mut answers = Vec::new();
        let mut deliver = |_, answer: Result<Answer, Refused>| {
            answers.push(answer);
            Ok(())
        };
        let asked = engine.answer(&prompts, &mut deliver);

        assert!(
            tokio::time::timeout(Duration::from_secs(2), asked)
                .await
                .is_err()
        );
        assert_eq!(answers, [good(&text.to_uppercase())]);
    }
}
