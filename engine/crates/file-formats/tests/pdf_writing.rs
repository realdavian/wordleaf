//! What a translated PDF looks like: the translation in the place of the original, everything else untouched.

#![allow(clippy::unwrap_used, clippy::panic)]

mod support;

use file_formats::{FileProblem, IDocumentWriter, PdfWriter, Translations, WritingSettings};
use lopdf::content::Content;
use lopdf::{Document, dictionary};
use stand_in_translators::StandInTranslator;
use support::small_pdfs::{SmallPage, file, found, place_of, read, settings, translated};
use support::{marked, written};

const PARAGRAPH: [&str; 3] = [
    "Deeper networks are more difficult to train than others, which is a prob-",
    "lem we look at in this short paper, and for which we have an answer that",
    "is simple.",
];

const TRANSLATION: &str = "Tiefere Netze sind schwieriger zu trainieren als andere; dieses Problem betrachten wir in \
                           diesem kurzen Artikel, und wir haben dafür eine einfache Antwort.";

fn paper() -> SmallPage {
    SmallPage::default()
        .words("F2", 16, 40, 50, "Learning in depth")
        .paragraph(40, 90, &PARAGRAPH)
        .drawn("q 100 0 0 50 40 300 cm /Picture Do Q 40 200 m 300 200 l S")
        .words("F1", 8, 198, 580, "7")
}

fn german(text: &str) -> Option<String> {
    let translation = if text.starts_with("Learning") {
        "Lernen in der Tiefe"
    } else {
        TRANSLATION
    };
    Some(translation.into())
}

/// The names of what a page is drawn with, in order, but for what sets the state.
fn shown(content: &[u8]) -> Vec<String> {
    let document = Document::load_mem(content).unwrap();
    let page = document.get_pages()[&1];
    let content = Content::decode(&document.get_page_content(page)).unwrap();
    let shown = content
        .operations
        .into_iter()
        .filter(|one| ["Do", "S", "f"].contains(&one.operator.as_str()));
    shown
        .map(
            |one| match one.operands.first().and_then(|name| name.as_name().ok()) {
                Some(name) => String::from_utf8_lossy(name).into_owned(),
                None => one.operator,
            },
        )
        .collect()
}

#[test]
fn the_translation_stands_where_the_original_stood_and_the_rest_stays() {
    let original = file(&[paper()]);
    let result = translated(&original, "de", german).unwrap();

    assert_eq!(result.notes, []);
    let expected = [
        "title: Lernen in der Tiefe".to_owned(),
        format!("text: {TRANSLATION}"),
    ];
    assert_eq!(found(&result.content), expected);
    assert_eq!(shown(&original), ["Picture", "S"]);
    assert_eq!(shown(&result.content), ["Picture", "S", "TranslatedText"]);
    for (before, after) in [("Learning", "Lernen"), ("Deeper", "Tiefere")] {
        let (old, new) = (
            place_of(&original, before).0,
            place_of(&result.content, after).0,
        );
        assert!(
            (old.x - new.x).abs() < 1.5 && (old.y - new.y).abs() < 2.0,
            "{old:?} {new:?}"
        );
    }
}

/// Such as "fl" and "ffi", also where a line may end within them. Whoever copies or searches the words has to get every
/// letter, and each once.
#[test]
fn letters_that_are_drawn_joined_are_all_in_the_text() {
    let words = "Die Dachfläche flog offiziell weg, und fünf öffentliche Offiziere fielen auf.";
    for font in ["F1", "F2", "F3", "F4"] {
        let page =
            SmallPage::default().words(font, 10, 40, 90, "They all fell off the roof in the end.");
        let result = translated(&file(&[page]), "de", |_| Some(words.into())).unwrap();
        let text = found(&result.content).concat();
        assert!(text.ends_with(&format!(": {words}")), "{font}: {text}");
    }
}

#[test]
fn a_text_without_a_translation_stays_letter_for_letter() {
    let original = file(&[paper()]);
    let result = translated(&original, "de", |text| {
        text.starts_with("Learning").then(|| "Lernen".into())
    });
    let result = result.unwrap().content;
    assert_eq!(found(&result)[1], found(&original)[1]);
    assert_eq!(place_of(&result, "Deeper"), place_of(&original, "Deeper"));
}

#[test]
fn chinese_is_set_in_a_font_with_its_letters() {
    let result = translated(&file(&[paper()]), "zh", |text| {
        let is_title = text.starts_with("Learning");
        Some(
            if is_title {
                "图像识别的深度学习"
            } else {
                "我们提出了一个框架，使网络更容易训练（见第节）。"
            }
            .into(),
        )
    });
    let expected = [
        "title: 图像识别的深度学习",
        "text: 我们提出了一个框架，使网络更容易训练（见第节）。",
    ];
    assert_eq!(found(&result.unwrap().content), expected);
}

