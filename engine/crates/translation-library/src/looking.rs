//! Looking at a file before anything is done with it.

use std::path::Path;

use document_steps::{DocumentText, texts_to_translate};
use file_formats::{FileProblem, load_file, recognise};
use translation::Language;
use whatlang::{Detector, Lang};

use crate::answers::{LookedAtFile, PageKind, Pages};
use crate::pages_to_recognise;
use crate::sheets::Layout;

/// So many letters are enough to make out a language.
const LETTERS_LOOKED_AT: usize = 6_000;
const LONGEST_TITLE: usize = 120;
const TEXTS_IN_A_PICTURE: usize = 14;

/// A file, and its texts where they can be read without looking at pictures.
pub(crate) struct Looked {
    pub(crate) file: LookedAtFile,
    pub(crate) document: DocumentText,
}

/// `reads_pictures` says whether pages from a scanner can be read here.
pub(crate) fn look_at(
    path: &Path,
    reads_pictures: bool,
    finds_layouts: bool,
) -> Result<Looked, FileProblem> {
    let content = load_file(path)?;
    let file_type = recognise(path, &content)?;
    let picture_pages = pages_to_recognise(file_type, &content)?.len();
    let elements = match file_type.reader.read(&content) {
        // Nothing but pictures: the texts are found when these are read.
        Err(FileProblem::ScannedPdf) if reads_pictures && picture_pages > 0 => Vec::new(),
        elements => elements?,
    };
    let pages = file_type.reader.pages(&content)?.map(|count| Pages {
        count,
        are: match file_type.name {
            "PowerPoint" => PageKind::Slides,
            _ => PageKind::Pages,
        },
    });
    let document = DocumentText {
        file_type: file_type.name.into(),
        elements,
    };
    let sheets = Layout::of(&document).sheets;
    let first_sheet = sheets.into_iter().find(|sheet| !sheet.texts.is_empty());
    let mut first_sheet = first_sheet.map(|sheet| sheet.texts).unwrap_or_default();
    first_sheet.truncate(TEXTS_IN_A_PICTURE);
    let file = LookedAtFile {
        path: path.to_string_lossy().into_owned(),
        name: name_of(path),
        file_type: file_type.name.into(),
        bytes: content.len() as u64,
        pages,
        picture_pages,
        has_reading_choice: finds_layouts && file_type.pictures.is_some(),
        texts: texts_to_translate(&document).count(),
        language: language_of(&document).map(|language| language.code.into()),
        title: title_of(&document),
        first_sheet,
    };
    Ok(Looked { file, document })
}

pub(crate) fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn title_of(document: &DocumentText) -> Option<String> {
    let first = texts_to_translate(document)
        .map(|(_, text)| text.plain_text())
        .find(|text| text.chars().any(char::is_alphabetic))?;
    let title: String = first.trim().chars().take(LONGEST_TITLE).collect();
    Some(title)
}

/// `None` when it cannot be told well enough: a wrong guess is worse than none.
fn language_of(document: &DocumentText) -> Option<Language> {
    let mut sample = String::new();
    for (_, text) in texts_to_translate(document) {
        sample.push_str(&text.plain_text());
        sample.push('\n');
        if sample.len() > LETTERS_LOOKED_AT {
            break;
        }
    }
    let detector = Detector::with_allowlist(KNOWN.iter().map(|(lang, _)| *lang).collect());
    let found = detector
        .detect(&sample)
        .filter(whatlang::Info::is_reliable)?;
    let (_, code) = KNOWN.iter().find(|(lang, _)| *lang == found.lang())?;
    Language::of(code)
}

/// The languages that both this app and the detector know.
const KNOWN: [(Lang, &str); 58] = [
    (Lang::Afr, "af"),
    (Lang::Amh, "am"),
    (Lang::Ara, "ar"),
    (Lang::Aze, "az"),
    (Lang::Bel, "be"),
    (Lang::Ben, "bn"),
    (Lang::Bul, "bg"),
    (Lang::Cat, "ca"),
    (Lang::Ces, "cs"),
    (Lang::Cmn, "zh"),
    (Lang::Dan, "da"),
    (Lang::Deu, "de"),
    (Lang::Ell, "el"),
    (Lang::Eng, "en"),
    (Lang::Est, "et"),
    (Lang::Fin, "fi"),
    (Lang::Fra, "fr"),
    (Lang::Guj, "gu"),
    (Lang::Heb, "he"),
    (Lang::Hin, "hi"),
    (Lang::Hrv, "hr"),
    (Lang::Hun, "hu"),
    (Lang::Hye, "hy"),
    (Lang::Ind, "id"),
    (Lang::Ita, "it"),
    (Lang::Jpn, "ja"),
    (Lang::Kan, "kn"),
    (Lang::Kat, "ka"),
    (Lang::Khm, "km"),
    (Lang::Kor, "ko"),
    (Lang::Lav, "lv"),
    (Lang::Lit, "lt"),
    (Lang::Mal, "ml"),
    (Lang::Mar, "mr"),
    (Lang::Mkd, "mk"),
    (Lang::Mya, "my"),
    (Lang::Nep, "ne"),
    (Lang::Nld, "nl"),
    (Lang::Nob, "no"),
    (Lang::Pan, "pa"),
    (Lang::Pes, "fa"),
    (Lang::Pol, "pl"),
    (Lang::Por, "pt"),
    (Lang::Ron, "ro"),
    (Lang::Rus, "ru"),
    (Lang::Sin, "si"),
    (Lang::Slk, "sk"),
    (Lang::Slv, "sl"),
    (Lang::Spa, "es"),
    (Lang::Srp, "sr"),
    (Lang::Swe, "sv"),
    (Lang::Tam, "ta"),
    (Lang::Tel, "te"),
    (Lang::Tha, "th"),
    (Lang::Tur, "tr"),
    (Lang::Ukr, "uk"),
    (Lang::Urd, "ur"),
    (Lang::Vie, "vi"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn look(name: &str, content: &str) -> Result<LookedAtFile, FileProblem> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(name);
        std::fs::write(&path, content).unwrap();
        look_at(&path, false, false).map(|looked| looked.file)
    }

    #[test]
    fn a_file_is_described_from_its_texts() {
        let file = look(
            "notes.md",
            "# Über das Wetter\n\nMorgen wird es am Nachmittag regnen, und am Abend scheint wieder die Sonne \
             über den Bergen.\n\n```\ncode\n```\n",
        )
        .unwrap();

        assert_eq!(file.name, "notes.md");
        assert_eq!(file.file_type, "Markdown");
        assert_eq!(file.texts, 2);
        assert_eq!(file.language.as_deref(), Some("de"));
        assert_eq!(file.title.as_deref(), Some("Über das Wetter"));
        assert_eq!(file.pages, None);
        assert_eq!(file.first_sheet.len(), 2);
    }

    #[test]
    fn a_language_that_cannot_be_told_is_not_guessed() {
        let file = look("list.md", "- ACME 300\n- X200\n").unwrap();

        assert_eq!(file.language, None);
    }

    #[test]
    fn every_language_of_the_detector_is_one_that_is_known_here() {
        for (lang, code) in KNOWN {
            let known = Language::of(code).map(|language| language.code);
            assert_eq!(known, Some(code), "{lang}");
        }
    }

    #[test]
    fn a_file_that_cannot_be_translated_says_why() {
        assert_eq!(look("photo.heic", "x"), Err(FileProblem::UnknownType));
        assert_eq!(
            look("code.md", "```\ncode\n```\n"),
            Err(FileProblem::NothingToTranslate)
        );
    }
}
