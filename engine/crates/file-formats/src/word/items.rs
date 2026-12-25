//! What stands in a paragraph of a Word file (`w:p`), in the order in which it is read.
//!
//! Changes that Word has tracked are read as if they were accepted: what was put in is there, and what was
//! taken out is not.

use document_model::MarkKind;
use roxmltree::Node;

use super::word;
use crate::office::drawing_text::is_typewriter;
use crate::office::paragraph::{Item, Look, Looks, Paragraph, Side};
use crate::office::xml::{
    Chunk, Prefix, Vocabulary, Xml, attribute, child, inside, is_on, name, start_tag, text_in,
};

/// A paragraph, and whether it has tracked changes.
pub(super) struct WordParagraph {
    pub(super) paragraph: Paragraph,
    pub(super) has_changes: bool,
}

pub(super) fn paragraph(source: &str, node: Node<'_, '_>) -> WordParagraph {
    let mut reading = Reading {
        source,
        prefix: Prefix::of(node),
        looks: Looks::default(),
        fields: vec![Vec::new()],
        open_fields: Vec::new(),
        has_changes: false,
    };
    reading.read(node);
    reading.finish()
}

/// A field that has begun, such as a link to a page number: Word writes what it does, then what it shows.
struct Field {
    /// Everything up to what it shows.
    beginning: Vec<Xml>,
    /// What it does, in the words of Word.
    says: String,
    shows_now: bool,
    /// How many links and the like have begun inside it, less those that have ended.
    depth: isize,
}

struct Reading<'s> {
    source: &'s str,
    prefix: Prefix,
    looks: Looks,
    /// The items of the paragraph, then those of each field that is open.
    fields: Vec<Vec<Item>>,
    open_fields: Vec<Field>,
    has_changes: bool,
}

