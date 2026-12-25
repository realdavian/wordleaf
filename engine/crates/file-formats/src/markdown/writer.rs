//! A copy of the original with the translations in their places. What is written is read back: it has to
//! be laid out as the original is, and every text has to be the one that was meant. A text for which that
//! fails is tried again with more escaping, and then kept as it was. There is always a file: at the worst
//! the original.

use std::collections::{BTreeMap, HashMap, HashSet};

use document_model::{Content, Element, MarkKind, MarkedText, Piece};
use pulldown_cmark::{Event, Tag};

use super::anchors::{fragment, heading_addresses};
use super::github_differences::reason_to_keep;
use super::html::with_links_moved;
use super::markup::{Escaping, Original, Replacements, labels};
use super::outline::{
    Block, LeftKind, Outline, Shape, SlotKind, outline, outline_within, shown_words,
};
use super::translation_check::check;
use super::{Part, id_of, parts, place_of, words_of};
use crate::text_encoding::decode;
use crate::{FileProblem, TextNote, Translations, WrittenDocument};

/// Every round writes at least one text in another way, and a document needs one or two. After this many,
/// a text that does not read back keeps its original at once.
const MOST_ROUNDS: usize = 8;

/// What is written in one slot.
enum Choice {
    Original,
    Translation {
        text: MarkedText,
        escaping: Escaping,
    },
}

struct Note {
    kept_original: bool,
    reason: String,
}

pub(super) fn write(
    content: &[u8],
    elements: Vec<Element>,
    translations: &Translations,
) -> Result<WrittenDocument, FileProblem> {
    let (source, encoding) = decode(content)?;
    let original = outline(&source);
    if original.too_many_pieces {
        return Err(FileProblem::TooManyPieces);
    }
    let numbered = parts(&original);
    if !were_read_from(&elements, &original, &numbered) {
        return Err(FileProblem::TranslationsDoNotFit);
    }
    // The layout and the markup come from the original itself, so no more is wanted of them.
    drop(elements);
    let footnotes = footnote_labels(&original);
    let mut choices: Vec<Choice> = original.slots.iter().map(|_| Choice::Original).collect();
    let mut notes: BTreeMap<usize, Note> = BTreeMap::new();

    let mut used = 0;
    for (&part, number) in numbered.iter().zip(1..) {
        let Part::Slot(slot) = part else {
            continue;
        };
        let Some(translation) = translations.get(&id_of(number)) else {
            continue;
        };
        used += 1;
        // Nothing to write, and nothing to judge: the original stays, byte for byte.
        if *translation == original.slots[slot].text {
            continue;
        }
        let checked = match reason_to_keep(&source, &original.slots[slot], &footnotes) {
            Some(reason) => Err(reason.into()),
            None => check(&original.slots[slot], translation),
        };
        match checked {
            Ok(checked) if checked.text == original.slots[slot].text => {}
            Ok(checked) => {
                if !checked.lost.is_empty() {
                    notes.insert(slot, lost(&checked.lost));
                }
                choices[slot] = Choice::Translation {
                    text: checked.text,
                    escaping: Escaping::WhereNeeded,
                };
            }
            Err(reason) => {
                notes.insert(
                    slot,
                    Note {
                        kept_original: true,
                        reason,
                    },
                );
            }
        }
    }
    if used != translations.len() {
        return Err(FileProblem::TranslationsDoNotFit);
    }

    let members: Vec<Vec<usize>> = original
        .runs
        .iter()
        .map(|&run| with_what_is_inside(&original, run))
        .collect();
    let written = settle(&mut choices, &mut notes, &members, |choices| {
        let (written, starts) = build(&source, &original, choices);
        let failed = read_back(&original, choices, &members, &written, &starts);
        (written, failed)
    });

    let notes = numbered
        .iter()
        .zip(1..)
        .filter_map(|(&part, number)| {
            let note = match part {
                Part::Slot(slot) => notes.remove(&slot)?,
                Part::Left(at) => why_left(original.left[at].kind),
            };
            Some(TextNote {
                element: id_of(number),
                places: vec![place_of(&original, part)],
                kept_original: note.kept_original,
                reason: note.reason,
            })
        })
        .collect();
    Ok(WrittenDocument {
        content: written.map_or_else(|| content.to_vec(), |written| encoding.encode(&written)),
        notes,
    })
}

