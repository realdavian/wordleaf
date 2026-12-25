//! Puts translations in the places of the texts of an Office file. Only the parts with such places are changed,
//! and of these only the paragraphs. Each changed part is read again, and has to say what was meant.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use document_model::{Element, Place};
use roxmltree::{Document, Node, NodeId};

use super::drawing_text;
use super::language::OfficeLanguage;
use super::package::Part;
use super::paragraph::{Checked, Paragraph, TextOfParagraph, checked};
use super::texts::{Outline, Spot, SpotPlace, Text, elements, id_of, left_id, plain};
use super::xml::{Changes, Chunk, Xml, escaped, parse};
use crate::{FileProblem, TextNote, Translations};

/// What is particular to the files of one program.
pub(crate) trait IProgramRules {
    /// Whether this is a paragraph: one of those that all Office files have, or one of its own.
    fn is_paragraph(&self, node: Node<'_, '_>) -> bool {
        drawing_text::is_paragraph(node)
    }

    /// A paragraph, and whether it has tracked changes.
    fn read(&self, source: &str, node: Node<'_, '_>) -> (Paragraph, bool) {
        (drawing_text::paragraph(source, node), false)
    }

    /// The XML of a paragraph of a part (by its number) with these translations.
    fn write(
        &self,
        _part: usize,
        source: &str,
        node: Node<'_, '_>,
        paragraph: &Paragraph,
        translated: &[(&TextOfParagraph, Checked)],
        language: &OfficeLanguage,
    ) -> Xml {
        let writer = drawing_text::RunWriter::new(source, node, language);
        writer.whole(paragraph.written(translated, &|text, look| {
            writer.run(text, &paragraph.looks[look])
        }))
    }

    /// Changes what stands around the paragraphs of a part (by its number) so that a translation can be seen as
    /// a whole.
    fn make_room(
        &self,
        part: usize,
        source: &str,
        paragraphs: &[Exchanged<'_>],
        changes: &mut Changes<'_>,
    );
}

/// A paragraph that gets a translation, with what a reader saw there and will see.
pub(crate) struct Exchanged<'d> {
    pub(crate) node: Node<'d, 'd>,
    pub(crate) showed: String,
    pub(crate) shows: String,
}

