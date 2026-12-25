//! The three rules for a whole file: unchanged stays byte for byte, changed keeps its layout, and nothing
//! that a translator sends back can break it or lose something without a word.

mod support;

#[path = "support/small_files.rs"]
mod small_files;

use file_formats::{FileProblem, IDocumentReader, MarkdownReader};
use stand_in_translators::StandInTranslator;
use support::judge;
use support::oracle::translate_with;

use small_files::SMALL;

const RIPGREP: &str = include_str!("fixtures/ripgrep-16.0.0-README.md");

fn all() -> impl Iterator<Item = &'static str> {
    std::iter::once(RIPGREP).chain(SMALL.iter().copied())
}

#[test]
fn unchanged_texts_give_back_the_very_same_file() {
    for document in all() {
        translate_with(document, StandInTranslator::Unchanged, 0);
    }
}

#[test]
fn a_well_behaved_translation_changes_every_text_and_nothing_else() {
    for document in all() {
        let (_, notes) = translate_with(document, StandInTranslator::WellBehaved, 0);
        assert_eq!(notes, [], "{document}");
    }
}

#[test]
fn no_misbehaving_translator_breaks_a_file_or_loses_anything_without_a_word() {
    for translator in StandInTranslator::MISBEHAVING {
        for (number, document) in all().enumerate() {
            for seed in 0..20 {
                translate_with(document, translator, seed * 1000 + number as u64);
            }
        }
    }
}

#[test]
fn the_fixture_reads_as_expected() {
    let elements = MarkdownReader.read(RIPGREP.as_bytes()).unwrap();
    let words: Vec<String> = elements
        .iter()
        .map(|element| support::text_of(element).plain_text())
        .collect();

    for wanted in [
        "ripgrep (rg)",
        "Quick examples comparing tools",
        "Build status",
        "Tool",
    ] {
        assert!(words.iter().any(|text| text == wanted), "{wanted}");
    }
    assert!(!words.iter().any(|text| text.contains("cargo build")));
    assert_eq!(
        MarkdownReader.read(b"```\nonly code\n```\n"),
        Err(FileProblem::NothingToTranslate)
    );
}

/// A judge that saw nothing would pass everything.
#[test]
fn the_judge_sees_the_faults_it_is_there_for() {
    let new = |before, after| {
        let found = judge::new_tags(&judge::tags(before), &judge::tags(after));
        found.into_keys().collect::<Vec<_>>()
    };
    // GitHub takes the `\` into the address, and the `<div>` is left standing.
    assert_eq!(
        new("http://a.io/1&lt;div>", "http://a.io/1\\<div>"),
        ["div"]
    );
    assert_eq!(new("[@a@b.io](u)", "[@<a@b.io>](u)"), ["/a", "a"]);
    assert_eq!(new("a **b** c", "a **b** c *d*"), ["/em", "em"]);
    assert_eq!(judge::tags("**a** `b`"), judge::tags("`x` **y**"));
}

/// Work saved for a file is put back by the ids of its texts, which holds only while the reader reads the
/// file alike. If this fails, the reader now gives other texts or other ids than it did: raise its version,
/// and put the new pair here.
#[test]
fn a_change_in_what_is_read_comes_with_a_new_version() {
    let mut fingerprint = 0xcbf2_9ce4_8422_2325_u64;
    for document in all() {
        for element in MarkdownReader.read(document.as_bytes()).unwrap() {
            let text = support::written(support::text_of(&element));
            let line = format!("{}|{:?}|{text}\n", element.id.0, element.kind);
            // FNV-1a, which is the same on every machine and every version of Rust.
            for byte in line.bytes() {
                fingerprint = (fingerprint ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }

    assert_eq!(
        (MarkdownReader.version(), fingerprint),
        (5, 0xbd1f_c48d_1860_a7e3),
        "{fingerprint:#x}"
    );
}
