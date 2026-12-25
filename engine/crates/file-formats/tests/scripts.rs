//! Translations in scripts whose letters carry signs, in scripts written without spaces, and with emoji of
//! several code points: what is inside each mark comes back exactly, and links to headings lead there.
#![allow(clippy::unwrap_used, clippy::panic)]

mod support;

use document_model::{Element, MarkedText, Piece, Policy};
use file_formats::{
    FileProblem, IDocumentReader, IDocumentWriter, MarkdownReader, MarkdownWriter, Translations,
    WritingSettings,
};
use stand_in_translators::SeededRandom;
use support::made_up::document;
use support::{text_of, to_translate, translated};

const SCRIPTS: &[(&str, &[&str])] = &[
    ("Tamil", &["நிறுவல்", "க்கு", "தமிழ்", "பக்கம்"]),
    ("Telugu", &["చేయడం్", "లో", "తెలుగు", "పేజీ"]),
    ("Burmese", &["ထည့်သွင်းခြင်း်", "အတွက်", "မြန်မာ"]),
    ("Hindi", &["स्थापना", "के", "हिन्दी", "क्\u{200d}ष"]),
    ("Bengali", &["ইনস্টল্", "এর", "বাংলা"]),
    ("Thai", &["การติดตั้ง", "นี้", "ภาษา"]),
    ("Khmer", &["ដំឡើង", "នេះ", "ខ្មែរ"]),
    ("Arabic", &["تثبيتٌ", "هنا", "الْعَرَبِيَّةُ"]),
    ("Hebrew", &["הַתְקָנָה", "כָּאן", "עִבְרִית"]),
    // The last as its letters apart, which are shown as syllables.
    (
        "Korean",
        &[
            "설치하기",
            "여기",
            "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}",
        ],
    ),
    ("emoji", &["a👨‍👩‍👧b", "c🇫🇷d", "e👍🏽f", "g❤️h", "i1️⃣j", "k🏳️‍🌈l"]),
];

/// Each run of letters of the text becomes a word of the script. Everything else stays.
fn in_script(text: &MarkedText, words: &[&str], random: &mut SeededRandom) -> MarkedText {
    let pieces: Vec<Piece> = text
        .pieces()
        .iter()
        .map(|piece| {
            let Piece::Text(old) = piece else {
                return piece.clone();
            };
            let mut new = String::new();
            let mut in_word = false;
            for c in old.chars() {
                if !c.is_alphabetic() {
                    new.push(c);
                } else if !in_word {
                    new.push_str(words[random.below(words.len())]);
                }
                in_word = c.is_alphabetic();
            }
            Piece::Text(new)
        })
        .collect();
    pieces.into()
}

/// For each mark, in the order in which they begin: its kind and the words inside it, without the spaces
/// and punctuation at their ends, which may move in or out.
fn inside_marks(text: &MarkedText) -> Vec<(String, String)> {
    let mut marks: Vec<(String, String)> = Vec::new();
    let mut open = Vec::new();
    for piece in text.pieces() {
        match piece {
            Piece::Start(mark) => {
                open.push(marks.len());
                marks.push((mark.kind.name().into(), String::new()));
            }
            Piece::End(_) => {
                open.pop();
            }
            Piece::Single(mark) => marks.push((mark.kind.name().into(), String::new())),
            Piece::Text(words) => {
                for &at in &open {
                    marks[at].1.push_str(words);
                }
            }
        }
    }
    let outer =
        |c: char| c.is_whitespace() || c.is_ascii_punctuation() || "“”—。、！？".contains(c);
    for (_, inside) in &mut marks {
        *inside = inside.trim_matches(outer).into();
    }
    marks
}

fn read(document: &str) -> Option<Vec<Element>> {
    match MarkdownReader.read(document.as_bytes()) {
        Err(FileProblem::NothingToTranslate) => None,
        elements => Some(elements.unwrap()),
    }
}

/// Translates the document into the script, reads it back and compares. Returns how many texts were read
/// back and how many were kept as they were.
fn round_trip(document: &str, words: &[&str], seed: u64) -> (usize, usize) {
    let Some(elements) = read(document) else {
        return (0, 0);
    };
    let mut random = SeededRandom::new(seed);
    let translations: Translations = to_translate(&elements)
        .map(|element| {
            let text = in_script(text_of(element), words, &mut random);
            (element.id.clone(), text)
        })
        .collect();
    let written = MarkdownWriter
        .write(
            document.as_bytes(),
            elements.clone(),
            &translations,
            &WritingSettings::default(),
        )
        .unwrap();
    let output = String::from_utf8(written.content).unwrap();
    let again = read(&output).unwrap_or_default();
    assert_eq!(again.len(), elements.len(), "{document:?}\n{output:?}");

    let (mut compared, mut kept) = (0, 0);
    for (element, read_back) in elements.iter().zip(&again) {
        if element.policy != Policy::Translate {
            continue;
        }
        if written.notes.iter().any(|note| note.element == element.id) {
            kept += 1;
            continue;
        }
        compared += 1;
        let wanted = &translations[&element.id];
        let found = text_of(read_back);
        let context = || format!("seed {seed}\n{document:?}\n{output:?}");
        assert_eq!(inside_marks(found), inside_marks(wanted), "{}", context());
        let without_spaces = |text: &MarkedText| text.plain_text().replace(char::is_whitespace, "");
        assert_eq!(
            without_spaces(found),
            without_spaces(wanted),
            "{}",
            context()
        );
    }
    (compared, kept)
}

