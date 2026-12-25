//! Which texts stand on which page. Flowing text has no pages, so it is divided into parts of about a page.

use std::collections::BTreeMap;

use document_model::{Location, MarkedText};
use document_steps::{DocumentText, texts_to_translate};

use crate::answers::Sheet;

/// About how many letters fill a page, and how many a line that ends early takes up at least.
const LETTERS_ON_A_PAGE: usize = 2_400;
const LEAST_FOR_A_TEXT: usize = 80;

/// The texts to translate of a document, sheet by sheet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) sheets: Vec<Sheet>,
    /// The unit of each text, in the order of the sheets.
    pub(crate) units: Vec<String>,
    /// Where each stands, in words.
    pub(crate) places: Vec<String>,
}

impl Layout {
    pub(crate) fn of(document: &DocumentText) -> Self {
        // Each text with its unit, its place and its length, by the number of its sheet.
        let mut sheets: BTreeMap<u32, Vec<(String, String, usize)>> = BTreeMap::new();
        let (mut part, mut filled) = (1, 0);
        for (element, text) in texts_to_translate(document) {
            let length = length_of(text);
            let sheet = match element.places.first().map(|place| &place.location) {
                Some(Location::Page { page, .. }) => *page,
                Some(Location::Slide { slide, .. }) => *slide,
                Some(Location::Body { .. }) | None => {
                    let takes = length.max(LEAST_FOR_A_TEXT);
                    if filled > 0 && filled + takes > LETTERS_ON_A_PAGE {
                        part += 1;
                        filled = 0;
                    }
                    filled += takes;
                    part
                }
            };
            let text = (element.id.0.clone(), element.place_in_words(), length);
            sheets.entry(sheet).or_default().push(text);
        }
        // A page without text is shown too, so that the pages can be counted.
        let last = sheets.last_key_value().map_or(0, |(number, _)| *number);
        let mut layout = Self::default();
        for number in 1..=last {
            let mut sheet = Sheet {
                name: number.to_string(),
                texts: Vec::new(),
            };
            for (unit, place, length) in sheets.remove(&number).unwrap_or_default() {
                sheet.texts.push(length);
                layout.units.push(unit);
                layout.places.push(place);
            }
            layout.sheets.push(sheet);
        }
        layout
    }
}

pub(crate) fn length_of(text: &MarkedText) -> usize {
    text.plain_text().chars().count()
}

#[cfg(test)]
mod tests {
    use file_formats::file_types;

    use super::*;

    fn markdown(text: &str) -> Layout {
        let file_type = &file_types()[0];
        Layout::of(&DocumentText {
            file_type: file_type.name.into(),
            elements: file_type.reader.read(text.as_bytes()).unwrap(),
        })
    }

    #[test]
    fn flowing_text_is_divided_into_sheets_of_about_a_page() {
        let paragraph = "word ".repeat(200);
        let layout = markdown(&format!(
            "# Head\n\n{}",
            format!("{paragraph}\n\n").repeat(5)
        ));

        let names: Vec<&str> = layout
            .sheets
            .iter()
            .map(|sheet| sheet.name.as_str())
            .collect();
        assert_eq!(names, ["1", "2", "3"]);
        let texts: Vec<usize> = layout
            .sheets
            .iter()
            .map(|sheet| sheet.texts.len())
            .collect();
        assert_eq!(texts, [3, 2, 1]);
        assert_eq!(layout.units.len(), 6);
        assert_eq!(layout.places.len(), 6);
    }

    #[test]
    fn a_text_longer_than_a_page_is_on_one_sheet() {
        let layout = markdown(&"word ".repeat(2_000));

        assert_eq!(layout.sheets.len(), 1);
        assert_eq!(layout.units.len(), 1);
    }
}
