//! A model that runs in a helper process of its own, so that whatever happens to it, the app goes on. The helper
//! is told one batch at a time and says each answer as soon as it has it; `mac-programs/Sources/
//! translate-text/ServeCommand.swift` describes the lines that go to and fro.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;

use flows::{StepError, StepFailure, StepFuture, StopCause};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

use crate::engine::Deliver;
use crate::{Answer, Ended, ITranslationEngine, Refused};

/// The most of a dead helper's last words that is looked at.
const LONGEST_LAST_WORDS: u64 = 64 * 1024;

pub struct HelperEngine {
    program: PathBuf,
    arguments: Vec<String>,
    model_name: String,
    /// The helper with its model, while it runs. It is taken out while it works and put back only when it has
    /// answered everything: one that is left in the middle is stopped by being dropped.
    running: Mutex<Option<Helper>>,
}

struct Helper {
    process: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
}

#[derive(Serialize)]
struct Batch<'a> {
    requests: Vec<Request<'a>>,
}

#[derive(Serialize)]
struct Request<'a> {
    id: String,
    prompt: &'a str,
}

/// Whatever the helper says. Exactly one of the first four is there.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    ready: Option<bool>,
    done: Option<bool>,
    failed: Option<String>,
    id: Option<String>,
    text: Option<String>,
    stop_reason: Option<StopReason>,
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum StopReason {
    Finished,
    LimitReached,
    Repeating,
}

fn no_clear_answer(reason: &str) -> StepError {
    StepFailure::NoClearAnswer {
        reason: reason.into(),
    }
    .into()
}

fn cannot_start(why: String) -> StepError {
    StepFailure::StopJob {
        cause: StopCause::NeedsAttention,
        why,
    }
    .into()
}

impl HelperEngine {
    /// `program` is started with these arguments when the first answer is needed, and again after it has died.
    pub fn new(
        program: impl Into<PathBuf>,
        arguments: impl IntoIterator<Item = String>,
        model_name: impl Into<String>,
    ) -> Self {
        Self {
            program: program.into(),
            arguments: arguments.into_iter().collect(),
            model_name: model_name.into(),
            running: Mutex::new(None),
        }
    }

    async fn start(&self) -> Result<Helper, StepError> {
        let mut process = Command::new(&self.program)
            .args(&self.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| {
                cannot_start(format!(
                    "The program that runs the local model cannot be started ({error})."
                ))
            })?;
        let (Some(input), Some(output)) = (process.stdin.take(), process.stdout.take()) else {
            return Err(no_clear_answer("The local model could not be reached."));
        };
        let mut helper = Helper {
            process,
            input,
            output: BufReader::new(output).lines(),
        };
        match helper.next().await? {
            Said {
                ready: Some(true), ..
            } => Ok(helper),
            Said {
                failed: Some(why), ..
            } => Err(cannot_start(format!(
                "The local model cannot be used: {why}"
            ))),
            _ => Err(cannot_start(
                "The program that runs the local model is not the one this version needs.".into(),
            )),
        }
    }
}

impl Helper {
    async fn next(&mut self) -> Result<Said, StepError> {
        match self.output.next_line().await {
            Ok(Some(line)) => Ok(serde_json::from_str(&line)?),
            Ok(None) | Err(_) => Err(self.why_it_died().await),
        }
    }

    /// The helper has closed its output. It says nothing of the document in its last words, but they are not
    /// passed on: they are written for a developer.
    async fn why_it_died(&mut self) -> StepError {
        let mut last_words = Vec::new();
        if let Some(errors) = self.process.stderr.take() {
            let _ = errors
                .take(LONGEST_LAST_WORDS)
                .read_to_end(&mut last_words)
                .await;
        }
        let last_words = String::from_utf8_lossy(&last_words).to_lowercase();
        if last_words.contains("insufficient memory") || last_words.contains("out of memory") {
            return StepFailure::ReduceLoad {
                reason: "There was not enough memory for the local model.".into(),
            }
            .into();
        }
        no_clear_answer("The local model stopped while it was working.")
    }

    async fn answer(
        &mut self,
        prompts: &[String],
        deliver: &mut Deliver<'_>,
    ) -> Result<(), StepError> {
        let requests = prompts.iter().enumerate().map(|(number, prompt)| Request {
            id: number.to_string(),
            prompt,
        });
        let mut line = serde_json::to_vec(&Batch {
            requests: requests.collect(),
        })?;
        line.push(b'\n');
        // A helper that has died says so when its answer is read.
        let _ = self.input.write_all(&line).await;
        let _ = self.input.flush().await;

        let mut waiting: HashMap<String, usize> = (0..prompts.len())
            .map(|number| (number.to_string(), number))
            .collect();
        loop {
            let said = self.next().await?;
            if said.done == Some(true) {
                break;
            }
            if said.failed.is_some() {
                return Err(no_clear_answer("The local model could not work on this."));
            }
            let Some(number) = said.id.as_ref().and_then(|id| waiting.remove(id)) else {
                return Err(no_clear_answer(
                    "The local model answered something that was not asked.",
                ));
            };
            let answer = match (said.text, said.stop_reason) {
                (Some(text), Some(reason)) => Ok(Answer {
                    text,
                    ended: match reason {
                        StopReason::Finished => Ended::Finished,
                        StopReason::LimitReached => Ended::AtLimit,
                        StopReason::Repeating => Ended::Repeating,
                    },
                }),
                _ => Err(Refused(match said.error {
                    Some(why) => format!("The local model did not take it: {why}"),
                    None => "The local model gave no answer.".into(),
                })),
            };
            deliver(number, answer)?;
        }
        if waiting.is_empty() {
            Ok(())
        } else {
            Err(no_clear_answer("The local model left something out."))
        }
    }
}

impl ITranslationEngine for HelperEngine {
    fn name(&self) -> String {
        self.model_name.clone()
    }

    fn sends_off_the_computer(&self) -> Option<String> {
        None
    }

    fn answer<'a>(
        &'a self,
        prompts: &'a [String],
        deliver: &'a mut Deliver<'a>,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            let mut running = self.running.lock().await;
            let mut helper = match running.take() {
                Some(helper) => helper,
                None => self.start().await?,
            };
            helper.answer(prompts, deliver).await?;
            *running = Some(helper);
            Ok(())
        })
    }
}
