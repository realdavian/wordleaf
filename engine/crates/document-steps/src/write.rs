//! The step that writes the document with what has been translated.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use document_model::{Content, ElementId, ElementKind, places_in_words};
use file_formats::{FileProblem, Translations, WritingSettings, load_file};
use flows::{
    DataKind, IStep, SavedUnit, StepError, StepFuture, StepInfo, StepInput, StepResults, StepType,
    Unit,
};

use crate::{
    DOCUMENT, DOCUMENT_TEXT, DocumentText, Outcome, Report, ReportedText, Translated,
    document_text, file_type_named, in_the_background, is_asked_for, page_findings, stop_with,
    texts_to_translate,
};

pub const WRITE_DOCUMENT: &str = "write the document";

/// `fonts` is the folder of the fonts that a file such as a PDF is written with.
pub fn write_document(fonts: Option<PathBuf>) -> StepType {
    StepType::new(
        WRITE_DOCUMENT,
        "Write the document",
        "Puts the translations into a copy of the file.",
        move |_| {
            Ok(Box::new(WriteDocument {
                fonts: fonts.clone(),
            }) as Box<dyn IStep>)
        },
    )
    .takes([DOCUMENT_TEXT, DataKind::TRANSLATED_TEXT])
    .gives([DataKind::OUTPUT_FILE])
}

struct WriteDocument {
    fonts: Option<PathBuf>,
}

impl IStep for WriteDocument {
    fn info(&self) -> StepInfo {
        StepInfo {
            version: "5".into(),
            ..StepInfo::default()
        }
    }

    fn units<'a>(&'a self, _: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async { Ok(vec![Unit::new(DOCUMENT)]) })
    }

    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        None
    }

    fn perform<'a>(
        &'a self,
        _: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        let (input, results, fonts) = (input.clone(), results.clone(), self.fonts.clone());
        Box::pin(in_the_background(move || write(&input, &results, fonts)))
    }
}

fn write(
    input: &StepInput,
    results: &StepResults,
    fonts: Option<PathBuf>,
) -> Result<(), StepError> {
    let document = document_text(input)?;
    let file_type =
        file_type_named(&document.file_type).ok_or_else(|| stop_with(FileProblem::UnknownType))?;
    let TranslationsMade {
        translations,
        mut without,
        doubts,
    } = translations_of(&document, input)?;
    without.extend(unreadable(&document));
    let asked: HashSet<ElementId> = document
        .elements
        .iter()
        .filter(|element| is_asked_for(element))
        .map(|element| element.id.clone())
        .collect();
    let mut texts = asked.len();
    // The writer takes the elements and lets go of them when it likes, so what the report needs of them is
    // taken first: where each stands in the order of the document, and the places of those left out.
    let kinds: Vec<ElementKind> = document
        .elements
        .iter()
        .map(|element| element.kind.clone())
        .collect();
    let positions: HashMap<ElementId, usize> = document
        .elements
        .iter()
        .map(|element| element.id.clone())
        .zip(0..)
        .collect();
    // By the position of the element, so that the report is in the order of the document.
    let mut reported: BTreeMap<usize, ReportedText> = BTreeMap::new();
    let kept = without
        .into_iter()
        .map(|(id, reason)| (id, reason, Outcome::KeptOriginal));
    let doubtful = doubts
        .into_iter()
        .map(|(id, reason)| (id, reason, Outcome::WorthChecking));
    for (id, reason, outcome) in kept.chain(doubtful) {
        if let Some(&position) = positions.get(&id) {
            let text = ReportedText {
                element: id,
                kind: kinds[position].clone(),
                place: document.elements[position].place_in_words(),
                outcome,
                reason,
            };
            reported.insert(position, text);
        }
    }

    let original = load_file(&input.source_file).map_err(stop_with)?;
    let settings = WritingSettings {
        target_language: input.target_language.clone(),
        fonts,
        findings: page_findings(input)?,
    };
    let written = file_type
        .writer
        .write(&original, document.elements, &translations, &settings)
        .map_err(stop_with)?;

    for note in written.notes {
        if let Some(&position) = positions.get(&note.element) {
            // What no translator is asked for, and a reader of the file sees, is one of its texts too.
            texts += usize::from(note.kept_original && !asked.contains(&note.element));
            // A translation that lost formatting may be doubtful too.
            let (outcome, reason) = match reported.remove(&position) {
                _ if note.kept_original => (Outcome::KeptOriginal, note.reason),
                Some(doubt) => (doubt.outcome, format!("{} {}", doubt.reason, note.reason)),
                None => (Outcome::LostFormatting, note.reason),
            };
            let text = ReportedText {
                element: note.element,
                kind: kinds[position].clone(),
                place: places_in_words(&note.places),
                outcome,
                reason,
            };
            reported.insert(position, text);
        }
    }

    // The same ending as the original's.
    let mut name = PathBuf::from("translated");
    if let Some(ending) = input.source_file.extension() {
        name.set_extension(ending);
    }
    let name = name.to_string_lossy();
    let file = input.temporary_folder.join(name.as_ref());
    std::fs::write(&file, written.content)?;
    let report = Report {
        texts,
        reported: reported.into_values().collect(),
    };
    results.finish_file_with(DOCUMENT, &file, &name, serde_json::to_vec(&report)?)
}