/// Writes the texts, in other ways where a run does not read back as meant, until all of it does:
/// `attempt` gives the file and the runs that failed. `None` when nothing is left to try. Then it is the
/// original that is to be written, which is always a right file, and every translation is noted as given up.
fn settle(
    choices: &mut [Choice],
    notes: &mut BTreeMap<usize, Note>,
    members: &[Vec<usize>],
    mut attempt: impl FnMut(&[Choice]) -> (String, Vec<usize>),
) -> Option<String> {
    let mut rounds = 0;
    loop {
        rounds += 1;
        let (written, failed) = attempt(choices);
        if failed.is_empty() {
            return Some(written);
        }
        let mut tried_otherwise = false;
        for slot in failed
            .into_iter()
            .flat_map(|run| members[run].iter().copied())
        {
            let Choice::Translation { escaping, .. } = &mut choices[slot] else {
                continue;
            };
            match escaping.next().filter(|_| rounds < MOST_ROUNDS) {
                Some(next) => *escaping = next,
                None => give_up(slot, choices, notes),
            }
            tried_otherwise = true;
        }
        if !tried_otherwise {
            for slot in 0..choices.len() {
                if matches!(choices[slot], Choice::Translation { .. }) {
                    give_up(slot, choices, notes);
                }
            }
            return None;
        }
    }
}

/// Leaves a text as it was, and says so.
fn give_up(slot: usize, choices: &mut [Choice], notes: &mut BTreeMap<usize, Note>) {
    choices[slot] = Choice::Original;
    let reason = "The translation could not be written without changing the layout, so the original is kept.";
    notes.insert(
        slot,
        Note {
            kept_original: true,
            reason: reason.into(),
        },
    );
}

/// Whether these are the elements that the reader gives for this file. A translation finds its place by
/// the id, and is meant for the text that was read there.
fn were_read_from(elements: &[Element], original: &Outline<'_>, numbered: &[Part]) -> bool {
    elements.len() == numbered.len()
        && elements
            .iter()
            .zip(numbered)
            .zip(1..)
            .all(|((element, &part), number)| {
                let text = words_of(original, part);
                element.id == id_of(number)
                    && matches!(&element.source, Some(Content::Text(read)) if *read == text)
            })
}

fn why_left(kind: LeftKind) -> Note {
    let reason = match kind {
        LeftKind::HtmlBlock => "Its words are in a block of HTML, which is not translated yet.",
        LeftKind::HtmlTags => {
            "Words that its HTML tags show, such as the description of a picture, are not \
             translated yet."
        }
        LeftKind::LinkTitle => {
            "A title that shows on hovering a link or a picture stands where it is not translated \
             yet."
        }
    };
    Note {
        kept_original: true,
        reason: reason.into(),
    }
}

fn lost(kinds: &[MarkKind]) -> Note {
    let mut names: Vec<&str> = kinds.iter().map(MarkKind::name).collect();
    names.sort_unstable();
    names.dedup();
    Note {
        kept_original: false,
        reason: format!(
            "Translated, but the {} could not be kept.",
            names.join(" and ")
        ),
    }
}

fn footnote_labels<'a>(outline: &'a Outline<'_>) -> HashSet<&'a str> {
    outline
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Event(Event::Start(Tag::FootnoteDefinition(label))) => Some(label.as_ref()),
            _ => None,
        })
        .collect()
}

/// A slot and every description and title inside it.
fn with_what_is_inside(outline: &Outline<'_>, slot: usize) -> Vec<usize> {
    let mut slots = vec![slot];
    let mut next = 0;
    while let Some(&slot) = slots.get(next) {
        next += 1;
        for mark in &outline.slots[slot].marks {
            match &mark.shape {
                Shape::Link(link) => slots.extend(link.title),
                Shape::Single(single) => slots.extend(&single.inner),
                Shape::Formatting(_) => {}
            }
        }
    }
    slots
}

fn chosen<'a>(outline: &'a Outline<'_>, choices: &'a [Choice], slot: usize) -> &'a MarkedText {
    match &choices[slot] {
        Choice::Original => &outline.slots[slot].text,
        Choice::Translation { text, .. } => text,
    }
}

/// The new address of each link to a heading whose words are not what they were.
fn moved_headings<'a>(
    original: &'a Outline<'_>,
    text_of: impl Fn(usize) -> &'a MarkedText,
) -> HashMap<String, String> {
    let headings: Vec<usize> = original
        .runs
        .iter()
        .copied()
        .filter(|&run| original.slots[run].kind == SlotKind::Heading)
        .collect();
    let addresses = |text_of: &dyn Fn(usize) -> &'a MarkedText| {
        heading_addresses(
            headings
                .iter()
                .map(|&slot| shown_words(&original.slots[slot], text_of(slot))),
        )
    };
    let before = addresses(&|slot| &original.slots[slot].text);
    let after = addresses(&text_of);
    before
        .into_iter()
        .zip(after)
        // A link that may lead to a place of the file's own stays as it is.
        .filter(|(before, after)| before != after && !original.anchors.contains(before))
        .collect()
}

/// The address that takes the place of this one.
fn moved(address: &str, headings: &HashMap<String, String>) -> Option<String> {
    let new = headings.get(&fragment(address)?)?;
    Some(format!("#{new}"))
}

