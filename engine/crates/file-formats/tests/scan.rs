//! The reader and writer interfaces are enough for a scan: a file of pictures of pages, with no text in it.
//! What its blocks say and where they are is not in the file for a writer to read again; it comes with the
//! elements. The format here is made up.
#![allow(clippy::unwrap_used)]

use document_model::{
    Content, Element, ElementId, ElementKind, ElementState, Location, MarkedText, PageBox, Place,
    Policy,
};
use file_formats::{
    FileProblem, IDocumentReader, IDocumentWriter, Translations, WritingSettings, WrittenDocument,
};

/// The rows of each page, 1 where there is ink and 0 where there is none. A file is the number of its
/// pages, then for each page its height and its rows.
fn pages(mut content: &[u8]) -> Result<Vec<&[u8]>, FileProblem> {
    let mut next = |length: usize| {
        let (taken, rest) = content
            .split_at_checked(length)
            .ok_or(FileProblem::Unreadable)?;
        content = rest;
        Ok::<_, FileProblem>(taken)
    };
    let number = next(1)?[0];
    (0..number)
        .map(|_| {
            let height = next(1)?[0];
            next(height.into())
        })
        .collect()
}

struct ScanReader;

impl IDocumentReader for ScanReader {
    fn recognise(&self, content: &[u8]) -> Result<(), FileProblem> {
        pages(content).map(|_| ())
    }

    /// An element for each run of inked rows, with its place and without its text.
    fn read(&self, content: &[u8]) -> Result<Vec<Element>, FileProblem> {
        let mut elements = Vec::new();
        for (rows, page) in pages(content)?.into_iter().zip(1..) {
            let mut top = 0;
            for (block, paragraph) in rows
                .split(|&row| row == 0)
                .filter(|block| !block.is_empty())
                .zip(1..)
            {
                top += rows[top..].iter().position(|&row| row != 0).unwrap();
                let area = PageBox {
                    x: 0.0,
                    y: top as f64,
                    width: 100.0,
                    height: block.len() as f64,
                };
                top += block.len();
                elements.push(Element {
                    id: ElementId(format!("{page}.{paragraph}")),
                    kind: ElementKind::TEXT,
                    places: vec![Place::new(Location::Page {
                        page,
                        paragraph,
                        area,
                    })],
                    source: None,
                    policy: Policy::Translate,
                    style: None,
                    translation: None,
                    state: ElementState::Pending,
                });
            }
        }
        Ok(elements)
    }

    fn version(&self) -> u32 {
        1
    }
}

/// Puts each translation where its element says, in a layer after the pictures.
struct ScanWriter;

impl IDocumentWriter for ScanWriter {
    fn write(
        &self,
        original: &[u8],
        elements: Vec<Element>,
        translations: &Translations,
        _: &WritingSettings,
    ) -> Result<WrittenDocument, FileProblem> {
        let pages = pages(original)?;
        let mut content = original.to_vec();
        let mut placed = 0;
        for element in elements {
            let Some(translation) = translations.get(&element.id) else {
                continue;
            };
            placed += 1;
            for place in element.places {
                let Location::Page { page, area, .. } = place.location else {
                    return Err(FileProblem::TranslationsDoNotFit);
                };
                let rows = pages.get(page as usize - 1);
                let bottom = area.y + area.height;
                if rows.is_none_or(|rows| bottom > rows.len() as f64) {
                    return Err(FileProblem::TranslationsDoNotFit);
                }
                let line = format!(
                    "page {page}, rows {} to {bottom}: {}\n",
                    area.y,
                    translation.plain_text()
                );
                content.extend_from_slice(line.as_bytes());
            }
        }
        if placed != translations.len() {
            return Err(FileProblem::TranslationsDoNotFit);
        }
        Ok(WrittenDocument {
            content,
            notes: Vec::new(),
        })
    }
}

/// Two pages: two blocks on the first, one on the second.
const SCAN: [u8; 12] = [2, 6, 1, 1, 0, 0, 1, 0, 3, 0, 1, 1];

/// The elements of the scan, after a step that recognises letters has found what each block says.
fn recognised() -> Vec<Element> {
    let mut elements = ScanReader.read(&SCAN).unwrap();
    assert!(elements.iter().all(|element| element.source.is_none()));
    for (element, words) in elements.iter_mut().zip(["one", "two", "three"]) {
        element.source = Some(Content::Text(MarkedText::from(words)));
    }
    elements
}

fn translations() -> Translations {
    [("1.1", "un"), ("1.2", "deux"), ("2.1", "trois")]
        .into_iter()
        .map(|(id, words)| (ElementId(id.into()), MarkedText::from(words)))
        .collect()
}

#[test]
fn a_scan_is_written_from_the_places_that_the_elements_bring() {
    let written = ScanWriter
        .write(
            &SCAN,
            recognised(),
            &translations(),
            &WritingSettings::default(),
        )
        .unwrap();

    assert_eq!(written.content[..SCAN.len()], SCAN);
    assert_eq!(
        std::str::from_utf8(&written.content[SCAN.len()..]).unwrap(),
        "page 1, rows 0 to 2: un\npage 1, rows 4 to 5: deux\npage 2, rows 1 to 3: trois\n"
    );
}

#[test]
fn without_the_elements_or_with_those_of_another_scan_there_is_no_file() {
    let another = [1, 3, 0, 1, 1];
    for (original, elements) in [(&SCAN[..], Vec::new()), (&another[..], recognised())] {
        assert_eq!(
            ScanWriter.write(
                original,
                elements,
                &translations(),
                &WritingSettings::default()
            ),
            Err(FileProblem::TranslationsDoNotFit)
        );
    }
}
