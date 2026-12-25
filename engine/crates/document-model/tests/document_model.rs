//! The document model through its public side.
// This file holds only tests, so its helpers may unwrap as the tests do.
#![allow(clippy::unwrap_used)]

use document_model::{
    Alignment, Colour, Content, Document, Element, ElementId, ElementKind, ElementState, Location,
    Page, PageBox, PageKind, PageSize, PageState, Place, Policy, TextStyle,
};

fn page_box() -> PageBox {
    PageBox {
        x: 72.0,
        y: 90.5,
        width: 450.0,
        height: 36.0,
    }
}

fn element(places: Vec<Place>) -> Element {
    Element {
        id: ElementId("e12".into()),
        kind: ElementKind::LIST_ITEM,
        places,
        source: Some(Content::Text("The water rose.".into())),
        policy: Policy::Translate,
        style: Some(TextStyle {
            size: 10.5,
            colour: Colour {
                red: 0.0,
                green: 0.2,
                blue: 0.4,
            },
            weight: 700,
            is_italic: true,
            is_serif: true,
            first_baseline: 101.25,
            alignment: Alignment::Justified,
            line_count: 3,
        }),
        translation: Some(Content::Text("水位上涨。".into())),
        state: ElementState::KeptSource {
            reason: "the number changed".into(),
        },
    }
}

fn saved(document: &Document) -> Document {
    serde_json::from_str(&serde_json::to_string(document).unwrap()).unwrap()
}

#[test]
fn a_document_with_pages_is_the_same_after_being_saved() {
    let page = Page {
        number: 3,
        size: PageSize {
            width: 595.0,
            height: 842.0,
        },
        rotation: 90,
        kind: PageKind::Scanned,
        state: PageState::KeptOriginal {
            reason: "unreadable".into(),
        },
    };
    let place = Place {
        location: Location::Page {
            page: 3,
            paragraph: 2,
            area: page_box(),
        },
        anchor: Some("block 7".into()),
    };
    let document = Document {
        id: "d1".into(),
        source_file: "source.pdf".into(),
        source_language: "en".into(),
        target_language: "zh".into(),
        elements: vec![element(vec![place])],
        pages: vec![page],
    };

    assert_eq!(saved(&document), document);
}

#[test]
fn a_document_needs_no_pages() {
    let document = Document {
        id: "d2".into(),
        source_file: "source.docx".into(),
        source_language: "en".into(),
        target_language: "zh".into(),
        elements: vec![
            element(vec![Place::new(Location::Body {
                paragraph: Some(4),
                part: 2,
                heading: Some("Methods".into()),
            })]),
            element(vec![Place {
                location: Location::Slide {
                    slide: 2,
                    text_box: 1,
                },
                anchor: Some("shape 5".into()),
            }]),
        ],
        pages: vec![],
    };

    assert_eq!(saved(&document), document);
}

#[test]
fn a_place_can_be_put_into_words() {
    let cases = [
        (
            Location::Page {
                page: 12,
                paragraph: 3,
                area: page_box(),
            },
            "page 12, paragraph 3",
        ),
        (
            Location::Slide {
                slide: 4,
                text_box: 2,
            },
            "slide 4, text box 2",
        ),
        (
            Location::Body {
                paragraph: Some(17),
                part: 1,
                heading: None,
            },
            "paragraph 17",
        ),
        (
            Location::Body {
                paragraph: Some(17),
                part: 3,
                heading: Some("Results".into()),
            },
            "paragraph 17, under “Results”",
        ),
        (
            Location::Body {
                paragraph: None,
                part: 3,
                heading: Some("Results".into()),
            },
            "under “Results”",
        ),
        (
            Location::Body {
                paragraph: None,
                part: 1,
                heading: None,
            },
            "outside the paragraphs",
        ),
    ];
    for (location, words) in cases {
        assert_eq!(Place::new(location).to_string(), words);
    }
}

#[test]
fn a_paragraph_that_runs_over_a_page_break_has_both_places() {
    let split = element(vec![
        Place::new(Location::Page {
            page: 12,
            paragraph: 3,
            area: page_box(),
        }),
        Place::new(Location::Page {
            page: 13,
            paragraph: 1,
            area: page_box(),
        }),
    ]);

    assert_eq!(
        split.place_in_words(),
        "page 12, paragraph 3 and page 13, paragraph 1"
    );
}

#[test]
fn a_kind_that_this_version_does_not_know_is_still_read() {
    let kind: ElementKind = serde_json::from_str(r#""footnote""#).unwrap();

    assert_eq!(kind, ElementKind::new("footnote"));
    assert_eq!(serde_json::to_string(&kind).unwrap(), r#""footnote""#);
}