#[test]
fn a_longer_translation_is_set_smaller_and_never_over_what_stands_below() {
    let page = SmallPage::default()
        .paragraph(40, 90, &PARAGRAPH)
        .drawn("q 300 0 0 100 40 370 cm /Picture Do Q");
    let original = file(&[page]);
    let long = format!("{TRANSLATION} {TRANSLATION}");
    let result = translated(&original, "de", |_| Some(long.clone())).unwrap();
    assert_eq!(result.notes, []);
    let (area, size) = place_of(&result.content, "Tiefere");
    assert!(size < 9.0, "{size}");
    // The picture begins at 130.
    assert!(area.y + area.height < 131.0, "{area:?}");
}

#[test]
fn what_has_no_room_at_all_keeps_its_original_and_is_told() {
    let mut page = SmallPage::default();
    for (row, y) in ["Yes", "Now", "Off"]
        .into_iter()
        .zip((100_i64..).step_by(12))
    {
        page = page
            .words("F1", 10, 60, y, row)
            .words("F1", 10, 85, y, "1.25")
            .words("F1", 10, 110, y, "7.50");
    }
    // Lines around every cell.
    for y in [90, 102, 114, 126] {
        page = page.drawn(&format!("55 {} m 140 {} l S", 600 - y, 600 - y));
    }
    for x in [55, 80, 107, 140] {
        page = page.drawn(&format!("{x} 510 m {x} 474 l S"));
    }
    let original = file(&[page]);
    let result = translated(&original, "de", |text| {
        Some(
            if text == "Now" {
                "Ausgeschaltet bis auf Weiteres"
            } else {
                "Ja"
            }
            .into(),
        )
    })
    .unwrap();
    let reasons: Vec<&str> = result
        .notes
        .iter()
        .map(|note| note.reason.as_str())
        .collect();
    assert_eq!(
        reasons,
        ["There is no room for the translation, so the original is kept."]
    );
    assert!(result.notes[0].kept_original);
    assert_eq!(
        found(&result.content),
        ["table cell: Ja", "table cell: Now", "table cell: Ja"]
    );
}

#[test]
fn a_formula_is_drawn_again_within_the_translation() {
    let page = SmallPage::default()
        .words("F1", 10, 40, 60, "It is written as")
        .words("F5", 10, 105, 60, "f = a + b")
        .words("F1", 10, 150, 60, "in all of the parts that follow it.");
    let original = file(&[page]);
    assert_eq!(
        found(&original),
        ["text: It is written as {1 formula} in all of the parts that follow it."]
    );
    let result = translated(&original, "de", |_| {
        Some("In allen Teilen steht {1 formula} dafür.".into())
    })
    .unwrap();
    assert_eq!(
        found(&result.content),
        ["text: In allen Teilen steht {1 formula} dafür."]
    );
    assert_eq!(result.notes, []);
}

#[test]
fn what_is_translated_from_hebrew_begins_on_the_left() {
    let page = SmallPage::default()
        .hebrew(
            440,
            60,
            &[
                "הוועדה התכנסה בחודש מרץ כדי לדון בשאלה אם להעמיק את הנמל לפני",
                "החורף.",
            ],
        )
        .hebrew(
            440,
            120,
            &["אף הצעה לא התקבלה מיד, כי בעלי הסירות", "הקטנות התנגדו."],
        );
    let english = |text: &str| {
        let is_first = text.starts_with("הוועדה");
        Some(
            if is_first {
                "The committee met in March."
            } else {
                "No plan was accepted."
            }
            .into(),
        )
    };
    let written = translated(&file(&[page]), "en", english).unwrap().content;

    let (first, _) = place_of(&written, "The committee");
    let (second, _) = place_of(&written, "No plan");
    // The first line of the first text is the widest of the column: 61 letters.
    assert!((first.x - 74.0).abs() < 1.0, "{first:?}");
    assert!((second.x - first.x).abs() < 1.0, "{second:?}");
}

#[test]
fn a_link_lies_over_its_words_in_the_translation() {
    let page = SmallPage::default()
        .paragraph(40, 60, &["The whole text of it is here for you to read."])
        .link([58, 50, 101, 63], "https://example.com");
    let original = file(&[page]);
    assert_eq!(
        found(&original),
        ["text: The {+1 link}whole text{-1} of it is here for you to read."]
    );
    let german = "Zum Lesen steht hier der {+1 link}ganze Text{-1}.";
    let result = translated(&original, "de", |_| Some(german.into())).unwrap();
    assert_eq!(found(&result.content), [format!("text: {german}")]);
}

