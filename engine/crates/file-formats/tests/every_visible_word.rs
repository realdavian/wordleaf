//! Every word that a reader of the page sees is in a text that is translated, or in what is said to be left
//! in the original. The page is as comrak, which follows GitHub's renderer, makes it of the translation.
#![allow(clippy::unwrap_used, clippy::panic)]

mod support;

use std::collections::HashSet;

use comrak::{Options, markdown_to_html};
use document_model::{Content, Element, Piece, Policy};
use file_formats::{
    FileProblem, IDocumentReader, IDocumentWriter, MarkdownReader, MarkdownWriter, Translations,
    WritingSettings,
};
use pulldown_cmark::{Options as ReadAs, Parser};
use stand_in_translators::StandInTranslator;
use support::judge;
use support::made_up::document;

/// How the front matter of the made-up documents that is data begins. GitHub shows it apart, as data.
const DATA: [&str; 3] = ["---\ntitle: Kept\n", "---\n# a comment\n", "+++\ntitle = "];

fn page(markdown: &str) -> String {
    let markdown = markdown
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n");
    // comrak takes whatever stands between two lines of dashes for front matter, so what is data is taken
    // off here and the rest is left to it as text.
    let mut markdown = markdown.as_str();
    if DATA.iter().any(|data| markdown.starts_with(data)) {
        let end = &markdown[..3];
        markdown = markdown[3..]
            .split_once(&format!("\n{end}\n"))
            .map_or(markdown, |(_, body)| body);
    }
    let mut options = Options::default();
    options.extension.autolink = true;
    options.extension.footnotes = true;
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.tasklist = true;
    options.render.r#unsafe = true;
    markdown_to_html(markdown, &options)
}

/// The text of a page and what its tags say for a picture or on hovering, without what stands in code.
fn seen(html: &str) -> String {
    let mut seen = String::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        seen.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        if !rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || "/!?".contains(c)) {
            seen.push('<');
            rest = &rest[1..];
            continue;
        }
        let mut quote = None;
        let mut end = rest.len();
        for (at, c) in rest.char_indices() {
            match quote {
                Some(open) if c == open => quote = None,
                Some(_) => {}
                None if c == '"' || c == '\'' => quote = Some(c),
                None if c == '>' => {
                    end = at + 1;
                    break;
                }
                None => {}
            }
        }
        let tag = &rest[..end];
        rest = &rest[end..];
        for attribute in [" alt=", " title="] {
            if let Some(value) = tag.split(attribute).nth(1) {
                let quoted = value.chars().next().filter(|&c| c == '"' || c == '\'');
                let value = match quoted {
                    Some(quote) => value[1..].split(quote).next(),
                    None => value.split([' ', '>']).next(),
                };
                // comrak gives a tag in a picture's description as part of what it says, which is no word.
                let mut value = value.unwrap_or_default().to_string();
                while let Some(start) = value.find("&lt;") {
                    let end = value[start..]
                        .find("&gt;")
                        .map_or(value.len(), |at| start + at + 4);
                    value.replace_range(start..end, " ");
                }
                seen.push_str(&format!(" {value} "));
            }
        }
        let name: String = tag[1..]
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        if ["code", "pre", "kbd", "samp", "var", "script", "style"].contains(&name.as_str()) {
            let closing = format!("</{name}");
            rest = rest.find(&closing).map_or("", |at| &rest[at..]);
        }
        seen.push(' ');
    }
    seen.push_str(rest);
    for (entity, shown) in [
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
    ] {
        seen = seen.replace(entity, shown);
    }
    // Any other reference by name is a sign, or a letter of a word that is seen without it.
    let mut parts = seen.split('&');
    let mut read = parts.next().unwrap_or_default().to_string();
    for part in parts {
        match part.split_once(';') {
            Some(("amp", rest)) => read = read + "&" + rest,
            Some((name, rest)) if name.bytes().all(|b| b.is_ascii_alphanumeric()) => {
                read = read + " " + rest;
            }
            _ => read = read + "&" + part,
        }
    }
    read
}

/// The formulas of the made-up documents. comrak, which knows none, shows them as text.
const FORMULAS: [&str; 4] = ["$x^2$", "$a|b$", "$$y$$", "$$\nx | y\n$$"];

fn without_formulas(seen: &str) -> String {
    FORMULAS
        .iter()
        .fold(seen.to_string(), |seen, formula| seen.replace(formula, " "))
}

