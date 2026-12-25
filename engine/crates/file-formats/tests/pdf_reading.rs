//! What is found in a PDF: paragraphs, headings, tables, links and formulas as someone who reads the page
//! would name them.

#![allow(clippy::panic, clippy::unwrap_used)]

mod support;

use document_model::Policy;
use file_formats::{FileProblem, IDocumentReader, PdfReader};
use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
use lopdf::{EncryptionState, EncryptionVersion, Permissions, dictionary};
use std::sync::Arc;
use support::small_pdfs::{SmallPage, document, file, found, read};

#[track_caller]
fn problem(content: &[u8]) -> FileProblem {
    match PdfReader.read(content) {
        Ok(_) => panic!("the file was read"),
        Err(problem) => problem,
    }
}

const FIRST: [&str; 3] = [
    "Deeper networks are more difficult to train than others, which is a prob-",
    "lem we look at in this short paper, and for which we have an answer that",
    "is simple.",
];

#[test]
fn lines_become_paragraphs_and_words_cut_at_a_line_end_are_whole_again() {
    let page = SmallPage::default()
        .words("F2", 16, 40, 50, "Learning in depth")
        .paragraph(40, 90, &FIRST)
        .paragraph(
            40,
            150,
            &[
                "This is the second paragraph of the page, and it is a short one of only",
                "two lines.",
            ],
        );

    let second =
        "This is the second paragraph of the page, and it is a short one of only two lines.";
    let first = "Deeper networks are more difficult to train than others, which is a problem we look at in this \
                 short paper, and for which we have an answer that is simple.";
    let expected = [
        "title: Learning in depth".to_owned(),
        format!("text: {first}"),
        format!("text: {second}"),
    ];
    assert_eq!(found(&file(&[page])), expected);
}

/// Lines as far apart as asked, the first one set in.
fn spaced(page: SmallPage, from: i64, spacing: i64, lines: &[&str]) -> SmallPage {
    lines.iter().enumerate().fold(page, |page, (at, line)| {
        let down = from + spacing * i64::try_from(at).unwrap();
        page.words("F1", 10, if at == 0 { 60 } else { 40 }, down, line)
    })
}

#[test]
fn lines_set_far_apart_are_still_one_paragraph() {
    let first = [
        "The committee met in March to consider whether the harbour should be",
        "deepened before the winter, and several of its members had asked for an",
        "estimate of the cost.",
    ];
    let second = [
        "Neither plan was accepted at once, since the owners of the small boats",
        "would have lost their moorings for most of the year, and had said so in",
        "a letter.",
    ];
    for spacing in [12, 18, 24, 34] {
        let page = spaced(SmallPage::default(), 60, spacing, &first);
        let page = spaced(page, 60 + 3 * spacing, spacing, &second);
        let expected = [
            format!("text: {}", first.join(" ")),
            format!("text: {}", second.join(" ")),
        ];
        assert_eq!(found(&file(&[page])), expected, "{spacing} apart");
    }
}

#[test]
fn a_page_may_have_two_line_spacings() {
    let close = [
        "This summary is set with its lines close to one another, as it often is",
        "in a manuscript, where only the text that follows it is set far apart so",
        "that a reader can write between its lines, which was once done by hand",
        "and is still asked for by many journals and by most of the universities",
        "that take a thesis.",
    ];
    let far = [
        "The committee met in March to consider whether the harbour should be",
        "deepened before the winter, and several of its members had asked for an",
        "estimate of the cost, which nobody was able to give them on that day in",
        "March.",
    ];
    let page = spaced(SmallPage::default(), 60, 12, &close);
    let page = spaced(page, 160, 26, &far);
    let expected = [
        format!("text: {}", close.join(" ")),
        format!("text: {}", far.join(" ")),
    ];
    assert_eq!(found(&file(&[page])), expected);
}

