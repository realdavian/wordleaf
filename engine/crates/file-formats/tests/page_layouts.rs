//! What the parts that a layout model has found on a page change in what is read from it.

#![allow(clippy::panic, clippy::unwrap_used)]

mod support;

use document_model::{Content, Policy};
use file_formats::{
    FoundPart, IDocumentReader, IDocumentWriter, IPagePictures, LayoutKind, PageFindings,
    PageLayout, PdfReader, PdfWriter, Translations, WritingSettings,
};
use support::small_pdfs::{HEIGHT, SmallPage, WIDTH, file, found, settings};

/// A part, and its left, upper, right and lower end on the page.
type Part = (LayoutKind, [i64; 4]);

/// The only page of the file with these parts, as a model would name them.
fn with_parts(content: &[u8], parts: &[Part]) -> PageFindings {
    #[expect(clippy::cast_precision_loss, reason = "small numbers")]
    let share = |place: i64, of: i64| place as f64 / of as f64;
    let parts: Vec<FoundPart> = parts
        .iter()
        .map(|&(kind, [left, top, right, bottom])| FoundPart {
            kind,
            sureness: 0.9,
            left: share(left, WIDTH),
            top: share(top, HEIGHT),
            right: share(right, WIDTH),
            bottom: share(bottom, HEIGHT),
        })
        .collect();
    let picture = PdfReader.small_picture(content, 1, false).unwrap();
    PageFindings {
        layouts: [(1, PageLayout::of(&picture, &parts))].into(),
        ..PageFindings::default()
    }
}

/// The texts to translate, each with what it is.
fn read(content: &[u8], parts: &[Part]) -> Vec<String> {
    let elements = PdfReader
        .read_with(content, &with_parts(content, parts))
        .unwrap();
    let texts = elements
        .iter()
        .filter(|element| element.policy == Policy::Translate);
    texts
        .map(|element| {
            let text = support::written(support::text_of(element));
            format!("{}: {text}", element.kind.name())
        })
        .collect()
}

const ADDRESS: [&str; 2] = [
    "The owner of the house in the street by the old harbour wall, where the",
    "Answers are to be sent within a month to the office of the town, which is",
];

#[test]
fn lines_belong_together_as_the_parts_say() {
    // Nothing on the page shows that the second line is a text of its own.
    let two = file(&[SmallPage::default().paragraph(40, 90, &ADDRESS)]);
    assert_eq!(found(&two).len(), 1);
    let parts = [
        (LayoutKind::Text, [38, 80, 370, 93]),
        (LayoutKind::Text, [38, 93, 370, 106]),
    ];
    assert_eq!(
        read(&two, &parts),
        ADDRESS.map(|line| format!("text: {line}"))
    );

    // Nor that these are one text: the second line is larger than the first one.
    let page = SmallPage::default()
        .words("F1", 10, 40, 90, "Drawn for the visitors of")
        .words("F1", 12, 40, 104, "the harbour museum");
    let one = file(&[page]);
    assert_eq!(found(&one).len(), 2);
    let parts = [(LayoutKind::Text, [38, 80, 200, 110])];
    let expected = "text: Drawn for the visitors of the harbour museum";
    assert_eq!(read(&one, &parts), [expected]);
}

#[test]
fn an_item_begins_a_text_even_if_the_model_overlooks_it() {
    let lines = [
        "- Bring the boat to the wall",
        "- Ask for the key of the shed",
    ];
    let list = file(&[SmallPage::default().paragraph(40, 90, &lines)]);
    let whole = [(LayoutKind::Texts, [30, 80, 370, 110])];
    assert_eq!(read(&list, &whole), found(&list));
    assert_eq!(found(&list).len(), 2);
}

#[test]
fn lines_far_apart_are_one_paragraph_though_the_model_takes_each_for_one() {
    let lines = [
        "The committee met in March to consider whether the harbour should be",
        "deepened before the winter, and several of its members had asked for an",
        "estimate of the cost of it, which nobody had been able to give them so",
        "far.",
    ];
    let down = |at: usize| 90 + 24 * i64::try_from(at).unwrap();
    let page = (0..)
        .zip(lines)
        .fold(SmallPage::default(), |page, (at, line)| {
            page.words("F1", 10, 40, down(at), line)
        });
    let content = file(&[page]);
    let each: Vec<Part> = (0..lines.len())
        .map(|at| (LayoutKind::Text, [38, down(at) - 10, 370, down(at) + 4]))
        .collect();
    assert_eq!(
        read(&content, &each),
        [format!("text: {}", lines.join(" "))]
    );
}

