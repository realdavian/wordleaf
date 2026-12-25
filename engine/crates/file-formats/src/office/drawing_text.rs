//! Paragraphs in shapes, tables and charts of all Office files: `a:p`.

use document_model::MarkKind;
use roxmltree::Node;

use super::language::{OfficeLanguage, ScriptGroup};
use super::paragraph::{Item, Look, Looks, Paragraph};
use super::xml::{
    Chunk, Prefix, Vocabulary, Xml, attribute, child, copy_with_attributes, escaped, inside, name,
    start_tag, text_in, with_attributes,
};

const fn drawing(name: &str) -> (Vocabulary, &str) {
    (Vocabulary::Drawing, name)
}

pub(crate) fn is_paragraph(node: Node<'_, '_>) -> bool {
    name(node) == drawing("p")
}

/// What stands in a paragraph, without its own properties and those of its end.
pub(crate) fn paragraph(source: &str, node: Node<'_, '_>) -> Paragraph {
    let mut looks = Looks::default();
    let mut items = Vec::new();
    for part in node.children().filter(Node::is_element) {
        match name(part) {
            (Vocabulary::Drawing, "pPr" | "endParaRPr") => {}
            (Vocabulary::Drawing, "r") => run(source, part, &mut looks, &mut items),
            (Vocabulary::Drawing, "br") => items.push(Item::Thing {
                kind: MarkKind::LINE_BREAK,
                shows: "\n".into(),
                xml: vec![Chunk::Copy(part.range())],
            }),
            // A field, such as the number of the slide, or a formula.
            _ => items.push(Item::Thing {
                kind: match name(part) {
                    (Vocabulary::Drawing, "fld") => MarkKind::new("field"),
                    _ => MarkKind::FORMULA,
                },
                shows: shown_text(part),
                xml: vec![Chunk::Copy(part.range())],
            }),
        }
    }
    Paragraph::new(items, looks)
}

/// The text of one way of writing a thing that is there in several.
fn shown_text(node: Node<'_, '_>) -> String {
    let choice = child(node, (Vocabulary::Choices, "Choice"));
    text_in(choice.unwrap_or(node))
}

fn run(source: &str, run: Node<'_, '_>, looks: &mut Looks, items: &mut Vec<Item>) {
    let properties = child(run, drawing("rPr"));
    let Some(text) = child(run, drawing("t")) else {
        return;
    };
    let words = text_in(text);
    let look = looks.number(look(source, properties), words.chars().count());
    let before = Chunk::Copy(run.range().start..start_tag(source, text).end);
    let after = Chunk::Copy(inside(source, text).end..run.range().end);
    // Tabs are letters here, and they divide a paragraph as they do in Word.
    for (number, part) in words.split('\t').enumerate() {
        let written = |part: &str| {
            vec![
                before.clone(),
                Chunk::New(escaped_with_tabs(part)),
                after.clone(),
            ]
        };
        if number > 0 {
            items.push(Item::Divider { xml: written("\t") });
        }
        if !part.is_empty() {
            items.push(Item::Text {
                text: part.replace(['\n', '\r'], " "),
                look,
                xml: written(part),
            });
        }
    }
}

fn escaped_with_tabs(text: &str) -> String {
    text.split('\t').map(escaped).collect::<Vec<_>>().join("\t")
}

/// Attributes of a run that nobody sees, or that only move letters a little.
const UNSEEN: [&str; 11] = [
    "lang",
    "altLang",
    "dirty",
    "err",
    "noProof",
    "smtClean",
    "smtId",
    "spc",
    "kern",
    "kumimoji",
    "normalizeH",
];

fn look(source: &str, properties: Option<Node<'_, '_>>) -> Look {
    let Some(properties) = properties else {
        return Look::default();
    };
    let is_set = |wanted: &str| {
        attribute(properties, wanted)
            .is_some_and(|value| !matches!(value, "0" | "false" | "none" | "noStrike"))
    };
    let mut seen: Vec<&str> = properties
        .attributes()
        .filter(|attribute| {
            !UNSEEN.contains(&attribute.name())
                && !matches!(attribute.value(), "0" | "false" | "none" | "noStrike")
        })
        .map(|attribute| &source[attribute.range()])
        .collect();
    seen.sort_unstable();
    let fonts = ["latin", "ea", "cs", "sym"];
    let inside: Vec<&str> = properties
        .children()
        .filter(Node::is_element)
        .filter(
            |child| !matches!(name(*child), (Vocabulary::Drawing, font) if fonts.contains(&font)),
        )
        .map(|child| &source[child.range()])
        .collect();
    let typeface = child(properties, drawing("latin"))
        .and_then(|latin| attribute(latin, "typeface"))
        .filter(|typeface| is_typewriter(typeface));
    Look {
        key: format!("{seen:?}{inside:?}{typeface:?}"),
        is_link: child(properties, drawing("hlinkClick")).is_some(),
        is_bold: is_set("b"),
        is_italic: is_set("i"),
        is_underlined: is_set("u"),
        is_struck_out: is_set("strike"),
        is_raised: is_set("baseline"),
        properties: Some(properties.range()),
    }
}

