use std::error::Error;
use std::fmt;
use std::time::Duration;

use crate::StopCause;

/// What a step says went wrong. Each says whose fault it is, as far as the step was told: the service's, this
/// unit's, the whole job's, or not known. A step passes on what it was told and guesses nothing.
///
/// Any other error counts as unknown. Some are recognised even so. A full disk and a connection that is
/// refused or unreachable stop the job; a time-out and a connection that was reset, aborted or broken count
/// as [`StepFailure::NoClearAnswer`].
///
/// The words given here are saved and shown to the user. Never put text of the document in them.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StepFailure {
    /// The service cannot take the request now, and says so: too many requests, 503 or 529, a model still
    /// loading. Nobody is blamed. No new request is started for this long, then work goes on with fewer at once.
    /// A wait of zero means that none was named: the runner then waits 1 s, 2 s, 4 s and so on.
    #[error("{reason}")]
    WaitAndRetry { wait: Duration, reason: String },
    /// An answer came and cannot be used: a number missing from the answer for a group, an empty text. It is
    /// the unit's: it is tried again a few times and then skipped.
    #[error("{reason}")]
    UnusableAnswer { reason: String },
    /// Nothing tells whose fault it is: a time-out, also one that the service reports (408, 504), a connection
    /// broken off, a plain 500, a 502. Not for a lost connection: that is `StopJob`.
    #[error("{reason}")]
    NoClearAnswer { reason: String },
    /// There was not enough memory. The request is tried again by itself, then with smaller settings
    /// ([`crate::StepInput::load_reductions`]), and then each of its units alone. One that does not fit even so
    /// has failed.
    #[error("{reason}")]
    ReduceLoad { reason: String },
    /// The service says no to this text: it is too long, or cannot be processed. The runner makes sure that it
    /// is the text, so report every refusal of a request as this unless it names the key, the account or money.
    /// The unit then keeps its original; in a step that uses no service, at once. Returned from
    /// [`crate::IStep::perform`] for several units, it has each of them tried alone: the answer to a request
    /// that is too large.
    #[error("{reason}")]
    SkipUnit { reason: String },
    /// Trouble that concerns the whole job, such as a refused key, no credit or no connection. No new request
    /// is started, and those in flight may still end, for up to a minute, before the job stops.
    #[error("{why}")]
    StopJob { cause: StopCause, why: String },
}

/// Handing over a result answers with this once the job is being paused or cancelled. The result is saved
/// all the same; the step should stop.
#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("The job is being paused or cancelled.")]
pub struct JobIsStopping;

/// What a step may fail with: any error. A [`StepFailure`] says what to do about it.
///
/// What an error says may hold text of the document, so this one is never printed: only the name of its
/// type is.
pub struct StepError {
    type_name: &'static str,
    error: Box<dyn Error + Send + Sync>,
}

impl StepError {
    pub fn downcast_ref<E: Error + 'static>(&self) -> Option<&E> {
        self.error.downcast_ref()
    }

    /// The error itself, for looking at what caused it.
    pub fn error(&self) -> &(dyn Error + 'static) {
        self.error.as_ref()
    }

    /// The name of the error's type: safe to log and to show.
    pub fn kind_name(&self) -> &'static str {
        let name = self.type_name;
        name.split_once('<').map_or(name, |(base, _)| base)
    }
}

impl<E: Error + Send + Sync + 'static> From<E> for StepError {
    fn from(error: E) -> Self {
        Self {
            type_name: std::any::type_name::<E>(),
            error: Box::new(error),
        }
    }
}

impl fmt::Debug for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StepError({})", self.kind_name())
    }
}