#[test]
fn what_is_inside_each_mark_comes_back_exactly_in_every_script() {
    let fixture = include_str!("fixtures/ripgrep-16.0.0-README.md");
    for (name, words) in SCRIPTS {
        let (mut compared, mut kept) = round_trip(fixture, words, 0);
        for seed in 0..300 {
            let (more, more_kept) = round_trip(&document(seed), words, seed);
            (compared, kept) = (compared + more, kept + more_kept);
        }
        assert!(
            compared > 1_000 && kept * 20 < compared,
            "{name}: {compared} compared, {kept} kept"
        );
    }
}

#[test]
fn a_sign_of_a_script_at_the_end_of_a_word_stays_inside_its_formatting() {
    for (bold, rest) in [
        ("நிறுவல்", "க்கு"),
        ("చేయడం్", "లో"),
        ("ထည့်သွင်းခြင်း်", "အတွက်"),
        ("स्थापना", "के"),
        ("การติดตั้ง", "นี้"),
        ("ដំឡើង", "នេះ"),
        ("ইনস্টল্", "এর"),
        ("تثبيتٌ", "هنا"),
    ] {
        let translation = format!("y {{+1 bold}}{bold}{{-1}}{rest} x.");
        assert_eq!(
            translated("Use **Setup** now.\n", &[(1, &translation)]),
            format!("y **{bold}**{rest} x.\n")
        );
    }
}

#[test]
fn punctuation_and_symbols_leave_formatting_by_whole_characters() {
    // Against a letter outside, a symbol just inside would undo the formatting, so it moves out.
    for (translation, written) in [
        ("a{+1 bold}👨‍👩‍👧 x{-1}", "a👨‍👩‍👧 **x**"),
        ("a{+1 bold}👍🏽x{-1}", "a👍🏽**x**"),
        ("a{+1 bold}❤️ x{-1}", "a❤️ **x**"),
        ("{+1 bold}x 🇫🇷{-1}a", "**x** 🇫🇷a"),
        // A sign that shows nothing of its own ends this one, which may stay.
        ("{+1 bold}x ❤️{-1}a", "**x ❤️**a"),
    ] {
        assert_eq!(
            translated("a **b**\n", &[(1, translation)]),
            format!("{written}\n")
        );
    }
}

#[test]
fn formatting_never_begins_or_ends_inside_a_character() {
    // The translator has cut between a letter and what belongs to it.
    for (translation, written) in [
        ("a {+1 bold}நிறுவல{-1}்க்கு c", "a **நிறுவல்**க்கு c"),
        ("பக்கம{+1 bold}் x{-1} c", "பக்கம் **x** c"),
        ("a {+1 bold}👨{-1}\u{200d}👩 c", "a **👨\u{200d}👩** c"),
        (
            "a {+1 bold}\u{1112}{-1}\u{1161}\u{11ab} c",
            "a **\u{1112}\u{1161}\u{11ab}** c",
        ),
        ("a {+1 bold}👨\u{200d}{-1}👩 c", "a **👨\u{200d}👩** c"),
    ] {
        assert_eq!(
            translated("a **b** c\n", &[(1, translation)]),
            format!("{written}\n")
        );
    }
}

#[test]
fn links_to_headings_in_other_scripts_lead_there() {
    for (name, words) in SCRIPTS {
        let original = "# One two three\n\n[there](#one-two-three)\n";
        let elements = read(original).unwrap();
        let mut random = SeededRandom::new(1);
        let translations: Translations = elements
            .iter()
            .map(|element| {
                let text = in_script(text_of(element), words, &mut random);
                (element.id.clone(), text)
            })
            .collect();

        let written = MarkdownWriter
            .write(
                original.as_bytes(),
                elements,
                &translations,
                &WritingSettings::default(),
            )
            .unwrap();

        let output = String::from_utf8(written.content).unwrap();
        let heading = output.lines().next().unwrap().trim_start_matches("# ");
        // The id that GitHub's renderer, as comrak has it, gives the new heading.
        let id = comrak::Anchorizer::new().anchorize(heading);
        assert!(output.contains(&format!("](#{id})")), "{name}: {output}");
    }
}
