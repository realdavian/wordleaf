//! What a translated file may and may not differ in, found with pulldown-cmark alone, so that a fault of
//! our reader cannot hide itself, and then by a judge that does not share that parser either.

use std::collections::BTreeMap;

use document_model::{Element, ElementId};
use file_formats::{
    FileProblem, IDocumentReader, IDocumentWriter, MarkdownReader, MarkdownWriter, TextNote,
    Translations, WritingSettings,
};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use stand_in_translators::StandInTranslator;

use super::{judge, text_of, to_translate};

pub fn parse(markdown: &str) -> Parser<'_> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH;
    Parser::new_ext(markdown.trim_start_matches('\u{feff}'), options)
}

/// The made-up documents hold the price `$5` in many places, no formula that begins with a 5, and two
/// formulas that a digit may stand right before or after. The parser reads formulas there, with links and all else between two
/// prices, and GitHub does not. A `%` stands in for the sign, as it is punctuation too.
fn without_prices(markdown: &str) -> String {
    let mut markdown = markdown.replace("$5", "%5");
    for digit in '0'..='9' {
        for formula in ["x^2", "a|b"] {
            let before = format!("${formula}${digit}");
            markdown = markdown.replace(&before, &format!("%{formula}%{digit}"));
            let after = format!("{digit}${formula}$");
            markdown = markdown.replace(&after, &format!("{digit}%{formula}%"));
        }
    }
    markdown
}

fn is_inline(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. }
    )
}

/// The blocks of a file, and what stands in those whose text is not for translation.
/// The HTML without where its links within the page lead, which follows the headings.
fn without_targets(html: &str) -> String {
    let mut parts = html.split("href=");
    let mut kept = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let value = part.trim_start_matches(['"', '\'']);
        let quote = &part[..part.len() - value.len()];
        let end = value.find(['"', '\'', ' ', '>']).unwrap_or(value.len());
        let target = if value.starts_with('#') {
            "#"
        } else {
            &value[..end]
        };
        kept = kept + "href=" + quote + target + &value[end..];
    }
    kept
}

pub fn layout(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut in_kept_block = false;
    for event in parse(&without_prices(markdown)) {
        match event {
            Event::Start(tag) if !is_inline(&tag) => {
                in_kept_block = matches!(tag, Tag::CodeBlock(_) | Tag::HtmlBlock);
                blocks.push(format!("{tag:?}"));
            }
            Event::End(
                TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image,
            ) => {}
            Event::End(tag) => {
                in_kept_block = false;
                blocks.push(format!("end {tag:?}"));
            }
            Event::Text(text) if in_kept_block => blocks.push(text.into_string()),
            Event::Html(html) => blocks.push(without_targets(&html)),
            Event::Rule => blocks.push("rule".into()),
            Event::TaskListMarker(done) => blocks.push(format!("task {done}")),
            _ => {}
        }
    }
    blocks
}

/// Everything in the text that stands for itself and must never be lost or repeated. Links within the
/// document are left out, as they follow their headings.
pub fn kept_things(markdown: &str) -> BTreeMap<String, usize> {
    let mut things = BTreeMap::new();
    let mut in_block = false;
    let mut in_autolink = false;
    for event in parse(&without_prices(markdown)) {
        let thing = match event {
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::MetadataBlock(_)) => {
                in_block = true;
                continue;
            }
            Event::End(TagEnd::CodeBlock | TagEnd::HtmlBlock) => {
                in_block = false;
                continue;
            }
            _ if in_block => continue,
            Event::Code(code) => format!("code {code}"),
            Event::InlineHtml(html) => {
                let html = without_targets(&html);
                format!("html {}", html.split_whitespace().collect::<String>())
            }
            Event::InlineMath(math) | Event::DisplayMath(math) => format!("math {math}"),
            Event::FootnoteReference(label) => format!("footnote {label}"),
            Event::HardBreak => "break".into(),
            // A bare address may come to stand between `<` and `>`, which is the same to a reader.
            Event::Start(Tag::Link {
                link_type: LinkType::Autolink | LinkType::Email,
                dest_url,
                ..
            }) => {
                in_autolink = true;
                // Two addresses glued together make one link, and count as they did before.
                let addresses = dest_url.matches("://").count() + dest_url.matches('@').count();
                *things.entry("address".into()).or_insert(0) += addresses.max(1);
                continue;
            }
            Event::Text(text) if !in_autolink => {
                let addresses = text.matches("://").count() + text.matches('@').count();
                if addresses > 0 {
                    *things.entry("address".into()).or_insert(0) += addresses;
                }
                continue;
            }
            Event::End(TagEnd::Link) => {
                in_autolink = false;
                continue;
            }
            Event::Start(Tag::Link { dest_url, .. }) if !dest_url.starts_with('#') => {
                format!("link {dest_url}")
            }
            Event::Start(Tag::Image { dest_url, .. }) if !dest_url.starts_with('#') => {
                format!("picture {dest_url}")
            }
            _ => continue,
        };
        *things.entry(thing).or_insert(0) += 1;
    }
    things
}

/// How many pieces of bold, italic and struck-out text there are.
pub fn formatting(markdown: &str) -> [usize; 3] {
    let mut counts = [0; 3];
    for event in parse(&without_prices(markdown)) {
        match event {
            Event::Start(Tag::Strong) => counts[0] += 1,
            Event::Start(Tag::Emphasis) => counts[1] += 1,
            Event::Start(Tag::Strikethrough) => counts[2] += 1,
            _ => {}
        }
    }
    counts
}

fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphabetic()).collect()
}

/// The tags of a text may change places, and with them what they say, so that is compared in any order.
fn letters_of(element: &Element, text: &str) -> String {
    let mut found = letters(text);
    if element.kind.name() == "HTML tag" {
        let mut sorted: Vec<char> = found.chars().collect();
        sorted.sort_unstable();
        found = sorted.into_iter().collect();
    }
    found
}

/// Translates a whole document with a stand-in and checks what the rule for that stand-in asks.
/// Returns what was written and noted.
pub fn translate_with(
    document: &str,
    translator: StandInTranslator,
    seed: u64,
) -> (String, Vec<TextNote>) {
    let elements = match MarkdownReader.read(document.as_bytes()) {
        Err(FileProblem::NothingToTranslate) => return (document.into(), Vec::new()),
        read => read.unwrap_or_else(|problem| panic!("{problem} in {document:?}")),
    };
    let translations: Translations = to_translate(&elements)
        .zip(seed..)
        .map(|(element, number)| {
            let translation = translator.translate(text_of(element), number);
            (element.id.clone(), translation)
        })
        .collect();
    let written = MarkdownWriter
        .write(
            document.as_bytes(),
            elements.clone(),
            &translations,
            &WritingSettings::default(),
        )
        .unwrap_or_else(|problem| {
            panic!("{translator:?} {seed}: {problem}\n{document:?}\n{translations:?}")
        });
    let output = String::from_utf8(written.content).unwrap();
    // What stays as it is by its nature is said, once. The rest of this is about the texts.
    let mut notes = written.notes;
    let stays: Vec<&ElementId> = elements
        .iter()
        .filter(|element| !translations.contains_key(&element.id))
        .map(|element| &element.id)
        .collect();
    for id in &stays {
        let said = notes
            .iter()
            .filter(|note| note.element == **id && note.kept_original);
        assert_eq!(
            said.count(),
            1,
            "{id:?} is not said to stay in {document:?}"
        );
    }
    notes.retain(|note| !stays.contains(&&note.element));
    let context =
        || format!("{translator:?}, seed {seed}\nfrom {document:?}\ninto {output:?}\n{notes:?}");

    if translator == StandInTranslator::Unchanged {
        assert_eq!(output, document, "{}", context());
        assert_eq!(notes, []);
        return (output, notes);
    }
    assert_eq!(layout(&output), layout(document), "{}", context());
    let (mut before, mut after) = (kept_things(document), kept_things(&output));
    // A line break may go, but not without a word.
    let [before_it, after_it] = [&mut before, &mut after].map(|things| things.remove("break"));
    let is_told = notes.iter().any(|note| note.reason.contains("line break"));
    assert!(
        after_it == before_it || (is_told && after_it < before_it),
        "{after_it:?} of {before_it:?} line breaks: {}",
        context()
    );
    assert_eq!(after, before, "{}", context());
    let (before, after) = (formatting(document), formatting(&output));
    if notes.is_empty() {
        assert_eq!(after, before, "{}", context());
    } else {
        assert!(
            (0..3).all(|kind| after[kind] <= before[kind]),
            "{}",
            context()
        );
    }
    check_every_text(&elements, &translations, &output, &notes, &context);
    let (before, after) = judge::pages(document, &output);
    let all_kept = notes.iter().all(|note| note.kept_original);
    if translator == StandInTranslator::WellBehaved && all_kept {
        assert_eq!(after, before, "{}", context());
    } else {
        assert_eq!(
            judge::new_tags(&before, &after),
            BTreeMap::new(),
            "{}",
            context()
        );
    }
    if translator == StandInTranslator::WellBehaved {
        // What stays in the source language is named in a note. Whether there may be any is for the caller.
        let again = MarkdownReader.read(output.as_bytes()).unwrap();
        for element in to_translate(&again) {
            if notes.iter().any(|note| note.element == element.id) {
                continue;
            }
            let words = text_of(element).plain_text();
            assert!(
                !words.chars().any(|c| c.is_ascii_alphabetic()),
                "left untranslated: {words:?}\n{}",
                context()
            );
        }
    }
    (output, notes)
}

/// Every text of the output holds the letters that were meant: those of its translation, or those of the
/// original where a note says that it was kept.
fn check_every_text(
    elements: &[Element],
    translations: &Translations,
    output: &str,
    notes: &[TextNote],
    context: &dyn Fn() -> String,
) {
    let kept: Vec<&ElementId> = notes
        .iter()
        .filter(|note| note.kept_original)
        .map(|note| &note.element)
        .collect();
    let again = MarkdownReader.read(output.as_bytes()).unwrap();
    assert_eq!(again.len(), elements.len(), "{}", context());
    // By what they hold, as pictures that changed places change the order of their descriptions.
    let mut meant: Vec<String> = elements
        .iter()
        .map(|element| {
            let translation = translations.get(&element.id);
            match translation.filter(|_| !kept.contains(&&element.id)) {
                Some(translation) => letters_of(element, &translation.plain_text()),
                None => letters_of(element, &text_of(element).plain_text()),
            }
        })
        .collect();
    let mut found: Vec<String> = again
        .iter()
        .map(|element| letters_of(element, &text_of(element).plain_text()))
        .collect();
    meant.sort();
    found.sort();
    assert_eq!(found, meant, "{}", context());
}
