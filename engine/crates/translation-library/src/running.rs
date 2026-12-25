//! The translations that are running or waiting for their turn, as far as they are not saved: what each is busy with and
//! how fast it goes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use jobs::JobEvent;
use storage::JobId;
use tokio::sync::{oneshot, watch};

use crate::answers::Doing;
use crate::document_job::{LAYOUT, READ, RECOGNISE, TRANSLATE_TEXTS, WRITE};

/// A guess from less would jump about.
const SECONDS_BEFORE_A_GUESS: f64 = 8.0;
const TEXTS_BEFORE_A_GUESS: usize = 8;

struct Run {
    doing: Doing,
    units: usize,
    settled: usize,
    /// When the present step began in this run, and what was settled before.
    began: Instant,
    settled_before: usize,
    /// Something has changed since the window was told.
    is_news: bool,
    /// Ends when the run does.
    ended: watch::Receiver<()>,
}

/// How a run stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Standing {
    pub(crate) doing: Doing,
    pub(crate) units: usize,
    pub(crate) settled: usize,
    pub(crate) seconds_left: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Running(Mutex<Runs>);

#[derive(Default)]
struct Runs {
    listed: HashMap<JobId, Run>,
    /// Told when the run that was listed last has taken its place in the line.
    last_in_line: Option<oneshot::Receiver<()>>,
}

impl Running {
    /// Lists a run that waits for its turn. It is taken off the list when what is returned is dropped. `None` when it is
    /// on the list already.
    pub(crate) fn list(self: &Arc<Self>, job: &JobId) -> Option<Listed> {
        let mut runs = self.runs();
        if runs.listed.contains_key(job) {
            return None;
        }
        let (ends, ended) = watch::channel(());
        let (in_line, is_in_line) = oneshot::channel();
        let run = Run {
            doing: Doing::Waiting,
            units: 0,
            settled: 0,
            began: Instant::now(),
            settled_before: 0,
            is_news: true,
            ended,
        };
        runs.listed.insert(job.clone(), run);
        Some(Listed {
            running: self.clone(),
            job: job.clone(),
            before: runs.last_in_line.replace(is_in_line),
            in_line: Some(in_line),
            _ends: ends,
        })
    }

    pub(crate) fn note(&self, job: &JobId, event: &JobEvent) {
        let mut runs = self.runs();
        let Some(run) = runs.listed.get_mut(job) else {
            return;
        };
        match event {
            JobEvent::Started => run.doing = Doing::Reading,
            JobEvent::StepStarted {
                step,
                units,
                settled,
            } => {
                run.doing = match step.as_str() {
                    RECOGNISE => Doing::ReadingPictures,
                    LAYOUT => Doing::LookingAtPages,
                    READ => Doing::Reading,
                    TRANSLATE_TEXTS => Doing::AwaitingTheModel,
                    WRITE => Doing::Writing,
                    _ => run.doing,
                };
                (run.units, run.settled, run.settled_before) = (*units, *settled, *settled);
                run.began = Instant::now();
            }
            JobEvent::UnitSaved { .. } | JobEvent::UnitSkipped { .. } => {
                run.settled += 1;
                if run.doing == Doing::AwaitingTheModel {
                    run.doing = Doing::Translating;
                }
            }
            JobEvent::Waiting { .. } | JobEvent::ReducedLoad { .. } | JobEvent::Stopped { .. } => {}
        }
        run.is_news = true;
    }

    /// Whether something has changed since this was last asked.
    pub(crate) fn is_news(&self, job: &JobId) -> bool {
        let mut runs = self.runs();
        runs.listed
            .get_mut(job)
            .is_some_and(|run| std::mem::take(&mut run.is_news))
    }

    /// `None` when it neither runs nor waits.
    pub(crate) fn standing(&self, job: &JobId) -> Option<Standing> {
        let runs = self.runs();
        let run = runs.listed.get(job)?;
        Some(Standing {
            doing: run.doing,
            units: run.units,
            settled: run.settled,
            seconds_left: seconds_left(
                run.began.elapsed().as_secs_f64(),
                run.settled.saturating_sub(run.settled_before),
                run.units.saturating_sub(run.settled),
            ),
        })
    }