#[test]
fn the_link_on_the_number_of_a_footnote_goes_with_it() {
    let page = SmallPage::default()
        .words("F1", 10, 40, 60, "These are the functions")
        .words("F1", 7, 135, 56, "2")
        .words("F1", 10, 142, 60, "that we look at.")
        .link([134, 49, 140, 57], "https://example.com");
    let original = file(&[page]);
    let result = translated(&original, "de", |_| {
        Some("Es sind Funktionen{1 footnote sign}, die wir ansehen.".into())
    })
    .unwrap();
    assert_eq!(result.notes, []);

    let document = Document::load_mem(&result.content).unwrap();
    let links = document
        .get_page_annotations(document.get_pages()[&1])
        .unwrap();
    let [link] = links.as_slice() else {
        panic!("there are {} links", links.len());
    };
    let area = link.get(b"Rect").and_then(|area| area.as_array()).unwrap();
    let left = area[0].as_float().unwrap();
    assert!((100.0..130.0).contains(&left), "{area:?}");
}

#[test]
fn a_translation_with_broken_marks_is_used_as_far_as_it_can_be() {
    let page = SmallPage::default()
        .words("F1", 10, 40, 60, "We call this the")
        .words("F2", 10, 110, 60, "residual function")
        .words("F1", 10, 190, 60, "of the block")
        .words("F5", 10, 245, 60, "f = a + b");
    let original = file(&[page]);
    let result = translated(&original, "de", |_| {
        Some("Wir nennen es {+1 bold}Restfunktion{-1}.".into())
    })
    .unwrap();
    assert!(result.notes[0].kept_original, "{:?}", result.notes);
    assert_eq!(found(&result.content), found(&original));

    let without_bold = "Wir nennen es Restfunktion {2 formula}.";
    let result = translated(&original, "de", |_| Some(without_bold.into())).unwrap();
    let notes: Vec<_> = result
        .notes
        .iter()
        .map(|note| (note.kept_original, note.reason.as_str()))
        .collect();
    assert_eq!(
        notes,
        [(
            false,
            "The translation lost some of the bold, slanted or underlined words."
        )]
    );
    assert_eq!(
        found(&result.content),
        ["text: Wir nennen es Restfunktion {1 formula}."]
    );
}

#[test]
fn a_page_that_lies_on_its_side_is_translated_as_it_is_seen() {
    for rotation in [90, 180, 270] {
        // Turned back by the content, as programs do for a wide table.
        let turn = match rotation {
            90 => "0 1 -1 0 400 0 cm",
            180 => "-1 0 0 -1 400 600 cm",
            _ => "0 -1 1 0 0 600 cm",
        };
        let upright = SmallPage::default().words("F2", 16, 40, 350, "Learning in depth");
        let page = SmallPage {
            content: format!("{turn}\n{}", upright.content),
            rotation,
            ..SmallPage::default()
        };
        let original = file(&[page]);
        assert_eq!(found(&original), ["title: Learning in depth"], "{rotation}");
        let result = translated(&original, "de", german).unwrap().content;
        assert_eq!(found(&result), ["title: Lernen in der Tiefe"], "{rotation}");
        let (old, new) = (
            place_of(&original, "Learning").0,
            place_of(&result, "Lernen").0,
        );
        assert!(
            (old.x - new.x).abs() < 1.5 && (old.y - new.y).abs() < 2.0,
            "{old:?} {new:?}"
        );
    }
}

#[test]
fn letters_drawn_as_shapes_go_with_the_hidden_text_over_them() {
    let shapes: String = (0..17)
        .map(|at| format!("{} 540 5 8 re ", 41 + at * 7))
        .collect();
    let page = SmallPage::default()
        .drawn(&format!("{shapes} f 40 500 200 3 re f"))
        .drawn("3 Tr")
        .words("F2", 16, 40, 60, "Learning in depth");
    let original = file(&[page]);
    let result = translated(&original, "de", german).unwrap();
    let document = Document::load_mem(&result.content).unwrap();
    let content = Content::decode(&document.get_page_content(document.get_pages()[&1])).unwrap();
    // The broad line below is no letter.
    assert_eq!(
        content
            .operations
            .iter()
            .filter(|one| one.operator == "re")
            .count(),
        1
    );
    assert_eq!(found(&result.content), ["title: Lernen in der Tiefe"]);
}

#[test]
fn a_page_within_a_form_is_written_as_any_other() {
    let wrapped = SmallPage {
        within_a_form: Some((400, dictionary! {})),
        ..paper()
    };
    let result = translated(&file(&[wrapped]), "de", german).unwrap().content;
    let expected = [
        "title: Lernen in der Tiefe".to_owned(),
        format!("text: {TRANSLATION}"),
    ];
    assert_eq!(found(&result), expected);
}