/// The document with the chosen texts. Only the runs for which `wanted` answers yes are changed.
/// The file with the chosen texts in it, and where each run of the original begins in it.
fn build(source: &str, original: &Outline<'_>, choices: &[Choice]) -> (String, Vec<usize>) {
    let headings = moved_headings(original, |slot| chosen(original, choices, slot));
    let mut replacements = Replacements::default();
    if !headings.is_empty() {
        let in_definitions = original
            .definitions
            .iter()
            .map(|definition| (&definition.address_range, &definition.address));
        let in_links = original
            .slots
            .iter()
            .flat_map(|slot| &slot.marks)
            .filter_map(|mark| match &mark.shape {
                Shape::Link(link) => Some((&link.address_range, &link.address)),
                _ => None,
            });
        for (range, address) in in_definitions.chain(in_links) {
            if let (Some(range), Some(new)) = (range, moved(address, &headings)) {
                replacements.replace(range.clone(), new);
            }
        }
        for range in &original.links_in_html {
            if let Some(new) = moved(&source[range.clone()], &headings) {
                replacements.replace(range.clone(), new);
            }
        }
    }
    let labels = labels(&original.definitions);
    // What is inside a text comes before it, so that the text is written with it.
    for (index, slot) in original.slots.iter().enumerate() {
        if let Choice::Translation { text, escaping } = &choices[index] {
            let parts = Original {
                source,
                labels: &labels,
                replacements: &replacements,
            };
            let mut written = parts.write(slot, text, *escaping);
            written.push_str(&slot.closing);
            replacements.replace(slot.range.clone(), written);
        }
    }
    let starts = original
        .runs
        .iter()
        .map(|&run| original.slots[run].range.start);
    (
        replacements.apply(source, 0..source.len()),
        replacements.moved(starts),
    )
}

/// The runs that do not read back as meant, or that are to blame for a layout that differs.
fn read_back(
    original: &Outline<'_>,
    choices: &[Choice],
    members: &[Vec<usize>],
    written: &str,
    starts: &[usize],
) -> Vec<usize> {
    // No limit: translations bring pieces of their own, and they are in memory already. Cut short, what is
    // read back would differ at its end, and texts would be given up one by one in search of the cause.
    let again = outline_within(written, usize::MAX);
    let headings = moved_headings(original, |slot| chosen(original, choices, slot));
    if same_layout(original, &again, &headings) {
        let mut seen = Fingerprints::default();
        let meant = seen.of_all(original, |slot| chosen(original, choices, slot), &headings);
        let none = HashMap::new();
        let found = seen.of_all(&again, |slot| &again.slots[slot].text, &none);
        return original
            .runs
            .iter()
            .zip(&again.runs)
            .enumerate()
            .filter(|(_, (before, after))| meant[**before] != found[**after])
            .map(|(run, _)| run)
            .collect();
    }
    let changed: Vec<usize> = (0..members.len())
        .filter(|&run| {
            members[run]
                .iter()
                .any(|&slot| matches!(choices[slot], Choice::Translation { .. }))
        })
        .collect();
    let culprits = spoiling_runs(original, &again, starts, &changed);
    if culprits.is_empty() {
        // The layout differs outside every stretch, as a definition would. Every run is to blame.
        (0..members.len()).collect()
    } else {
        culprits
    }
}

/// Compares the two layouts stretch by stretch, each from the start of one run to the start of the next,
/// which finds every place that differs in one pass. Where a stretch differs, the changed run that begins
/// it is to blame, or else the nearest changed one before it, or after it. A wrong guess is put right in
/// the next round: with that run as it was, the difference is still there and another is blamed.
fn spoiling_runs(
    original: &Outline<'_>,
    again: &Outline<'_>,
    starts: &[usize],
    changed: &[usize],
) -> Vec<usize> {
    let before: Vec<usize> = original
        .runs
        .iter()
        .map(|&run| original.slots[run].range.start)
        .collect();
    let stretch = |outline: &Outline<'_>, starts: &[usize], number: usize| {
        let at = |start: usize| outline.positions.partition_point(|&place| place < start);
        let from = number.checked_sub(1).map_or(0, |run| at(starts[run]));
        let to = starts
            .get(number)
            .map_or(outline.blocks.len(), |&start| at(start));
        from..to.max(from)
    };
    let mut culprits: Vec<usize> = (0..=before.len())
        .filter(|&number| {
            original.blocks[stretch(original, &before, number)]
                != again.blocks[stretch(again, starts, number)]
        })
        .filter_map(|number| {
            let run = number.saturating_sub(1);
            let after = changed.partition_point(|&other| other <= run);
            changed
                .get(after.wrapping_sub(1))
                .or_else(|| changed.get(after))
                .copied()
        })
        .collect();
    culprits.dedup();
    culprits
}

