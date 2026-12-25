//! Pages from a scanner: what is read on them, what is looked at again, and how the translation is written over
//! them.
#![allow(clippy::panic, clippy::unwrap_used)]

mod support;

use document_model::{Content, MarkedText, PageBox, Policy};
use file_formats::{
    FoundLine, IDocumentReader, IDocumentWriter, IPagePictures, PdfReader, PdfWriter,
    RecognisedPages, Translations, WritingSettings, WrittenDocument,
};
use support::scan::{SCAN, findings, lines, page_1, page_1_after, recognised, texts};
use support::small_pdfs::{SmallPage, file, settings};

const PAGE_1: [&str; 4] = [
    "title: The harbour in winter",
    "text: The weather was cold and clear, and nobody came to the harbour before noon. Three boats lay at the pier, and \
     their crews had gone home for the holidays.",
    "text: In the evening the lamps were lit. The keeper wrote the depth of the water into the book.",
    "caption: Figure 1. Water levels in December",
];

fn on_page_1(lines: &[FoundLine]) -> Vec<String> {
    texts(&RecognisedPages::from([(1, page_1(lines))]))
        .into_iter()
        .filter(|text| !text.contains("Remarks") && !text.contains("never printed"))
        .collect()
}

#[test]
fn the_pages_that_are_pictures_are_named() {
    assert_eq!(PdfReader.pages_to_recognise(SCAN).unwrap(), [1, 2]);
    assert_eq!(PdfReader.pages(SCAN).unwrap(), Some(3));
    let real = file(&[SmallPage::default().paragraph(40, 90, &["Real words."])]);
    assert!(PdfReader.pages_to_recognise(&real).unwrap().is_empty());
}

#[test]
fn recognised_pages_are_read_like_pages_with_real_text() {
    let texts = texts(&recognised());

    assert_eq!(texts[..4], PAGE_1);
    // Of the crooked page not the hidden words, which are wrong.
    let rest = [
        "title: What the keeper saw",
        "text: A ship without a name passed the light at four in the morning. It carried no flag, and nobody answered \
         when the keeper called.",
        "title: Remarks",
        "text: This page was never printed. Its words can be selected, and no picture stands behind them.",
    ];
    assert_eq!(texts[4..], rest);
}

#[test]
fn nothing_is_looked_at_again_when_every_word_was_read() {
    for page in recognised().values() {
        assert_eq!(page.to_look_at(&[]), []);
    }
}

fn is_within(place: &PageBox, line: &FoundLine) -> bool {
    let middle = (line.corners[0][1] + line.corners[2][1]) / 2.0 * 560.0;
    (place.y..place.y + place.height).contains(&middle)
}

#[test]
fn a_line_that_was_not_seen_is_looked_at_and_read() {
    let mut lines = lines(1);
    let missing = lines.remove(2);
    let page = page_1(&lines);
    assert!(
        on_page_1(&lines)
            .iter()
            .all(|text| !text.contains("Three boats"))
    );

    let places = page.to_look_at(&[]);
    assert_eq!(places.len(), 1);
    assert!(is_within(&places[0], &missing));

    let page = page_1_after(&lines, places[0], &missing.text);
    assert_eq!(page.to_look_at(&places), []);
    assert_eq!(texts(&[(1, page)].into())[..4], PAGE_1);
}

#[test]
fn two_rows_read_as_one_are_dropped_and_looked_at_one_by_one() {
    let mut lines = lines(1);
    let second = lines.remove(2);
    let first = &mut lines[1];
    first.text = "The hweather bwas coldn an clear, Three nobody boats".into();
    first.corners[2][1] = second.corners[2][1];
    first.corners[3][1] = second.corners[3][1];

    assert!(on_page_1(&lines).iter().all(|text| !text.contains("coldn")));
    let places = page_1(&lines).to_look_at(&[]);
    assert_eq!(places.len(), 2);
    assert!(places.iter().any(|place| is_within(place, &second)));
}

#[test]
fn a_line_without_its_end_is_read_again_as_a_whole_and_kept_until_then() {
    let mut lines = lines(1);
    let whole = lines[2].clone();
    let cut = &mut lines[2];
    // Without "at the pier,".
    let end = cut.words[7];
    cut.text = whole.text.chars().take(end.start + end.length).collect();
    cut.words.truncate(8);
    cut.corners[1][0] = end.right;
    cut.corners[2][0] = end.right;
    let cut = cut.text.clone();

    assert!(on_page_1(&lines).iter().any(|text| text.contains(&cut)));
    let mut page = page_1(&lines);
    let mut looked_at = Vec::new();
    // First the words themselves, or at once the whole line.
    let is_whole = |place: &PageBox| place.width > 200.0;
    while !page.to_look_at(&looked_at).iter().any(is_whole) {
        looked_at.extend(page.to_look_at(&looked_at));
        assert!(looked_at.len() < 5);
        page = page_1(&lines);
    }
    let places = page.to_look_at(&looked_at);
    let place = places.iter().find(|place| is_whole(place)).unwrap();
    assert!(is_within(place, &whole));
    let page = page_1_after(&lines, *place, &whole.text);
    assert_eq!(texts(&[(1, page)].into())[..4], PAGE_1);
}

