//! The download of the model for this computer: whether it runs, how far it is, and why it has stopped.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use model_download::{ModelFiles, Patience};
use network_access::NetworkAccess;
use tokio::runtime::Handle;
use tokio::sync::watch;

use crate::answers::ModelDownload;
use crate::models::LocalModel;
use crate::news::{self, News};
use crate::{BETWEEN_HINTS, ITranslationListener, Problem};

/// A guess from less would jump about.
const TIME_BEFORE_A_GUESS: Duration = Duration::from_secs(4);

pub(crate) struct LocalModelDownload {
    /// The name of the model.
    name: String,
    files: ModelFiles,
    folder: PathBuf,
    network: NetworkAccess,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    run: Option<Run>,
    /// Why the last run did not get to its end.
    problem: Option<String>,
}

struct Run {
    /// In bytes: what is there, and what was there when the run began to fetch.
    fetched: u64,
    fetched_before: Option<(u64, Instant)>,
    /// Set to end the run.
    stop: watch::Sender<bool>,
    /// Ends when the run has.
    ended: watch::Receiver<()>,
}

impl LocalModelDownload {
    /// `None` when the app does not know where to fetch the model from.
    pub(crate) fn of(model: &LocalModel, network: NetworkAccess) -> Option<Arc<Self>> {
        let files = model.files.clone()?;
        Some(Arc::new(Self {
            name: model.name.clone(),
            files,
            folder: model.folder.clone(),
            network,
            now: Mutex::default(),
        }))
    }

    pub(crate) fn state(&self) -> ModelDownload {
        let now = self.now();
        let size = self.files.size();
        let run = now.run.as_ref();
        ModelDownload {
            size,
            fetched: run.map_or_else(|| self.files.fetched(&self.folder), |run| run.fetched),
            is_running: run.is_some(),
            seconds_left: run.and_then(|run| {
                let (before, began) = run.fetched_before?;
                seconds_left(
                    began.elapsed(),
                    run.fetched.saturating_sub(before),
                    size.saturating_sub(run.fetched),
                )
            }),
            problem: now.problem.clone(),
        }
    }

    pub(crate) fn is_running(&self) -> bool {
        self.now().run.is_some()
    }

    /// Fetches what is missing, beside everything else. When it runs already, nothing changes.
    pub(crate) fn start(
        self: &Arc<Self>,
        runtime: &Handle,
        listener: Arc<dyn ITranslationListener>,
    ) {
        let mut now = self.now();
        if now.run.is_some() {
            return;
        }
        let (stop, mut stopped) = watch::channel(false);
        let (ends, ended) = watch::channel(());
        now.problem = None;
        now.run = Some(Run {
            fetched: self.files.fetched(&self.folder),
            fetched_before: None,
            stop,
            ended,
        });
        drop(now);
        let download = self.clone();
        runtime.spawn(async move {
            listener.local_model_changed();
            let fetching = download.files.fetch(
                &download.network,
                &download.folder,
                Patience::default(),
                |fetched| download.note(fetched),
            );
            let telling = async {
                loop {
                    tokio::time::sleep(BETWEEN_HINTS).await;
                    listener.local_model_changed();
                }
            };
            let result = tokio::select! {
                result = fetching => Some(result.map_err(|problem| problem.to_string())),
                () = telling => None,
                _ = stopped.wait_for(|is_stopped| *is_stopped) => None,
            };
            let news = download.end(result);
            drop(ends);
            listener.local_model_changed();
            if let Some(news) = news {
                listener.local_model_ended(&news);
            }
        });
    }

    fn note(&self, fetched: u64) {
        if let Some(run) = self.now().run.as_mut() {
            run.fetched = fetched;
            run.fetched_before.get_or_insert((fetched, Instant::now()));
        }
    }

    /// Without a result the user has stopped it, and knows.
    fn end(&self, result: Option<Result<(), String>>) -> Option<News> {
        let mut now = self.now();
        now.run = None;
        now.problem = result.as_ref()?.as_ref().err().cloned();
        Some(news::of_local_model(&self.name, now.problem.as_deref()))
    }

    /// Ends the run, if there is one. What was fetched stays.
    pub(crate) async fn stop(&self) {
        let ended = self.now().run.as_ref().map(|run| {
            run.stop.send_replace(true);
            run.ended.clone()
        });
        if let Some(mut ended) = ended {
            while ended.changed().await.is_ok() {}
        }
    }

    /// Ends the run and removes what was fetched. A model that is whole stays.
    pub(crate) async fn discard(&self) -> Result<(), Problem> {
        self.stop().await;
        self.now().problem = None;
        if self.files.are_in(&self.folder) {
            return Ok(());
        }
        let removed = self.files.remove(&self.folder);
        removed.map_err(|error| Problem(format!("It could not be removed: {error}")))
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How long the rest takes if it goes on as it did in this run.
fn seconds_left(elapsed: Duration, fetched: u64, left: u64) -> Option<u64> {
    let can_tell = elapsed >= TIME_BEFORE_A_GUESS && fetched > 0;
    (can_tell && left > 0)
        .then(|| (elapsed.as_secs_f64() * left as f64 / fetched as f64).ceil() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_left_is_told_only_from_what_has_been_seen() {
        let seconds = Duration::from_secs;
        assert_eq!(seconds_left(seconds(10), 100, 900), Some(90));
        assert_eq!(seconds_left(seconds(1), 100, 900), None);
        assert_eq!(seconds_left(seconds(10), 0, 900), None);
        assert_eq!(seconds_left(seconds(10), 100, 0), None);
    }
}
