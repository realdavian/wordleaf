//! What a model is to the rest: something that answers prompts.

use flows::{StepError, StepFuture};

/// Why the model stopped writing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It ended the text itself.
    Finished,
    /// It was cut off at the most it may write.
    AtLimit,
    /// It went on repeating itself and was stopped.
    Repeating,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    pub ended: Ended,
}

/// The engine will not answer this prompt, such as one that is too long. The reason is a sentence for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

/// Takes the answer to the prompt with this number.
pub type Deliver<'a> =
    dyn FnMut(usize, Result<Answer, Refused>) -> Result<(), StepError> + Send + 'a;

/// Runs a model. It knows nothing of documents, marks or checks.
///
/// Its errors are the kinds of [`flows::StepFailure`], by the table in the engine's README: they pass on what the
/// service or the helper said, and guess nothing.
pub trait ITranslationEngine: Send + Sync {
    /// The engine and its model, for a report that says what made which translation.
    fn name(&self) -> String;

    /// The service that texts are sent to, if they leave the computer.
    fn sends_off_the_computer(&self) -> Option<String>;

    /// Answers every prompt, each handed to `deliver` once and as soon as it is there, in any order. Dropping the
    /// future stops the work.
    fn answer<'a>(
        &'a self,
        prompts: &'a [String],
        deliver: &'a mut Deliver<'a>,
    ) -> StepFuture<'a, ()>;
}
