//! PowerPoint files from PowerPoint 2007 on: `.pptx`, and `.pptm` with macros.

mod fitting;
mod inheritance;
mod letter_widths;
mod outline;
mod parts;
mod writer;

use document_model::Element;

use self::outline::outline;
use self::parts::Parts;
use crate::office::package::{Package, main_part, open_package};
use crate::office::texts::elements;
use crate::office::xml::Vocabulary;
use crate::{
    FileProblem, IDocumentReader, IDocumentWriter, Translations, WritingSettings, WrittenDocument,
};

const fn slides(name: &str) -> (Vocabulary, &str) {
    (Vocabulary::Slides, name)
}

const fn drawing(name: &str) -> (Vocabulary, &str) {
    (Vocabulary::Drawing, name)
}

fn open(content: &[u8]) -> Result<Package<'_>, FileProblem> {
    open_package(
        content,
        FileProblem::DamagedPowerPoint,
        FileProblem::OldPowerPoint,
    )
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PowerPointReader;

impl IDocumentReader for PowerPointReader {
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

    fn pages(&self, content: &[u8]) -> Result<Option<u32>, FileProblem> {
        Ok(Some(Parts::read(&mut open(content)?)?.slides()))
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PowerPointWriter;

impl IDocumentWriter for PowerPointWriter {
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
