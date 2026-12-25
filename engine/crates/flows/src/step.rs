use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use crate::{
    DataKind, SettingDeclaration, StepError, StepInput, StepResults, StepSettings,
    StepSettingsError,
};

/// What a step's asynchronous work returns.
pub type StepFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, StepError>> + Send + 'a>>;

/// One unit of a step's work, such as a page or a paragraph, as the step lists it before the work starts.
/// All three are saved with the unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// Names it (`page 3, element 12`). It never holds text of the document, because keys are logged.
    pub key: String,
    /// How large it is, counted as the step likes, such as in characters. See
    /// [`StepInfo::size_per_request`].
    pub size: u32,
    /// Units of different sections never share a request. A number, so that it cannot hold text.
    pub section: u32,
}

impl Unit {
    /// A unit of no particular size, in the first section.
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            size: 0,
            section: 0,
        }
    }

    pub fn size(mut self, size: u32) -> Self {
        self.size = size;
        self
    }

    pub fn section(mut self, section: u32) -> Self {
        self.section = section;
        self
    }
}

/// One step of a flow, set up with its settings.
///
/// The work divides into units, and each finished unit is saved at once. A request is what the step does in
/// one go: one paragraph for a local model, a numbered group for a cloud model, one page for text
/// recognition. Requests are made of units in order, inside the limits the step gives in [`StepInfo`], and
/// several may run side by side.
///
/// All requests share one task, so `perform` never blocks the thread: blocking work goes to a blocking task.
/// The first requests arrive together, and a step that loads its model when first asked must load it once.
///
/// Pausing or cancelling drops the futures of the requests in flight, each at its next `.await`. What was
/// handed over is kept; the rest is done again later. Work that blocks a thread, such as a model running on a
/// blocking task, goes on after the drop, and `perform` may be called again while it still runs: an engine
/// must hold its own lock on its model.
///
/// A finished unit may be asked for once more, by itself, to see whether real work still goes through. What the
/// step hands over for it then is thrown away.
///
/// What to report ([`crate::StepFailure`]) is what the step was told, and no guess of its own:
/// - A number missing from the answer for a group: `fail(unit, UnusableAnswer)`.
/// - A request that is too large: return `SkipUnit` for it, and the runner tries each of its units alone.
///   Not `WaitAndRetry`, which would send the same again.
/// - A helper process that died: report `NoClearAnswer`, and start it again when next asked for anything.
///
/// A connection that was reset, aborted or broken, and that the step did not sort, counts as
/// `NoClearAnswer`.
pub trait IStep: Send + Sync {
    fn info(&self) -> StepInfo;

    /// The units, in order. The list is saved, so this is not asked again when a job is resumed.
    fn units<'a>(&'a self, input: &'a StepInput) -> StepFuture<'a, Vec<Unit>>;

    /// Does one request: these units, together. Hand each one over to `results` as soon as it is done, in any
    /// order. Report trouble with one unit to `results`, or return a [`crate::StepFailure`] for all that are
    /// not done yet. What was handed over is kept either way.
    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()>;

    /// Asks whether what the step works with is working. The runner asks when a failure left it open whose fault
    /// it was. `None` when the step uses no service, helper or model: its failures are then its units' own.
    ///
    /// What it sends must be a real piece of the same work, with the same key, model and address: a sentence to
    /// translate, for example. A health page that answers while the model does not would be worse than nothing.
    /// A step with a helper process that has died starts it again first.
    ///
    /// `Ok` means that an answer came. An error says what is wrong, as from `perform`: `WaitAndRetry` that it is
    /// not ready yet, `SkipUnit` that it refuses even this, so that a setting is wrong, `StopJob` that the job
    /// cannot go on, and anything else that it is not working.
    ///
    /// Nothing may happen before the future is first polled. The request must not have to wait behind the step's
    /// own: a local server needs a free place for it. It is given a time limit, dropped when the job is paused or
    /// cancelled, and never saved.
    fn check_service<'a>(&'a self, input: &'a StepInput) -> Option<StepFuture<'a, ()>>;
}

