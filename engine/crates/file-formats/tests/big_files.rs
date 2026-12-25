//! Large and hostile files are read and written in seconds. Each shape here once took, or could take,
//! time that grew with the square of its size; at these sizes that is minutes, and linear work is well
//! under a second. The bound is generous so that a busy machine does not fail it.

mod support;

use std::time::{Duration, Instant};

use document_model::{MarkedText, Piece};
use file_formats::{
    FileProblem, IDocumentReader, IDocumentWriter, LARGEST_NUMBER_OF_PIECES, MarkdownReader,
    MarkdownWriter, Translations, WritingSettings,
};
use stand_in_translators::StandInTranslator;

const LIMIT: Duration = Duration::from_secs(20);
const TIMES: usize = 40_000;

/// Reads a document, translates it and writes it, in time. Returns how many texts kept their original.
fn round_trip(name: &str, document: &str, translate: impl Fn(&MarkedText) -> MarkedText) -> usize {
    let started = Instant::now();
    let kept = match MarkdownReader.read(document.as_bytes()) {
        Err(FileProblem::NothingToTranslate) => 0,
        read => {
            let elements = read.unwrap_or_else(|problem| panic!("{name}: {problem}"));
            let translations: Translations = support::to_translate(&elements)
                .map(|element| (element.id.clone(), translate(support::text_of(element))))
                .collect();
            let written = MarkdownWriter
                .write(
                    document.as_bytes(),
                    elements,
                    &translations,
                    &WritingSettings::default(),
                )
                .unwrap_or_else(|problem| panic!("{name}: {problem}"));
            written
                .notes
                .iter()
                .filter(|note| note.kept_original)
                .count()
        }
    };
    let elapsed = started.elapsed();
    assert!(elapsed < LIMIT, "{name} took {elapsed:?}");
    kept
}

fn well_behaved(text: &MarkedText) -> MarkedText {
    StandInTranslator::WellBehaved.translate(text, 0)
}

#[test]
fn a_large_ordinary_file_is_read_and_written_in_time() {
    let readme = include_str!("fixtures/ripgrep-16.0.0-README.md");
    let large = format!("{readme}\n").repeat(100);
    assert!(large.len() > 2_000_000);

    assert_eq!(round_trip("large", &large, well_behaved), 0);
}

#[test]
fn of_many_texts_only_those_that_spoil_the_layout_keep_their_original() {
    // A line with only `|` ends a table. Joined to the line after it, it would be a row of the table.
    let document = "good words\n\n|a|\n|-|\n|\nbc de\n\n".repeat(5_000);

    assert_eq!(
        round_trip("spoiled layouts", &document, well_behaved),
        5_000
    );
}

#[test]
fn deep_nesting_is_read_and_written_in_time() {
    let deep = 10_000;
    for (name, document) in [
        ("quotes", format!("{}a\n", ">".repeat(deep))),
        ("lists", format!("{}a\n", "- ".repeat(deep))),
        (
            "brackets",
            format!("{}a{}\n", "[".repeat(deep), "]".repeat(deep)),
        ),
        (
            "pictures",
            format!("{}a{}\n", "![".repeat(deep), "](u)".repeat(deep)),
        ),
        (
            "emphasis",
            format!("{}a{}\n", "*_".repeat(deep), "_*".repeat(deep)),
        ),
    ] {
        assert_eq!(round_trip(name, &document, well_behaved), 0, "{name}");
    }
}

#[test]
fn a_text_with_tens_of_thousands_of_anything_is_written_in_time() {
    let definitions: String = (0..4_000).map(|i| format!("[d{i}]: x\n")).collect();
    for (name, document) in [
        ("links", "[a](u) ".repeat(TIMES)),
        (
            "shortcut links",
            format!("{}\n\n[a]: u\n", "[a] ".repeat(TIMES)),
        ),
        (
            "brackets and definitions",
            format!("{}\n\n{definitions}", "[z ".repeat(TIMES)),
        ),
        ("brackets", format!("a {}\n", "[".repeat(TIMES))),
        ("stars", "*a ".repeat(TIMES)),
        ("full stops", "a. ".repeat(TIMES)),
        ("backticks", format!("a{}\n", "`".repeat(TIMES))),
        ("angles", format!("a{}\n", "<".repeat(TIMES))),
        ("hashes", format!("a {}\n", "#".repeat(TIMES * 4))),
        ("quote signs", format!("a\\\n{}\n", "\\>".repeat(TIMES * 4))),
        ("addresses", "a www.a.com ".repeat(TIMES)),
        (
            "brackets after an address",
            format!("a www.a.bc{}\n", ")".repeat(TIMES)),
        ),
        (
            "table cells",
            format!("{}|\n{}|\n", "|a".repeat(TIMES), "|-".repeat(TIMES)),
        ),
    ] {
        round_trip(name, &document, well_behaved);
    }
}

