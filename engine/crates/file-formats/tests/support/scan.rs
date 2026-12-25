//! A file with two pages from a scanner and one with real text, and what a program finds on the two.

use std::sync::OnceLock;

use document_model::{Element, PageBox, Policy};
use file_formats::{
    FoundLine, IDocumentReader, IPagePictures, PageFindings, PagePicture, PdfReader,
    RecognisedPage, RecognisedPages,
};

pub const SCAN: &[u8] = include_bytes!("../fixtures/made-up-scan.pdf");
const FOUND: [&str; 2] = [
    include_str!("../fixtures/made-up-scan page 1.json"),
    include_str!("../fixtures/made-up-scan page 2.json"),
];

pub fn lines(page: u32) -> Vec<FoundLine> {
    #[derive(serde::Deserialize)]
    struct Found {
        lines: Vec<FoundLine>,
    }
    let found: Vec<Found> = serde_json::from_str(FOUND[page as usize - 1]).unwrap();
    found.into_iter().next().unwrap().lines
}

pub fn picture(page: u32) -> &'static PagePicture {
    static PICTURES: [OnceLock<PagePicture>; 2] = [OnceLock::new(), OnceLock::new()];
    PICTURES[page as usize - 1].get_or_init(|| PdfReader.picture(SCAN, page).unwrap())
}

/// Page 1 with these lines on it.
pub fn page_1(lines: &[FoundLine]) -> RecognisedPage {
    let picture = picture(1);
    RecognisedPage::of(picture, picture.on_page(lines), &[])
}

/// Page 1 with these lines on it once `place` has been looked at more closely, where only `text` stands.
pub fn page_1_after(lines: &[FoundLine], place: PageBox, text: &str) -> RecognisedPage {
    let picture = picture(1);
    let closer = picture.enlarged(&place);
    #[expect(clippy::cast_precision_loss, reason = "pixels")]
    let margin = closer.height as f64 / 3.0 / closer.width as f64;
    let (left, right, top, bottom) = (margin, 1.0 - margin, 0.35, 0.65);
    let line = FoundLine {
        text: text.into(),
        sureness: 1.0,
        corners: [[left, top], [right, top], [right, bottom], [left, bottom]],
        words: Vec::new(),
    };
    let mut lines = picture.on_page(lines);
    lines.extend(closer.on_page(&[line]));
    RecognisedPage::of(picture, lines, &[place])
}

pub fn recognised() -> RecognisedPages {
    [1, 2]
        .map(|page| {
            let picture = picture(page);
            let lines = picture.on_page(&lines(page));
            (page, RecognisedPage::of(picture, lines, &[]))
        })
        .into()
}

pub fn findings(recognised: &RecognisedPages) -> PageFindings {
    PageFindings {
        recognised: recognised.clone(),
        ..PageFindings::default()
    }
}

/// The texts to translate, each with what it is.
pub fn texts(recognised: &RecognisedPages) -> Vec<String> {
    let elements = PdfReader.read_with(SCAN, &findings(recognised)).unwrap();
    let to_translate = |element: &&Element| element.policy == Policy::Translate;
    elements
        .iter()
        .filter(to_translate)
        .map(|element| {
            let text = super::written(super::text_of(element));
            format!("{}: {text}", element.kind.name())
        })
        .collect()
}
