//! Every construct next to, inside and across every other one, in every sort of block, and thousands of
//! lines of their halves put together by chance. Whatever a file holds, it is read, it is written byte for
//! byte when nothing is changed, and a translation of any sort gives a file.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use document_model::{Content, MarkedText, Piece, Policy};
use file_formats::{
    FileProblem, IDocumentReader, IDocumentWriter, MarkdownReader, MarkdownWriter, Translations,
    WritingSettings,
};
use stand_in_translators::{SeededRandom, StandInTranslator};

/// What opens and what closes each construct that can hold others.
const AROUND: &[(&str, &str)] = &[
    ("*", "*"),
    ("**", "**"),
    ("_", "_"),
    ("~~", "~~"),
    ("[", "](u)"),
    ("[", "](u \"the title\")"),
    ("[", "](#top)"),
    ("[", "][r]"),
    ("![", "](p.png)"),
    ("![", "](p.png \"the title\")"),
    ("<code>", "</code>"),
    ("<kbd>", "</kbd>"),
    ("<samp>", "</samp>"),
    ("<var>", "</var>"),
    ("<b>", "</b>"),
    ("<a href=\"#top\">", "</a>"),
    ("<!--", "-->"),
    ("`", "`"),
    ("$", "$"),
    ("(", ")"),
];

/// What holds nothing.
const ALONE: &[&str] = &[
    "word",
    "two words",
    ":tada:",
    "www.a.io",
    "https://a.io/x_y",
    "<https://a.io>",
    "a@b.io",
    "[^n]",
    "<br>",
    "&amp;",
    "\\*",
    "\\",
    "*",
    "**",
    "_",
    "~",
    "`",
    "$",
    "[",
    "]",
    "<",
    ">",
    "|",
    "#",
    "!",
    "\"",
    "'",
    "1.",
    "-",
    "=",
    ":",
    "{",
    "}",
    "",
];

fn nested_and_crossed() -> Vec<String> {
    let mut lines = Vec::new();
    for &(open, close) in AROUND {
        for &(other, end) in AROUND {
            lines.push(format!("see {open}one {other}two{end} three{close} now"));
            lines.push(format!("{open}one{close}{other}two{end}"));
            lines.push(format!("see {open}one {other}two{close} three{end} now"));
        }
        for alone in ALONE {
            lines.push(format!("see {open}{alone}{close} now"));
            lines.push(format!("see {open}one {alone}{close} or {alone} now"));
            lines.push(format!("see {alone} {open}one{close}{alone}"));
        }
    }
    lines
}

fn by_chance(count: u64) -> Vec<String> {
    let mut halves: Vec<&str> = ALONE.to_vec();
    halves.extend(AROUND.iter().flat_map(|&(open, close)| [open, close]));
    (0..count)
        .map(|seed| {
            let mut random = SeededRandom::new(seed);
            let mut line = String::new();
            for _ in 0..2 + random.below(9) {
                line.push_str(halves[random.below(halves.len())]);
                if random.below(2) == 0 {
                    line.push(' ');
                }
            }
            line
        })
        .collect()
}

/// The line in each sort of block, with what it may refer to.
fn documents(line: &str, number: usize) -> String {
    let cell = line.replace("\\|", "|").replace('|', "\\|");
    let block = match number % 7 {
        0 => format!("{line}\n"),
        1 => format!("## {line}\n"),
        2 => format!("- {line}\n"),
        3 => format!("| {cell} |\n|---|\n| {cell} |\n"),
        4 => format!("> {line}\n"),
        5 => format!("w[^z]\n\n[^z]: {line}\n"),
        _ => format!("{line}\nand {line}\n"),
    };
    format!("{block}\n# Top\n\n[r]: u\n[^n]: note\n")
}

/// What a line can begin with, to make it part of some block.
const BEGINNINGS: &[&str] = &[
    "",
    "",
    "",
    "",
    "# ",
    "> ",
    "- ",
    "1. ",
    "* [ ] ",
    "    ",
    "\t",
    "  ",
    "```",
    "~~~",
    "---",
    "+++",
    "===",
    "***",
    "| ",
    "|---|",
    "$$",
    "<div>",
    "</div>",
    "<p align=\"center\">",
    "<details><summary>",
    "<!--",
    "<pre>",
    "[r]: ",
    "[^n]: ",
    "> [!NOTE]",
    "key: ",
];

/// Several lines of chance, which make and end blocks as they come.
fn documents_by_chance(count: u64) -> Vec<String> {
    let mut halves: Vec<&str> = ALONE.to_vec();
    halves.extend(AROUND.iter().flat_map(|&(open, close)| [open, close]));
    (0..count)
        .map(|seed| {
            let mut random = SeededRandom::new(seed + 1_000_000);
            let mut document = String::new();
            for _ in 0..2 + random.below(7) {
                document.push_str(BEGINNINGS[random.below(BEGINNINGS.len())]);
                for _ in 0..random.below(6) {
                    document.push_str(halves[random.below(halves.len())]);
                    if random.below(2) == 0 {
                        document.push(' ');
                    }
                }
                document.push_str(["\n", "\n", "\n", "\n\n", "\r\n", "  \n"][random.below(6)]);
            }
            document
        })
        .collect()
}

