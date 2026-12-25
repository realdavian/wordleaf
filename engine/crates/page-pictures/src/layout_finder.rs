use std::path::PathBuf;

use file_formats::FoundPart;
use flows::StepFuture;

/// Something that finds the parts of pages in pictures of them: paragraphs, headings, figures, tables and formulas.
pub trait ILayoutFinder: Send + Sync {
    /// What saved jobs call it.
    fn name(&self) -> String;

    /// For each of these PNG files the parts that are in it, in any order.
    fn find<'a>(&'a self, pictures: &'a [PathBuf]) -> StepFuture<'a, Vec<Vec<FoundPart>>>;
}
