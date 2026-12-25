//! What the window is told, as it is told it. The window's own types are written from these by the tests of this crate:
//! run them after a change here.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "engine.ts")]
pub struct Language {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub enum PageKind {
    Pages,
    Slides,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "engine.ts")]
pub struct Pages {
    pub count: u32,
    pub are: PageKind,
}

/// A file that was dropped or chosen, looked at but not changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct LookedAtFile {
    pub path: String,
    pub name: String,
    /// Such as "PDF" or "Word".
    pub file_type: String,
    pub bytes: u64,
    /// Pages or slides. A file of flowing text has none before it is laid out.
    pub pages: Option<Pages>,
    /// Pages that are pictures, from a scanner. Their text has to be read first.
    pub picture_pages: usize,
    /// Whether it makes a difference how its pages are read.
    pub has_reading_choice: bool,
    pub texts: usize,
    /// What was made out from the text, by its code.
    pub language: Option<String>,
    /// The first words of the document.
    pub title: Option<String>,
    /// The lengths of the first texts, to draw a small picture of the first sheet.
    pub first_sheet: Vec<usize>,
}

/// A file that cannot be translated, with the reason in a sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "engine.ts")]
pub struct RefusedFile {
    pub path: String,
    pub name: String,
    pub why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "engine.ts")]
pub struct LookedAt {
    pub files: Vec<LookedAtFile>,
    pub refused: Vec<RefusedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct Model {
    pub id: String,
    pub name: String,
    /// Where the text goes: `null` for a model that runs on this computer.
    pub sends_to: Option<String>,
    /// Why it cannot be used now, in a sentence.
    pub unavailable: Option<String>,
}

/// The most that a service asks for these files, when its price is known.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[ts(export, export_to = "engine.ts")]
pub struct Estimate {
    pub dollars: Option<f64>,
}

/// How the pages of a PDF are read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub enum PageReading {
    /// A layout model looks at each page and says what is a paragraph, a figure, a table or a formula; the rules help.
    #[default]
    Accurate,
    /// By rules alone.
    Fast,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct StartRequest {
    pub files: Vec<String>,
    pub from: String,
    pub into: String,
    pub model: String,
    /// Counts for the files that have a choice.
    pub page_reading: PageReading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub enum TranslationState {
    Waiting,
    Running,
    Stopped,
    Done,
}

/// What a running translation is busy with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub enum Doing {
    Waiting,
    ReadingPictures,
    LookingAtPages,
    Reading,
    /// Nothing has come back from the model yet in this run: it is being loaded, or it is thinking.
    AwaitingTheModel,
    Translating,
    Writing,
}

/// What the user can do about a translation that stands still.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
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

impl From<flows::UserAction> for UserAction {
    fn from(action: flows::UserAction) -> Self {
        use flows::UserAction as Known;
        match action {
            Known::Resume => Self::Resume,
            Known::ResumeLater => Self::ResumeLater,
            Known::CheckKey => Self::CheckKey,
            Known::AddCredit => Self::AddCredit,
            Known::CheckConnection => Self::CheckConnection,
            Known::FreeDiskSpace => Self::FreeDiskSpace,
            Known::CloseOtherApps => Self::CloseOtherApps,
            Known::AllowRedoing => Self::AllowRedoing,
            Known::ChangeFlow => Self::ChangeFlow,
            Known::UpdateApp => Self::UpdateApp,
            Known::ReportProblem => Self::ReportProblem,
        }
    }
}

/// Why a translation stands still, and what to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct Stop {
    pub why: String,
    pub what_to_do: String,
    pub action: UserAction,
    /// It stands still because the user wanted it to.
    pub was_asked_for: bool,
}

/// One document, as the library lists it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct Translation {
    pub id: String,
    pub name: String,
    pub file_type: String,
    pub from: Language,
    pub into: Language,
    pub model: Model,
    pub state: TranslationState,
    /// `null` when it is not running.
    pub doing: Option<Doing>,
    /// How many there are of what it is busy with: texts, or pages while scanned pages are read.
    pub texts: usize,
    pub settled: usize,
    pub kept_original: usize,
    pub worth_checking: usize,
    /// Seconds since 1970.
    pub started_at: i64,
    pub seconds_left: Option<u64>,
    pub stop: Option<Stop>,
    /// Where the finished file was put, also when it is no longer there. `null` when it could not be put anywhere yet.
    pub output: Option<String>,
}

