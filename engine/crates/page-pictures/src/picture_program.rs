//! A program beside the app that looks at pictures and answers in JSON.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use flows::{StepError, StepFailure, StopCause};
use tokio::process::Command;

pub(crate) struct PictureProgram {
    pub file: PathBuf,
    /// How long one run may take.
    longest: Duration,
}

/// How a run ended.
pub(crate) enum Ended {
    WithAnswer(Vec<u8>),
    /// With another number than 0, if it has one.
    WithProblem(Option<i32>),
}

impl PictureProgram {
    pub fn new(file: PathBuf, longest: Duration) -> Self {
        Self { file, longest }
    }

    pub fn longest(self, longest: Duration) -> Self {
        Self { longest, ..self }
    }

    pub fn name(&self) -> String {
        let name = self.file.file_stem().unwrap_or(self.file.as_os_str());
        name.to_string_lossy().into_owned()
    }

    /// `what_it_is` begins the sentence that says that it cannot be started.
    pub async fn run(
        &self,
        settings: &[&str],
        pictures: &[PathBuf],
        what_it_is: &str,
    ) -> Result<Ended, StepError> {
        let mut command = Command::new(&self.file);
        command
            .args(settings)
            .args(pictures)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let running = command
            .spawn()
            .map_err(|error| stop(format!("{what_it_is} cannot be started ({error}).")))?;
        let ended = tokio::time::timeout(self.longest, running.wait_with_output())
            .await
            .map_err(|_| no_clear_answer("Reading the page took too long."))??;
        Ok(if ended.status.success() {
            Ended::WithAnswer(ended.stdout)
        } else {
            Ended::WithProblem(ended.status.code())
        })
    }
}

pub(crate) fn stop(why: String) -> StepError {
    StepFailure::StopJob {
        cause: StopCause::NeedsAttention,
        why,
    }
    .into()
}

pub(crate) fn no_clear_answer(reason: &str) -> StepError {
    StepFailure::NoClearAnswer {
        reason: reason.into(),
    }
    .into()
}