#[test]
fn a_long_heading_is_not_copied_onto_every_text_under_it() {
    let document = format!("# {}\n\n{}", "word ".repeat(TIMES), "a\n\n".repeat(TIMES));
    let elements = MarkdownReader.read(document.as_bytes()).unwrap();

    let longest = elements
        .iter()
        .flat_map(|element| &element.places)
        .filter_map(|place| match &place.location {
            document_model::Location::Body { heading, .. } => heading.as_deref(),
            _ => None,
        })
        .map(str::len)
        .max();

    assert!(longest.is_some_and(|length| length <= 800), "{longest:?}");
}

#[test]
fn a_translation_that_empties_every_pair_of_formatting_is_written_in_time() {
    let document = "a **b** ".repeat(TIMES);

    round_trip("emptied bold", &document, |text| {
        let mut inside = false;
        let pieces: Vec<Piece> = text
            .pieces()
            .iter()
            .filter_map(|piece| match piece {
                Piece::Start(_) => {
                    inside = true;
                    Some(piece.clone())
                }
                Piece::End(_) => {
                    inside = false;
                    Some(piece.clone())
                }
                _ => (!inside).then(|| piece.clone()),
            })
            .collect();
        pieces.into()
    });
}

#[test]
fn many_headings_of_the_same_name_and_links_to_them_are_written_in_time() {
    let document = format!(
        "{}{}",
        "# a\n\n".repeat(TIMES),
        "[x](#a-9)\n\n".repeat(TIMES)
    );

    assert_eq!(round_trip("headings", &document, well_behaved), 0);
}

#[test]
fn what_is_looked_up_for_github_is_found_in_time() {
    for (name, document) in [
        // A `"` ends an address here and not for GitHub, and between words of Chinese there is no space.
        ("glued addresses", "http://a.b\"x".repeat(TIMES)),
        ("addresses without a space", "看http://a.b。".repeat(TIMES)),
        (
            "footnote signs never closed",
            format!("a[^n] {}\n\n[^n]: x\n", "\\[^".repeat(TIMES * 4)),
        ),
        (
            "table cells on one long line",
            format!(
                "{}|\n{}|\n{}|\n",
                "|a".repeat(TIMES),
                "|-".repeat(TIMES),
                "|b".repeat(TIMES)
            ),
        ),
    ] {
        round_trip(name, &document, well_behaved);
    }
}

#[test]
fn much_html_and_many_titles_are_read_and_written_in_time() {
    let links: String = (0..TIMES * 2).map(|i| format!("[a][d{i}]\n\n")).collect();
    let titled: String = (0..TIMES * 2)
        .map(|i| format!("[d{i}]: u \"t{i}\"\n"))
        .collect();
    for (name, document) in [
        (
            "code in a block of HTML",
            format!("<div>\n{}</div>\n", "<code>x</code> word\n".repeat(TIMES)),
        ),
        (
            "names of emoji in HTML",
            format!("<p>{}word</p>\n", ":a: ".repeat(TIMES * 16)),
        ),
        (
            "references that never end",
            format!("<p>{} word</p>\n", "&".repeat(TIMES * 16)),
        ),
        (
            "tags closed that were never opened",
            format!(
                "a {}{}\n",
                "<b> ".repeat(TIMES * 2),
                "</i> ".repeat(TIMES * 2)
            ),
        ),
        ("titles of reference links", format!("{links}{titled}")),
        ("prices", format!("{}\n", "US$5/$6 ($7) ".repeat(TIMES))),
        (
            "prices that only the last sign ends",
            format!("{}a$5\n", "$5 ".repeat(TIMES * 2)),
        ),
    ] {
        round_trip(name, &document, well_behaved);
    }
}

#[test]
fn bare_addresses_and_lone_signs_count_as_pieces_as_marks_do() {
    // All on one line, as a line end is a piece itself. None of these is written with markup of its own,
    // and each costs memory like a mark.
    for words in [
        "see a@b.cd ",
        "see www.a.bc ",
        "see [ here ",
        "see ] here ",
        "see[^n] ",
        "see* ",
        "see_ ",
        "see< ",
        "see~ ",
    ] {
        let many = words.repeat(LARGEST_NUMBER_OF_PIECES + 1);

        assert_eq!(
            MarkdownReader.read(many.as_bytes()),
            Err(FileProblem::TooManyPieces),
            "{words:?}"
        );
    }
}

#[test]
fn a_translation_that_adds_pieces_to_a_file_at_the_limit_is_still_written() {
    // A paragraph is one piece. Each translation brings brackets with it, which are pieces in what is read
    // back, though not in the original.
    let document = "words\n\n".repeat(LARGEST_NUMBER_OF_PIECES - 1);
    let elements = MarkdownReader.read(document.as_bytes()).unwrap();
    // So many that what is read back has several times the pieces of the original.
    let translations: Translations = elements
        .iter()
        .map(|element| {
            let words = vec![Piece::Text("a [b] [c] d".into())];
            (element.id.clone(), words.into())
        })
        .collect();

    let started = Instant::now();
    let written = MarkdownWriter
        .write(
            document.as_bytes(),
            elements,
            &translations,
            &WritingSettings::default(),
        )
        .unwrap();

    assert!(started.elapsed() < LIMIT, "{:?}", started.elapsed());
    assert_eq!(written.notes, []);
}