#[test]
fn rows_with_two_words_each_stay_rows() {
    let page = (0..6).fold(SmallPage::default(), |page, at| {
        let down = 90 + 20 * at;
        page.words("F1", 10, 40, down, "Annex")
            .words("F1", 10, 120, down, "Harbour")
    });
    let content = file(&[page]);
    let rows: Vec<Part> = (0..6)
        .map(|at| (LayoutKind::Text, [38, 80 + 20 * at, 170, 94 + 20 * at]))
        .collect();
    let read = read(&content, &rows);
    assert_eq!(read.len(), 12, "{read:?}");
}

#[test]
fn headings_and_cells_are_told_by_the_model() {
    let page = SmallPage::default()
        .words("F1", 10, 40, 60, "Harbours of the north")
        .words("F1", 10, 40, 100, "Depth in metres")
        .words(
            "F2",
            10,
            40,
            140,
            "All of this is only set in bold to be seen.",
        );
    let parts = [
        (LayoutKind::Title, [38, 50, 200, 64]),
        (LayoutKind::Table, [38, 90, 200, 104]),
        (LayoutKind::Text, [38, 130, 300, 144]),
    ];
    let read = read(&file(&[page]), &parts);
    let kinds: Vec<&str> = read
        .iter()
        .filter_map(|text| text.split(':').next())
        .collect();
    assert_eq!(kinds, ["title", "table cell", "text"], "{read:?}");
}

/// Words, then a chart with words in it, then a formula.
fn with_a_chart() -> Vec<u8> {
    let page = SmallPage::default()
        .words("F1", 10, 40, 60, "The harbour is deeper than the river.")
        .words("F1", 10, 100, 200, "depth of the river")
        .words("F1", 10, 100, 260, "depth of the harbour")
        .words("F1", 10, 100, 400, "area equals width by length");
    file(&[page])
}

const CHART: [Part; 3] = [
    (LayoutKind::Figure, [80, 150, 300, 300]),
    // Its own words, which such a model finds too.
    (LayoutKind::Text, [95, 190, 200, 204]),
    (LayoutKind::Formula, [80, 388, 300, 406]),
];

#[test]
fn words_in_figures_and_formulas_stay_and_those_in_figures_are_told() {
    let content = with_a_chart();
    assert_eq!(found(&content).len(), 4);
    assert_eq!(
        read(&content, &CHART),
        ["text: The harbour is deeper than the river."]
    );

    let findings = with_parts(&content, &CHART);
    let elements = PdfReader.read_with(&content, &findings).unwrap();
    let translations: Translations = elements
        .iter()
        .filter(|element| matches!(&element.source, Some(Content::Text(_))))
        .map(|element| (element.id.clone(), support::marked("Der Hafen ist tiefer.")))
        .collect();
    let settings = WritingSettings {
        findings,
        ..settings("de")
    };
    let written = PdfWriter
        .write(&content, elements, &translations, &settings)
        .unwrap();
    let found = found(&written.content);
    let words: Vec<&str> = found
        .iter()
        .filter_map(|text| text.split_once(": "))
        .map(|(_, words)| words)
        .collect();
    let expected = [
        "Der Hafen ist tiefer.",
        "depth of the river",
        "depth of the harbour",
        "area equals width by length",
    ];
    assert_eq!(words, expected);
    let told: Vec<&str> = written
        .notes
        .iter()
        .map(|note| note.reason.as_str())
        .filter(|reason| !reason.contains("no font"))
        .collect();
    assert_eq!(told, ["The words within figures are not translated yet."]);
}

#[test]
fn a_picture_behind_the_whole_page_is_no_figure() {
    let content = with_a_chart();
    let whole = [(LayoutKind::Figure, [0, 0, WIDTH, HEIGHT])];
    assert_eq!(read(&content, &whole), found(&content));
}

#[test]
fn a_formula_among_words_is_kept_as_it_is() {
    let page =
        SmallPage::default().words("F1", 10, 40, 60, "We call dxy the depth of the harbour.");
    let content = file(&[page]);
    assert!(!found(&content)[0].contains("formula"));
    // "We call " is about 35 points wide in this font, and "dxy" 15.
    let parts = [
        (LayoutKind::Text, [38, 50, 250, 64]),
        (LayoutKind::FormulaInWords, [74, 50, 91, 64]),
    ];
    let read = read(&content, &parts);
    assert!(read[0].contains("formula}"), "{read:?}");
    assert!(read[0].contains("We call"), "{read:?}");
}
