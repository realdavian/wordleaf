//! Finds the paragraphs, figures, tables and formulas on pictures of pages and writes the parts of each as JSON. One run
//! looks at one page or a few, so that whatever happens to it costs no more.

use std::error::Error;
use std::path::PathBuf;

use clap::Parser;
use file_formats::FoundPart;
use paddleocr::{LayoutFinder, Picture};
use serde::Serialize;

#[derive(Parser)]
#[command(
    name = "find-layout-paddleocr",
    about = "Finds the paragraphs, figures, tables and formulas on pictures of pages."
)]
struct Arguments {
    /// The folder of the models; without it, "text-models" beside this program.
    #[arg(long)]
    models: Option<PathBuf>,
    /// PNG files.
    #[arg(required = true)]
    pictures: Vec<PathBuf>,
}

#[derive(Serialize)]
struct Found {
    parts: Vec<FoundPart>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments = Arguments::parse();
    let models = match arguments.models {
        Some(folder) => folder,
        None => std::env::current_exe()?.with_file_name("text-models"),
    };
    let finder = LayoutFinder::load(&models)?;
    let mut found = Vec::with_capacity(arguments.pictures.len());
    for file in &arguments.pictures {
        let parts = finder.find(&Picture::read(&std::fs::read(file)?)?)?;
        found.push(Found { parts });
    }
    serde_json::to_writer(std::io::stdout().lock(), &found)?;
    Ok(())
}