/// The parts that change, by their numbers, and what is to be told. `read` is what the reader found in the same
/// file.
pub(crate) fn exchange(
    parts: &[(&Part, Option<&Document<'_>>)],
    outline: &Outline,
    read: &[Element],
    translations: &Translations,
    language: &OfficeLanguage,
    rules: &dyn IProgramRules,
) -> Result<(BTreeMap<usize, String>, Vec<TextNote>), FileProblem> {
    let own = elements(outline);
    let is_same = |(own, given): (&Element, &Element)| {
        own.id == given.id && own.source == given.source && own.kind == given.kind
    };
    if own.len() != read.len() || !own.iter().zip(read).all(is_same) {
        return Err(FileProblem::TranslationsDoNotFit);
    }
    let mut notes = Notes::default();
    let written = checked_texts(outline, translations, &mut notes)?;
    let mut by_part: BTreeMap<usize, SpotsOfPart> = BTreeMap::new();
    for (number, translation) in &written {
        for spot in &outline.texts[*number].spots {
            by_part
                .entry(spot.part)
                .or_default()
                .add(spot, *number, translation);
        }
    }
    let mut changed = BTreeMap::new();
    for (number, spots) in &by_part {
        let Some((part, Some(document))) = parts.get(*number) else {
            continue;
        };
        let writing = PartWriting {
            number: *number,
            source: &part.text,
            document,
            language,
            rules,
        };
        let text = writing.part_with(spots, &mut notes)?;
        changed.insert(*number, text);
    }
    Ok((changed, notes.told(outline)))
}

/// What is to be told about the texts, by their number.
#[derive(Default)]
struct Notes {
    kept: HashMap<usize, String>,
    lost: HashMap<usize, String>,
}

impl Notes {
    fn told(mut self, outline: &Outline) -> Vec<TextNote> {
        let mut notes = Vec::new();
        let mut left = outline.left.iter().enumerate().peekable();
        for number in 0..=outline.texts.len() {
            while let Some((at, thing)) = left.next_if(|(_, thing)| thing.before <= number) {
                notes.push(TextNote {
                    element: left_id(at),
                    places: vec![Place::new(thing.location.clone())],
                    kept_original: true,
                    reason: thing.reason.into(),
                });
            }
            let Some(text) = outline.texts.get(number) else {
                break;
            };
            let kept = self.kept.remove(&number).map(|reason| (true, reason));
            let lost = self.lost.remove(&number).map(|reason| (false, reason));
            notes.extend(kept.or(lost).map(|(kept_original, reason)| TextNote {
                element: id_of(number),
                places: vec![Place::new(text.location.clone())],
                kept_original,
                reason,
            }));
        }
        notes
    }
}

/// The translations that can be written and differ from the original, by the number of their text.
fn checked_texts(
    outline: &Outline,
    translations: &Translations,
    notes: &mut Notes,
) -> Result<Vec<(usize, Checked)>, FileProblem> {
    let mut used = 0;
    let mut texts = Vec::new();
    for (number, Text { text, .. }) in outline.texts.iter().enumerate() {
        let Some(translation) = translations.get(&id_of(number)) else {
            continue;
        };
        used += 1;
        if translation == text {
            continue;
        }
        match checked(text, translation) {
            Ok(translation) => {
                if let Some(lost) = &translation.lost {
                    notes.lost.insert(number, lost.clone());
                }
                texts.push((number, translation));
            }
            Err(reason) => {
                notes.kept.insert(number, reason);
            }
        }
    }
    if used != translations.len() {
        return Err(FileProblem::TranslationsDoNotFit);
    }
    Ok(texts)
}

/// What is to be changed in one part.
#[derive(Default)]
struct SpotsOfPart<'t> {
    /// By where in the part the paragraph is, the texts of it that are changed: which it is, the number of the text
    /// in the document, and the translation.
    paragraphs: HashMap<NodeId, BTreeMap<usize, (usize, &'t Checked)>>,
    plain: Vec<(Range<usize>, &'t Checked)>,
}

impl<'t> SpotsOfPart<'t> {
    fn add(&mut self, spot: &Spot, number: usize, translation: &'t Checked) {
        match &spot.place {
            SpotPlace::Paragraph { node, text } => {
                self.paragraphs
                    .entry(*node)
                    .or_default()
                    .insert(*text, (number, translation));
            }
            SpotPlace::Plain(place) => self.plain.push((place.clone(), translation)),
        }
    }
}

struct PartWriting<'d> {
    number: usize,
    source: &'d str,
    document: &'d Document<'d>,
    language: &'d OfficeLanguage,
    rules: &'d dyn IProgramRules,
}

impl PartWriting<'_> {
    fn part_with(&self, spots: &SpotsOfPart<'_>, notes: &mut Notes) -> Result<String, FileProblem> {
        let mut changes = Changes::new(self.source);
        for (place, translation) in &spots.plain {
            let text = escaped(&plain(translation.text()));
            changes.change(place.clone(), vec![Chunk::New(text)]);
        }
        let mut meant: HashMap<NodeId, String> = HashMap::new();
        let mut exchanged = Vec::with_capacity(spots.paragraphs.len());
        for (id, texts) in &spots.paragraphs {
            let node = self.document.get_node(*id).ok_or(FileProblem::NotWritten)?;
            let (paragraph, has_changes) = self.rules.read(self.source, node);
            let own = paragraph.texts();
            let mut translated = Vec::with_capacity(texts.len());
            for (at, (number, translation)) in texts {
                let text = own.get(*at).ok_or(FileProblem::NotWritten)?;
                translated.push((text, (*translation).clone()));
                if has_changes {
                    notes.lost.entry(*number).or_insert_with(|| {
                        "The changes that were tracked in it are accepted in the translation."
                            .into()
                    });
                }
            }
            let shows = paragraph.shown(&translated);
            meant.insert(*id, words_of(&shows));
            exchanged.push(Exchanged {
                node,
                showed: paragraph.shown(&[]),
                shows,
            });
            let xml = self.rules.write(
                self.number,
                self.source,
                node,
                &paragraph,
                &translated,
                self.language,
            );
            changes.change(node.range(), xml);
        }
        self.rules
            .make_room(self.number, self.source, &exchanged, &mut changes);
        let made = changes.made();
        self.is_as_meant(&made, &meant)?;
        Ok(made)
    }

    /// Reads the part again. It has to have as many paragraphs as before, and each changed one has to show the
    /// words that were meant.
    fn is_as_meant(&self, made: &str, meant: &HashMap<NodeId, String>) -> Result<(), FileProblem> {
        let again = parse(made, FileProblem::NotWritten)?;
        let mut after = again
            .descendants()
            .filter(|node| self.rules.is_paragraph(*node));
        let before = self.document.descendants();
        for before in before.filter(|node| self.rules.is_paragraph(*node)) {
            let after = after.next().ok_or(FileProblem::NotWritten)?;
            if let Some(meant) = meant.get(&before.id())
                && words_of(&self.rules.read(made, after).0.shown(&[])) != *meant
            {
                return Err(FileProblem::NotWritten);
            }
        }
        match after.next() {
            Some(_) => Err(FileProblem::NotWritten),
            None => Ok(()),
        }
    }
}

/// The letters and digits alone: spaces may be written in several ways.
fn words_of(shown: &str) -> String {
    shown.chars().filter(|c| c.is_alphanumeric()).collect()
}