/// What a step set up with its settings says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepInfo {
    /// Changes only when results saved before can no longer be used: saved results are reused for the same
    /// version only, and doing them again costs time or money. Better wording or a new model file does not
    /// belong here but in `made_by`. It must not depend on a setting that can change for the rest of the
    /// work.
    pub version: String,
    /// Who does the work with these settings, for example an engine, its model file and their versions. It is
    /// saved with every unit, so that a report can say what made which. A change here keeps the saved
    /// results.
    pub made_by: String,
    /// How many requests may run side by side.
    pub requests_at_once: usize,
    /// The most units in one request.
    pub units_per_request: usize,
    /// The largest total size of the units of one request, counted as [`Unit::size`] is. A unit larger than
    /// this goes in a request by itself.
    pub size_per_request: u64,
    /// Doing finished work again would cost the user much time or money. A run then stops before it does so,
    /// unless its options allow it.
    pub redoing_is_costly: bool,
    /// What it sends off the computer, in plain words. `None` when nothing leaves.
    pub sends_off_the_computer: Option<String>,
    pub needs: StepNeeds,
}

impl Default for StepInfo {
    fn default() -> Self {
        Self {
            version: String::new(),
            made_by: String::new(),
            requests_at_once: 1,
            units_per_request: 1,
            size_per_request: u64::MAX,
            redoing_is_costly: false,
            sends_off_the_computer: None,
            needs: StepNeeds::default(),
        }
    }
}

/// What a step needs in order to run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepNeeds {
    pub network: bool,
    /// Whose key, when it needs one.
    pub key: Option<String>,
    /// Which model, when it needs one.
    pub model: Option<String>,
    /// About how much memory.
    pub memory_bytes: Option<u64>,
}

type Make = Box<dyn Fn(&StepSettings) -> Result<Box<dyn IStep>, StepSettingsError> + Send + Sync>;

/// A sort of step that a flow can name. It describes itself well enough to be drawn and set up without any
/// code written for it: its names, what it takes and gives, and its settings.
pub struct StepType {
    /// Its name in a saved flow.
    pub name: String,
    /// Its name for people.
    pub title: String,
    /// One or two sentences on what it does.
    pub summary: String,
    pub takes: Vec<DataKind>,
    pub gives: Vec<DataKind>,
    pub settings: Vec<SettingDeclaration>,
    make: Make,
}

impl StepType {
    /// `make` sets a step up from settings that have their defaults filled in. Keep it cheap and load
    /// nothing: it is also called to check a flow.
    pub fn new(
        name: impl Into<String>,
        title: impl Into<String>,
        summary: impl Into<String>,
        make: impl Fn(&StepSettings) -> Result<Box<dyn IStep>, StepSettingsError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            title: title.into(),
            summary: summary.into(),
            takes: Vec::new(),
            gives: Vec::new(),
            settings: Vec::new(),
            make: Box::new(make),
        }
    }

    pub fn takes(mut self, kinds: impl IntoIterator<Item = DataKind>) -> Self {
        self.takes = kinds.into_iter().collect();
        self
    }

    pub fn gives(mut self, kinds: impl IntoIterator<Item = DataKind>) -> Self {
        self.gives = kinds.into_iter().collect();
        self
    }

    pub fn settings(mut self, settings: impl IntoIterator<Item = SettingDeclaration>) -> Self {
        self.settings = settings.into_iter().collect();
        self
    }

    /// The settings as the step sees them: what the flow says, and the defaults for the rest. A new job's flow
    /// is saved with them written out (see [`SettingDeclaration`]).
    pub fn completed(&self, settings: &StepSettings) -> StepSettings {
        let mut completed = settings.clone();
        for declared in &self.settings {
            if let Some(value) = &declared.default {
                completed
                    .entry(declared.name.clone())
                    .or_insert_with(|| value.clone());
            }
        }
        completed
    }

    pub fn step(&self, settings: &StepSettings) -> Result<Box<dyn IStep>, StepSettingsError> {
        (self.make)(&self.completed(settings))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Two types of step are both named \"{0}\".")]
pub struct DuplicateStepType(String);

/// The steps that flows can be made of.
pub struct StepCatalog(BTreeMap<String, StepType>);

impl StepCatalog {
    pub fn new(types: impl IntoIterator<Item = StepType>) -> Result<Self, DuplicateStepType> {
        let mut catalog = BTreeMap::new();
        for kind in types {
            let name = kind.name.clone();
            if catalog.insert(name.clone(), kind).is_some() {
                return Err(DuplicateStepType(name));
            }
        }
        Ok(Self(catalog))
    }

    pub fn get(&self, name: &str) -> Option<&StepType> {
        self.0.get(name)
    }

    /// Every type of step, by name.
    pub fn all(&self) -> impl Iterator<Item = &StepType> {
        self.0.values()
    }
}
