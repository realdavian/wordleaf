//! The stand-ins do what their names say.

use document_model::{Mark, MarkKind, MarkedText, Piece};
use stand_in_translators::{SeededRandom, StandInTranslator};

fn sentence() -> MarkedText {
    MarkedText::from(vec![
        Piece::Text("Water rises, 水位 ".into()),
        Piece::Start(Mark::new(1, MarkKind::BOLD)),
        Piece::Text("quickly".into()),
        Piece::End(1),
        Piece::Text(" in ".into()),
        Piece::Single(Mark::new(2, MarkKind::CODE)),
        Piece::Text(".".into()),
    ])
}

fn marks(text: &MarkedText) -> Vec<&Piece> {
    text.pieces()
        .iter()
        .filter(|piece| !matches!(piece, Piece::Text(_)))
        .collect()
}

fn letters(text: &MarkedText) -> usize {
    text.plain_text()
        .chars()
        .filter(|c| c.is_alphabetic())
        .count()
}

/// Whether `check` holds for the answer to some number.
fn some(translator: StandInTranslator, check: impl Fn(&MarkedText) -> bool) -> bool {
    (0..50).any(|number| check(&translator.translate(&sentence(), number)))
}

#[test]
fn the_unchanged_one_gives_back_what_it_got() {
    assert_eq!(
        StandInTranslator::Unchanged.translate(&sentence(), 7),
        sentence()
    );
}

#[test]
fn the_well_behaved_one_changes_every_letter_adds_a_third_and_keeps_the_marks() {
    let answer = StandInTranslator::WellBehaved.translate(&sentence(), 0);
    let words = answer.plain_text();

    assert!(!words.chars().any(|c| c.is_ascii_alphabetic()), "{words}");
    // A letter that is not one of a to z gets an accent after it.
    assert!(
        words.contains("水\u{301}") && words.contains("位\u{301}"),
        "{words}"
    );
    assert_eq!(marks(&answer), marks(&sentence()));
    let (before, after) = (letters(&sentence()), letters(&answer));
    assert!(
        after * 10 >= before * 12 && after * 10 <= before * 14,
        "{before} {after}"
    );
}

#[test]
fn the_same_text_and_number_give_the_same_answer() {
    for translator in StandInTranslator::MISBEHAVING {
        assert_eq!(
            translator.translate(&sentence(), 3),
            translator.translate(&sentence(), 3)
        );
    }
}

#[test]
fn each_misbehaving_one_misbehaves() {
    let intact = sentence();
    let count = marks(&intact).len();
    use StandInTranslator as T;

    assert!(some(T::DropsMarks, |answer| marks(answer).len() < count));
    assert!(some(T::DoublesMarks, |answer| marks(answer).len() > count));
    assert!(some(T::SwapsMarks, |answer| {
        marks(answer).len() == count && marks(answer) != marks(&intact)
    }));
    assert!(some(T::InventsMarks, |answer| {
        marks(answer)
            .iter()
            .any(|mark| !marks(&intact).contains(mark))
    }));
    assert!(some(T::AddsSpecialCharacters, |answer| answer
        .plain_text()
        .contains('*')));
    assert!(some(T::AddsSpecialCharacters, |answer| answer
        .plain_text()
        .contains('<')));
    assert!(some(T::AddsLineBreaks, |answer| answer
        .plain_text()
        .contains('\n')));
    assert!(some(T::SaysNothing, |answer| answer.pieces().is_empty()));
    assert!(some(T::SaysNothing, |answer| {
        !marks(answer).is_empty() && answer.plain_text().trim().is_empty()
    }));
}

#[test]
fn seeded_numbers_stay_below_the_limit_and_repeat_for_the_same_seed() {
    let numbers = |seed| {
        let mut random = SeededRandom::new(seed);
        (0..100).map(|_| random.below(5)).collect::<Vec<_>>()
    };

    assert_eq!(numbers(1), numbers(1));
    assert_ne!(numbers(1), numbers(2));
    for wanted in 0..5 {
        assert!(numbers(1).contains(&wanted));
    }
    assert!(numbers(1).iter().all(|&number| number < 5));
}
