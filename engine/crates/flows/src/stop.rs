use serde::{Deserialize, Serialize};

/// Why a job stopped before it was complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StopCause {
    PausedByUser,
    CancelledByUser,
    AppStopped,
    FlowCannotRun,
    MadeByNewerApp,
    KeyRejected,
    NoCredit,
    NoConnection,
    /// A provider that keeps asking to wait.
    ProviderLimit,
    DiskFull,
    NotEnoughMemory,
    /// Something that may pass by itself did not.
    KeptFailing,
    TooManyPartsFailed,
    /// Going on would do costly work again that is already done.
    FinishedWorkWouldBeRedone,
    /// Anything else a step says the user has to see to.
    NeedsAttention,
    Unexpected,
}

/// What the user can do about a stopped job. A window offers it as a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UserAction {
    Resume,
    ResumeLater,
    CheckKey,
    AddCredit,
    CheckConnection,
    FreeDiskSpace,
    CloseOtherApps,
    AllowRedoing,
    ChangeFlow,
    UpdateApp,
    ReportProblem,
}

impl StopCause {
    pub const ALL: [Self; 16] = [
        Self::PausedByUser,
        Self::CancelledByUser,
        Self::AppStopped,
        Self::FlowCannotRun,
        Self::MadeByNewerApp,
        Self::KeyRejected,
        Self::NoCredit,
        Self::NoConnection,
        Self::ProviderLimit,
        Self::DiskFull,
        Self::NotEnoughMemory,
        Self::KeptFailing,
        Self::TooManyPartsFailed,
        Self::FinishedWorkWouldBeRedone,
        Self::NeedsAttention,
        Self::Unexpected,
    ];

    /// The name under which it is saved.
    pub fn name(self) -> &'static str {
        match self {
            Self::PausedByUser => "pausedByUser",
            Self::CancelledByUser => "cancelledByUser",
            Self::AppStopped => "appStopped",
            Self::FlowCannotRun => "flowCannotRun",
            Self::MadeByNewerApp => "madeByNewerApp",
            Self::KeyRejected => "keyRejected",
            Self::NoCredit => "noCredit",
            Self::NoConnection => "noConnection",
            Self::ProviderLimit => "providerLimit",
            Self::DiskFull => "diskFull",
            Self::NotEnoughMemory => "notEnoughMemory",
            Self::KeptFailing => "keptFailing",
            Self::TooManyPartsFailed => "tooManyPartsFailed",
            Self::FinishedWorkWouldBeRedone => "finishedWorkWouldBeRedone",
            Self::NeedsAttention => "needsAttention",
            Self::Unexpected => "unexpected",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|cause| cause.name() == name)
    }

    /// What the user can do about it.
    pub fn action(self) -> UserAction {
        match self {
            Self::PausedByUser
            | Self::CancelledByUser
            | Self::AppStopped
            | Self::KeptFailing
            | Self::TooManyPartsFailed
            | Self::NeedsAttention => UserAction::Resume,
            Self::FinishedWorkWouldBeRedone => UserAction::AllowRedoing,
            Self::FlowCannotRun => UserAction::ChangeFlow,
            Self::MadeByNewerApp => UserAction::UpdateApp,
            Self::KeyRejected => UserAction::CheckKey,
            Self::NoCredit => UserAction::AddCredit,
            Self::NoConnection => UserAction::CheckConnection,
            Self::ProviderLimit => UserAction::ResumeLater,
            Self::DiskFull => UserAction::FreeDiskSpace,
            Self::NotEnoughMemory => UserAction::CloseOtherApps,
            Self::Unexpected => UserAction::ReportProblem,
        }
    }

    /// Said when there is nothing more exact to say.
    pub fn usual_why(self) -> &'static str {
        match self {
            Self::PausedByUser => "It was paused.",
            Self::CancelledByUser => "It was cancelled.",
            Self::AppStopped => "The app stopped while it was running.",
            Self::FlowCannotRun => "The flow cannot be run.",
            Self::MadeByNewerApp => "It was made by a newer version of the app.",
            Self::KeyRejected => "The provider refused the key.",
            Self::NoCredit => "The provider's account has no credit left.",
            Self::NoConnection => "There is no connection to the provider.",
            Self::ProviderLimit => "The provider keeps asking to wait.",
            Self::DiskFull => "The disk is full.",
            Self::NotEnoughMemory => "There is not enough free memory.",
            Self::KeptFailing => "It kept failing.",
            Self::TooManyPartsFailed => "Nothing in one of its steps could be done.",
            Self::FinishedWorkWouldBeRedone => "Finished work would be done again.",
            Self::NeedsAttention => "Something needs your attention.",
            Self::Unexpected => "Something unexpected went wrong.",
        }
    }
}

impl UserAction {
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Resume => "Resume to go on from where it stopped.",
            Self::ResumeLater => "Resume later.",
            Self::CheckKey => "Check the key, then resume.",
            Self::AddCredit => "Add credit with the provider, then resume.",
            Self::CheckConnection => "Check the connection, then resume.",
            Self::FreeDiskSpace => "Free some space, then resume.",
            Self::CloseOtherApps => "Close other apps, then resume.",
            Self::AllowRedoing => "Allow it to be done again, then resume.",
            Self::ChangeFlow => "Change the flow, then resume.",
            Self::UpdateApp => "Update the app.",
            Self::ReportProblem => "Resume to try again, or report the problem.",
        }
    }
}

/// A job that is not complete: why, and what to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobStop {
    pub cause: StopCause,
    /// In plain words.
    pub why: String,
}

impl JobStop {
    pub fn new(cause: StopCause, why: impl Into<String>) -> Self {
        Self {
            cause,
            why: why.into(),
        }
    }

    pub fn action(&self) -> UserAction {
        self.cause.action()
    }

    pub fn sentence(&self) -> String {
        format!(
            "The job isn't complete. {} {}",
            self.why,
            self.action().sentence()
        )
    }
}
