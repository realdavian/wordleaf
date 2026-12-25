//! Small PDF files made for a test, and what is found in them.

use std::path::PathBuf;

use document_model::{Content, Element, Location, MarkedText, PageBox, Policy};
use file_formats::{
    FileProblem, IDocumentReader, IDocumentWriter, PdfReader, PdfWriter, Translations,
    WritingSettings, WrittenDocument,
};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

pub const WIDTH: i64 = 400;
pub const HEIGHT: i64 = 600;

/// What is on a page. Heights are counted from the upper end, as they are read.
#[derive(Default, Clone)]
pub struct SmallPage {
    pub content: String,
    pub links: Vec<([i64; 4], &'static str)>,
    /// All the content in a form of this width, with these settings.
    pub within_a_form: Option<(i64, Dictionary)>,
    pub rotation: i64,
}

impl SmallPage {
    /// Words in `F1` (Times), `F2` (Times bold), `F3` (Times slanted), `F4` (Helvetica), `F5` (Symbol) or `F6`
    /// (Courier, whose small letters are Hebrew ones).
    pub fn words(mut self, font: &str, size: i64, x: i64, y: i64, words: &str) -> Self {
        let y = HEIGHT - y;
        self.content += &format!("BT /{font} {size} Tf {x} {y} Td ({words}) Tj ET\n");
        self
    }

    /// Lines of Times in size 10, one every 12 points.
    pub fn paragraph(self, x: i64, y: i64, lines: &[&str]) -> Self {
        let places = lines.iter().zip((y..).step_by(12));
        places.fold(self, |page, (line, y)| page.words("F1", 10, x, y, line))
    }

    /// Lines in Hebrew that begin on the right at `x`, in size 10, each letter drawn where it stands, from left to
    /// right.
    pub fn hebrew(self, x: i64, y: i64, lines: &[&str]) -> Self {
        (y..).step_by(12).zip(lines).fold(self, |page, (y, line)| {
            let mut shown: Vec<char> = line.chars().rev().collect();
            for number in shown.chunk_by_mut(|a, b| a.is_ascii_digit() && b.is_ascii_digit()) {
                number.reverse();
            }
            let drawn: String = shown
                .into_iter()
                .map(|letter| match letter {
                    '\u{5d0}'..='\u{5ea}' => {
                        char::from(b'a' + u8::try_from(u32::from(letter) - 0x5d0).unwrap())
                    }
                    // Drawn the other way round.
                    '(' => ')',
                    ')' => '(',
                    other => other,
                })
                .collect();
            let width = 6 * i64::try_from(drawn.len()).unwrap();
            page.words("F6", 10, x - width, y, &drawn)
        })
    }

    pub fn drawn(mut self, instructions: &str) -> Self {
        self.content += instructions;
        self.content.push('\n');
        self
    }

    /// `area` is left, upper end, right, lower end.
    pub fn link(mut self, area: [i64; 4], leads_to: &'static str) -> Self {
        self.links.push((area, leads_to));
        self
    }
}

/// A picture of one grey dot, drawn as `Picture`.
const HEBREW_LETTERS: &str = "begincmap 1 begincodespacerange <00> <FF> endcodespacerange \
    1 beginbfrange <61> <7B> <05D0> endbfrange endcmap";

fn picture() -> Stream {
    let entries = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
        "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
    };
    Stream::new(entries, vec![200])
}

/// With words of its own, drawn as `Figure`.
fn figure(fonts: ObjectId) -> Stream {
    let entries = dictionary! {
        "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 100.into(), 50.into()],
        "Resources" => dictionary! { "Font" => fonts },
    };
    Stream::new(
        entries,
        b"BT /F1 8 Tf 5 20 Td (training error) Tj ET 0 0 100 50 re S".to_vec(),
    )
}

