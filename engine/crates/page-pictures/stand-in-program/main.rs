//! Says about pictures what stands in files beside it: for "page 1 part 0.png" what "page 1 part 0.json" holds, and
//! nothing found when there is no such file. "how.txt" there can name something else for it to do, for every page or, as
//! in "crash at page 2", for one. The pictures that it is asked about go to "asked.txt". The languages that it says it
//! reads stand in "languages.txt"; without that file it says nothing.

use std::io::Write;
use std::path::Path;
use std::time::Duration;

fn main() -> std::process::ExitCode {
    let arguments: Vec<String> = std::env::args().collect();
    let beside = Path::new(&arguments[0]).parent().unwrap_or(Path::new("."));
    if arguments[1] == "--list-languages" {
        let Ok(languages) = std::fs::read_to_string(beside.join("languages.txt")) else {
            return 1.into();
        };
        print!("{languages}");
        return 0.into();
    }
    let pictures = match &arguments[1..] {
        [option, language, pictures @ ..] if option == "--language" => {
            if language == "tlh" {
                return 3.into();
            }
            pictures
        }
        pictures => pictures,
    };
    let name = |picture: &String| {
        let name = Path::new(picture).file_stem().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    let asked = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(beside.join("asked.txt"));
    let is_noted = asked.is_ok_and(|mut file| {
        let names: String = pictures
            .iter()
            .map(|picture| name(picture) + "\n")
            .collect();
        file.write_all(names.as_bytes()).is_ok()
    });
    let are_pictures = pictures
        .iter()
        .all(|picture| std::fs::read(picture).is_ok_and(|file| file.starts_with(b"\x89PNG")));
    if !is_noted || !are_pictures {
        return 1.into();
    }
    let how = std::fs::read_to_string(beside.join("how.txt")).unwrap_or_default();
    let (what, page) = how
        .trim()
        .split_once(" at ")
        .unwrap_or((how.trim(), "page"));
    match what {
        _ if !pictures
            .iter()
            .any(|picture| name(picture).starts_with(page)) => {}
        "crash" => std::process::abort(),
        "talk" => {
            println!("I see a page.");
            return 0.into();
        }
        "leave one out" => {
            println!("[]");
            return 0.into();
        }
        "hang" => std::thread::sleep(Duration::from_secs(60)),
        _ => {}
    }
    let found: Vec<String> = pictures
        .iter()
        .map(|picture| {
            std::fs::read_to_string(beside.join(name(picture) + ".json"))
                .unwrap_or_else(|_| r#"{"lines": [], "parts": []}"#.into())
        })
        .collect();
    println!("[{}]", found.join(","));
    0.into()
}
