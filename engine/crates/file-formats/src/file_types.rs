use std::path::Path;

use crate::{
    FileProblem, IDocumentReader, IDocumentWriter, IPagePictures, LARGEST_FILE_BYTES,
    LARGEST_OFFICE_BYTES, LARGEST_PDF_BYTES, MarkdownReader, MarkdownWriter, PdfReader, PdfWriter,
    PowerPointReader, PowerPointWriter, WordReader, WordWriter,
};

/// A type of file that can be translated.
pub struct FileType {
    /// Its name for people.
    pub name: &'static str,
    /// The endings of its file names, without the dot, in lower case.
    pub endings: &'static [&'static str],
    /// Larger files are refused.
    pub largest_bytes: u64,
    pub reader: &'static dyn IDocumentReader,
    pub writer: &'static dyn IDocumentWriter,
    /// For a type whose pages may be pictures.
    pub pictures: Option<&'static dyn IPagePictures>,
}

const FILE_TYPES: &[FileType] = &[
    FileType {
        name: "Markdown",
        endings: &["md", "markdown", "mdown", "mkd", "mkdn"],
        largest_bytes: LARGEST_FILE_BYTES,
        reader: &MarkdownReader,
        writer: &MarkdownWriter,
        pictures: None,
    },
    FileType {
        name: "PDF",
        endings: &["pdf"],
        largest_bytes: LARGEST_PDF_BYTES,
        reader: &PdfReader,
        writer: &PdfWriter,
        pictures: Some(&PdfReader),
    },
    FileType {
        name: "Word",
        endings: &["docx", "docm", "dotx", "dotm"],
        largest_bytes: LARGEST_OFFICE_BYTES,
        reader: &WordReader,
        writer: &WordWriter,
        pictures: None,
    },
    FileType {
        name: "PowerPoint",
        endings: &["pptx", "pptm", "ppsx", "ppsm", "potx", "potm"],
        largest_bytes: LARGEST_OFFICE_BYTES,
        reader: &PowerPointReader,
        writer: &PowerPointWriter,
        pictures: None,
    },
];

/// Every type of file that is supported.
pub fn file_types() -> &'static [FileType] {
    FILE_TYPES
}

/// The type of a file, by the ending of its name and then by what is in it.
pub fn recognise(name: &Path, content: &[u8]) -> Result<&'static FileType, FileProblem> {
    let file_type = by_name(name).ok_or(FileProblem::UnknownType)?;
    file_type.reader.recognise(content)?;
    Ok(file_type)
}

/// The type that the ending of a name stands for.
pub(crate) fn by_name(name: &Path) -> Option<&'static FileType> {
    let ending = name.extension()?.to_str()?.to_ascii_lowercase();
    FILE_TYPES
        .iter()
        .find(|file_type| file_type.endings.contains(&ending.as_str()))
}