#[test]
fn a_reading_that_nothing_on_the_page_bears_out_is_dropped() {
    let mut lines = lines(1);
    let mut nothing = lines[4].clone();
    nothing.text = "Words that nobody wrote".into();
    for corner in &mut nothing.corners {
        corner[1] += 0.15;
    }
    lines.push(nothing);

    assert_eq!(on_page_1(&lines), PAGE_1);
}

#[test]
fn signs_on_a_chart_are_left_alone() {
    let mut lines = lines(1);
    let caption = lines.last_mut().unwrap();
    caption.text = "Cm 2,a".into();

    assert_eq!(on_page_1(&lines), PAGE_1[..3]);
}

/// The file with each text as `translate` gives it.
fn translated(recognised: RecognisedPages, translate: impl Fn(&str) -> String) -> WrittenDocument {
    let findings = findings(&recognised);
    let elements = PdfReader.read_with(SCAN, &findings).unwrap();
    let translations: Translations = elements
        .iter()
        .filter(|element| element.policy == Policy::Translate)
        .filter_map(|element| match &element.source {
            Some(Content::Text(text)) => {
                let translation: MarkedText = support::marked(&translate(&support::written(text)));
                Some((element.id.clone(), translation))
            }
            _ => None,
        })
        .collect();
    let settings = WritingSettings {
        findings,
        ..settings("de")
    };
    PdfWriter
        .write(SCAN, elements, &translations, &settings)
        .unwrap()
}

/// How dark the darkest place of an area is, from 0 for paper to 255, and a sum of all of it. In points.
fn ink(content: &[u8], page: u32, area: PageBox) -> (u8, u64) {
    let png = PdfReader.picture(content, page).unwrap().png().unwrap();
    let mut picture = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; picture.output_buffer_size().unwrap()];
    let info = picture.next_frame(&mut pixels).unwrap();
    let (width, height) = (info.width as usize, info.height as usize);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "pixels"
    )]
    let pixel = |points: f64| (points * height as f64 / 560.0) as usize;
    let rows = pixel(area.y)..pixel(area.y + area.height);
    let dark = rows.flat_map(|y| {
        let row = 3 * width * y;
        &pixels[row + 3 * pixel(area.x)..row + 3 * pixel(area.x + area.width)]
    });
    let dark: Vec<u8> = dark.map(|value| 255 - value).collect();
    (
        dark.iter().copied().max().unwrap(),
        dark.iter().map(|&value| u64::from(value)).sum(),
    )
}

fn area(x: f64, y: f64, width: f64, height: f64) -> PageBox {
    PageBox {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn a_translation_stands_in_place_of_the_words_and_the_rest_of_the_picture_is_as_it_was() {
    let written = translated(recognised(), |text| {
        if text.len() < 25 {
            "Kurz".into()
        } else {
            "Ein Satz.".into()
        }
    });

    assert_eq!(written.notes, []);
    // Behind the short words on the level page and on the crooked one there is clean paper.
    for page in [1, 2] {
        let rest_of_title = area(130.0, 50.0, 200.0, 45.0);
        assert!(ink(SCAN, page, rest_of_title).0 > 200);
        assert!(
            ink(&written.content, page, rest_of_title).0 < 20,
            "page {page}"
        );
        assert!(ink(&written.content, page, area(55.0, 60.0, 60.0, 30.0)).0 > 200);
    }
    let chart = area(65.0, 340.0, 250.0, 98.0);
    assert_eq!(ink(&written.content, 1, chart), ink(SCAN, 1, chart));
    // The translation is real text, and the hidden words are gone.
    let content = lopdf::Document::load_mem(&written.content).unwrap();
    let hidden = |content: &lopdf::Document| content.extract_text(&[2]).unwrap().contains("shlp");
    assert!(hidden(&lopdf::Document::load_mem(SCAN).unwrap()));
    assert!(!hidden(&content));
    let texts = support::small_pdfs::found(&written.content);
    let short = texts.iter().filter(|text| text.ends_with("Kurz"));
    assert_eq!(short.count(), 3, "{texts:?}");
}

#[test]
fn pages_and_words_that_were_not_read_are_told() {
    let mut lines = lines(1);
    let mut up = lines.pop().unwrap();
    let [left, right] = [up.corners[0][0], up.corners[1][0]];
    up.corners = [[left, 0.83], [left, 0.6], [right, 0.6], [right, 0.83]];
    lines.push(up);
    let recognised = RecognisedPages::from([(1, page_1(&lines))]);

    let written = translated(recognised, str::to_owned);

    let notes: Vec<(String, &str)> = written
        .notes
        .iter()
        .filter(|note| note.kept_original)
        .map(|note| (note.places[0].to_string(), note.reason.as_str()))
        .collect();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].0.starts_with("page 1"));
    assert_eq!(notes[1].0, "page 2");
    assert_eq!(
        notes[1].1,
        "The page is a picture, and its words could not be read."
    );
}

#[test]
fn a_page_that_there_is_not_has_no_picture() {
    for page in [0, 4] {
        assert!(PdfReader.picture(SCAN, page).is_err());
    }
}
