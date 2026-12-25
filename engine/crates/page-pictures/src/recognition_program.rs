use std::path::PathBuf;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use file_formats::FoundLine;
use flows::StepFuture;
use serde::Deserialize;

use crate::ITextRecogniser;
use crate::picture_program::{Ended, PictureProgram, no_clear_answer, stop};

/// For one run. A page takes a few seconds at most.
const LONGEST: Duration = Duration::from_secs(90);

/// What the program ends with when it does not know the language.
const UNKNOWN_LANGUAGE: i32 = 3;

/// What is known of a program by the name of its file.
struct About {
    name: &'static str,
    /// With what it is better at, because the user sees them side by side.
    title: &'static str,
    pages_at_once: usize,
}

const KNOWN: [About; 2] = [
    // It asks a part of the Mac that gains little from more.
    About {
        name: "recognise-text",
        title: "Apple Vision (faster)",
        pages_at_once: 3,
    },
    // One page keeps every fast core busy, and takes about half a gigabyte.
    About {
        name: "recognise-text-paddleocr",
        title: "PaddleOCR (more languages)",
        pages_at_once: 1,
    },
];

/// A program of its own that reads pictures of one page in each run, so that whatever happens to it costs one page:
/// `mac-programs/Sources/recognise-text`, which asks the Mac's own text recognition, or `recognise-text-paddleocr`.
pub struct RecognitionProgram {
    program: PictureProgram,
    /// Asked for once. `None` when the program does not say.
    languages: OnceLock<Option<Vec<String>>>,
}

#[derive(Deserialize)]
struct Found {
    lines: Vec<FoundLine>,
}

impl RecognitionProgram {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: PictureProgram::new(program.into(), LONGEST),
            languages: OnceLock::new(),
        }
    }

    /// How long one run may take.
    #[must_use]
    pub fn longest(self, longest: Duration) -> Self {
        Self {
            program: self.program.longest(longest),
            ..self
        }
    }

    fn about(&self) -> Option<&'static About> {
        let name = self.name();
        KNOWN.iter().find(|about| about.name == name)
    }

    fn languages(&self) -> Option<Vec<String>> {
        let mut command = std::process::Command::new(&self.program.file);
        let listed = command.arg("--list-languages").stdin(Stdio::null());
        let listed = listed.output().ok().filter(|run| run.status.success())?;
        let listed = String::from_utf8(listed.stdout).ok()?;
        Some(listed.lines().map(primary).collect())
    }
}

/// "zh" for "zh-Hant".
fn primary(language: &str) -> String {
    let end = language.find(['-', '_']).unwrap_or(language.len());
    language[..end].trim().to_ascii_lowercase()
}

impl ITextRecogniser for RecognitionProgram {
    fn name(&self) -> String {
        self.program.name()
    }

    fn title(&self) -> String {
        self.about()
            .map_or_else(|| self.name(), |about| about.title.into())
    }

    fn reads(&self, language: &str) -> bool {
        let languages = self.languages.get_or_init(|| self.languages());
        let read = languages.as_ref();
        read.is_none_or(|languages| languages.contains(&primary(language)))
    }

    fn pages_at_once(&self) -> usize {
        self.about().map_or(1, |about| about.pages_at_once)
    }

    fn sends_off_the_computer(&self) -> Option<String> {
        None
    }

    fn recognise<'a>(
        &'a self,
        pictures: &'a [PathBuf],
        language: &'a str,
    ) -> StepFuture<'a, Vec<Vec<FoundLine>>> {
        Box::pin(async move {
            let what_it_is = "The program that reads text in pictures";
            let settings = ["--language", language];
            let answer = match self.program.run(&settings, pictures, what_it_is).await? {
                Ended::WithAnswer(answer) => answer,
                Ended::WithProblem(Some(UNKNOWN_LANGUAGE)) => {
                    return Err(stop(format!(
                        "Pages of this file are pictures, and text in pictures cannot be read in the language \
                         \"{language}\" on this computer; choose a file whose text can be selected."
                    )));
                }
                Ended::WithProblem(_) => {
                    return Err(no_clear_answer("The page could not be read."));
                }
            };
            let found: Vec<Found> = serde_json::from_slice(&answer)
                .map_err(|_| no_clear_answer("What was read on the page cannot be used."))?;
            if found.len() != pictures.len() {
                return Err(no_clear_answer("Not all of the page was read."));
            }
            Ok(found.into_iter().map(|picture| picture.lines).collect())
        })
    }
}
