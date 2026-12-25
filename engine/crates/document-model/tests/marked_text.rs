//! Text with marks: plain text with numbered marks where the formatting and the fixed parts are.

use document_model::{Mark, MarkKind, MarkedText, Piece};

fn text(words: &str) -> Piece {
    Piece::Text(words.into())
}

/// "Run `ls` to see the **result**."
fn sentence() -> MarkedText {
    MarkedText::from(vec![
        text("Run "),
        Piece::Single(Mark::new(1, MarkKind::CODE)),
        text(" to see the "),
        Piece::Start(Mark::new(2, MarkKind::BOLD)),
        text("result"),
        Piece::End(2),
        text("."),
    ])
}

#[test]
fn pieces_of_text_that_touch_are_one_and_empty_ones_are_left_out() {
    let joined = MarkedText::from(vec![text("Wa"), text(""), text("ter"), Piece::End(1)]);

    assert_eq!(joined.pieces(), [text("Water"), Piece::End(1)]);
    assert_eq!(MarkedText::from("").pieces(), []);
}

#[test]
fn the_plain_text_is_what_stands_between_the_marks() {
    assert_eq!(sentence().plain_text(), "Run  to see the result.");
}

#[test]
fn marks_digits_and_punctuation_are_not_letters() {
    let without = MarkedText::from(vec![
        text("12.5 % – "),
        Piece::Single(Mark::new(1, MarkKind::CODE)),
        text(" 😀"),
    ]);

    assert!(!without.has_letters());
    assert!(sentence().has_letters());
    assert!(MarkedText::from("水").has_letters());
}

#[test]
fn a_marked_text_is_the_same_after_being_saved() {
    let saved = serde_json::to_string(&sentence()).unwrap_or_default();

    assert_eq!(
        saved,
        r#"[{"text":"Run "},{"single":{"number":1,"kind":"code"}},{"text":" to see the "},{"start":{"number":2,"kind":"bold"}},{"text":"result"},{"end":2},{"text":"."}]"#
    );
    assert_eq!(
        serde_json::from_str::<MarkedText>(&saved).ok(),
        Some(sentence())
    );
}

#[test]
fn a_kind_of_mark_that_is_not_named_here_is_still_read() {
    let kind = serde_json::from_str::<MarkKind>(r#""underlined""#).ok();

    assert_eq!(kind, Some(MarkKind::new("underlined")));
    assert_eq!(MarkKind::FOOTNOTE_SIGN.name(), "footnote sign");
}

#[test]
fn a_single_mark_carries_what_it_shows_cut_to_a_length() {
    let code = Mark::new(1, MarkKind::CODE).showing("cargo build");

    assert_eq!(code.shows(), "cargo build");
    assert_eq!(Mark::new(1, MarkKind::CODE).shows(), "");
    // By characters, not by bytes.
    let long = Mark::new(1, MarkKind::CODE).showing(&"水".repeat(250));
    assert_eq!(long.shows(), "水".repeat(200));
}

#[test]
fn what_a_mark_shows_is_no_part_of_which_mark_it_is() {
    let one = Mark::new(1, MarkKind::CODE).showing("ls");

    assert_eq!(one, Mark::new(1, MarkKind::CODE).showing("rm"));
    assert_eq!(one, Mark::new(1, MarkKind::CODE));
    assert_ne!(one, Mark::new(2, MarkKind::CODE).showing("ls"));
}

#[test]
fn what_a_mark_shows_is_saved_with_it() {
    let text = MarkedText::from(vec![Piece::Single(
        Mark::new(1, MarkKind::CODE).showing("ls"),
    )]);
    let saved = serde_json::to_string(&text).unwrap_or_default();

    assert_eq!(
        saved,
        r#"[{"single":{"number":1,"kind":"code","shows":"ls"}}]"#
    );
    let loaded = serde_json::from_str::<MarkedText>(&saved).unwrap_or_default();
    assert!(matches!(&loaded.pieces()[0], Piece::Single(mark) if mark.shows() == "ls"));
}