pub fn document(pages: &[SmallPage]) -> Document {
    let mut document = Document::with_version("1.7");
    let mut fonts = Dictionary::new();
    let names = [
        "Times-Roman",
        "Times-Bold",
        "Times-Italic",
        "Helvetica",
        "Symbol",
    ];
    for (number, name) in names.into_iter().enumerate() {
        let mut font = dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => name };
        if name != "Symbol" {
            font.set("Encoding", "WinAnsiEncoding");
        }
        fonts.set(format!("F{}", number + 1), document.add_object(font));
    }
    let letters = document.add_object(Stream::new(dictionary! {}, HEBREW_LETTERS.into()));
    let hebrew = dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier", "Encoding" => "WinAnsiEncoding",
        "ToUnicode" => letters,
    };
    fonts.set("F6", document.add_object(hebrew));
    let fonts = document.add_object(fonts);
    let picture = document.add_object(picture());
    let figure = document.add_object(figure(fonts));
    let all = document.new_object_id();
    let resources = dictionary! {
        "Font" => fonts, "XObject" => dictionary! { "Picture" => picture, "Figure" => figure },
    };
    let mut kids = Vec::new();
    for page in pages {
        let whole = |width: i64| vec![0.into(), 0.into(), width.into(), HEIGHT.into()];
        let mut own = resources.clone();
        let mut content = page.content.clone().into_bytes();
        if let Some((width, settings)) = &page.within_a_form {
            let entries = dictionary! {
                "Type" => "XObject", "Subtype" => "Form", "BBox" => whole(*width), "Resources" => resources.clone(),
            };
            let form = document.add_object(Stream::new(entries, content));
            own = dictionary! {
                "XObject" => dictionary! { "Whole" => form },
                "ExtGState" => dictionary! { "Settings" => settings.clone() },
            };
            content = b"q /Settings gs /Whole Do Q".to_vec();
        }
        let links = page
            .links
            .iter()
            .map(|([left, top, right, bottom], leads_to)| {
                let area = [*left, HEIGHT - bottom, *right, HEIGHT - top]
                    .map(Object::from)
                    .to_vec();
                Object::from(document.add_object(dictionary! {
                    "Type" => "Annot", "Subtype" => "Link", "Rect" => area,
                    "A" => dictionary! { "S" => "URI", "URI" => Object::string_literal(*leads_to) },
                }))
            });
        let links: Vec<Object> = links.collect();
        let content = document.add_object(Stream::new(dictionary! {}, content));
        kids.push(Object::from(document.add_object(dictionary! {
            "Type" => "Page", "Parent" => all, "MediaBox" => whole(WIDTH), "Contents" => content,
            "Resources" => own, "Annots" => links, "Rotate" => page.rotation,
        })));
    }
    let count = i64::try_from(kids.len()).unwrap();
    document.set_object(
        all,
        dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count },
    );
    let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => all });
    document.trailer.set("Root", catalog);
    document
}

pub fn file(pages: &[SmallPage]) -> Vec<u8> {
    let mut content = Vec::new();
    document(pages).save_to(&mut content).unwrap();
    content
}

pub fn read(content: &[u8]) -> Vec<Element> {
    PdfReader.read(content).unwrap()
}

/// The texts to translate, each with what it is: "title: Results".
pub fn found(content: &[u8]) -> Vec<String> {
    let elements = read(content);
    let texts = elements
        .iter()
        .filter(|element| element.policy == Policy::Translate);
    texts
        .map(|element| {
            format!(
                "{}: {}",
                element.kind.name(),
                super::written(super::text_of(element))
            )
        })
        .collect()
}

pub fn settings(language: &str) -> WritingSettings {
    let fonts = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fonts");
    WritingSettings {
        target_language: language.into(),
        fonts: Some(fonts),
        ..WritingSettings::default()
    }
}

/// The file with each text as `translate` gives it. One for which it gives nothing has no translation.
pub fn translated(
    content: &[u8],
    language: &str,
    translate: impl Fn(&str) -> Option<String>,
) -> Result<WrittenDocument, FileProblem> {
    let elements = read(content);
    let translations: Translations = elements
        .iter()
        .filter(|element| element.policy == Policy::Translate)
        .filter_map(|element| match &element.source {
            Some(Content::Text(text)) => {
                let translation: MarkedText = super::marked(&translate(&super::written(text))?);
                Some((element.id.clone(), translation))
            }
            _ => None,
        })
        .collect();
    PdfWriter.write(content, elements, &translations, &settings(language))
}

/// Where the text that begins with these words stands, and the size of its letters.
pub fn place_of(content: &[u8], begins: &str) -> (PageBox, f64) {
    let elements = read(content);
    let element = elements
        .iter()
        .find(|element| match &element.source {
            Some(Content::Text(text)) => super::written(text).starts_with(begins),
            _ => false,
        })
        .unwrap_or_else(|| panic!("no text begins with {begins:?} in {:?}", found(content)));
    match &element.places[0].location {
        Location::Page { area, .. } => (*area, element.style.as_ref().unwrap().size),
        other => panic!("not on a page: {other:?}"),
    }
}
