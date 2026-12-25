use std::path::Path;

use file_formats::{FoundLine, FoundWord};
use rten::{Model, ModelOptions};

use crate::letters::{LineReader, ReadLine};
use crate::lines::LineFinder;
use crate::picture::{Part, Picture};
use crate::scripts::script_of;

/// What is less sure is more often a drawing than words.
const SURE_ENOUGH: f32 = 0.5;

/// By how much a part is taller than wide when its words may run up or down the page, and when they surely do.
const MAYBE_SIDEWAYS: f32 = 1.5;
const SURELY_SIDEWAYS: f32 = 4.0;

/// Why a picture is not read.
#[derive(Debug, thiserror::Error)]
pub enum Problem {
    #[error("there is no model for this language")]
    UnknownLanguage,
    #[error("the file is not a picture that can be read")]
    NotAPicture,
    #[error("the models are missing or damaged")]
    Models,
    #[error("a model failed: {0}")]
    Failed(String),
}

impl From<rten::RunError> for Problem {
    fn from(error: rten::RunError) -> Self {
        Self::Failed(error.to_string())
    }
}

impl From<rten::TryFromValueError> for Problem {
    fn from(_: rten::TryFromValueError) -> Self {
        Self::Models
    }
}

/// The models for one language.
pub struct Recogniser {
    finder: LineFinder,
    reader: LineReader,
}

impl Recogniser {
    /// `models` is the folder that `make_text_models.py` has made.
    pub fn load(models: &Path, language: &str) -> Result<Self, Problem> {
        let script = script_of(language).ok_or(Problem::UnknownLanguage)?;
        let model = |name: &str| -> Result<Model, Problem> {
            let file = models.join(format!("{name}.onnx"));
            let options = ModelOptions::with_all_ops();
            options.load_file(file).map_err(|_| Problem::Models)
        };
        let letters = std::fs::read_to_string(models.join(format!("{}.txt", script.name)))
            .map_err(|_| Problem::Models)?;
        Ok(Self {
            finder: LineFinder(model("lines")?),
            reader: LineReader {
                model: model(script.name)?,
                letters: letters.split_terminator('\n').map(Into::into).collect(),
                is_right_to_left: script.is_right_to_left,
            },
        })
    }

    /// The lines of text in the picture.
    pub fn recognise(&self, picture: &Picture) -> Result<Vec<FoundLine>, Problem> {
        let parts = self.finder.find(picture)?;
        let ways: Vec<Vec<Part>> = parts.iter().map(ways_to_read).collect();
        let read = self.reader.read(picture, &ways.concat())?;
        let mut read = ways.concat().into_iter().zip(read);
        let lines = ways.iter().filter_map(|ways| {
            let read = read.by_ref().take(ways.len());
            let (part, line) =
                read.max_by(|(_, one), (_, other)| one.sureness.total_cmp(&other.sureness))?;
            let is_read = line.sureness >= SURE_ENOUGH && !line.text.is_empty();
            is_read.then(|| found(&part, line, picture))
        });
        Ok(lines.collect())
    }
}

/// A tall part holds a word that runs up or down the page, or one narrow letter. Only reading it tells.
fn ways_to_read(part: &Part) -> Vec<Part> {
    let taller = part.height() / part.width().max(1.0);
    let sideways = [part.read_upwards(), part.read_downwards()];
    if taller < MAYBE_SIDEWAYS {
        vec![*part]
    } else if taller < SURELY_SIDEWAYS {
        [&[*part][..], &sideways].concat()
    } else {
        sideways.to_vec()
    }
}

/// The line with its places as shares of the picture.
fn found(part: &Part, line: ReadLine, picture: &Picture) -> FoundLine {
    let (width, height) = (picture.width as f64, picture.height as f64);
    let corners = part
        .0
        .map(|[x, y]| [f64::from(x) / width, f64::from(y) / height]);
    let across = |share: f64| corners[0][0] + share * (corners[1][0] - corners[0][0]);
    let words = line.words.into_iter().map(|word| FoundWord {
        left: across(word.left),
        right: across(word.right),
        ..word
    });
    FoundLine {
        words: words.collect(),
        text: line.text,
        sureness: f64::from(line.sureness),
        corners,
    }
}
