use std::io;

use file_formats::FileProblem;
use flows::{StepError, StepFailure};
use jobs::JobRunnerError;
use storage::StorageError;
use translation::GlossaryProblem;
use user_settings::SettingsProblem;

/// Why something that was asked for was not done, in a sentence for the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Problem(pub String);

impl Problem {
    pub(crate) fn new(why: impl Into<String>) -> Self {
        Self(why.into())
    }
}

macro_rules! said_as_it_is {
    ($($error:ty),*) => {
        $(impl From<$error> for Problem {
            fn from(error: $error) -> Self {
                Self(error.to_string())
            }
        })*
    };
}

said_as_it_is!(
    FileProblem,
    GlossaryProblem,
    JobRunnerError,
    SettingsProblem,
    StorageError
);

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self(format!("The file could not be written ({error})."))
    }
}

/// What an error says may hold text of a document, so only what a step has said on purpose is passed on.
impl From<StepError> for Problem {
    fn from(error: StepError) -> Self {
        match error.downcast_ref::<StepFailure>() {
            Some(failure) => Self(failure.to_string()),
            None => Self::new("Something unexpected went wrong."),
        }
    }
}
