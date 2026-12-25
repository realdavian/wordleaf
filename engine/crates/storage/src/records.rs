use std::fmt;
use std::path::PathBuf;

/// Names a job. Lower-case letters and digits, so that it is a folder name on every system.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JobId(String);

impl JobId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for JobId {
    fn from(id: &str) -> Self {
        Self(id.into())
    }
}

impl From<String> for JobId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

impl fmt::Display for JobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a job stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running,
    Paused,
    Failed,
    Cancelled,
    Done,
    /// The app stopped while the job was running. It can be resumed.
    Interrupted,
}

impl JobState {
    const ALL: [Self; 7] = [
        Self::Queued,
        Self::Running,
        Self::Paused,
        Self::Failed,
        Self::Cancelled,
        Self::Done,
        Self::Interrupted,
    ];

    /// The word it is saved as.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Done => "done",
            Self::Interrupted => "interrupted",
        }
    }

    pub(crate) fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.word() == word)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitState {
    Pending,
    /// Handed to the step. A unit found like this at start was being worked on when the app stopped.
    Running,
    Done,
    Skipped,
}

impl UnitState {
    /// From the word it is saved as. The database refuses any other word.
    pub(crate) fn from_word(word: &str) -> Self {
        match word {
            "running" => Self::Running,
            "done" => Self::Done,
            "skipped" => Self::Skipped,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRecord {
    pub id: JobId,
    pub state: JobState,
    /// The cause of a stop, as the runner named it.
    pub stop_cause: Option<String>,
    /// Why it stands there, in plain words, when there is something to say.
    pub reason: Option<String>,
    /// The flow as it was saved.
    pub flow: Vec<u8>,
    /// The name of the job's own copy of the source file.
    pub source_name: String,
    /// SHA-256 of the source file.
    pub source_digest: String,
    pub source_language: String,
    pub target_language: String,
    /// When it was made, in seconds since 1970, or 0 when that is not known.
    pub made_at: i64,
    /// Where its finished file was put for the user.
    pub output: Option<PathBuf>,
}

/// How a step of a job stands after its latest run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRecord {
    /// Which list of the step's units counts.
    pub fingerprint: String,
    /// Counts the times its work was asked to be done again.
    pub generation: u32,
    /// How many times the step has been told to use less memory, for the whole job.
    pub load_reductions: u32,
    /// The settings that can change for the rest of the work, as last used.
    pub changeable_settings: String,
}

/// The units of one step of one job, for one state of the step's input, settings and version. Results
/// saved under another fingerprint stay where they are and do not count.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnitList {
    pub job: JobId,
    pub step: String,
    pub fingerprint: String,
}

/// A unit as a step lists it: its name, its size as the step counts it, and its section. Neither the name
/// nor the section holds text of the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedUnit {
    pub key: String,
    pub size: u32,
    pub section: u32,
}

/// What is held against a unit that is not done.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnitFailures {
    /// Failures that were its own.
    pub counted: u32,
    /// How often it has failed since, with nothing yet to show whose fault that was.
    pub unproven: u32,
    /// The latest failure was a refusal.
    pub was_refused: bool,
    /// What was said of the latest. It never holds text of the document.
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitRecord {
    pub key: String,
    pub size: u32,
    pub section: u32,
    pub state: UnitState,
    /// Was in flight when the app stopped: run it last, with nothing beside it.
    pub is_suspect: bool,
    /// Was in a request of several units that was alone in flight when the app stopped: one to a request.
    pub goes_singly: bool,
    /// Times the app stopped, for whatever reason, while this unit was in flight alone.
    pub deaths: u32,
    pub failures: UnitFailures,
    /// Why it was skipped, the last time it was: kept while it waits to be tried again.
    pub skip_reason: Option<String>,
    /// Who made it, or was asked to.
    pub made_by: Option<String>,
}

/// What is saved for a unit that is settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredResult {
    Result(Vec<u8>),
    /// A file, the name for people it was handed over with, and the data about it, which may be empty.
    File {
        path: PathBuf,
        name: String,
        data: Vec<u8>,
    },
    Skipped {
        reason: String,
    },
}

/// Finished units that were made with the same changeable settings by the same maker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MakerShare {
    pub made_with: String,
    pub made_by: String,
    pub units: usize,
}
