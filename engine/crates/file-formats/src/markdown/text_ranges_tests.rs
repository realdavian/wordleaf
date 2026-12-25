//! Only the texts change: whatever stands between them is the same bytes in the same order.

use document_model::{Content, Policy};
use stand_in_translators::StandInTranslator;

use super::outline::outline;
use super::{MarkdownReader, MarkdownWriter};
use crate::{IDocumentReader, IDocumentWriter, Translations, WritingSettings};

/// What stands before, between and after the runs of text.
fn between_the_texts(markdown: &str) -> Vec<String> {
    let outline = outline(markdown);
    let mut gaps = Vec::new();
    let mut at = 0;
    for &run in &outline.runs {
        let range = &outline.slots[run].range;
        gaps.push(markdown[at..range.start].into());
        at = range.end;
    }
    gaps.push(markdown[at..].into());
    gaps
}

#[test]
fn a_translation_leaves_every_byte_between_the_texts() {
    let documents = [
        include_str!("../../tests/fixtures/ripgrep-16.0.0-README.md"),
        "## A ##\r\n\r\n>  - *b*  \r\n>    c\r\n\r\n|  d  |e|\r\n|:--|--|\r\n| `f` | g |\r\n\r\nh\r\n===\r\n",
        "\n\n1) a [b][]\n\n\tcode\n\n<p>\nhtml\n</p>\n\n***\n\n[b]: c\n\n",
    ];
    for document in documents {
        let elements = MarkdownReader.read(document.as_bytes()).unwrap();
        let translations: Translations = elements
            .iter()
            .filter(|element| element.policy == Policy::Translate)
            .filter_map(|element| {
                let Some(Content::Text(text)) = &element.source else {
                    return None;
                };
                Some((
                    element.id.clone(),
                    StandInTranslator::WellBehaved.translate(text, 0),
                ))
            })
            .collect();

        let written = MarkdownWriter
            .write(
                document.as_bytes(),
                elements,
                &translations,
                &WritingSettings::default(),
            )
            .unwrap();
        let output = String::from_utf8(written.content).unwrap();

        assert_ne!(output, document);
        // What is said to stay is not of concern here.
        let about_texts = written
            .notes
            .iter()
            .filter(|note| translations.contains_key(&note.element));
        assert_eq!(about_texts.count(), 0);
        assert_eq!(between_the_texts(&output), between_the_texts(document));
    }
}
