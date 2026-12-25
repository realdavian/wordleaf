//! Everything that differs between the systems, and why. No other code in the engine depends on the system.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::Connection;

/// Makes new names and renames inside a folder survive a power cut.
///
/// Unix keeps a folder's names apart from the files' contents, so the folder has to be flushed itself.
/// Windows cannot open a folder as a file; NTFS journals its names on its own.
pub(crate) fn sync_folder(folder: &Path) -> io::Result<()> {
    if cfg!(unix) {
        std::fs::File::open(folder)?.sync_all()
    } else {
        Ok(())
    }
}

/// Makes a folder that only this user can read.
///
/// Unix needs the mode to be said. On Windows a folder in the user's profile, where an app keeps its data,
/// is private already.
pub(crate) fn create_private_folder(folder: &Path) -> io::Result<()> {
    private_folders().create(folder)
}

/// The same for a folder and any above it that are missing, without waiting for the disk.
pub(crate) fn create_private_folders(folder: &Path) -> io::Result<()> {
    private_folders().recursive(true).create(folder)
}

fn private_folders() -> std::fs::DirBuilder {
    let builder = std::fs::DirBuilder::new();
    // The one piece that can only be compiled where it is used: the mode is not there to be said elsewhere.
    #[cfg(unix)]
    let builder = {
        let mut builder = builder;
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
    };
    builder
}

/// Whether a rename failed only because another program has one of the two files open.
///
/// Only Windows refuses then, typically while a virus scanner or a viewer holds a file. Elsewhere an open
/// file can be renamed and replaced.
pub(crate) fn is_in_use(error: &io::Error) -> bool {
    /// `ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`.
    const IN_USE: [i32; 3] = [5, 32, 33];
    cfg!(windows)
        && error
            .raw_os_error()
            .is_some_and(|code| IN_USE.contains(&code))
}

/// How long to wait, in turn, for the lock on the jobs' folder before taking it that another app holds it.
///
/// Windows lets go of a dead process's locks a little after the process has ended, so an app started right
/// after a crash could find its own lock still held. Elsewhere the lock goes with the process.
pub(crate) fn waits_for_a_lock() -> &'static [Duration] {
    if cfg!(windows) {
        &crate::files::WAITS_FOR_A_FILE_IN_USE
    } else {
        &[]
    }
}

/// The path in the form SQLite can open.
///
/// SQLite's usual way of opening files on Windows stops at paths of 260 characters. Its long-path variant
/// does not, given the path in the `\\?\` form that `canonicalize` returns. The file need not exist yet,
/// so the folder's path is what is asked for.
pub(crate) fn path_for_sqlite(file: &Path) -> PathBuf {
    let long = cfg!(windows)
        .then(|| {
            Some(
                std::fs::canonicalize(file.parent()?)
                    .ok()?
                    .join(file.file_name()?),
            )
        })
        .flatten();
    long.unwrap_or_else(|| file.to_path_buf())
}

/// Opens the database, with the long-path variant on Windows.
pub(crate) fn open_database(file: &Path) -> rusqlite::Result<Connection> {
    if cfg!(windows) {
        let flags = rusqlite::OpenFlags::default();
        Connection::open_with_flags_and_vfs(path_for_sqlite(file), flags, c"win32-longpath")
    } else {
        Connection::open(file)
    }
}

/// What only Windows does: refusing to rename what another program holds.
#[cfg(all(test, windows))]
mod tests {
    use std::fs;
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::Path;

    use super::is_in_use;
    use crate::files::{copy, digest_of, rename};

    /// Opens a file the way a program that does not share it would.
    fn hold(file: &Path, shares_reading: bool) -> io::Result<fs::File> {
        const SHARE_READ: u32 = 1;
        fs::File::options()
            .read(true)
            .share_mode(if shares_reading { SHARE_READ } else { 0 })
            .open(file)
    }

    #[test]
    fn a_file_that_another_program_holds_is_still_copied() {
        let folder = tempfile::tempdir().unwrap();
        let (source, destination) = (folder.path().join("source"), folder.path().join("output"));
        fs::write(&source, "result").unwrap();
        let held = hold(&source, true).unwrap();

        let copied = copy(&source, &destination, || Ok(()));

        drop(held);
        assert_eq!(copied.unwrap(), (digest_of(b"result"), 6));
        assert_eq!(fs::read(destination).unwrap(), b"result");
    }

    #[test]
    fn replacing_a_file_that_another_program_holds_says_so_and_leaves_it() {
        let folder = tempfile::tempdir().unwrap();
        let (source, destination) = (folder.path().join("source"), folder.path().join("output"));
        fs::write(&source, "new").unwrap();
        fs::write(&destination, "old").unwrap();
        let held = hold(&destination, false).unwrap();

        let refused = rename(&source, &destination, &[]);

        drop(held);
        assert!(is_in_use(&refused.unwrap_err()));
        assert_eq!(fs::read(&destination).unwrap(), b"old");
        rename(&source, &destination, &[]).unwrap();
        assert_eq!(fs::read(destination).unwrap(), b"new");
    }
}
