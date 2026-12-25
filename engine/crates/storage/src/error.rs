use std::io;

use rusqlite::ErrorCode;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("The disk is full. Free some space, then resume.")]
    DiskFull,
    #[error("These jobs are already open in another copy of the app.")]
    AlreadyOpen,
    #[error("The saved jobs were made by a newer version of the app. Update the app to open them.")]
    MadeByNewerVersion,
    #[error("The file that holds the saved jobs is damaged. It has been left as it is.")]
    Damaged,
    #[error("There is no such job.")]
    NoSuchJob,
    /// The unit was not waiting for a result.
    #[error("A result was handed over for a unit that was not being worked on.")]
    NotRunning,
    #[error("A file of a job could not be read or written: {0}.")]
    Io(#[source] io::Error),
    #[error("The saved jobs could not be read or written: {0}.")]
    Database(String),
}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::DiskFull,
            _ => Self::Io(error),
        }
    }
}

impl From<rusqlite::Error> for StorageError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::DiskFull) => Self::DiskFull,
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Self::Damaged,
            _ => Self::Database(error.to_string()),
        }
    }
}