impl Reading<'_> {
    fn read(&mut self, node: Node<'_, '_>) {
        for part in node.children().filter(Node::is_element) {
            self.read_part(part);
        }
    }

    fn read_part(&mut self, part: Node<'_, '_>) {
        let (vocabulary, kind) = name(part);
        let whole = || vec![Chunk::Copy(part.range())];
        match (vocabulary, kind) {
            (Vocabulary::Word, kind) => match kind {
                "pPr" | "proofErr" | "smartTagPr" | "customXmlPr" => {}
                "r" => self.read_run(part),
                "hyperlink" => self.read_around(part, part, MarkKind::LINK),
                "sdt" => self.read_control(part),
                "fldSimple" => {
                    let says = attribute(part, "instr").unwrap_or_default();
                    match Shown::of(says) {
                        Shown::Words(kind) => self.read_around(part, part, kind),
                        Shown::Fixed | Shown::Nothing => self.push(Item::Thing {
                            kind: MarkKind::new("field"),
                            shows: text_in(part),
                            xml: whole(),
                        }),
                    }
                }
                "ins" | "moveTo" => {
                    self.has_changes = true;
                    self.read(part);
                }
                "del" | "moveFrom" => self.has_changes = true,
                "smartTag" | "customXml" | "dir" | "bdo" => self.read(part),
                kind => {
                    let side = if kind.ends_with("End") {
                        Side::End
                    } else {
                        Side::Start
                    };
                    self.push(Item::Unseen { side, xml: whole() });
                }
            },
            (Vocabulary::Math, _) => self.push(Item::Thing {
                kind: MarkKind::FORMULA,
                shows: text_in(part),
                xml: whole(),
            }),
            _ => self.push(Item::Unseen {
                side: Side::Start,
                xml: whole(),
            }),
        }
    }

    /// Something with words inside: `inner` is the element right around these.
    fn read_around(&mut self, outer: Node<'_, '_>, inner: Node<'_, '_>, kind: MarkKind) {
        let words = inside(self.source, inner);
        if words.is_empty() {
            self.push(Item::Unseen {
                side: Side::Start,
                xml: vec![Chunk::Copy(outer.range())],
            });
            return;
        }
        self.push(Item::Open {
            kind,
            xml: vec![Chunk::Copy(outer.range().start..words.start)],
        });
        self.read(inner);
        self.push(Item::Close {
            xml: vec![Chunk::Copy(words.end..outer.range().end)],
        });
    }

    /// A control, such as a field of a form. One that offers a choice is left as it is.
    fn read_control(&mut self, control: Node<'_, '_>) {
        let settings = child(control, word("sdtPr"));
        let has_words_of_its_own = settings.is_some_and(|settings| {
            settings.children().any(|setting| {
                matches!(
                    setting.tag_name().name(),
                    "dropDownList"
                        | "comboBox"
                        | "date"
                        | "checkbox"
                        | "picture"
                        | "equation"
                        | "citation"
                )
            })
        });
        match child(control, word("sdtContent")) {
            Some(content) if !has_words_of_its_own => {
                self.read_around(control, content, MarkKind::new("field"));
            }
            content => self.push(Item::Thing {
                kind: MarkKind::new("field"),
                shows: content.map(text_in).unwrap_or_default(),
                xml: vec![Chunk::Copy(control.range())],
            }),
        }
    }

    fn read_run(&mut self, run: Node<'_, '_>) {
        let properties = child(run, word("rPr"));
        let is_hidden = properties
            .and_then(|properties| child(properties, word("vanish")))
            .is_some_and(is_on);
        let is_of_signs = properties.is_some_and(is_font_of_signs);
        for part in run.children().filter(Node::is_element) {
            let (vocabulary, kind) = name(part);
            let kind = if vocabulary == Vocabulary::Word {
                kind
            } else {
                ""
            };
            let xml = self.run_with(properties, part);
            match kind {
                "rPr" | "lastRenderedPageBreak" | "delText" | "delInstrText" | "softHyphen" => {}
                "fldChar" => match attribute(part, "fldCharType") {
                    Some("begin") => self.begin_field(xml),
                    Some("separate") => self.show_field(xml),
                    _ => self.end_field(xml),
                },
                "instrText" => self.say_field(&text_in(part), xml),
                _ if is_hidden => self.push(Item::Unseen {
                    side: Side::Start,
                    xml,
                }),
                "t" | "noBreakHyphen" | "ruby" => {
                    let text = match kind {
                        "t" => text_of(part),
                        "ruby" => child(part, word("rubyBase"))
                            .map(text_in)
                            .unwrap_or_default(),
                        _ => "\u{2011}".into(),
                    };
                    if text.is_empty() {
                        continue;
                    }
                    if is_of_signs {
                        self.push(Item::Thing {
                            kind: MarkKind::new("symbol"),
                            shows: String::new(),
                            xml,
                        });
                        continue;
                    }
                    let look = look_of(self.source, properties);
                    let look = self.looks.number(look, text.chars().count());
                    self.push(Item::Text { text, look, xml });
                }
                "tab" | "ptab" => self.push(Item::Divider { xml }),
                "br" if matches!(attribute(part, "type"), Some("page" | "column")) => {
                    self.push(Item::Divider { xml });
                }
                "br" | "cr" => self.push(Item::Thing {
                    kind: MarkKind::LINE_BREAK,
                    shows: "\n".into(),
                    xml,
                }),
                "footnoteReference" | "endnoteReference" | "footnoteRef" | "endnoteRef"
                | "annotationRef" => self.push(Item::Thing {
                    kind: MarkKind::FOOTNOTE_SIGN,
                    shows: String::new(),
                    xml,
                }),
                "commentReference" => self.push(Item::Unseen {
                    side: Side::End,
                    xml,
                }),
                "sym" | "pgNum" | "separator" | "continuationSeparator" => {
                    self.push(Item::Thing {
                        kind: MarkKind::new("symbol"),
                        shows: String::new(),
                        xml,
                    });
                }
                _ if floats(part) => self.push(Item::Unseen {
                    side: Side::Start,
                    xml,
                }),
                _ => self.push(Item::Thing {
                    kind: MarkKind::PICTURE,
                    shows: String::new(),
                    xml,
                }),
            }
        }
    }

    /// A run that holds one part of another, and looks like that.
    fn run_with(&self, properties: Option<Node<'_, '_>>, part: Node<'_, '_>) -> Xml {
        let Prefix {
            prefix,
            declaration,
        } = &self.prefix;
        let mut xml = vec![Chunk::New(format!("<{prefix}r{declaration}>"))];
        xml.extend(properties.map(|properties| Chunk::Copy(properties.range())));
        xml.push(Chunk::Copy(part.range()));
        xml.push(Chunk::New(format!("</{prefix}r>")));
        xml
    }

    fn push(&mut self, item: Item) {
        if let Some(field) = self.open_fields.last_mut() {
            if !field.shows_now {
                field.beginning.push(item.into_xml());
                return;
            }
            match item {
                Item::Open { .. } => field.depth += 1,
                Item::Close { .. } => field.depth -= 1,
                _ => {}
            }
            if field.depth < 0 {
                // It began inside something that ends before it does.
                self.give_up_field();
                self.push(item);
                return;
            }
        }
        if let Some(items) = self.fields.last_mut() {
            items.push(item);
        }
    }

    fn begin_field(&mut self, xml: Xml) {
        self.open_fields.push(Field {
            beginning: vec![xml],
            says: String::new(),
            shows_now: false,
            depth: 0,
        });
        self.fields.push(Vec::new());
    }

    fn say_field(&mut self, says: &str, xml: Xml) {
        match self.open_fields.last_mut() {
            Some(field) if !field.shows_now => {
                field.says.push_str(says);
                field.beginning.push(xml);
            }
            _ => self.push(Item::Unseen {
                side: Side::Start,
                xml,
            }),
        }
    }

    fn show_field(&mut self, xml: Xml) {
        match self.open_fields.last_mut() {
            Some(field) if !field.shows_now => {
                field.beginning.push(xml);
                field.shows_now = true;
            }
            _ => self.push(Item::Unseen {
                side: Side::Start,
                xml,
            }),
        }
    }

    fn end_field(&mut self, xml: Xml) {
        if self
            .open_fields
            .last()
            .is_some_and(|field| field.depth != 0)
        {
            self.give_up_field();
        }
        let (Some(field), Some(items)) = (
            self.open_fields.pop(),
            (self.fields.len() > 1).then(|| self.fields.pop()).flatten(),
        ) else {
            // It began in a paragraph before this one, as a list of contents does.
            self.push(Item::Unseen {
                side: Side::End,
                xml,
            });
            return;
        };
        let beginning = field.beginning.concat();
        match Shown::of(&field.says) {
            Shown::Words(kind) if !items.is_empty() => {
                self.push(Item::Open {
                    kind,
                    xml: beginning,
                });
                for item in items {
                    self.push(item);
                }
                self.push(Item::Close { xml });
            }
            shown => {
                let shows: String = items.iter().map(Item::shows).collect();
                let inner = items.into_iter().flat_map(Item::into_xml);
                let xml = beginning.into_iter().chain(inner).chain(xml).collect();
                self.push(if shown == Shown::Nothing {
                    Item::Unseen {
                        side: Side::Start,
                        xml,
                    }
                } else {
                    Item::Thing {
                        kind: MarkKind::new("field"),
                        shows,
                        xml,
                    }
                });
            }
        }
    }

    /// Treats a field that does not end where it should as if it were not one: its words are words.
    fn give_up_field(&mut self) {
        let (Some(field), Some(items)) = (self.open_fields.pop(), self.fields.pop()) else {
            return;
        };
        for xml in field.beginning {
            self.push(Item::Unseen {
                side: Side::Start,
                xml,
            });
        }
        for item in items {
            self.push(item);
        }
    }

    fn finish(mut self) -> WordParagraph {
        while !self.open_fields.is_empty() {
            self.give_up_field();
        }
        let items = self.fields.into_iter().flatten().collect();
        WordParagraph {
            paragraph: Paragraph::new(items, self.looks),
            has_changes: self.has_changes,
        }
    }
}