/// A page, a slide, or as much flowing text as fills about a page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "engine.ts")]
pub struct Sheet {
    pub name: String,
    /// How long each text on it is.
    pub texts: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub enum TextState {
    Waiting,
    Working,
    Done,
    WorthChecking,
    KeptOriginal,
}

/// Every text of a document: which sheet it is on, how long it is, and how it stands. The states are those of the texts
/// of the first sheet, then of the second, and so on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "engine.ts")]
pub struct Progress {
    pub sheets: Vec<Sheet>,
    pub states: Vec<TextState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub enum Outcome {
    KeptOriginal,
    LostFormatting,
    WorthChecking,
}

impl From<document_steps::Outcome> for Outcome {
    fn from(outcome: document_steps::Outcome) -> Self {
        match outcome {
            document_steps::Outcome::KeptOriginal => Self::KeptOriginal,
            document_steps::Outcome::LostFormatting => Self::LostFormatting,
            document_steps::Outcome::WorthChecking => Self::WorthChecking,
        }
    }
}

/// A text of which there is something to tell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "engine.ts")]
pub struct ReportedText {
    pub place: String,
    pub outcome: Outcome,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "engine.ts")]
pub struct MadeBy {
    pub model: String,
    pub texts: usize,
}

/// What there is to know before going on with another model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct Continuing {
    /// Which model has translated how many texts so far.
    pub made_by: Vec<MadeBy>,
    pub left: usize,
    /// The rest would be translated by another model than the texts before.
    pub differs: bool,
}

/// A service that the app knows, so that the user need not look up its address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct KnownService {
    pub name: String,
    pub address: String,
    /// The hosts, with their ports, that it is known by. One that begins with a dot stands for all that end with it.
    pub places: Vec<String>,
    /// Whether there is a page where the user gets a key. Those without one need no key.
    pub has_key_page: bool,
}

/// A service of the user's own, with the models of it that they use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct OwnService {
    pub id: String,
    pub name: String,
    pub address: String,
    pub models: Vec<String>,
    pub has_key: bool,
    /// How the key begins and ends. `None` when there is none, or while it is not known yet.
    pub key_hint: Option<String>,
}

/// A service as the user has set it up. It is never printed: it may hold a key.
#[derive(Clone, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "engine.ts")]
pub struct OwnServiceEntry {
    pub id: Option<String>,
    /// Empty for the usual name.
    pub name: String,
    pub address: String,
    pub models: Vec<String>,
    /// `null` leaves the saved key as it is.
    pub key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub enum LocalModelReadiness {
    Ready,
    Missing,
    NotForThisComputer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "engine.ts")]
pub struct LocalModelState {
    pub name: String,
    pub state: LocalModelReadiness,
    /// The same in a sentence.
    pub what: String,
    /// `null` when it is here already, or when the app cannot fetch it.
    pub download: Option<ModelDownload>,
}

/// A model that the app can fetch, and how far it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct ModelDownload {
    /// In bytes, like `fetched`.
    #[ts(type = "number")]
    pub size: u64,
    #[ts(type = "number")]
    pub fetched: u64,
    pub is_running: bool,
    #[ts(type = "number | null")]
    pub seconds_left: Option<u64>,
    /// Why it stopped before its end, if the user did not ask for that.
    pub problem: Option<String>,
}

/// The warnings that can be told not to come again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub enum Warning {
    AnotherModel,
    RemoveUnfinished,
}

impl Warning {
    const ALL: [Self; 2] = [Self::AnotherModel, Self::RemoveUnfinished];

    /// The name under which it is saved.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::AnotherModel => "anotherModel",
            Self::RemoveUnfinished => "removeUnfinished",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|warning| warning.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct Settings {
    pub hidden_warnings: Vec<Warning>,
    /// What was chosen last, to begin with it the next time.
    pub last_into: Option<String>,
    pub last_model: Option<String>,
    pub last_page_reading: PageReading,
    /// Where finished files go. `null` puts each beside its original.
    pub output_folder: Option<String>,
    /// What files are translated into and with that are handed over without the window. `null` when nothing was set.
    pub preset_into: Option<String>,
    pub preset_model: Option<String>,
    pub appearance: Appearance,
    /// Whether the user wants to be told by the system. The system has to allow it too.
    pub notifications: bool,
    /// What can read text in pictures on this computer.
    pub text_recognisers: Vec<TextRecogniser>,
    /// The id of the one that does. `null` when there is none.
    pub text_recogniser: Option<String>,
}

/// Something that reads text in pictures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct TextRecogniser {
    pub id: String,
    pub name: String,
}

/// Whether the app is light or dark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    /// The word it is saved as. The system's is not saved.
    pub(crate) fn name(self) -> Option<&'static str> {
        match self {
            Self::System => None,
            Self::Light => Some("light"),
            Self::Dark => Some("dark"),
        }
    }

    pub(crate) fn from_name(name: Option<&str>) -> Self {
        let named = [Self::Light, Self::Dark];
        let mut named = named.into_iter().filter(|_| name.is_some());
        named.find(|one| one.name() == name).unwrap_or_default()
    }
}

/// One of the two files of a finished translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub enum Side {
    Original,
    Translated,
}

/// What became of files that were handed over without the window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StartedWithPreset {
    pub started: Vec<Translation>,
    pub refused: Vec<RefusedFile>,
}