fn same_layout(
    original: &Outline<'_>,
    again: &Outline<'_>,
    headings: &HashMap<String, String>,
) -> bool {
    let is_same_block = |(before, after): (&Block<'_>, &Block<'_>)| match (before, after) {
        (Block::Event(Event::Html(before)), Block::Event(Event::Html(after))) => {
            with_links_moved(before, |address| moved(address, headings)) == **after
        }
        _ => before == after,
    };
    original.blocks.len() == again.blocks.len()
        && original.blocks.iter().zip(&again.blocks).all(is_same_block)
        && original.definitions.len() == again.definitions.len()
        && original
            .definitions
            .iter()
            .zip(&again.definitions)
            .all(|(before, after)| {
                let address = moved(&before.address, headings);
                before.label == after.label
                    && before.title == after.title
                    && address.as_ref().unwrap_or(&before.address) == &after.address
            })
}

/// What a reader of the file sees of a text, piece by piece, with what each mark stands for and not its
/// number, which depends on the order.
#[derive(Hash, PartialEq, Eq, Clone)]
enum Seen {
    Words(String),
    Start(Identity),
    End(Identity),
    Single(Identity),
}

/// The kind of a mark, what tells it apart, and the texts inside it.
type Identity = (MarkKind, String, Vec<usize>);

/// Gives each different text a number, so that a text inside another is compared by its number.
#[derive(Default)]
struct Fingerprints(HashMap<Vec<Seen>, usize>);

impl Fingerprints {
    fn of_all<'a>(
        &mut self,
        outline: &'a Outline<'_>,
        text_of: impl Fn(usize) -> &'a MarkedText,
        headings: &HashMap<String, String>,
    ) -> Vec<usize> {
        let mut numbers: Vec<usize> = Vec::with_capacity(outline.slots.len());
        for (index, slot) in outline.slots.iter().enumerate() {
            let identity = |number: u32| -> Identity {
                let mark = &slot.marks[number as usize - 1];
                let (content, inner) = match &mark.shape {
                    Shape::Formatting(_) => (String::new(), Vec::new()),
                    Shape::Link(link) => (
                        moved(&link.address, headings).unwrap_or_else(|| link.address.clone()),
                        link.title.iter().map(|&title| numbers[title]).collect(),
                    ),
                    Shape::Single(single) => (
                        // A picture of a heading is no picture, and its address may or may not have
                        // followed the heading, as it was written. Any of the file's own addresses will do.
                        if mark.kind == MarkKind::PICTURE && single.content.starts_with('#') {
                            "#".into()
                        } else if mark.kind == MarkKind::TAG {
                            with_links_moved(&single.content, |address| moved(address, headings))
                        } else {
                            single.content.clone()
                        },
                        single.inner.iter().map(|&inner| numbers[inner]).collect(),
                    ),
                };
                (mark.kind.clone(), content, inner)
            };
            let seen: Vec<Seen> = text_of(index)
                .pieces()
                .iter()
                .map(|piece| match piece {
                    Piece::Text(words) => Seen::Words(words.clone()),
                    Piece::Start(mark) => Seen::Start(identity(mark.number)),
                    Piece::End(number) => Seen::End(identity(*number)),
                    Piece::Single(mark) => Seen::Single(identity(mark.number)),
                })
                .collect();
            let next = self.0.len();
            numbers.push(*self.0.entry(seen).or_insert(next));
        }
        numbers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn translation() -> Choice {
        Choice::Translation {
            text: MarkedText::from("x"),
            escaping: Escaping::WhereNeeded,
        }
    }

    #[test]
    fn a_text_that_no_way_of_writing_saves_is_given_up_and_the_rest_written() {
        let mut choices = vec![translation(), translation()];
        let mut notes = BTreeMap::new();

        let written = settle(&mut choices, &mut notes, &[vec![0], vec![1]], |choices| {
            let failed = matches!(choices[0], Choice::Translation { .. });
            ("the file".into(), if failed { vec![0] } else { Vec::new() })
        });

        assert_eq!(written.as_deref(), Some("the file"));
        assert!(matches!(choices[1], Choice::Translation { .. }));
        assert_eq!(notes.keys().copied().collect::<Vec<_>>(), [0]);
    }

    #[test]
    fn when_no_text_is_to_blame_the_original_is_written_and_every_translation_noted() {
        // The second run does not read back however often, and nothing in it was translated.
        let mut choices = vec![translation(), Choice::Original];
        let mut notes = BTreeMap::new();

        let written = settle(&mut choices, &mut notes, &[vec![0], vec![1]], |_| {
            (String::new(), vec![1])
        });

        assert_eq!(written, None);
        assert!(matches!(choices[0], Choice::Original));
        assert_eq!(notes.keys().copied().collect::<Vec<_>>(), [0]);
        assert!(notes[&0].kept_original);
    }
}