/// The runs of plain letters in what is seen. The good translator leaves none in what it translates.
/// Addresses, formulas, the names of emoji and the sign of a note or warning are no words.
fn plain_words(seen: &str) -> Vec<String> {
    let mut text = without_formulas(seen);
    for sign in [
        "[!NOTE]",
        "[!TIP]",
        "[!IMPORTANT]",
        "[!WARNING]",
        "[!CAUTION]",
    ] {
        text = text.replace(sign, " ");
    }
    let mut words = Vec::new();
    for token in text.split(char::is_whitespace) {
        if ["://", "www.", "@"].iter().any(|sign| token.contains(sign)) {
            continue;
        }
        // `:white_check_mark:` and the like.
        let mut parts = token.split(':');
        let mut kept = parts.next().unwrap_or_default().to_string();
        let rest: Vec<&str> = parts.collect();
        for (at, part) in rest.iter().enumerate() {
            let is_name = at + 1 < rest.len()
                && !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_+-".contains(&b));
            kept.push(' ');
            if !is_name {
                kept.push_str(part);
            }
        }
        words.extend(
            kept.split(|c: char| !c.is_ascii_alphabetic())
                .filter(|word| !word.is_empty())
                .map(String::from),
        );
    }
    words
}

fn words_of(element: &Element) -> String {
    match &element.source {
        Some(Content::Text(text)) => {
            let words = text.pieces().iter().map(|piece| match piece {
                Piece::Text(text) => text.as_str(),
                _ => " ",
            });
            words.collect()
        }
        _ => String::new(),
    }
}

/// The plain words of the translated page that nothing says are left.
fn unsaid(document: &str) -> Vec<String> {
    let elements = match MarkdownReader.read(document.as_bytes()) {
        Err(FileProblem::NothingToTranslate) => return plain_words(&seen(&page(document))),
        elements => elements.unwrap(),
    };
    let translations: Translations = elements
        .iter()
        .filter(|element| element.policy == Policy::Translate)
        .filter_map(|element| match &element.source {
            Some(Content::Text(text)) => {
                let translated = StandInTranslator::WellBehaved.translate(text, 0);
                Some((element.id.clone(), translated))
            }
            _ => None,
        })
        .collect();
    let written = MarkdownWriter
        .write(
            document.as_bytes(),
            elements.clone(),
            &translations,
            &WritingSettings::default(),
        )
        .unwrap();
    let mut said: String = elements
        .iter()
        .filter(|element| {
            !translations.contains_key(&element.id)
                || written.notes.iter().any(|note| note.element == element.id)
        })
        .map(|element| format!("{}\n", words_of(element)))
        .collect();
    // A line that only says where a link leads is none of its words. comrak shows some of them.
    let parser = Parser::new_ext(document, ReadAs::ENABLE_MATH | ReadAs::ENABLE_GFM);
    for (label, _) in parser.reference_definitions().iter() {
        said.push_str(label);
        said.push('\n');
    }
    let said: HashSet<&str> = said.split(|c: char| !c.is_ascii_alphabetic()).collect();
    let output = String::from_utf8(written.content).unwrap();
    let mut words = plain_words(&seen(&page(&output)));
    words.retain(|word| !said.contains(word.as_str()));
    words
}

#[test]
fn no_word_stays_in_the_original_without_being_said() {
    let fixture = include_str!("fixtures/ripgrep-16.0.0-README.md");
    assert_eq!(unsaid(fixture), Vec::<String>::new());
    let prices = "It costs 20$/month or 200$/year. Set $HOME, then use `$PATH` ($5 or $6 more).\n";
    assert_eq!(unsaid(prices), Vec::<String>::new());
    let failures: Vec<(u64, Vec<String>)> = (0..2500)
        // Where GitHub reads links otherwise than the parser under us, such as by taking brackets into an
        // address, its page shows what for us is a part of a link.
        .filter(|&seed| judge::left_out(&document(seed)).is_some_and(|tags| !tags.contains("a")))
        .map(|seed| (seed, unsaid(&document(seed))))
        .filter(|(_, words)| !words.is_empty())
        .collect();
    let shortest = failures
        .iter()
        .min_by_key(|(seed, _)| document(*seed).len())
        .map(|(seed, words)| (document(*seed), words));
    assert!(
        failures.is_empty(),
        "{} documents, such as {shortest:#?}",
        failures.len()
    );
}
