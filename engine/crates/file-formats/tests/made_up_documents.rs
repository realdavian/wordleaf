//! Thousands of documents put together by chance, held to the same three rules as real files.

mod support;

use std::time::Instant;

use stand_in_translators::StandInTranslator;
use support::made_up::document;
use support::oracle::translate_with;

const DOCUMENTS: u64 = 2500;

/// The most texts that a well-behaved translation may leave as they were. Chance puts together what people
/// hardly write, such as a stray `*` touching emphasis, where no writing of new words reads back as meant.
const MOST_LEFT_BY_A_GOOD_TRANSLATION: usize = 20;

/// And the most that may be kept because GitHub reads their lines otherwise than we do. Chance writes a
/// link around a footnote's sign, or one right after it, far more often than people do.
const MOST_KEPT_FOR_GITHUB: usize = 170;

#[test]
fn made_up_documents_hold_to_all_three_rules() {
    let started = Instant::now();
    let threads = std::thread::available_parallelism().map_or(1, |count| count.get().min(4)) as u64;
    let (left, for_github, kept_originals) = std::thread::scope(|scope| {
        let parts: Vec<_> = (0..threads)
            .map(|part| {
                scope.spawn(move || {
                    let (mut left, mut for_github, mut kept) = (0, 0, 0);
                    for seed in (part..DOCUMENTS).step_by(threads as usize) {
                        let document = document(seed);
                        translate_with(&document, StandInTranslator::Unchanged, seed);
                        let (_, notes) =
                            translate_with(&document, StandInTranslator::WellBehaved, seed);
                        let otherwise = notes
                            .iter()
                            .filter(|note| note.reason.contains("cannot be read"))
                            .count();
                        for_github += otherwise;
                        left += notes.len() - otherwise;
                        let misbehaving = StandInTranslator::MISBEHAVING;
                        for turn in [seed, seed / 7 + 3] {
                            let translator = misbehaving[turn as usize % misbehaving.len()];
                            let (_, notes) = translate_with(&document, translator, seed);
                            kept += notes.iter().filter(|note| note.kept_original).count();
                        }
                    }
                    (left, for_github, kept)
                })
            })
            .collect();
        parts
            .into_iter()
            .map(|part| {
                part.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .fold((0, 0, 0), |sum, part| {
                (sum.0 + part.0, sum.1 + part.1, sum.2 + part.2)
            })
    });
    println!(
        "{DOCUMENTS} documents, each translated four times, in {:.1?}; {left} texts of the good \
         translation could not be written, and {for_github} were kept for GitHub's reading; misbehaving \
         translators had {kept_originals} texts kept as they were",
        started.elapsed()
    );
    assert!(left <= MOST_LEFT_BY_A_GOOD_TRANSLATION, "{left} texts left");
    assert!(
        for_github <= MOST_KEPT_FOR_GITHUB,
        "{for_github} texts kept"
    );
}

#[test]
fn the_documents_hold_every_sort_of_thing() {
    let all: String = (0..300).map(document).collect();

    for wanted in [
        "> - ",
        "- > ",
        "> > ",
        "| `a\\|b` |",
        "[![",
        "[^n1]",
        "[!NOTE]",
        "```sh",
        "水位",
        "مرحبا",
        "テキスト",
        "😀",
        "](#top)",
        "][ref",
        "\\\n",
        "  \n",
        "<kbd>",
        "===",
        "[ ] ",
        "$$",
    ] {
        assert!(all.contains(wanted), "{wanted:?}");
    }
}
