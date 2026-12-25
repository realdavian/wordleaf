//! Shared by the runner's tests: scripted steps in the place of real ones, and what they were asked.
//! The tests run on tokio's paused clock, so that a wait of a day takes no time.
#![allow(dead_code, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flows::{
    DataKind, Flow, FlowStep, IStep, JobStop, SettingDeclaration, SettingKind, StepCatalog,
    StepError, StepFailure, StepFuture, StepInfo, StepInput, StepResults, StepSettings, StepType,
    Unit,
};
use jobs::{JobEvent, JobRunner, RetryPolicy, RunOptions, why_stopped};
use storage::{JobId, JobState, JobStorage, UnitList, UnitRecord};

pub type Work = Arc<
    dyn Fn(
            Vec<String>,
            StepInput,
            StepResults,
        ) -> Pin<Box<dyn Future<Output = Result<(), StepError>> + Send>>
        + Send
        + Sync,
>;

/// A step's work that never waits.
pub fn work(
    run: impl Fn(&[String], &StepInput, &StepResults) -> Result<(), StepError> + Send + Sync + 'static,
) -> Work {
    let run = Arc::new(run);
    Arc::new(move |units, input, results| {
        let run = run.clone();
        Box::pin(async move { run(&units, &input, &results) })
    })
}

/// A step's work that may wait.
pub fn async_work<F, Fut>(run: F) -> Work
where
    F: Fn(Vec<String>, StepInput, StepResults) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<(), StepError>> + Send + 'static,
{
    Arc::new(move |units, input, results| Box::pin(run(units, input, results)))
}

/// Finishes every unit, saying which step did it.
pub fn finishing(step: &str) -> Work {
    let step = step.to_string();
    work(move |units, _, results| {
        units
            .iter()
            .try_for_each(|unit| results.finish(unit, format!("{step} {unit}")))
    })
}

/// Fails the units named as often as the count says, and finishes the others.
pub fn failing(failure: StepFailure, units: &[(&str, usize)]) -> Work {
    let left: BTreeMap<String, usize> = units.iter().map(|(u, n)| (u.to_string(), *n)).collect();
    let left = Mutex::new(left);
    work(move |units, _, results| {
        for unit in units {
            let fails = left.lock().unwrap().get_mut(unit).is_some_and(|left| {
                let fails = *left > 0;
                *left = left.saturating_sub(1);
                fails
            });
            if fails {
                results.fail(unit, failure.clone())?;
            } else {
                results.finish(unit, unit)?;
            }
        }
        Ok(())
    })
}

pub fn no_clear_answer(reason: &str) -> StepFailure {
    StepFailure::NoClearAnswer {
        reason: reason.into(),
    }
}

pub fn unusable(reason: &str) -> StepFailure {
    StepFailure::UnusableAnswer {
        reason: reason.into(),
    }
}

pub fn skip(reason: &str) -> StepFailure {
    StepFailure::SkipUnit {
        reason: reason.into(),
    }
}

pub fn wait(seconds: u64, reason: &str) -> StepFailure {
    StepFailure::WaitAndRetry {
        wait: Duration::from_secs(seconds),
        reason: reason.into(),
    }
}

pub fn seconds(all: &[u64]) -> Vec<Duration> {
    all.iter().map(|&s| Duration::from_secs(s)).collect()
}

pub const TEN: [&str; 10] = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];

pub fn numbered(count: usize) -> Vec<String> {
    (0..count).map(|number| number.to_string()).collect()
}

pub fn strings(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| s.to_string()).collect()
}

/// What a step answers when asked whether what it works with is working.
pub type Answer =
    Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), StepError>> + Send>> + Send + Sync>;

/// An answer that is ready at once.
pub fn answering(answer: impl Fn() -> Result<(), StepError> + Send + Sync + 'static) -> Answer {
    let answer = Arc::new(answer);
    Arc::new(move || {
        let answer = answer.clone();
        Box::pin(async move { answer() })
    })
}