#[test]
fn a_line_that_begins_with_a_dash_goes_on_with_its_sentence() {
    let lines = [
        "The words that people use for a chance are open to more than one reading",
        "- and a reader rarely knows which one was meant - so that a number is the",
        "better choice.",
    ];
    let page = SmallPage::default().paragraph(40, 60, &lines);
    assert_eq!(
        found(&file(&[page])),
        [format!("text: {}", lines.join(" "))]
    );

    let items = ["- the state of the walls;", "- the cost of the work."];
    let page = SmallPage::default().paragraph(40, 60, &items);
    assert_eq!(found(&file(&[page])).len(), 2);
}

#[test]
fn an_accent_over_a_letter_is_no_column_of_its_own() {
    let lines = [
        "The number of states is not known, and the estimate N of it grows with",
        "the length of the series, so that N is mostly larger than it should be",
        "in the end.",
    ];
    let page = SmallPage::default()
        .paragraph(40, 60, &lines)
        .words("F1", 10, 186, 69, "^");
    let texts = found(&file(&[page]));
    let whole = format!("text: {}", lines.join(" "));
    assert!(texts.contains(&whole), "{texts:?}");
}

#[test]
fn short_lines_set_far_apart_stay_by_themselves() {
    let page = ["Name of the owner", "Name of the boat", "Length in metres"]
        .iter()
        .zip([60, 90, 120])
        .fold(SmallPage::default(), |page, (line, down)| {
            page.words("F1", 10, 40, down, line)
        });
    assert_eq!(found(&file(&[page])).len(), 3);
}

#[test]
fn each_footnote_and_each_line_of_contents_is_a_text_of_its_own() {
    let notes = [
        "Hunt, a book, p. 171.",
        "The same, p. 184.",
        "The same, p. 190.",
    ];
    let page = notes
        .iter()
        .zip(1i64..)
        .fold(SmallPage::default(), |page, (note, number)| {
            let down = 300 + 14 * number;
            page.words("F1", 6, 40, down - 4, &number.to_string())
                .words("F1", 10, 45, down, note)
        });
    let found_notes = found(&file(&[page]));
    assert_eq!(found_notes.len(), 3, "{found_notes:?}");

    let contents = [
        "The first chapter, on the harbour ................................ 3",
        "The second chapter, on the boats ................................. 9",
        "The third chapter, on the owners ................................ 14",
        "The fourth chapter, on the winter ............................... 21",
    ];
    for spacing in [14, 26] {
        let page = contents
            .iter()
            .zip(1i64..)
            .fold(SmallPage::default(), |page, (line, number)| {
                page.words("F1", 10, 40, 60 + spacing * number, line)
            });
        assert_eq!(found(&file(&[page])).len(), 4, "{spacing} apart");
    }
}

#[test]
fn two_columns_are_read_one_after_the_other() {
    let left = [
        "The left column has some",
        "lines of its own that end",
        "here.",
    ];
    let right = [
        "The right column begins",
        "beside it and goes on for",
        "some lines too.",
    ];
    let page = SmallPage::default()
        .paragraph(40, 60, &left)
        .paragraph(220, 60, &right);
    let expected = [
        "text: The left column has some lines of its own that end here.",
        "text: The right column begins beside it and goes on for some lines too.",
    ];
    assert_eq!(found(&file(&[page])), expected);
}

#[test]
fn a_paragraph_that_runs_over_the_page_is_one_text() {
    let first = [
        "This paragraph begins at the end of a page that is full of other words and",
        "goes on with just as many words in its second line, the last of which is on the",
    ];
    let pages = [
        SmallPage::default().paragraph(40, 540, &first),
        SmallPage::default().paragraph(40, 60, &["next page, where it ends."]),
    ];
    let content = file(&pages);
    let expected = "text: This paragraph begins at the end of a page that is full of other words and goes on with \
                    just as many words in its second line, the last of which is on the next page, where it ends.";
    assert_eq!(found(&content), [expected]);
    assert_eq!(read(&content)[0].places.len(), 2);
}

