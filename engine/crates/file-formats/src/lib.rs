//! A reader and a writer for each file type. A reader takes the text out of a file; a writer
//! puts translations into a copy of the original and leaves every other byte as it was. Nothing here
//! translates or knows about jobs.
//!
//! A new file type is a reader, a writer and one line in [`file_types`]. Whatever uses them asks
//! [`recognise`] and does not change.

mod file_problem;
mod file_types;
mod interfaces;
mod load;
mod markdown;
mod office;
mod pdf;
mod powerpoint;
mod text_encoding;
mod word;

pub use file_problem::FileProblem;
pub use file_types::{FileType, file_types, recognise};
pub use interfaces::{
    IDocumentReader, IDocumentWriter, IPagePictures, PageFindings, TextNote, Translations,
    WritingSettings, WrittenDocument,
};
pub use load::{
    LARGEST_FILE_BYTES, LARGEST_NUMBER_OF_PIECES, LARGEST_OFFICE_BYTES, LARGEST_PDF_BYTES,
    load_file,
};
pub use markdown::{MarkdownReader, MarkdownWriter};
pub use pdf::{
    FoundLine, FoundPart, FoundWord, LayoutKind, LineOnPage, PageLayout, PageLayouts, PagePicture,
    PdfReader, PdfWriter, RecognisedPage, RecognisedPages,
};
pub use powerpoint::{PowerPointReader, PowerPointWriter};
pub use word::{WordReader, WordWriter};
