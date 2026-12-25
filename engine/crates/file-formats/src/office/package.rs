//! The package that an Office file is: a zip file of parts, and the relations between them.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::xml::parse;
use crate::FileProblem;
use crate::text_encoding::{Encoding, decode};

/// The most bytes that the XML of one part may have when it is unpacked. The text of a 500-page document has
/// about 20 MB. A small file can be made to unpack to any size.
const LARGEST_PART: u64 = 100 * 1024 * 1024;

/// The most bytes that all parts we read may have together.
const LARGEST_WHOLE: u64 = 500 * 1024 * 1024;

pub(crate) struct Package<'c> {
    archive: ZipArchive<Cursor<&'c [u8]>>,
    damaged: FileProblem,
    /// How many bytes were unpacked so far.
    unpacked: u64,
}

/// One part, as text.
pub(crate) struct Part {
    pub(crate) name: String,
    pub(crate) text: String,
    encoding: Encoding,
}

/// How one part names another.
#[derive(Debug, PartialEq)]
pub(crate) struct Relation {
    /// What the part calls it.
    pub(crate) id: String,
    /// The last word of its type, such as "header".
    pub(crate) kind: String,
    /// The name of the other part.
    pub(crate) part: String,
}

impl<'c> Package<'c> {
    /// `damaged` is what to say when it cannot be read.
    pub(crate) fn open(content: &'c [u8], damaged: FileProblem) -> Result<Self, FileProblem> {
        let archive = ZipArchive::new(Cursor::new(content)).map_err(|_| damaged)?;
        Ok(Self {
            archive,
            damaged,
            unpacked: 0,
        })
    }

    /// The number of a part in the file. Names are the same in capital and small letters.
    fn find(&self, name: &str) -> Option<usize> {
        self.archive.index_for_name(name).or_else(|| {
            let mut names = self.archive.file_names().flatten();
            let same = names.find(|other| other.eq_ignore_ascii_case(name))?;
            self.archive.index_for_name(&same)
        })
    }

    /// The text of a part, or `None` when there is no such part.
    pub(crate) fn part(&mut self, name: &str) -> Result<Option<Part>, FileProblem> {
        let Some(number) = self.find(name) else {
            return Ok(None);
        };
        let file = self
            .archive
            .by_index(number)
            .map_err(|problem| match problem {
                zip::result::ZipError::UnsupportedArchive(_) => FileProblem::PasswordNeeded,
                _ => self.damaged,
            })?;
        let mut content = Vec::new();
        file.take(LARGEST_PART + 1)
            .read_to_end(&mut content)
            .map_err(|_| self.damaged)?;
        self.unpacked += content.len() as u64;
        for (size, largest) in [
            (content.len() as u64, LARGEST_PART),
            (self.unpacked, LARGEST_WHOLE),
        ] {
            if size > largest {
                return Err(FileProblem::TooLarge {
                    megabytes: largest / (1024 * 1024),
                });
            }
        }
        let (text, encoding) = decode(&content).map_err(|_| self.damaged)?;
        Ok(Some(Part {
            name: name.into(),
            text,
            encoding,
        }))
    }

    /// What a part refers to within the file, in the order in which it is written there. An empty name is the
    /// file as a whole.
    pub(crate) fn relations(&mut self, part: &str) -> Result<Vec<Relation>, FileProblem> {
        let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
        let list = format!("{folder}/_rels/{name}.rels");
        let Some(list) = self.part(list.trim_start_matches('/'))? else {
            return Ok(Vec::new());
        };
        let list = parse(&list.text, self.damaged)?;
        let relations = list.root_element().children().filter_map(|relation| {
            if relation.attribute("TargetMode") == Some("External") {
                return None;
            }
            let kind = relation.attribute("Type")?.rsplit('/').next()?;
            Some(Relation {
                id: relation.attribute("Id").unwrap_or_default().into(),
                kind: kind.into(),
                part: resolved(folder, relation.attribute("Target")?),
            })
        });
        Ok(relations.collect())
    }

