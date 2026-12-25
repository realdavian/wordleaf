//! A copy of a Word file with the translations in their places. Everything else is as it was to the byte, but for
//! the language and the fonts of the document.

use std::collections::BTreeMap;

use document_model::Element;
use roxmltree::{Document, Node};

use super::outline::{PartKind, Parts, outline};
use super::run_properties::{RunWriter, fitting_font};
use super::{items, word};
use crate::office::drawing_text;
use crate::office::exchange::{Exchanged, IProgramRules, exchange};
use crate::office::language::{OfficeLanguage, ScriptGroup, has_right_to_left_letters};
use crate::office::package::can_be_opened;
use crate::office::paragraph::{Checked, Paragraph, TextOfParagraph};
use crate::office::xml::{Changes, Chunk, Prefix, Xml, attribute, child, name, with_attributes};
use crate::{FileProblem, Translations, WrittenDocument};

pub(super) fn write(
    original: &[u8],
    read: Vec<Element>,
    translations: &Translations,
    language: &str,
) -> Result<WrittenDocument, FileProblem> {
    let mut package = super::open(original)?;
    let parts = Parts::read(&mut package)?;
    let documents = parts.documents()?;
    let outline = outline(&parts, &documents)?;
    let language = OfficeLanguage::of(language);
    let both: Vec<_> = parts
        .parts
        .iter()
        .zip(&documents)
        .map(|((_, part), document)| (part, document.as_ref()))
        .collect();
    let (texts, notes) = exchange(&both, &outline, &read, translations, &language, &WordRules)?;
    drop(read);
    let mut changed: BTreeMap<String, Vec<u8>> = texts
        .into_iter()
        .map(|(number, text)| {
            let (_, part) = &parts.parts[number];
            (part.name.clone(), part.encoded(&text))
        })
        .collect();
    if !changed.is_empty() {
        changed.extend(settings_for(&parts, &documents, &language));
        changed.extend(styles_for(&parts, &documents, &language));
    }
    let content = if changed.is_empty() {
        original.to_vec()
    } else {
        package.with(&changed)?
    };
    can_be_opened(&content)?;
    Ok(WrittenDocument { content, notes })
}

struct WordRules;

impl IProgramRules for WordRules {
    fn is_paragraph(&self, node: Node<'_, '_>) -> bool {
        name(node) == word("p") || drawing_text::is_paragraph(node)
    }

    fn read(&self, source: &str, node: Node<'_, '_>) -> (Paragraph, bool) {
        if name(node) == word("p") {
            let read = items::paragraph(source, node);
            (read.paragraph, read.has_changes)
        } else {
            (drawing_text::paragraph(source, node), false)
        }
    }

    fn write(
        &self,
        _part: usize,
        source: &str,
        node: Node<'_, '_>,
        paragraph: &Paragraph,
        translated: &[(&TextOfParagraph, Checked)],
        language: &OfficeLanguage,
    ) -> Xml {
        if name(node) != word("p") {
            let writer = drawing_text::RunWriter::new(source, node, language);
            return writer.whole(paragraph.written(translated, &|text, look| {
                writer.run(text, &paragraph.looks[look])
            }));
        }
        let was_right_to_left = has_right_to_left_letters(&paragraph.shown(&[]));
        let writer = RunWriter::new(source, node, language, was_right_to_left);
        writer.whole(paragraph.written(translated, &|text, look| {
            writer.run(text, &paragraph.looks[look])
        }))
    }

    fn make_room(
        &self,
        _part: usize,
        source: &str,
        paragraphs: &[Exchanged<'_>],
        changes: &mut Changes<'_>,
    ) {
        for paragraph in paragraphs {
            make_room(source, paragraph.node, changes);
        }
    }
}

/// What stands around a translation has to let it be seen: a control that shows what is stored elsewhere in
/// the file would put the original back, and a table row of a fixed height would cut the end off.
fn make_room(source: &str, paragraph: Node<'_, '_>, changes: &mut Changes<'_>) {
    let around = paragraph.ancestors().skip(1).filter_map(|node| {
        if name(node) == word("sdt") {
            child(node, word("sdtPr"))
        } else if name(node) == word("tr") {
            child(node, word("trPr"))
        } else {
            None
        }
    });
    let within = paragraph
        .descendants()
        .filter(|node| name(*node) == word("sdtPr"));
    for settings in around.chain(within) {
        for setting in settings.children().filter(Node::is_element) {
            match setting.tag_name().name() {
                "dataBinding" => changes.change(setting.range(), Vec::new()),
                "trHeight" if attribute(setting, "hRule") == Some("exact") => {
                    let prefix = Prefix::of(setting).prefix;
                    let row =
                        with_attributes(source, setting, &prefix, &[("hRule", Some("atLeast"))]);
                    changes.change(setting.range(), vec![Chunk::New(row)]);
                }
                _ => {}
            }
        }
    }
}

/// The settings of the document with the language of the translation, by which Word chooses among the fonts
/// of its theme. `None` when there is nothing to change.
fn settings_for(
    parts: &Parts,
    documents: &[Option<Document<'_>>],
    language: &OfficeLanguage,
) -> Option<(String, Vec<u8>)> {
    if language.group == ScriptGroup::Western {
        return None;
    }
    let ((_, part), document) = parts
        .parts
        .iter()
        .zip(documents)
        .find(|((kind, _), _)| *kind == PartKind::Settings)?;
    let fonts = child(document.as_ref()?.root_element(), word("themeFontLang"))?;
    let prefix = Prefix::of(fonts).prefix;
    let attribute = drawing_text::attribute_of(language.group);
    let changed = [(attribute, Some(language.name.as_str()))];
    let mut changes = Changes::new(&part.text);
    changes.change(
        fonts.range(),
        vec![Chunk::New(with_attributes(
            &part.text, fonts, &prefix, &changed,
        ))],
    );
    Some((part.name.clone(), part.encoded(&changes.made())))
}

/// The styles, with fonts that have the letters of the translation. `None` where they have them.
fn styles_for(
    parts: &Parts,
    documents: &[Option<Document<'_>>],
    language: &OfficeLanguage,
) -> Option<(String, Vec<u8>)> {
    let ((_, part), document) = parts
        .parts
        .iter()
        .zip(documents)
        .find(|((kind, _), _)| *kind == PartKind::Styles)?;
    let mut changes = Changes::new(&part.text);
    let mut has_changes = false;
    let styles = document.as_ref()?.descendants();
    for fonts in styles.filter(|node| name(*node) == word("rFonts")) {
        let Some(fitting) = fitting_font(fonts, language) else {
            continue;
        };
        let prefix = Prefix::of(fonts).prefix;
        let fonts_then = with_attributes(&part.text, fonts, &prefix, &fitting);
        changes.change(fonts.range(), vec![Chunk::New(fonts_then)]);
        has_changes = true;
    }
    has_changes.then(|| (part.name.clone(), part.encoded(&changes.made())))
}