/// Whether all letters of a font are as wide as each other, as code is set.
pub(crate) fn is_typewriter(font: &str) -> bool {
    let font = font.to_ascii_lowercase();
    ["courier", "consol", "mono", "menlo", "monaco", "code"]
        .iter()
        .any(|known| font.contains(known))
}

/// How the runs of a translated paragraph are written.
pub(crate) struct RunWriter<'d, 's> {
    source: &'s str,
    prefix: Prefix,
    paragraph: Node<'d, 's>,
    language: &'d OfficeLanguage,
    /// The alignment to write where the direction changes.
    aligned: Option<&'static str>,
}

impl<'d, 's> RunWriter<'d, 's> {
    pub(crate) fn new(
        source: &'s str,
        paragraph: Node<'d, 's>,
        language: &'d OfficeLanguage,
    ) -> Self {
        Self {
            source,
            prefix: Prefix::of(paragraph),
            paragraph,
            language,
            aligned: None,
        }
    }

    pub(crate) fn aligned_when_turned(mut self, aligned: Option<&'static str>) -> Self {
        self.aligned = aligned;
        self
    }

    pub(crate) fn run(&self, text: &str, look: &Look) -> String {
        let Prefix {
            prefix,
            declaration,
        } = &self.prefix;
        let properties = self.properties(look);
        format!(
            "<{prefix}r{declaration}>{properties}<{prefix}t>{}</{prefix}t></{prefix}r>",
            escaped(text)
        )
    }

    fn properties(&self, look: &Look) -> String {
        let Prefix { prefix, .. } = &self.prefix;
        let language = &self.language.name;
        let node = look.properties.clone().and_then(|range| {
            self.paragraph
                .descendants()
                .find(|node| node.is_element() && node.range() == range)
        });
        let Some(node) = node else {
            return format!("<{prefix}rPr lang=\"{language}\"/>");
        };
        let changed = [
            ("lang", Some(language.as_str())),
            ("altLang", None),
            ("dirty", None),
            ("err", None),
        ];
        // These attributes are of no set of names, so they stand without a prefix.
        with_attributes(self.source, node, "", &changed)
    }

    /// The whole paragraph, around what `items` writes.
    pub(crate) fn whole(&self, items: Xml) -> Xml {
        let (source, node) = (self.source, self.paragraph);
        let properties = child(node, drawing("pPr"));
        let end = child(node, drawing("endParaRPr"));
        let mut xml = vec![Chunk::Copy(start_tag(source, node))];
        xml.extend(self.direction(properties));
        xml.extend(items);
        xml.extend(end.map(|end| Chunk::Copy(end.range())));
        xml.push(Chunk::Copy(inside(source, node).end..node.range().end));
        xml
    }

    /// The properties of the paragraph, turned to the direction of the language where the original has another.
    fn direction(&self, properties: Option<Node<'_, '_>>) -> Xml {
        let was = properties
            .and_then(|properties| attribute(properties, "rtl"))
            .is_some_and(|value| value != "0" && value != "false");
        let wanted = self.language.is_right_to_left;
        if was == wanted {
            let same = properties.map(|properties| Chunk::Copy(properties.range()));
            return same.into_iter().collect();
        }
        let value = if wanted { "1" } else { "0" };
        let Prefix {
            prefix,
            declaration,
        } = &self.prefix;
        let mut changed = vec![("rtl", Some(value))];
        if self.aligned.is_some() {
            changed.push(("algn", self.aligned));
        }
        let Some(node) = properties else {
            let attributes: String = changed
                .iter()
                .map(|(name, value)| format!(" {name}=\"{}\"", value.unwrap_or_default()))
                .collect();
            return vec![Chunk::New(format!(
                "<{prefix}pPr{declaration}{attributes}/>"
            ))];
        };
        copy_with_attributes(self.source, node, &changed)
    }
}

/// Which attribute of a list of fonts or languages stands for a group of scripts.
pub(crate) const fn attribute_of(group: ScriptGroup) -> &'static str {
    match group {
        ScriptGroup::Western => "val",
        ScriptGroup::EastAsian => "eastAsia",
        ScriptGroup::Complex => "bidi",
    }
}
