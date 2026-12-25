//! Puts every Word and PowerPoint file of a folder through the reader and the writer, with a stand-in for the translation:
//! `cargo run --release --example try_office_files <folder> <folder for the results> [language] [misbehaving]`.
#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stdout)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use document_model::{Content, MarkedText, Policy};
use file_formats::{Translations, WritingSettings, load_file, recognise};
use stand_in_translators::StandInTranslator;

fn files(folder: &Path, found: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = folder.read_dir().unwrap().flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::path);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            files(&path, found);
        } else if path.extension().is_some_and(|ending| {
            ["docx", "docm", "pptx", "pptm", "ppsx", "ppsm", "potx"]
                .iter()
                .any(|known| ending == *known)
        }) {
            found.push(path);
        }
    }
}

fn translate(text: &MarkedText, misbehaves: bool, number: usize) -> MarkedText {
    let ways = StandInTranslator::MISBEHAVING;
    let way = if misbehaves {
        ways[number % ways.len()]
    } else {
        StandInTranslator::WellBehaved
    };
    way.translate(text, u64::try_from(number).unwrap())
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let from = arguments.next().unwrap();
    let to = PathBuf::from(arguments.next().unwrap());
    let language = arguments.next().unwrap_or_else(|| "fr".into());
    let misbehaves = arguments.next().is_some();
    std::fs::create_dir_all(&to).unwrap();
    let mut found = Vec::new();
    files(Path::new(&from), &mut found);
    let mut reasons: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in &found {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let start = Instant::now();
        let read = load_file(path).and_then(|content| {
            let file_type = recognise(path, &content)?;
            Ok((file_type.reader.read(&content)?, content, file_type))
        });
        let (elements, content, file_type) = match read {
            Ok(read) => read,
            Err(problem) => {
                reasons.entry(problem.to_string()).or_default().push(name);
                continue;
            }
        };
        let translations: Translations = elements
            .iter()
            .filter(|element| element.policy == Policy::Translate)
            .filter_map(|element| match &element.source {
                Some(Content::Text(text)) => Some((
                    element.id.clone(),
                    translate(text, misbehaves, element.id.0.parse().unwrap_or(0)),
                )),
                _ => None,
            })
            .collect();
        let texts = translations.len();
        let settings = WritingSettings {
            target_language: language.clone(),
            ..WritingSettings::default()
        };
        match file_type
            .writer
            .write(&content, elements, &translations, &settings)
        {
            Ok(written) => {
                std::fs::write(to.join(&name), &written.content).unwrap();
                let again = file_type
                    .reader
                    .read(&written.content)
                    .map(|read| read.len());
                println!(
                    "{texts:6} texts, {:3} notes, {:5} ms, again {again:?}  {name}",
                    written.notes.len(),
                    start.elapsed().as_millis()
                );
                for note in written.notes {
                    let known = reasons.entry(format!("note: {}", note.reason)).or_default();
                    known.push(name.clone());
                }
            }
            Err(problem) => reasons
                .entry(format!("NOT WRITTEN: {problem}"))
                .or_default()
                .push(name),
        }
    }
    println!("{} files", found.len());
    for (reason, files) in reasons {
        println!("{:4}  {reason}\n      {}", files.len(), files.join(", "));
    }
}
