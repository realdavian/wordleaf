/// Why a file could not be read or written. Each says in one sentence what is wrong and what to do, and
/// none holds text of the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FileProblem {
    #[error("The file is not there; check where it is and try again.")]
    Missing,
    #[error("This account is not allowed to read the file; change its permissions and try again.")]
    NotAllowed,
    #[error("That is a folder and not a file; choose a file.")]
    Folder,
    #[error("The file cannot be read; copy it to another place and try again.")]
    Unreadable,
    #[error(
        "The file is larger than {megabytes} MB, which is too large to translate at once; split it into smaller files."
    )]
    TooLarge { megabytes: u64 },
    #[error(
        "The file is made of too many small pieces, such as list items, table cells or links, to translate at once; split it into smaller files."
    )]
    TooManyPieces,
    #[error(
        "This type of file is not supported yet; choose a PDF file, a Word file, whose name ends in .docx, a PowerPoint file, whose name ends in .pptx, or a Markdown file, whose name ends in .md or .markdown."
    )]
    UnknownType,
    #[error(
        "The PDF is damaged and cannot be read; open it in another program, save it again and try the new file."
    )]
    DamagedPdf,
    #[error(
        "The Word file is damaged and cannot be read; open it in Word, save it again and try the new file."
    )]
    DamagedWord,
    #[error(
        "This is a Word file of the kind from before 2007; open it in Word, save it as .docx and try the new file."
    )]
    OldWord,
    #[error(
        "The PowerPoint file is damaged and cannot be read; open it in PowerPoint, save it again and try the new file."
    )]
    DamagedPowerPoint,
    #[error(
        "This is a PowerPoint file of the kind from before 2007; open it in PowerPoint, save it as .pptx and try the new file."
    )]
    OldPowerPoint,
    #[error(
        "The translated file did not pass its check, so nothing was written; the original is unchanged."
    )]
    NotWritten,
    #[error("The fonts that a translated PDF is written with are missing; install the app again.")]
    FontsMissing,
    #[error(
        "There is no font for the letters of this language yet, so a PDF cannot be written in it; choose another language."
    )]
    NoFontForLanguage,
    #[error(
        "The pages of this PDF are pictures, as from a scanner, and nothing here can read text in pictures; choose a PDF whose text can be selected."
    )]
    ScannedPdf,
    #[error("The file is protected with a password; save a copy without one and try that.")]
    PasswordNeeded,
    #[error("The file is empty; choose a file that has text in it.")]
    Empty,
    #[error(
        "This is not a text file, whatever its name says; choose the text file itself, or save it as UTF-8 if it is UTF-16 without a byte order mark."
    )]
    NotText,
    #[error(
        "The text is neither UTF-8 nor UTF-16 with a byte order mark, so its letters cannot be read safely; save it as UTF-8 and try again."
    )]
    UnknownEncoding,
    #[error(
        "There is nothing to translate in this file, only things that stay as they are, such as code and addresses, so it can be used as it is."
    )]
    NothingToTranslate,
    #[error(
        "The translations do not belong to this file as it is now; translate it again from the start."
    )]
    TranslationsDoNotFit,
}
