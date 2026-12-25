use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};

/// A kind of data that one step gives and a later one takes. The name is in plain words, for messages.
/// A new step may bring a new kind: nothing has to be registered.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DataKind(Cow<'static, str>);

impl DataKind {
    /// The job's own input. It is there before the first step.
    pub const SOURCE_FILE: Self = Self(Cow::Borrowed("source file"));
    pub const PAGES_WITH_TEXT: Self = Self(Cow::Borrowed("pages with text"));
    pub const TRANSLATED_TEXT: Self = Self(Cow::Borrowed("translated text"));
    pub const LAID_OUT_PAGES: Self = Self(Cow::Borrowed("laid-out pages"));
    pub const OUTPUT_FILE: Self = Self(Cow::Borrowed("output file"));

    /// For a kind that a step declares as a constant.
    pub const fn from_static(name: &'static str) -> Self {
        Self(Cow::Borrowed(name))
    }

    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self(name.into())
    }
}

impl fmt::Display for DataKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
