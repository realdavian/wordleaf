//! Regular expressions that may look at what stands before and after a match.

use std::ops::Range;

use fancy_regex::{Captures, Regex};

/// A pattern that finds nothing if it is not a valid one, which its first use in a test build says.
pub(crate) struct Pattern(Option<Regex>);

impl Pattern {
    pub(crate) fn new(pattern: &str) -> Self {
        let regex = Regex::new(pattern);
        debug_assert!(regex.is_ok(), "{pattern}: {regex:?}");
        Self(regex.ok())
    }

    pub(crate) fn is_in(&self, text: &str) -> bool {
        self.ranges(text).next().is_some()
    }

    /// Where it is found. It ends early in a text on which the search would take too long.
    pub(crate) fn ranges(&self, text: &str) -> impl Iterator<Item = Range<usize>> {
        self.0
            .iter()
            .flat_map(move |regex| regex.find_iter(text).map_while(Result::ok))
            .map(|found| found.range())
    }

    pub(crate) fn all<'t>(&self, text: &'t str) -> impl Iterator<Item = &'t str> {
        self.ranges(text).map(move |range| &text[range])
    }

    pub(crate) fn groups<'t>(&self, text: &'t str) -> impl Iterator<Item = Captures<'t, str>> {
        self.0
            .iter()
            .flat_map(move |regex| regex.captures_iter(text).map_while(Result::ok))
    }

    /// The text with `with` in place of each match; `$1` stands for the first group.
    pub(crate) fn replaced(&self, text: &str, with: &str) -> String {
        self.replaced_by(text, |groups| {
            let mut written = String::new();
            groups.expand(with, &mut written);
            written
        })
    }

    pub(crate) fn replaced_by(
        &self,
        text: &str,
        with: impl Fn(&Captures<str>) -> String,
    ) -> String {
        let mut written = String::with_capacity(text.len());
        let mut at = 0;
        for groups in self.groups(text) {
            let Some(whole) = groups.get(0) else { continue };
            written.push_str(&text[at..whole.start()]);
            written.push_str(&with(&groups));
            at = whole.end();
        }
        written.push_str(&text[at..]);
        written
    }
}

/// The text as a pattern that finds just that.
pub(crate) fn literally(text: &str) -> String {
    fancy_regex::escape(text).into_owned()
}
