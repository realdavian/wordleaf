//! Word files from Word 2007 on: `.docx`, and `.docm` with macros.

mod items;
mod outline;
mod run_properties;
mod styles;
mod writer;

use document_model::Element;

use self::outline::{Parts, outline};
use crate::office::package::{Package, main_part, open_package};
use crate::office::texts::elements;
use crate::office::xml::Vocabulary;
use crate::{
    FileProblem, IDocumentReader, IDocumentWriter, Translations, WritingSettings, WrittenDocument,
};

const fn word(name: &str) -> (Vocabulary, &str) {
    (Vocabulary::Word, name)
}

fn open(content: &[u8]) -> Result<Package<'_>, FileProblem> {
    open_package(content, FileProblem::DamagedWord, FileProblem::OldWord)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct WordReader;

impl IDocumentReader for WordReader {
    fn version(&self) -> u32 {
        1
    }

    fn recognise(&self, content: &[u8]) -> Result<(), FileProblem> {
        main_part(&mut open(content)?).map(|_| ())
    }

    fn read(&self, content: &[u8]) -> Result<Vec<Element>, FileProblem> {
        let parts = Parts::read(&mut open(content)?)?;
        let outline = outline(&parts, &parts.documents()?)?;
        if outline.texts.is_empty() {
            return Err(FileProblem::NothingToTranslate);
        }
        Ok(elements(&outline))
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct WordWriter;

impl IDocumentWriter for WordWriter {
    fn write(
        &self,
        original: &[u8],
        elements: Vec<Element>,
        translations: &Translations,
        settings: &WritingSettings,
    ) -> Result<WrittenDocument, FileProblem> {
        writer::write(original, elements, translations, &settings.target_language)
    }
}