    /// Whether nothing runs or waits.
    pub(crate) fn is_empty(&self) -> bool {
        self.runs().listed.is_empty()
    }

    /// Waits until the job is off the list.
    pub(crate) async fn until_ended(&self, job: &JobId) {
        let ended = self.runs().listed.get(job).map(|run| run.ended.clone());
        if let Some(mut ended) = ended {
            while ended.changed().await.is_ok() {}
        }
    }

    fn runs(&self) -> MutexGuard<'_, Runs> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A run on the list.
pub(crate) struct Listed {
    running: Arc<Running>,
    job: JobId,
    before: Option<oneshot::Receiver<()>>,
    in_line: Option<oneshot::Sender<()>>,
    _ends: watch::Sender<()>,
}

impl Listed {
    /// Waits until every run that was listed before has taken its place in the line, or is gone.
    pub(crate) async fn until_the_others_are_in_line(&mut self) {
        if let Some(before) = self.before.take() {
            let _ = before.await;
        }
    }

    /// Lets the next one take its place.
    pub(crate) fn is_in_line(&mut self) {
        self.in_line.take();
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        // Before the sender goes, so that whoever waits finds it off the list.
        self.running.runs().listed.remove(&self.job);
    }
}

/// How long the rest takes if it goes on as it did in this run.
fn seconds_left(seconds: f64, settled: usize, left: usize) -> Option<u64> {
    let can_tell = seconds >= SECONDS_BEFORE_A_GUESS && settled >= TEXTS_BEFORE_A_GUESS;
    (can_tell && left > 0).then(|| (seconds * left as f64 / settled as f64).ceil() as u64)
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::task::{Context, Waker};

    use super::*;

    #[test]
    fn the_time_left_is_told_only_from_what_has_been_seen() {
        assert_eq!(seconds_left(20.0, 40, 100), Some(50));
        assert_eq!(seconds_left(2.0, 40, 100), None);
        assert_eq!(seconds_left(20.0, 3, 100), None);
        assert_eq!(seconds_left(20.0, 40, 0), None);
    }

    #[tokio::test]
    async fn runs_take_their_places_in_the_order_in_which_they_were_listed() {
        let running = Arc::new(Running::default());
        let [mut one, mut two, mut three] =
            ["a", "b", "c"].map(|job| running.list(&JobId::from(job)).unwrap());

        one.until_the_others_are_in_line().await;
        {
            let waits = two.until_the_others_are_in_line();
            tokio::pin!(waits);
            let mut looking = Context::from_waker(Waker::noop());
            assert!(waits.as_mut().poll(&mut looking).is_pending());
            one.is_in_line();
            waits.await;
        }
        // One that ends before its place holds nobody up.
        drop(two);
        three.until_the_others_are_in_line().await;
    }

    #[test]
    fn a_run_is_followed_from_its_events() {
        let running = Arc::new(Running::default());
        let job = JobId::from("a");
        let listed = running.list(&job).unwrap();
        assert!(running.list(&job).is_none(), "it runs only once");
        assert_eq!(running.standing(&job).unwrap().doing, Doing::Waiting);
        assert!(running.is_news(&job) && !running.is_news(&job));

        let started = JobEvent::StepStarted {
            step: TRANSLATE_TEXTS.into(),
            units: 10,
            settled: 4,
        };
        let saved = JobEvent::UnitSaved {
            step: TRANSLATE_TEXTS.into(),
            unit: "5".into(),
        };
        for event in [JobEvent::Started, started] {
            running.note(&job, &event);
        }
        let standing = running.standing(&job).unwrap();
        assert_eq!(standing.doing, Doing::AwaitingTheModel);
        running.note(&job, &saved);

        let standing = running.standing(&job).unwrap();
        assert_eq!(standing.doing, Doing::Translating);
        assert_eq!((standing.settled, standing.units), (5, 10));
        assert!(running.is_news(&job));
        drop(listed);
        assert_eq!(running.standing(&job), None);
    }
}
