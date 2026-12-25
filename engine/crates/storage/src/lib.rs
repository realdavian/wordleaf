//! The saved jobs: a database and a folder of files for each job. This is the only code that runs SQL or
//! writes job files.
//!
//! The database uses write-ahead logging with `synchronous = FULL`: each commit is pushed to the disk before
//! it counts, so what was finished stays finished when the process dies or the power goes. One thing does not
//! wait for the disk (`NORMAL`): the note that work has started while other work is in flight, which a power
//! cut may lose without harm. The log is one file, so the next commit that waits takes such notes with it. A
//! unit and its result are one row written in one transaction, so neither is there without the other. A result
//! that is a file is pushed to the disk before the row that names it. On the Mac the drive itself may still
//! hold the last commits in its cache at a power cut; those units are then done again, and nothing is damaged.

mod database;
mod delivery;
mod error;
mod files;
mod jobs;
mod platform;
mod records;
mod units;

pub use delivery::translated_name;
pub use error::StorageError;
pub use files::is_reserved_on_windows;
pub use jobs::{JobStorage, Observer};
pub use records::{
    JobId, JobRecord, JobState, ListedUnit, MakerShare, StepRecord, StoredResult, UnitFailures,
    UnitList, UnitRecord, UnitState,
};