#[test]
fn bold_words_links_and_formulas_have_marks() {
    let page = SmallPage::default()
        .words("F1", 10, 40, 60, "We call this the")
        .words("F2", 10, 110, 60, "residual function")
        .words("F1", 10, 190, 60, "of the block, see the full text here.")
        .words("F1", 10, 40, 72, "It is written as")
        .words("F5", 10, 105, 72, "f = a + b")
        .words("F1", 10, 150, 72, "in all of the parts that follow it.")
        .link([274, 50, 308, 63], "https://example.com");
    let found = found(&file(&[page]));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("{+1 bold}residual function{-1}"),
        "{found:?}"
    );
    assert!(found[0].contains("link}full text"), "{found:?}");
    assert!(
        found[0].contains("written as {3 formula} in all"),
        "{found:?}"
    );
}

#[test]
fn cells_of_a_table_are_texts_of_their_own_and_numbers_are_none() {
    let mut page = SmallPage::default();
    let rows = [
        ["Method", "Error rate", "Depth"],
        ["Plain network", "28.5", "34"],
        ["Residual network", "25.0", "34"],
    ];
    for (row, y) in rows.iter().zip((100_i64..).step_by(14)) {
        for (cell, x) in row.iter().zip([60, 180, 280]) {
            page = page.words("F1", 10, x, y, cell);
        }
    }
    for y in [88, 104, 134] {
        page = page.drawn(&format!("55 {} m 330 {} l S", 600 - y, 600 - y));
    }
    // Column by column.
    let expected = [
        "Method",
        "Plain network",
        "Residual network",
        "Error rate",
        "Depth",
    ];
    let expected = expected.map(|cell| format!("table cell: {cell}"));
    assert_eq!(found(&file(&[page])), expected);
}

#[test]
fn the_list_of_references_stays_as_it_is() {
    let page = SmallPage::default()
        .paragraph(40, 60, &["The method is that of an earlier paper [1]."])
        .words("F2", 14, 40, 100, "References")
        .paragraph(
            40,
            120,
            &["[1] A. Writer. A paper about methods. In Proceedings, 2015."],
        );
    let texts = read(&file(&[page]));
    let kept = texts
        .iter()
        .filter(|element| element.policy == Policy::KeepAsIs)
        .count();
    assert_eq!((texts.len(), kept), (3, 1));
}

#[test]
fn a_file_that_cannot_be_translated_says_why() {
    let words = file(&[SmallPage::default().paragraph(40, 60, &["Some words."])]);
    assert_eq!(
        PdfReader.recognise(b"PK\x03\x04"),
        Err(FileProblem::DamagedPdf)
    );
    assert_eq!(problem(&words[..40]), FileProblem::DamagedPdf);
    assert_eq!(
        problem(&file(&[SmallPage::default()])),
        FileProblem::NothingToTranslate
    );
    assert_eq!(
        problem(&file(&[SmallPage::default().paragraph(
            40,
            60,
            &["12.5 %"]
        )])),
        FileProblem::NothingToTranslate
    );

    let scan = SmallPage::default().drawn("q 400 0 0 600 0 0 cm /Picture Do Q");
    assert_eq!(
        problem(&file(std::slice::from_ref(&scan))),
        FileProblem::ScannedPdf
    );
    // Many scanners lay the words they have made out over the picture, where nobody sees them.
    let with_hidden_words =
        scan.drawn("3 Tr")
            .paragraph(40, 60, &["Some words that a scanner has read."]);
    assert_eq!(
        problem(&file(&[with_hidden_words])),
        FileProblem::ScannedPdf
    );
}