/// What a field shows.
#[derive(Debug, Clone, PartialEq)]
enum Shown {
    /// Words of the document, such as those of a link or of the heading that is referred to.
    Words(MarkKind),
    /// What Word or another program finds out by itself, such as a page number, a date or a citation.
    Fixed,
    /// Nothing: it marks a place, such as one for the index.
    Nothing,
}

impl Shown {
    fn of(says: &str) -> Self {
        let word = says.split_whitespace().next().unwrap_or_default();
        match word.to_ascii_uppercase().as_str() {
            "HYPERLINK" => Self::Words(MarkKind::LINK),
            "REF" | "STYLEREF" | "TOC" | "FORMTEXT" | "QUOTE" | "INDEX" | "BIBLIOGRAPHY"
            | "INCLUDETEXT" => Self::Words(MarkKind::new("field")),
            "XE" | "TC" | "RD" | "TA" | "SET" | "ASK" | "PRINT" | "PRIVATE" => Self::Nothing,
            _ => Self::Fixed,
        }
    }
}

/// The words of a `w:t`. Spaces at its ends only count when it says so.
fn text_of(node: Node<'_, '_>) -> String {
    let text = text_in(node).replace(['\n', '\r', '\t'], " ");
    let keeps_spaces = node.attributes().any(|attribute| {
        attribute.name() == "space"
            && attribute.namespace().is_some()
            && attribute.value() == "preserve"
    });
    if keeps_spaces {
        text
    } else {
        text.trim_matches(' ').into()
    }
}