    /// The file with some parts changed. All others are copied as they are, without being unpacked.
    pub(crate) fn with(
        &mut self,
        changed: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Vec<u8>, FileProblem> {
        let numbers: BTreeMap<usize, &Vec<u8>> = changed
            .iter()
            .filter_map(|(name, content)| Some((self.find(name)?, content)))
            .collect();
        let failed = |_| FileProblem::NotWritten;
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for number in 0..self.archive.len() {
            let file = self
                .archive
                .by_index_raw(number)
                .map_err(|_| self.damaged)?;
            match numbers.get(&number) {
                Some(content) => {
                    let options = SimpleFileOptions::default()
                        .compression_method(CompressionMethod::Deflated)
                        .last_modified_time(file.last_modified().unwrap_or_default());
                    let name = file.name().map_err(failed)?;
                    writer.start_file(name, options).map_err(failed)?;
                    writer
                        .write_all(content)
                        .map_err(|_| FileProblem::NotWritten)?;
                }
                None => writer.raw_copy_file(file).map_err(failed)?,
            }
        }
        Ok(writer.finish().map_err(failed)?.into_inner())
    }
}

impl Part {
    /// Other text for this part, as it is written in the file.
    pub(crate) fn encoded(&self, text: &str) -> Vec<u8> {
        self.encoding.encode(text)
    }
}

/// The name of a part that is named from within a folder.
fn resolved(folder: &str, target: &str) -> String {
    let mut names: Vec<&str> = match target.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => folder.split('/').filter(|name| !name.is_empty()).collect(),
    };
    for name in target.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            name => names.push(name),
        }
    }
    names.join("/")
}

/// The name of the part that is the document itself.
pub(crate) fn main_part(package: &mut Package<'_>) -> Result<String, FileProblem> {
    let damaged = package.damaged;
    package
        .relations("")?
        .into_iter()
        .find(|relation| relation.kind == "officeDocument")
        .map(|relation| relation.part)
        .ok_or(damaged)
}

/// Whether the package that was made opens, with the document in it.
pub(crate) fn can_be_opened(content: &[u8]) -> Result<(), FileProblem> {
    let mut package = Package::open(content, FileProblem::NotWritten)?;
    let main = main_part(&mut package)?;
    package
        .part(&main)?
        .map(|_| ())
        .ok_or(FileProblem::NotWritten)
}

/// Opens a file, or says what is wrong with it: `old` for one of the kind that Office wrote until 2003.
pub(crate) fn open_package(
    content: &[u8],
    damaged: FileProblem,
    old: FileProblem,
) -> Result<Package<'_>, FileProblem> {
    if content.is_empty() {
        return Err(FileProblem::Empty);
    }
    match is_old_and_locked(content) {
        Some(true) => Err(FileProblem::PasswordNeeded),
        Some(false) => Err(old),
        None => Package::open(content, damaged),
    }
}

/// Whether the file is of the kind that Office wrote until 2003, and whether it is locked with a password: both
/// are not zip files but small file systems. `None` for any other file.
fn is_old_and_locked(content: &[u8]) -> Option<bool> {
    const LOCKED: &str = "EncryptedPackage";
    if !content.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
        return None;
    }
    let name: Vec<u8> = LOCKED.encode_utf16().flat_map(u16::to_le_bytes).collect();
    Some(content.windows(name.len()).any(|bytes| bytes == name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_named_from_the_folder_of_the_part_that_names_it() {
        for (folder, target, name) in [
            ("word", "header1.xml", "word/header1.xml"),
            ("word", "/word/header1.xml", "word/header1.xml"),
            (
                "ppt/slides",
                "../charts/chart1.xml",
                "ppt/charts/chart1.xml",
            ),
            ("", "word/document.xml", "word/document.xml"),
            ("a", "../../../b.xml", "b.xml"),
        ] {
            assert_eq!(resolved(folder, target), name);
        }
    }
}
