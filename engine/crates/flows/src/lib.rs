//! What a step is, saved flows and their check, and the typed ways a step fails and a job stops.
//!
//! A new sort of step implements [`IStep`], is described by a [`StepType`] and is put into the
//! [`StepCatalog`]; nothing else changes.

mod check;
mod data_kind;
mod failure;
mod flow;
mod input_and_results;
mod settings;
mod shape;
mod step;
mod stop;

pub use data_kind::DataKind;
pub use failure::{JobIsStopping, StepError, StepFailure};
pub use flow::{Connection, Flow, FlowError, FlowStep};
pub use input_and_results::{IEarlierResults, IStepResults, SavedUnit, StepInput, StepResults};
pub use settings::{
    AllowedValues, SettingDeclaration, SettingKind, SettingValue, StepSettings, StepSettingsError,
};
pub use step::{
    DuplicateStepType, IStep, StepCatalog, StepFuture, StepInfo, StepNeeds, StepType, Unit,
};
pub use stop::{JobStop, StopCause, UserAction};