/// "No clear answer" for as long as `is_down` says so, and "working" otherwise.
pub fn not_working_while(is_down: impl Fn() -> bool + Send + Sync + 'static) -> Answer {
    answering(move || {
        if is_down() {
            return Err(no_clear_answer("It does not answer the small request.").into());
        }
        Ok(())
    })
}

/// The questions asked: the step, and how many times its settings were to be made smaller.
pub type Questions = Arc<Mutex<Vec<(String, u32)>>>;

/// What one test's steps were asked, one entry for each call.
pub type Calls = Arc<Mutex<Vec<(String, Vec<String>)>>>;

/// The runner of the latest `Harness::runner`, for steps that stop their own job.
pub type Controls = Arc<Mutex<Option<Arc<JobRunner>>>>;

pub struct ScriptedStep {
    pub info: StepInfo,
    pub name: String,
    pub units: Vec<Unit>,
    pub calls: Calls,
    pub work: Work,
    pub answer: Option<Answer>,
    pub questions: Questions,
}

impl IStep for ScriptedStep {
    fn info(&self) -> StepInfo {
        self.info.clone()
    }

    fn units<'a>(&'a self, _: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async { Ok(self.units.clone()) })
    }

    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        self.calls
            .lock()
            .unwrap()
            .push((self.name.clone(), units.to_vec()));
        (self.work)(units.to_vec(), input.clone(), results.clone())
    }

    fn check_service<'a>(&'a self, input: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        let answer = self.answer.as_ref()?;
        Some(Box::pin(async {
            let question = (self.name.clone(), input.load_reductions);
            self.questions.lock().unwrap().push(question);
            answer().await
        }))
    }
}

/// A type of step that finishes every unit unless `work` says otherwise. Its one setting, `variant`, is for
/// tests to change.
pub struct Script {
    name: String,
    units: Vec<Unit>,
    takes: Vec<DataKind>,
    gives: Vec<DataKind>,
    info: StepInfo,
    work: Work,
    calls: Calls,
    answer: Option<Answer>,
    questions: Questions,
}

impl Script {
    /// Without it the step answers that what it works with is working.
    pub fn answers(mut self, answer: Answer) -> Self {
        self.answer = Some(answer);
        self
    }

    pub fn without_a_service(mut self) -> Self {
        self.answer = None;
        self
    }

    pub fn units(self, units: &[&str]) -> Self {
        self.unit_list(strings(units))
    }

    pub fn unit_list(mut self, units: Vec<String>) -> Self {
        self.units = units.into_iter().map(Unit::new).collect();
        self
    }

    /// Units with their sizes and sections.
    pub fn listed(mut self, units: &[(&str, u32, u32)]) -> Self {
        self.units = units
            .iter()
            .map(|&(key, size, section)| Unit::new(key).size(size).section(section))
            .collect();
        self
    }

    pub fn takes(mut self, kind: DataKind) -> Self {
        self.takes.push(kind);
        self
    }

    pub fn gives(mut self, kind: DataKind) -> Self {
        self.gives.push(kind);
        self
    }

    pub fn per_request(mut self, units: usize) -> Self {
        self.info.units_per_request = units;
        self
    }

    pub fn size_per_request(mut self, size: u64) -> Self {
        self.info.size_per_request = size;
        self
    }

    pub fn at_once(mut self, requests: usize) -> Self {
        self.info.requests_at_once = requests;
        self
    }

    pub fn version(mut self, version: &str) -> Self {
        self.info.version = version.into();
        self
    }

    pub fn costly(mut self) -> Self {
        self.info.redoing_is_costly = true;
        self
    }

    pub fn sends(mut self, what: &str) -> Self {
        self.info.sends_off_the_computer = Some(what.into());
        self
    }

    pub fn work(mut self, work: Work) -> Self {
        self.work = work;
        self
    }