#[test]
fn words_in_figures_and_pages_that_are_pictures_are_told() {
    let pages = [
        paper().drawn("q 1 0 0 1 200 300 cm /Figure Do Q"),
        SmallPage::default().drawn("q 400 0 0 600 0 0 cm /Picture Do Q"),
    ];
    let result = translated(&file(&pages), "de", german).unwrap();
    let notes: Vec<_> = result
        .notes
        .iter()
        .map(|note| (note.places[0].to_string(), note.reason.as_str()))
        .collect();
    let expected = [
        (
            "page 1".to_owned(),
            "The words within figures are not translated yet.",
        ),
        (
            "page 2".to_owned(),
            "The page is a picture, and its words could not be read.",
        ),
    ];
    assert_eq!(notes, expected);
}

#[test]
fn a_translated_file_can_be_translated_again() {
    let german = translated(&file(&[paper()]), "de", german).unwrap().content;
    let again = translated(&german, "en", |text| Some(text.replace("Tiefe", "deep")))
        .unwrap()
        .content;
    assert_eq!(found(&again)[0], "title: Lernen in der deep");
}

#[test]
fn whatever_a_translator_sends_back_there_is_a_file_that_opens() {
    let page = paper()
        .words("F1", 10, 40, 200, "We call this the")
        .words("F2", 10, 110, 200, "residual function")
        .words("F1", 10, 190, 200, "of the block")
        .words("F5", 10, 245, 200, "f = a + b");
    let original = file(&[page.clone(), page]);
    for translator in StandInTranslator::MISBEHAVING
        .into_iter()
        .chain([StandInTranslator::WellBehaved])
    {
        for number in 0..5 {
            let translate =
                |text: &str| Some(written(&translator.translate(&marked(text), number)));
            let result = translated(&original, "de", translate);
            let result =
                result.unwrap_or_else(|problem| panic!("{translator:?} {number}: {problem}"));
            assert!(!read(&result.content).is_empty());
        }
    }
}

#[test]
fn what_is_missing_or_does_not_fit_is_said() {
    let original = file(&[paper()]);
    let write = |elements, translations: &Translations, settings: &WritingSettings| {
        PdfWriter
            .write(&original, elements, translations, settings)
            .map(|_| ())
            .unwrap_err()
    };
    let none = Translations::new();
    let without_fonts = WritingSettings {
        fonts: None,
        ..settings("de")
    };
    assert_eq!(
        write(read(&original), &none, &without_fonts),
        FileProblem::FontsMissing
    );
    let empty = tempfile::tempdir().unwrap();
    let without_fonts = WritingSettings {
        fonts: Some(empty.path().into()),
        ..settings("de")
    };
    assert_eq!(
        write(read(&original), &none, &without_fonts),
        FileProblem::FontsMissing
    );
    assert_eq!(
        write(Vec::new(), &none, &settings("de")),
        FileProblem::TranslationsDoNotFit
    );
    let other = Translations::from([(document_model::ElementId("9.9".into()), marked("x"))]);
    assert_eq!(
        write(read(&original), &other, &settings("de")),
        FileProblem::TranslationsDoNotFit
    );
}

#[test]
fn a_language_without_a_font_is_refused_before_anything_is_translated() {
    assert_eq!(PdfWriter.check(&settings("de")), Ok(()));
    assert_eq!(PdfWriter.check(&settings("zh")), Ok(()));
    assert_eq!(
        PdfWriter.check(&settings("th")),
        Err(FileProblem::NoFontForLanguage)
    );
    let without_fonts = WritingSettings {
        fonts: None,
        ..settings("de")
    };
    assert_eq!(
        PdfWriter.check(&without_fonts),
        Err(FileProblem::FontsMissing)
    );
}

#[test]
fn letters_without_a_font_are_told_and_never_drawn_as_boxes() {
    let original = file(&[paper()]);
    let translate = |text: &str| {
        Some(
            if text.starts_with("Learning") {
                "การเรียนรู้"
            } else {
                "Tiefere Netze ➜ besser"
            }
            .into(),
        )
    };
    let result = translated(&original, "de", translate).unwrap();
    let notes: Vec<_> = result
        .notes
        .iter()
        .map(|note| (note.kept_original, note.reason.as_str()))
        .collect();
    let expected = [
        (
            true,
            "There is no font for its letters, so the original is kept.",
        ),
        (false, "There is no font for some of its signs."),
    ];
    assert_eq!(notes, expected);
    assert_eq!(found(&result.content)[0], "title: Learning in depth");
}

#[test]
fn words_quoted_from_another_script_are_written_too() {
    let original = file(&[paper()]);
    let translate = |text: &str| {
        text.starts_with("Learning")
            .then(|| "Tiefe Netze (深度网络)".into())
    };
    let result = translated(&original, "de", translate).unwrap();
    assert_eq!(result.notes, []);
    assert_eq!(found(&result.content)[0], "title: Tiefe Netze (深度网络)");
}