/// Each mark stands once, and the pairs are whole and nested.
fn is_well_formed(text: &MarkedText) -> bool {
    let mut open = Vec::new();
    let mut seen = BTreeSet::new();
    for piece in text.pieces() {
        match piece {
            Piece::Start(mark) => {
                open.push(mark.number);
                if !seen.insert(mark.number) {
                    return false;
                }
            }
            Piece::Single(mark) => {
                if !seen.insert(mark.number) {
                    return false;
                }
            }
            Piece::End(number) => {
                if open.pop() != Some(*number) {
                    return false;
                }
            }
            Piece::Text(_) => {}
        }
    }
    open.is_empty() && seen.iter().copied().eq(1..=seen.len() as u32)
}

fn check(document: &str, seed: u64) -> Result<(), String> {
    let elements = match MarkdownReader.read(document.as_bytes()) {
        Ok(elements) => elements,
        Err(FileProblem::NothingToTranslate) => return Ok(()),
        Err(problem) => return Err(format!("not read: {problem}")),
    };
    let texts: Vec<_> = elements
        .iter()
        .filter(|element| element.policy == Policy::Translate)
        .filter_map(|element| match &element.source {
            Some(Content::Text(text)) => Some((element.id.clone(), text.clone())),
            _ => None,
        })
        .collect();
    if let Some((_, text)) = texts.iter().find(|(_, text)| !is_well_formed(text)) {
        return Err(format!("marks out of order: {text:?}"));
    }
    let translators = [
        StandInTranslator::Unchanged,
        StandInTranslator::WellBehaved,
        StandInTranslator::MISBEHAVING[seed as usize % StandInTranslator::MISBEHAVING.len()],
    ];
    for translator in translators {
        let translations: Translations = texts
            .iter()
            .zip(seed..)
            .map(|((id, text), number)| (id.clone(), translator.translate(text, number)))
            .collect();
        let written = MarkdownWriter
            .write(
                document.as_bytes(),
                elements.clone(),
                &translations,
                &WritingSettings::default(),
            )
            .map_err(|problem| format!("{translator:?}: no file: {problem}"))?;
        if translator == StandInTranslator::Unchanged
            && (written.content != document.as_bytes()
                || written.notes.len() != elements.len() - texts.len())
        {
            let output = String::from_utf8_lossy(&written.content);
            return Err(format!(
                "changed by nothing: {output:?} {:?}",
                written.notes
            ));
        }
    }
    Ok(())
}

#[test]
fn whatever_a_file_holds_it_is_read_and_written() {
    let mut lines = nested_and_crossed();
    lines.extend(by_chance(30_000));
    let mut documents: Vec<String> = lines
        .iter()
        .enumerate()
        // The nestings in every sort of block, and each line of chance in one.
        .flat_map(|(at, line)| {
            let blocks = if at < lines.len() - 30_000 {
                0..7
            } else {
                at..at + 1
            };
            blocks.map(move |number| documents(line, number))
        })
        .collect();
    documents.extend(documents_by_chance(30_000));

    let threads = std::thread::available_parallelism().map_or(1, |count| count.get().min(4));
    let failures: Vec<(String, String)> = std::thread::scope(|scope| {
        let parts: Vec<_> = (0..threads)
            .map(|part| {
                let documents = &documents;
                scope.spawn(move || {
                    let mut failures = Vec::new();
                    for seed in (part..documents.len()).step_by(threads) {
                        let document = &documents[seed];
                        let outcome =
                            catch_unwind(AssertUnwindSafe(|| check(document, seed as u64)));
                        let why = match outcome {
                            Ok(Ok(())) => continue,
                            Ok(Err(why)) => why,
                            Err(_) => "panic".into(),
                        };
                        failures.push((why, document.clone()));
                    }
                    failures
                })
            })
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().unwrap())
            .collect()
    });

    println!("{} documents", documents.len());
    let shortest = |wanted: &str| {
        failures
            .iter()
            .filter(|(why, _)| why.starts_with(wanted))
            .min_by_key(|(_, document)| document.len())
    };
    let examples: Vec<_> = ["panic", "marks", "not read", "changed", ""]
        .iter()
        .filter_map(|wanted| shortest(wanted))
        .collect();
    assert!(
        failures.is_empty(),
        "{} fail, such as {examples:#?}",
        failures.len()
    );
}

#[test]
fn what_stands_between_two_tags_of_code_stays_whole() {
    for document in [
        "Use <code>SELECT *</code> or COUNT(*) here.\n",
        "*a <code>b* c</code>\n",
        "<kbd>[Docs](d.md \"Read them\")</kbd>\n",
        "# Installation\n\n<kbd>[Install](#installation)</kbd>\n",
        "<code>a ![b](c.png) d</code>\n",
    ] {
        assert_eq!(check(document, 0), Ok(()), "{document}");
    }
}

#[test]
fn a_forced_line_break_in_a_description_ends_there() {
    // What follows the picture belongs to another list of marks than the break does.
    for document in ["![<b>  \n]()*\n", "`x` ![\\\n]() more `y` words\n"] {
        assert_eq!(check(document, 0), Ok(()), "{document}");
    }
}
