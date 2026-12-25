use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use crate::FileProblem;
use crate::file_types::by_name;

/// Larger text files are refused: reading one takes memory many times its size. A 500-page document is about
/// 2 MB of Markdown.
pub const LARGEST_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// Larger PDF files are refused. Most of a large one is pictures, which are not looked at.
pub const LARGEST_PDF_BYTES: u64 = 100 * 1024 * 1024;

/// Larger Word and PowerPoint files are refused, for the same reason.
pub const LARGEST_OFFICE_BYTES: u64 = 100 * 1024 * 1024;

/// A file made of more separate pieces than this is refused: paragraphs, cells and marks, addresses
/// written without markup, and signs that could have been markup. Memory follows their number more than
/// the bytes: at this limit it stays under 900 MB, while a file of tiny pieces within the size limit would
/// take several gigabytes. A file of ordinary writing at the size limit has about 250,000.
pub const LARGEST_NUMBER_OF_PIECES: usize = 300_000;

/// The content of a file.
pub fn load_file(path: &Path) -> Result<Vec<u8>, FileProblem> {
    // Asked before it is opened: Windows calls opening a folder forbidden.
    if path.is_dir() {
        return Err(FileProblem::Folder);
    }
    let file = File::open(path).map_err(problem_of)?;
    let metadata = file.metadata().map_err(problem_of)?;
    if !metadata.is_file() {
        return Err(FileProblem::Unreadable);
    }
    let largest = by_name(path).map_or(LARGEST_FILE_BYTES, |file_type| file_type.largest_bytes);
    let too_large = FileProblem::TooLarge {
        megabytes: largest / (1024 * 1024),
    };
    if metadata.len() > largest {
        return Err(too_large);
    }
    let mut content = Vec::new();
    // It may still be growing.
    file.take(largest + 1)
        .read_to_end(&mut content)
        .map_err(problem_of)?;
    if content.len() as u64 > largest {
        return Err(too_large);
    }
    Ok(content)
}

fn problem_of(error: io::Error) -> FileProblem {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => FileProblem::Missing,
        io::ErrorKind::PermissionDenied => FileProblem::NotAllowed,
        _ => FileProblem::Unreadable,
    }
}
