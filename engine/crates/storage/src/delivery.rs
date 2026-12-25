//! Putting a finished file where the user asked for it. It gets its name only when it is complete, and takes
//! the name of no file that is there, unless told to.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::files::is_reserved_on_windows;
use crate::{JobId, JobStorage, platform};

/// The longest stem, in bytes, that a made-up name is given: every system takes 255 with the rest.
const LONGEST_STEM: usize = 200;

/// What the translation of `file` is called when only a folder is named.
pub fn translated_name(file: &Path) -> PathBuf {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let mut length = stem.len().min(LONGEST_STEM);
    while !stem.is_char_boundary(length) {
        length -= 1;
    }
    let stem = &stem[..length];
    // Made so that the file can be taken to Windows too.
    let mark = if is_reserved_on_windows(stem) {
        "_"
    } else {
        ""
    };
    let mut name = format!("{mark}{stem}.translated");
    if let Some(ending) = file.extension() {
        name = format!("{name}.{}", ending.to_string_lossy());
    }
    name.into()
}

/// The name asked for, then `name-2`, `name-3` and so on.
fn candidates(wanted: &Path) -> impl Iterator<Item = PathBuf> {
    let others = (2..=9_999).map(|number| {
        let mut name = wanted.file_stem().unwrap_or_default().to_os_string();
        name.push(format!("-{number}"));
        if let Some(ending) = wanted.extension() {
            name.push(".");
            name.push(ending);
        }
        wanted.with_file_name(name)
    });
    std::iter::once(wanted.to_path_buf()).chain(others)
}

impl JobStorage {
    /// Puts `content` in a file and returns where. Without `replace` it takes the first free name from
    /// `wanted` on, or one that already holds exactly this.
    pub fn deliver(
        &self,
        content: &[u8],
        wanted: &Path,
        replace: bool,
        job: &JobId,
    ) -> io::Result<PathBuf> {
        // One name for the job, so that what a run that died has left is found and not left behind.
        let temporary = wanted.with_file_name(format!(".translation-{job}.writing"));
        // What is there is not known to be whole, so it is never taken for this file.
        match fs::remove_file(&temporary) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                let why = format!("{} cannot be removed: {error}", temporary.display());
                return Err(io::Error::new(error.kind(), why));
            }
            _ => {}
        }
        let mut is_written = false;
        let placed = (|| {
            for name in candidates(wanted) {
                if !replace && name.symlink_metadata().is_ok() {
                    if fs::read(&name).is_ok_and(|there| there == content) {
                        return Ok(name);
                    }
                    continue;
                }
                if !is_written {
                    let mut file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&temporary)?;
                    self.moment("writing translated file")?;
                    file.write_all(content)?;
                    file.sync_all()?;
                    self.moment("naming translated file")?;
                    is_written = true;
                }
                if replace {
                    fs::rename(&temporary, &name)?;
                } else if !take_free_name(&temporary, &name, |from, to| fs::hard_link(from, to))? {
                    continue;
                }
                // So that the new name survives a power cut. Not every disk can do this, and the file is there
                // whether it can or not.
                let folder = name
                    .parent()
                    .filter(|folder| !folder.as_os_str().is_empty());
                let _ = platform::sync_folder(folder.unwrap_or(Path::new(".")));
                self.moment("translated file written")?;
                return Ok(name);
            }
            Err(io::Error::from(io::ErrorKind::AlreadyExists))
        })();
        let _ = fs::remove_file(&temporary);
        placed
    }
}

