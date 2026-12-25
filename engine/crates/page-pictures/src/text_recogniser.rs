use std::path::PathBuf;

use file_formats::FoundLine;
use flows::StepFuture;

/// Something that finds the lines of text in pictures.
pub trait ITextRecogniser: Send + Sync {
    /// What saved jobs call it.
    fn name(&self) -> String;

    /// What the user knows it as.
    fn title(&self) -> String;

    /// Whether it can read this language, by its code, such as "de-AT". When that cannot be told, it is said to:
    /// reading then says what is wrong.
    fn reads(&self, language: &str) -> bool;

    /// How many pages it can read side by side before that slows each down as much as it helps.
    fn pages_at_once(&self) -> usize;

    /// What it sends off the computer, in plain words. `None` when nothing leaves.
    fn sends_off_the_computer(&self) -> Option<String>;

    /// For each of these PNG files its lines, in any order; none when there are no words in it. All are of one page.
    /// `language` is a code, such as "de".
    fn recognise<'a>(
        &'a self,
        pictures: &'a [PathBuf],
        language: &'a str,
    ) -> StepFuture<'a, Vec<Vec<FoundLine>>>;
}
