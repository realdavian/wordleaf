//! Reads the text on pictures and writes the lines of each as JSON, like the program that asks the Mac's own text
//! recognition (`mac-programs/Sources/recognise-text`). One run reads one page, or some parts of it, so that whatever happens
//! to it costs one page.

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use file_formats::FoundLine;
use paddleocr::{Picture, Problem, Recogniser, languages};
use serde::Serialize;

const UNKNOWN_LANGUAGE: u8 = 3;

#[derive(Parser)]
#[command(
    name = "recognise-text-paddleocr",
    about = "Reads the text on pictures."
)]
struct Arguments {
    /// The language of the text as a code, such as "fr".
    #[arg(long, default_value = "en")]
    language: String,
    /// List the languages it can read, one in each line, and do nothing else.
    #[arg(long)]
    list_languages: bool,
    /// The folder of the models; without it, "text-models" beside this program.
    #[arg(long)]
    models: Option<PathBuf>,
    /// PNG files.
    #[arg(required_unless_present = "list_languages")]
    pictures: Vec<PathBuf>,
}

#[derive(Serialize)]
struct Found {
    lines: Vec<FoundLine>,
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let arguments = Arguments::parse();
    if arguments.list_languages {
        for language in languages() {
            println!("{language}");
        }
        return Ok(ExitCode::SUCCESS);
    }
    let models = match arguments.models {
        Some(folder) => folder,
        None => std::env::current_exe()?.with_file_name("text-models"),
    };
    let recogniser = match Recogniser::load(&models, &arguments.language) {
        Err(problem @ Problem::UnknownLanguage) => {
            eprintln!("{problem}");
            return Ok(ExitCode::from(UNKNOWN_LANGUAGE));
        }
        recogniser => recogniser?,
    };
    let mut found = Vec::with_capacity(arguments.pictures.len());
    for file in &arguments.pictures {
        let picture = Picture::read(&std::fs::read(file)?)?;
        let lines = recogniser.recognise(&picture)?;
        found.push(Found { lines });
    }
    serde_json::to_writer(std::io::stdout().lock(), &found)?;
    Ok(ExitCode::SUCCESS)
}