/// Gives the complete file `temporary` the name `name` if no file has it. False when one has.
fn take_free_name(
    temporary: &Path,
    name: &Path,
    link: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<bool> {
    match link(temporary, name) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        // Some disks, such as most USB sticks, have no links. The name is taken with an empty file, which
        // the complete one then replaces.
        Err(_) => match OpenOptions::new().write(true).create_new(true).open(name) {
            Ok(_) => fs::rename(temporary, name).map(|()| true).inspect_err(|_| {
                let _ = fs::remove_file(name);
            }),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(error),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::Observer;

    #[test]
    fn the_translation_is_named_after_the_file_in_a_way_every_system_takes() {
        for (file, name) in [
            ("a/README.md", "README.translated.md"),
            (
                "Über die Flüsse.Markdown",
                "Über die Flüsse.translated.Markdown",
            ),
            ("notes.tar.md", "notes.tar.translated.md"),
            ("con.md", "_con.translated.md"),
            ("Lpt1.draft.md", "_Lpt1.draft.translated.md"),
            ("console.md", "console.translated.md"),
        ] {
            assert_eq!(translated_name(Path::new(file)), Path::new(name));
        }
        let long = translated_name(Path::new(&format!("{}.md", "报".repeat(90))));
        assert!(long.as_os_str().len() < 255, "{}", long.as_os_str().len());
    }

    #[test]
    fn a_taken_name_is_followed_by_numbered_ones() {
        let names: Vec<PathBuf> = candidates(Path::new("a/b.translated.md")).take(3).collect();

        assert_eq!(
            names,
            [
                "a/b.translated.md",
                "a/b.translated-2.md",
                "a/b.translated-3.md"
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn a_free_name_is_taken_also_where_there_are_no_links_and_a_taken_one_never() {
        let folder = tempfile::tempdir().unwrap();
        let (temporary, name) = (folder.path().join("t"), folder.path().join("name"));
        fs::write(&temporary, "new").unwrap();
        let no_links = |_: &Path, _: &Path| Err(io::Error::from(io::ErrorKind::Unsupported));
        fs::write(&name, "another's").unwrap();

        // Taken by someone else between the look and the taking.
        assert!(!take_free_name(&temporary, &name, |a, b| fs::hard_link(a, b)).unwrap());
        assert!(!take_free_name(&temporary, &name, no_links).unwrap());
        assert_eq!(fs::read(&name).unwrap(), b"another's");

        fs::remove_file(&name).unwrap();
        assert!(take_free_name(&temporary, &name, no_links).unwrap());
        assert_eq!(fs::read(&name).unwrap(), b"new");
        assert!(!temporary.exists());
    }

    /// Each moment, with the size of the file that is being written then, if there is one.
    type Seen = Arc<Mutex<Vec<(String, Option<u64>)>>>;

    /// A folder with jobs, which notes what is seen at each moment of one delivery.
    fn storage(folder: &Path, seen: Seen) -> (JobStorage, JobId) {
        let temporary = folder.join(".translation-7.writing");
        let observer: Observer = Arc::new(move |moment: &str| {
            let size = fs::metadata(&temporary).ok().map(|file| file.len());
            seen.lock().unwrap().push((moment.to_string(), size));
            Ok(())
        });
        let storage = JobStorage::open_observed(&folder.join("data"), observer).unwrap();
        (storage, JobId::from("7"))
    }

    #[test]
    fn what_a_dead_run_left_is_taken_away_and_not_used() {
        let folder = tempfile::tempdir().unwrap();
        let (seen, wanted) = (Arc::default(), folder.path().join("a.md"));
        let (storage, job) = storage(folder.path(), Arc::clone(&seen));
        fs::write(folder.path().join(".translation-7.writing"), "half").unwrap();
        seen.lock().unwrap().clear();

        let written = storage.deliver(b"whole text", &wanted, true, &job).unwrap();

        assert_eq!(fs::read(written).unwrap(), b"whole text");
        // It stands at a moment before anything is written into it, and at one when it is complete.
        assert_eq!(
            *seen.lock().unwrap(),
            [
                ("writing translated file".to_string(), Some(0)),
                ("naming translated file".to_string(), Some(10)),
                ("translated file written".to_string(), None),
            ]
        );
    }

    #[test]
    fn what_cannot_be_taken_away_is_an_error_and_is_not_used() {
        for replace in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let (storage, job) = storage(folder.path(), Arc::default());
            let wanted = folder.path().join("a.md");
            // A folder in the way, which no removing of a file takes away.
            fs::create_dir(folder.path().join(".translation-7.writing")).unwrap();

            let result = storage.deliver(b"whole text", &wanted, replace, &job);

            assert!(result.is_err(), "{result:?}");
            assert!(!wanted.exists());
        }
    }
}
