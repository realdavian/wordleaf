//! A short way to write text with marks in the tests: `{1 code}` is a single mark, `{+2 bold}` and `{-2}`
//! stand around a pair.
// Each file of tests uses its own share of these.
#![allow(dead_code, clippy::unwrap_used, clippy::panic)]

pub mod judge;
pub mod made_up;
pub mod oracle;
pub mod scan;
pub mod small_pdfs;
pub mod small_powerpoint_files;
pub mod small_word_files;

use document_model::{
    Content, Element, ElementId, Location, Mark, MarkKind, MarkedText, Piece, Policy,
};
use file_formats::{
    IDocumentReader, IDocumentWriter, MarkdownReader, MarkdownWriter, TextNote, WritingSettings,
};

pub fn marked(written: &str) -> MarkedText {
    let mut pieces = Vec::new();
    let mut rest = written;
    while let Some(open) = rest.find('{') {
        pieces.push(Piece::Text(rest[..open].into()));
        let close = open + rest[open..].find('}').unwrap();
        let inside = &rest[open + 1..close];
        rest = &rest[close + 1..];
        if let Some(number) = inside.strip_prefix('-') {
            pieces.push(Piece::End(number.parse().unwrap()));
            continue;
        }
        let (number, kind) = inside.split_once(' ').unwrap();
        let mark =
            |number: &str| Mark::new(number.parse().unwrap(), MarkKind::new(kind.to_string()));
        pieces.push(match number.strip_prefix('+') {
            Some(number) => Piece::Start(mark(number)),
            None => Piece::Single(mark(number)),
        });
    }
    pieces.push(Piece::Text(rest.into()));
    pieces.into()
}

pub fn written(text: &MarkedText) -> String {
    text.pieces()
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.clone(),
            Piece::Start(mark) => format!("{{+{} {}}}", mark.number, mark.kind.name()),
            Piece::End(number) => format!("{{-{number}}}"),
            Piece::Single(mark) => format!("{{{} {}}}", mark.number, mark.kind.name()),
        })
        .collect()
}

pub fn elements(markdown: &str) -> Vec<Element> {
    MarkdownReader.read(markdown.as_bytes()).unwrap()
}

pub fn text_of(element: &Element) -> &MarkedText {
    match &element.source {
        Some(Content::Text(text)) => text,
        other => panic!("not text: {other:?}"),
    }
}

/// The elements that are to be translated: not those that are only said to stay as they are.
pub fn to_translate(elements: &[Element]) -> impl Iterator<Item = &Element> {
    elements
        .iter()
        .filter(|element| element.policy == Policy::Translate)
}

/// The kind and the text of every element.
pub fn texts(markdown: &str) -> Vec<(String, String)> {
    elements(markdown)
        .iter()
        .map(|element| (element.kind.name().into(), written(text_of(element))))
        .collect()
}

pub fn only_texts(markdown: &str) -> Vec<String> {
    texts(markdown).into_iter().map(|(_, text)| text).collect()
}

pub fn part_and_heading(element: &Element) -> (Option<u32>, u32, Option<String>) {
    match &element.places[0].location {
        Location::Body {
            paragraph,
            part,
            heading,
        } => (*paragraph, *part, heading.clone()),
        other => panic!("not in the body: {other:?}"),
    }
}

/// Writes the document with these translations: the number of each text, from 1, and its translation.
pub fn translate(markdown: &str, translations: &[(u32, &str)]) -> (String, Vec<TextNote>) {
    let translations = translations
        .iter()
        .map(|(number, text)| (ElementId(number.to_string()), marked(text)))
        .collect();
    let elements = MarkdownReader.read(markdown.as_bytes()).unwrap();
    let document = MarkdownWriter
        .write(
            markdown.as_bytes(),
            elements,
            &translations,
            &WritingSettings::default(),
        )
        .unwrap();
    (String::from_utf8(document.content).unwrap(), document.notes)
}

/// The document after translating, when nothing had to be noted.
pub fn translated(markdown: &str, translations: &[(u32, &str)]) -> String {
    let (document, notes) = translate(markdown, translations);
    assert_eq!(notes, [], "in {document:?}");
    document
}