    pub fn build(self) -> StepType {
        let Self {
            name,
            units,
            takes,
            gives,
            info,
            work,
            calls,
            answer,
            questions,
        } = self;
        let step_name = name.clone();
        StepType::new(name.clone(), name, "A step for tests.", move |_| {
            Ok(Box::new(ScriptedStep {
                info: info.clone(),
                name: step_name.clone(),
                units: units.clone(),
                calls: calls.clone(),
                work: work.clone(),
                answer: answer.clone(),
                questions: questions.clone(),
            }) as Box<dyn IStep>)
        })
        .takes(takes)
        .gives(gives)
        .settings([SettingDeclaration::new(
            "variant",
            "Variant",
            SettingKind::Number,
        )])
    }
}

pub struct Harness {
    pub folder: tempfile::TempDir,
    pub storage: Arc<JobStorage>,
    pub calls: Calls,
    pub questions: Questions,
    pub events: Arc<Mutex<Vec<JobEvent>>>,
    pub controls: Controls,
}

impl Harness {
    pub fn new() -> Self {
        Self::observed(Arc::new(|_| Ok(())))
    }

    /// The same, with a storage that tells its named moments, so that a test can make them fail.
    pub fn observed(observer: storage::Observer) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let data = folder.path().join("data");
        let storage = Arc::new(JobStorage::open_observed(&data, observer).unwrap());
        Self {
            folder,
            storage,
            calls: Calls::default(),
            questions: Questions::default(),
            events: Arc::default(),
            controls: Controls::default(),
        }
    }

    /// A step that finishes its three units.
    pub fn script(&self, name: &str) -> Script {
        Script {
            name: name.into(),
            units: TEN[..3].iter().map(|key| Unit::new(*key)).collect(),
            takes: Vec::new(),
            gives: Vec::new(),
            info: StepInfo {
                version: "1".into(),
                ..StepInfo::default()
            },
            work: finishing(name),
            calls: self.calls.clone(),
            answer: Some(answering(|| Ok(()))),
            questions: self.questions.clone(),
        }
    }

    /// How many times a step was asked whether what it works with is working.
    pub fn questions(&self) -> usize {
        self.questions.lock().unwrap().len()
    }

    /// One step per type name, each with its name as its id.
    pub fn flow(&self, steps: &[&str]) -> Flow {
        Flow::straight("test", steps.iter().map(|step| FlowStep::new(*step, *step)))
    }

    pub fn flow_with(&self, steps: &[&str], step: &str, settings: StepSettings) -> Flow {
        let mut flow = self.flow(steps);
        flow.steps
            .iter_mut()
            .find(|s| s.id == step)
            .unwrap()
            .settings = settings;
        flow
    }

    pub fn set_flow(&self, job: &JobId, flow: &Flow) {
        self.storage.set_flow(job, &flow.encode().unwrap()).unwrap();
    }

    pub fn job(&self, steps: &[&str]) -> JobId {
        let source = self.folder.path().join("source.txt");
        std::fs::write(&source, "source").unwrap();
        self.storage
            .create_job(&self.flow(steps).encode().unwrap(), &source, "en", "zh")
            .unwrap()
    }

    pub fn runner(&self, types: Vec<StepType>) -> Arc<JobRunner> {
        self.runner_with(types, RetryPolicy::default())
    }

    pub fn runner_with(&self, types: Vec<StepType>, policy: RetryPolicy) -> Arc<JobRunner> {
        let catalog = StepCatalog::new(types).unwrap();
        let runner = Arc::new(JobRunner::new(self.storage.clone(), catalog).with_policy(policy));
        *self.controls.lock().unwrap() = Some(runner.clone());
        runner
    }

    /// Takes the runner's events into `events`.
    pub fn listener(&self) -> impl Fn(JobEvent) + Send + Sync + 'static {
        let events = self.events.clone();
        move |event| events.lock().unwrap().push(event)
    }

    pub async fn run(&self, runner: &JobRunner, job: &JobId) -> JobState {
        self.run_with(runner, job, RunOptions::default()).await
    }

    pub async fn run_with(&self, runner: &JobRunner, job: &JobId, options: RunOptions) -> JobState {
        runner.run(job, options, self.listener()).await.unwrap()
    }

    /// The units asked of a step, one list for each call.
    pub fn asked(&self, step: &str) -> Vec<Vec<String>> {
        let calls = self.calls.lock().unwrap();
        calls
            .iter()
            .filter(|(name, _)| name == step)
            .map(|(_, units)| units.clone())
            .collect()
    }

    pub fn sizes(&self, step: &str) -> Vec<usize> {
        self.asked(step).iter().map(Vec::len).collect()
    }

    pub fn steps_called(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(name, _)| name.clone())
            .collect()
    }

    pub fn forget_calls(&self) {
        self.calls.lock().unwrap().clear();
    }

    pub fn events(&self) -> Vec<JobEvent> {
        self.events.lock().unwrap().clone()
    }

    pub fn skipped(&self) -> BTreeMap<String, String> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                JobEvent::UnitSkipped { unit, reason, .. } => Some((unit, reason)),
                _ => None,
            })
            .collect()
    }

    pub fn skipped_units(&self) -> Vec<String> {
        self.skipped().into_keys().collect()
    }

    /// "step unit" for every unit reported as saved.
    pub fn saved(&self) -> Vec<String> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                JobEvent::UnitSaved { step, unit } => Some(format!("{step} {unit}")),
                _ => None,
            })
            .collect()
    }

    /// The waits the runner announced.
    pub fn waits(&self) -> Vec<Duration> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                JobEvent::Waiting { wait, .. } => Some(wait),
                _ => None,
            })
            .collect()
    }

    pub fn stop(&self, job: &JobId) -> Option<JobStop> {
        why_stopped(&self.storage.job(job).unwrap().unwrap())
    }

    pub fn reason(&self, job: &JobId) -> String {
        self.storage
            .job(job)
            .unwrap()
            .unwrap()
            .reason
            .unwrap_or_default()
    }

    pub fn state(&self, job: &JobId) -> JobState {
        self.storage.job(job).unwrap().unwrap().state
    }

    pub fn list(&self, step: &str, job: &JobId) -> UnitList {
        self.storage.unit_list(step, job).unwrap().unwrap()
    }

    pub fn units(&self, step: &str, job: &JobId) -> Vec<UnitRecord> {
        self.storage.units(&self.list(step, job)).unwrap()
    }

    /// Runs the job until the step's list of units is saved, then stops it.
    pub async fn saved_list(&self, step: &str, job: &JobId, units: &[&str]) -> UnitList {
        let stop = work(|_, _, _| {
            Err(StepFailure::StopJob {
                cause: flows::StopCause::NeedsAttention,
                why: "stop".into(),
            }
            .into())
        });
        let stopping = self.script(step).units(units).work(stop).build();
        self.run(&self.runner(vec![stopping]), job).await;
        self.forget_calls();
        self.list(step, job)
    }

    /// What the next start does after a process died while these units were in flight, in one request.
    pub fn die(&self, list: &UnitList, units: &[&str]) {
        self.die_with_requests(list, &[units]);
    }

    /// The same with several requests in flight.
    pub fn die_with_requests(&self, list: &UnitList, requests: &[&[&str]]) {
        for (number, units) in (0..).zip(requests) {
            self.storage
                .start_units(&strings(units), list, number, "{}", "", false)
                .unwrap();
        }
        self.storage
            .set_state(&list.job, JobState::Running, None, None)
            .unwrap();
        self.storage.recover_unfinished_work().unwrap();
    }
}

/// The time the test's clock has moved, which is the time spent waiting.
pub fn since(start: tokio::time::Instant) -> Duration {
    tokio::time::Instant::now() - start
}
