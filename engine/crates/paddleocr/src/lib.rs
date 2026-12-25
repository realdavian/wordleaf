//! Reads the text on pictures with the models of PaddleOCR, on any computer: one model finds the lines, and another
//! reads them, of which there is one for each script. A third one finds the parts of a page. The models are made by `engine/text-models/make_text_models.py`.

mod layout;
mod letters;
mod lines;
mod picture;
mod recogniser;
mod scripts;

pub use layout::LayoutFinder;
pub use picture::Picture;
pub use recogniser::{Problem, Recogniser};
pub use scripts::languages;
