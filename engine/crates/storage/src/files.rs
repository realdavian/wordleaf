//! Files that are either there complete or not there at all, also after a power cut: written under a
//! temporary name, pushed to the disk, then renamed. And names that every system takes.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::platform;

/// How long to wait, in turn, for another program to let go of a file: about 1.3 seconds in all.
pub(crate) const WAITS_FOR_A_FILE_IN_USE: [Duration; 8] = [
    Duration::from_millis(5),
    Duration::from_millis(10),
    Duration::from_millis(20),
    Duration::from_millis(40),
    Duration::from_millis(80),
    Duration::from_millis(160),
    Duration::from_millis(320),
    Duration::from_millis(640),
];

const PIECE: usize = 1 << 20;

/// What a file is called, after its own name, until it is complete.
const HALF_WRITTEN: &str = ".writing";

pub(crate) fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn digest_of(data: &[u8]) -> String {
    hexadecimal(&Sha256::digest(data))
}

/// Reads everything from `source` a piece at a time, so that a large file is never in memory as a whole.
fn read_in_pieces(
    mut source: File,
    mut take: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let mut piece = vec![0; PIECE];
    loop {
        match source.read(&mut piece) {
            Ok(0) => return Ok(()),
            Ok(length) => take(&piece[..length])?,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// Puts a copy of `source` at `destination`, complete or not at all, and returns its SHA-256 and size.
/// Only reading is asked of the source, so it may still be open elsewhere.
pub(crate) fn copy(
    source: &Path,
    destination: &Path,
    before_rename: impl FnOnce() -> io::Result<()>,
) -> io::Result<(String, u64)> {
    let mut temporary = destination.as_os_str().to_owned();
    temporary.push(HALF_WRITTEN);
    let temporary = Path::new(&temporary);
    let copied = File::create(temporary).and_then(|mut output| {
        let (mut hash, mut size) = (Sha256::new(), 0);
        read_in_pieces(File::open(source)?, |piece| {
            hash.update(piece);
            size += piece.len() as u64;
            output.write_all(piece)
        })?;
        output.sync_all()?;
        drop(output);
        before_rename()?;
        rename(temporary, destination, &WAITS_FOR_A_FILE_IN_USE)?;
        Ok((hexadecimal(&hash.finalize()), size))
    });
    if copied.is_err() {
        // What is left of a failed copy is of no use; the error to report is the first one.
        let _ = fs::remove_file(temporary);
    }
    copied
}

/// Renames, replacing what is there, and makes the new name durable.
pub(crate) fn rename(source: &Path, destination: &Path, waits: &[Duration]) -> io::Result<()> {
    keep_trying(waits, platform::is_in_use, || {
        fs::rename(source, destination)
    })?;
    destination.parent().map_or(Ok(()), platform::sync_folder)
}

/// Tries again after each wait, for as long as the error is one that may pass.
pub(crate) fn keep_trying<T, E>(
    waits: &[Duration],
    may_pass: impl Fn(&E) -> bool,
    mut attempt: impl FnMut() -> Result<T, E>,
) -> Result<T, E> {
    let mut waits = waits.iter();
    loop {
        match attempt() {
            Err(error) if may_pass(&error) => match waits.next() {
                Some(wait) => std::thread::sleep(*wait),
                None => return Err(error),
            },
            outcome => return outcome,
        }
    }
}

/// Makes a folder, and those above it, so that its name is on the disk as well.
pub(crate) fn make_folder(folder: &Path) -> io::Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    let above = folder
        .parent()
        .filter(|above| !above.as_os_str().is_empty());
    if let Some(above) = above {
        make_folder(above)?;
    }
    match platform::create_private_folder(folder) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        made => {
            made?;
            above.map_or(Ok(()), platform::sync_folder)
        }
    }
}

/// The longest name, in bytes, that a file is given here. Every system takes 255.
const LONGEST_NAME: usize = 120;
/// An ending longer than this is part of the name rather than a file type.
const LONGEST_ENDING: usize = 16;

/// A name that every system takes for a file, made from a name for people.
pub(crate) fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Windows drops dots and spaces at the end of a name by itself.
    let cleaned = cleaned.trim_end_matches(['.', ' ']).trim_start_matches(' ');
    let dot = cleaned
        .rfind('.')
        .filter(|&dot| dot > 0 && cleaned.len() - dot <= LONGEST_ENDING);
    let (stem, ending) = cleaned.split_at(dot.unwrap_or(cleaned.len()));
    let mut length = stem.len().min(LONGEST_NAME - ending.len());
    while !stem.is_char_boundary(length) {
        length -= 1;
    }
    let stem = stem[..length].trim_end_matches(['.', ' ']);
    let stem = if stem.is_empty() { "file" } else { stem };
    let mark = if is_reserved_on_windows(stem) {
        "_"
    } else {
        ""
    };
    format!("{mark}{stem}{ending}")
}

