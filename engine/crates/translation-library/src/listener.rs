//! Who is told what happens to the translations and to the model on this computer.

use crate::answers::Translation;
use crate::news::News;

/// Called from any thread, and never while the library holds something back.
pub trait ITranslationListener: Send + Sync {
    /// Something of this translation has changed.
    fn changed(&self, id: &str);

    /// Nothing runs or waits any more. `ended` is what has ended since this was told last, without what the user has
    /// stopped themselves. It is never empty.
    fn all_ended(&self, ended: &[Translation]);

    /// Something about the download of the model for this computer has changed.
    fn local_model_changed(&self);

    /// The download has got to its end, or to one that the user did not ask for.
    fn local_model_ended(&self, news: &News);
}