/// Whether a picture or a shape stands beside the text and not in a line of it.
fn floats(node: Node<'_, '_>) -> bool {
    node.descendants().any(|part| match name(part) {
        (Vocabulary::WordDrawing, "anchor") => true,
        (Vocabulary::OldDrawing, _) => attribute(part, "style").is_some_and(|style| {
            style
                .split(';')
                .any(|rule| rule.replace(' ', "") == "position:absolute")
        }),
        _ => false,
    })
}

/// Whether the letters of a run are signs, as those of the font Wingdings are.
fn is_font_of_signs(properties: Node<'_, '_>) -> bool {
    child(properties, word("rFonts"))
        .and_then(|fonts| attribute(fonts, "ascii"))
        .is_some_and(|font| {
            let font = font.to_ascii_lowercase();
            font.starts_with("wingdings")
                || ["symbol", "webdings", "marlett", "mt extra", "zapfdingbats"]
                    .contains(&font.as_str())
        })
}

/// Properties of a run that nobody sees, that only move letters a little, or that say again for one group of
/// scripts what another says.
const UNSEEN: [&str; 21] = [
    "lang",
    "noProof",
    "rFonts",
    "bCs",
    "iCs",
    "szCs",
    "rtl",
    "cs",
    "kern",
    "spacing",
    "w",
    "webHidden",
    "rPrChange",
    "snapToGrid",
    "specVanish",
    "vanish",
    "ins",
    "del",
    "moveFrom",
    "moveTo",
    "position",
];

fn look_of(source: &str, properties: Option<Node<'_, '_>>) -> Look {
    let Some(properties) = properties else {
        return Look::default();
    };
    let is_set = |wanted: &str| child(properties, word(wanted)).is_some_and(is_on);
    let mut seen: Vec<&str> = properties
        .children()
        .filter(Node::is_element)
        .filter(|property| {
            let (vocabulary, kind) = name(*property);
            let value = attribute(*property, "val");
            let is_plain = match kind {
                "color" => matches!(value, Some("auto" | "000000")),
                "vertAlign" => value == Some("baseline"),
                "shd" => {
                    matches!(attribute(*property, "fill"), None | Some("auto" | "FFFFFF"))
                }
                _ => !is_on(*property),
            };
            vocabulary == Vocabulary::Word && !UNSEEN.contains(&kind) && !is_plain
        })
        .map(|property| &source[property.range()])
        .collect();
    seen.sort_unstable();
    let font = child(properties, word("rFonts"))
        .and_then(|fonts| attribute(fonts, "ascii"))
        .filter(|font| is_typewriter(font));
    Look {
        key: if seen.is_empty() && font.is_none() {
            String::new()
        } else {
            format!("{seen:?}{font:?}")
        },
        is_link: false,
        is_bold: is_set("b"),
        is_italic: is_set("i"),
        is_underlined: is_set("u"),
        is_struck_out: is_set("strike") || is_set("dstrike"),
        is_raised: child(properties, word("vertAlign"))
            .and_then(|raised| attribute(raised, "val"))
            .is_some_and(|raised| raised != "baseline"),
        properties: Some(properties.range()),
    }
}

/// Where the items of a paragraph begin and end in the source: behind its properties.
pub(super) fn tags_of(source: &str, node: Node<'_, '_>) -> (Chunk, Chunk) {
    (
        Chunk::Copy(start_tag(source, node)),
        Chunk::Copy(inside(source, node).end..node.range().end),
    )
}
