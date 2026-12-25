//! The steps that look at pages as pictures before the document is read, page by page, and save each: one reads the
//! words of pages that are pictures, such as those from a scanner, and one finds the parts of every page. What looks at
//! a picture stands behind [`ITextRecogniser`] and [`ILayoutFinder`].

mod layout_finder;
mod layout_program;
mod layout_step;
mod page_source;
mod picture_program;
mod recognition_program;
mod recognition_step;
mod text_recogniser;

pub use layout_finder::ILayoutFinder;
pub use layout_program::LayoutProgram;
pub use layout_step::{FIND_LAYOUT, LAYOUT_FINDER, find_layout};
pub use recognition_program::RecognitionProgram;
pub use recognition_step::{RECOGNISE_PAGES, RECOGNISER, recognise_pages};
pub use text_recogniser::ITextRecogniser;