/// Windows keeps these names for devices, with any ending and in any case.
pub fn is_reserved_on_windows(name: &str) -> bool {
    let first = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|device| {
        first.strip_prefix(device).is_some_and(|number| {
            matches!(
                number,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    numbered
        || matches!(
            first.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
}

/// The job's own name for its copy of `source`: only the ending of the user's name is kept, in lower case.
pub(crate) fn source_name(source: &Path) -> String {
    let ending: String = source
        .extension()
        .and_then(|ending| ending.to_str())
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(LONGEST_ENDING)
        .collect();
    if ending.is_empty() {
        "source".into()
    } else {
        format!("source.{}", ending.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_windows_keeps_are_known_on_every_system() {
        for name in [
            "CON",
            "nul.md",
            "com0.txt",
            "LPT¹",
            "aux .md",
            "CONOUT$.log",
        ] {
            assert!(is_reserved_on_windows(name), "{name}");
        }
        for name in ["console.md", "com10", "com", "a.con", ""] {
            assert!(!is_reserved_on_windows(name), "{name}");
        }
    }

    #[test]
    fn a_name_for_people_becomes_a_name_every_system_takes() {
        let cases = [
            ("paper.pdf", "paper.pdf"),
            ("Über die Flüsse 报告.pdf", "Über die Flüsse 报告.pdf"),
            (r#"a<b>c:d"e/f\g|h?i*j.pdf"#, "a_b_c_d_e_f_g_h_i_j.pdf"),
            ("line\nbreak\t.md", "line_break_.md"),
            ("trailing dots... ", "trailing dots"),
            ("  leading.txt", "leading.txt"),
            ("..", "file"),
            ("", "file"),
            (".hidden", ".hidden"),
            ("CON", "_CON"),
            ("con.txt", "_con.txt"),
            ("Nul .tar.gz", "_Nul .tar.gz"),
            ("lpt1.pdf", "_lpt1.pdf"),
            ("COM².pdf", "_COM².pdf"),
            ("console.txt", "console.txt"),
            ("com10", "com10"),
        ];
        for (name, safe) in cases {
            assert_eq!(safe_file_name(name), safe, "{name:?}");
        }
    }

    #[test]
    fn a_long_name_is_cut_between_characters_and_keeps_its_ending() {
        let name = safe_file_name(&format!("{}.docx", "报".repeat(200)));

        assert!(name.len() <= LONGEST_NAME, "{}", name.len());
        assert!(name.ends_with("报.docx"));
        assert!(safe_file_name(&"a.".repeat(200)).len() <= LONGEST_NAME);
    }

    #[test]
    fn a_source_copy_keeps_only_the_ending_of_the_users_name() {
        for (source, name) in [
            ("Report.PDF", "source.pdf"),
            ("notes", "source"),
            ("odd.p?d*f", "source.pdf"),
            ("x.报告", "source"),
        ] {
            assert_eq!(source_name(Path::new(source)), name);
        }
    }

    #[test]
    fn an_attempt_that_may_pass_is_made_again_after_each_wait() {
        let in_use = |error: &io::Error| error.kind() == io::ErrorKind::PermissionDenied;
        let waits = [Duration::ZERO; 3];
        let fail = |times: usize, kind: io::ErrorKind| {
            let mut left = times;
            let mut made = 0;
            let outcome = keep_trying(&waits, in_use, || {
                made += 1;
                if left == 0 {
                    return Ok(());
                }
                left -= 1;
                Err(io::Error::from(kind))
            });
            (outcome.is_ok(), made)
        };

        assert_eq!(fail(0, io::ErrorKind::PermissionDenied), (true, 1));
        assert_eq!(fail(3, io::ErrorKind::PermissionDenied), (true, 4));
        assert_eq!(fail(4, io::ErrorKind::PermissionDenied), (false, 4));
        assert_eq!(fail(1, io::ErrorKind::NotFound), (false, 1));
    }

    #[test]
    fn a_file_gets_its_name_only_once_it_is_complete() {
        let folder = tempfile::tempdir().unwrap();
        let (source, destination) = (folder.path().join("source"), folder.path().join("output"));
        fs::write(&source, "result").unwrap();

        // Where a process that died here would leave things.
        copy(&source, &destination, || {
            assert!(!destination.exists());
            Ok(())
        })
        .unwrap();

        assert_eq!(fs::read(destination).unwrap(), b"result");
    }

    #[test]
    fn a_file_replaces_an_older_one_of_the_same_name_by_renaming() {
        let folder = tempfile::tempdir().unwrap();
        let (source, destination) = (folder.path().join("source"), folder.path().join("output"));
        fs::write(&source, "new").unwrap();
        fs::write(&destination, "something older").unwrap();

        let copied = copy(&source, &destination, || Ok(())).unwrap();

        assert_eq!(copied, (digest_of(b"new"), 3));
        assert_eq!(fs::read(destination).unwrap(), b"new");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
    }
}