#[test]
fn a_file_with_a_password_says_so() {
    let mut locked = document(&[SmallPage::default().paragraph(40, 60, &["Some words."])]);
    let id = lopdf::Object::string_literal("0123456789abcdef");
    locked.trailer.set("ID", vec![id.clone(), id]);
    let secrets = dictionary! {
        "Filter" => "Standard", "V" => 1, "R" => 2, "P" => -4,
        "O" => lopdf::Object::string_literal(vec![1_u8; 32]), "U" => lopdf::Object::string_literal(vec![2_u8; 32]),
    };
    let secrets = locked.add_object(secrets);
    locked.trailer.set("Encrypt", secrets);
    let mut content = Vec::new();
    locked.save_to(&mut content).unwrap();
    assert_eq!(problem(&content), FileProblem::PasswordNeeded);
}

/// As by programs that forbid changes: the file is encrypted, and `password` opens it.
fn encrypted(password: &str, is_new: bool) -> Vec<u8> {
    let page = SmallPage::default().paragraph(40, 60, &["Some words."]);
    let mut locked = document(&[page]);
    let id = lopdf::Object::string_literal("0123456789abcdef");
    locked.trailer.set("ID", vec![id.clone(), id]);
    let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
    let version = if is_new {
        EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters: [(b"StdCF".to_vec(), filter)].into(),
            file_encryption_key: &[7; 32],
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: password,
            permissions: Permissions::PRINTABLE,
        }
    } else {
        EncryptionVersion::V2 {
            document: &locked,
            owner_password: "owner",
            user_password: password,
            key_length: 128,
            permissions: Permissions::PRINTABLE,
        }
    };
    let state = EncryptionState::try_from(version).unwrap();
    locked.encrypt(&state).unwrap();
    let mut content = Vec::new();
    locked.save_to(&mut content).unwrap();
    content
}

#[test]
fn a_protected_file_that_opens_without_a_password_is_read() {
    for is_new in [false, true] {
        assert_eq!(found(&encrypted("", is_new)), ["text: Some words."]);
        let locked = encrypted("secret", is_new);
        assert_eq!(problem(&locked), FileProblem::PasswordNeeded);
    }
}

#[test]
fn hebrew_is_read_from_the_right() {
    let first = [
        "הוועדה התכנסה בחודש מרץ כדי לדון בשאלה אם להעמיק את הנמל לפני",
        "החורף (במחיר של 95 אלף), וכמה מחבריה ביקשו לדעת מה יהיה המחיר",
        "של העבודה.",
    ];
    let second = [
        "אף הצעה לא התקבלה מיד, כי בעלי הסירות הקטנות היו מאבדים את מקום",
        "העגינה שלהם.",
    ];
    let page = SmallPage::default()
        .hebrew(440, 60, &first)
        .hebrew(440, 120, &second);
    let expected = [
        format!("text: {}", first.join(" ")),
        format!("text: {}", second.join(" ")),
    ];
    assert_eq!(found(&file(&[page])), expected);
}

#[test]
fn a_page_within_a_form_is_read_as_any_other() {
    let page = SmallPage::default().paragraph(40, 90, &FIRST);
    let plain = found(&file(std::slice::from_ref(&page)));
    let wrapped = SmallPage {
        within_a_form: Some((400, dictionary! {})),
        ..page
    };
    assert_eq!(found(&file(&[wrapped])), plain);
}

#[test]
fn a_damaged_file_never_brings_the_program_down() {
    let page = SmallPage::default()
        .words("F2", 16, 40, 50, "Learning in depth")
        .paragraph(40, 90, &FIRST)
        .drawn("q 100 0 0 50 40 300 cm /Picture Do Q q 1 0 0 1 200 300 cm /Figure Do Q")
        .link([40, 80, 100, 92], "https://example.com");
    let whole = file(&[page.clone(), page]);
    let mut random = stand_in_translators::SeededRandom::new(9);
    for _ in 0..400 {
        let mut content = whole.clone();
        if random.below(4) == 0 {
            content.truncate(random.below(whole.len()));
        }
        for _ in 0..=random.below(6) {
            if let Some(byte) = (!content.is_empty()).then(|| random.below(content.len())) {
                content[byte] = u8::try_from(random.below(256)).unwrap();
            }
        }
        // Either texts or a problem.
        let _ = PdfReader.read(&content);
    }
}