/// What is to be translated and has no words that a translator could be given, each with why.
fn unreadable(document: &DocumentText) -> impl Iterator<Item = (ElementId, String)> {
    document.elements.iter().filter_map(|element| {
        let why = match &element.source {
            _ if !is_asked_for(element) => return None,
            Some(Content::Text(_)) => return None,
            Some(Content::TableHtml(_)) => "It is a table, which is not translated yet.",
            Some(Content::Latex(_)) | None => "Its text could not be read.",
        };
        Some((element.id.clone(), why.into()))
    })
}

/// What the latest translating step has made.
struct TranslationsMade {
    translations: Translations,
    /// The texts without a translation, each with why.
    without: Vec<(ElementId, String)>,
    /// The texts whose translation may be wrong, each with what may be.
    doubts: Vec<(ElementId, String)>,
}

fn translations_of(
    document: &DocumentText,
    input: &StepInput,
) -> Result<TranslationsMade, StepError> {
    let made: HashSet<String> = input
        .unit_keys(&DataKind::TRANSLATED_TEXT)?
        .into_iter()
        .collect();
    let mut translations = Translations::new();
    let (mut without, mut found_doubts) = (Vec::new(), Vec::new());
    for (element, _) in texts_to_translate(document) {
        let unit = &element.id.0;
        let why = if !made.contains(unit) {
            "No translation was made of it.".into()
        } else {
            let data = match input.saved(&DataKind::TRANSLATED_TEXT, unit)? {
                SavedUnit::Result(data) => Some(data),
                SavedUnit::Skipped { reason } => {
                    without.push((element.id.clone(), reason));
                    continue;
                }
                SavedUnit::File { .. } => None,
            };
            match data.and_then(|data| serde_json::from_slice::<Translated>(&data).ok()) {
                Some(Translated::Sound(text)) => {
                    translations.insert(element.id.clone(), text);
                    continue;
                }
                Some(Translated::Doubtful { text, doubts }) => {
                    translations.insert(element.id.clone(), text);
                    found_doubts.push((element.id.clone(), doubts.join(" ")));
                    continue;
                }
                None => "What was made of it cannot be read as a translation.".into(),
            }
        };
        without.push((element.id.clone(), why));
    }
    Ok(TranslationsMade {
        translations,
        without,
        doubts: found_doubts,
    })
}

#[cfg(test)]
mod tests {
    use document_model::Policy;

    use super::*;

    #[test]
    fn what_has_no_words_to_translate_is_told_apart_from_what_is_not_to_be_translated() {
        let mut elements = file_formats::file_types()[0]
            .reader
            .read(b"one\n\ntwo\n\nthree\n\nfour\n\nfive\n")
            .unwrap_or_default();
        elements[1].source = None;
        elements[2].source = Some(Content::TableHtml("<table></table>".into()));
        elements[2].policy = Policy::TranslateTableCells;
        elements[3].source = None;
        elements[3].policy = Policy::Image;
        elements[4].source = None;
        elements[4].policy = Policy::KeepAsIs;
        let document = DocumentText {
            file_type: "Markdown".into(),
            elements,
        };

        let found: Vec<(String, String)> =
            unreadable(&document).map(|(id, why)| (id.0, why)).collect();

        assert_eq!(
            found,
            [
                ("2".into(), "Its text could not be read.".into()),
                (
                    "3".into(),
                    "It is a table, which is not translated yet.".into()
                ),
            ]
        );
    }
}
