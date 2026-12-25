//! What a step may fail with, and what a stopped job says.
// This file holds only tests, so its helpers may unwrap as the tests do.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use flows::{JobStop, StepError, StepFailure, StopCause, UserAction};

#[derive(Debug)]
struct Odd;

impl std::fmt::Display for Odd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the words of the document")
    }
}

impl std::error::Error for Odd {}

#[test]
fn an_error_of_a_step_keeps_the_name_of_its_type_and_never_shows_its_words() {
    let error = StepError::from(Odd);

    assert!(error.kind_name().ends_with("Odd"), "{}", error.kind_name());
    assert!(!format!("{error:?}").contains("the words"));
    assert!(error.downcast_ref::<Odd>().is_some());
    assert!(error.downcast_ref::<StepFailure>().is_none());
}

#[test]
fn a_sorted_failure_is_found_again_in_the_error_of_a_step() {
    let failure = StepFailure::WaitAndRetry {
        wait: Duration::from_secs(3),
        reason: "limit".into(),
    };

    let error = StepError::from(failure.clone());

    assert_eq!(error.downcast_ref::<StepFailure>(), Some(&failure));
}

#[test]
fn every_cause_has_a_plain_sentence_and_something_to_do() {
    assert_eq!(StopCause::ALL.len(), 16);
    for cause in StopCause::ALL {
        let stop = JobStop::new(cause, cause.usual_why());

        assert!(stop.sentence().starts_with("The job isn't complete. "));
        assert!(!cause.usual_why().is_empty() && !stop.action().sentence().is_empty());
        // The name under which a stop is saved leads back to the cause.
        assert_eq!(StopCause::from_name(cause.name()), Some(cause));
    }
    assert_eq!(StopCause::from_name("from a later version"), None);
    let stop = JobStop::new(StopCause::KeyRejected, "The provider refused your key.");
    assert_eq!(stop.action(), UserAction::CheckKey);
    assert_eq!(
        stop.sentence(),
        "The job isn't complete. The provider refused your key. Check the key, then resume."
    );
}
