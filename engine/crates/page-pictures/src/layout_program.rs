use std::path::PathBuf;
use std::time::Duration;

use file_formats::FoundPart;
use flows::StepFuture;
use serde::Deserialize;

use crate::ILayoutFinder;
use crate::picture_program::{Ended, PictureProgram, no_clear_answer};

/// For one run. A page takes about a second.
const LONGEST: Duration = Duration::from_secs(90);

/// A program of its own that finds the parts of one page in each run, so that whatever happens to it costs one page:
/// `find-layout-paddleocr`.
pub struct LayoutProgram(PictureProgram);

#[derive(Deserialize)]
struct Found {
    parts: Vec<FoundPart>,
}

impl LayoutProgram {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self(PictureProgram::new(program.into(), LONGEST))
    }

    /// How long one run may take.
    #[must_use]
    pub fn longest(self, longest: Duration) -> Self {
        Self(self.0.longest(longest))
    }
}

impl ILayoutFinder for LayoutProgram {
    fn name(&self) -> String {
        self.0.name()
    }

    fn find<'a>(&'a self, pictures: &'a [PathBuf]) -> StepFuture<'a, Vec<Vec<FoundPart>>> {
        Box::pin(async move {
            let ended = self
                .0
                .run(&[], pictures, "The program that finds the parts of a page")
                .await?;
            let Ended::WithAnswer(answer) = ended else {
                return Err(no_clear_answer("The parts of the page could not be found."));
            };
            let found: Vec<Found> = serde_json::from_slice(&answer)
                .map_err(|_| no_clear_answer("What was found on the page cannot be used."))?;
            if found.len() != pictures.len() {
                return Err(no_clear_answer("Not all of the page was looked at."));
            }
            Ok(found.into_iter().map(|picture| picture.parts).collect())
        })
    }
}
