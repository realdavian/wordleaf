//! How a translated run and its paragraph are written: as in the original, but in the language, the direction
//! and the group of fonts of the translation.

use roxmltree::Node;

use super::word;
use crate::office::drawing_text::attribute_of;
use crate::office::language::{OfficeLanguage, ScriptGroup};
use crate::office::paragraph::Look;
use crate::office::xml::{
    Chunk, Prefix, Vocabulary, attribute, child, escaped, is_on, name, with_attributes,
};

/// The order that Word wants the properties of a run in.
const ORDER_IN_RUN: [&str; 38] = [
    "rStyle",
    "rFonts",
    "b",
    "bCs",
    "i",
    "iCs",
    "caps",
    "smallCaps",
    "strike",
    "dstrike",
    "outline",
    "shadow",
    "emboss",
    "imprint",
    "noProof",
    "snapToGrid",
    "vanish",
    "webHidden",
    "color",
    "spacing",
    "w",
    "kern",
    "position",
    "sz",
    "szCs",
    "highlight",
    "u",
    "effect",
    "bdr",
    "shd",
    "fitText",
    "vertAlign",
    "rtl",
    "cs",
    "em",
    "lang",
    "eastAsianLayout",
    "specVanish",
];

/// The order that Word wants the properties of a paragraph in, as far as the direction.
const ORDER_IN_PARAGRAPH: [&str; 20] = [
    "pStyle",
    "keepNext",
    "keepLines",
    "pageBreakBefore",
    "framePr",
    "widowControl",
    "numPr",
    "suppressLineNumbers",
    "pBdr",
    "shd",
    "tabs",
    "suppressAutoHyphens",
    "kinsoku",
    "wordWrap",
    "overflowPunct",
    "topLinePunct",
    "autoSpaceDE",
    "autoSpaceDN",
    "bidi",
    "adjustRightInd",
];

pub(super) struct RunWriter<'d, 's> {
    source: &'s str,
    prefix: Prefix,
    paragraph: Node<'d, 's>,
    language: &'d OfficeLanguage,
    /// Whether the original is written from right to left and the translation is not.
    turns_to_left: bool,
}

/// What to change in the fonts of a run or a style (`rFonts`), so that the letters of the translation have one
/// that knows them. A style that names no font for them takes that of the style below it.
pub(super) fn fitting_font(
    fonts: Node<'_, '_>,
    language: &OfficeLanguage,
) -> Option<[(&'static str, Option<&'static str>); 2]> {
    let theme = attribute(fonts, "eastAsiaTheme");
    // A theme has a font for each script, but not where it is told to take that of the Western letters.
    if theme.is_some_and(|theme| theme.ends_with("EastAsia")) {
        return None;
    }
    let named = attribute(fonts, "eastAsia").or(theme)?;
    let western = attribute(fonts, "ascii").unwrap_or(match theme {
        Some(_) => "",
        None => named,
    });
    let fitting = language.font_in_place_of(if theme.is_some() { "" } else { named }, western)?;
    Some([("eastAsia", Some(fitting)), ("eastAsiaTheme", None)])
}

impl<'d, 's> RunWriter<'d, 's> {
    pub(super) fn new(
        source: &'s str,
        paragraph: Node<'d, 's>,
        language: &'d OfficeLanguage,
        was_right_to_left: bool,
    ) -> Self {
        Self {
            source,
            prefix: Prefix::of(paragraph),
            paragraph,
            language,
            turns_to_left: was_right_to_left && !language.is_right_to_left,
        }
    }

    pub(super) fn run(&self, text: &str, look: &Look) -> String {
        let Prefix {
            prefix,
            declaration,
        } = &self.prefix;
        format!(
            "<{prefix}r{declaration}>{}<{prefix}t xml:space=\"preserve\">{}</{prefix}t></{prefix}r>",
            self.properties(look),
            escaped(text)
        )
    }

    fn properties(&self, look: &Look) -> String {
        let node = look.properties.clone().and_then(|range| {
            self.paragraph
                .descendants()
                .find(|node| node.is_element() && node.range() == range)
        });
        let prefix = &self.prefix.prefix;
        let mut properties: Vec<(String, String)> = node
            .iter()
            .flat_map(|node| node.children().filter(Node::is_element))
            .filter(|property| {
                let (vocabulary, kind) = name(*property);
                vocabulary != Vocabulary::Word
                    || !matches!(
                        kind,
                        "rFonts"
                            | "lang"
                            | "rtl"
                            | "cs"
                            | "noProof"
                            | "rPrChange"
                            | "ins"
                            | "del"
                            | "moveFrom"
                            | "moveTo"
                    )
            })
            .map(|property| {
                (
                    name(property).1.to_owned(),
                    self.source[property.range()].to_owned(),
                )
            })
            .collect();
        let fonts = node.and_then(|node| child(node, word("rFonts")));
        if let Some(fonts) = self.fonts(fonts) {
            insert(&mut properties, &ORDER_IN_RUN, "rFonts", fonts);
        }
        if self.language.is_right_to_left || self.turns_to_left {
            let rtl = self.switch("rtl", self.language.is_right_to_left);
            insert(&mut properties, &ORDER_IN_RUN, "rtl", rtl);
        }
        let attribute = attribute_of(self.language.group);
        let language = format!(
            "<{prefix}lang {prefix}{attribute}=\"{}\"/>",
            self.language.name
        );
        insert(&mut properties, &ORDER_IN_RUN, "lang", language);
        let inner: String = properties.into_iter().map(|(_, xml)| xml).collect();
        format!("<{prefix}rPr>{inner}</{prefix}rPr>")
    }

    /// The same fonts. The hint says that signs which many scripts share, such as quotation marks, are of the
    /// East Asian font; without it they are of the Western one.
    fn fonts(&self, fonts: Option<Node<'_, '_>>) -> Option<String> {
        let prefix = &self.prefix.prefix;
        let hint = (self.language.group == ScriptGroup::EastAsian).then_some("eastAsia");
        match (fonts, hint) {
            (Some(fonts), hint) => {
                let mut changed = vec![("hint", hint)];
                if let Some(fitting) = fitting_font(fonts, self.language) {
                    changed.extend(fitting);
                }
                Some(with_attributes(self.source, fonts, prefix, &changed))
            }
            (None, Some(hint)) => Some(format!("<{prefix}rFonts {prefix}hint=\"{hint}\"/>")),
            (None, None) => None,
        }
    }

    fn switch(&self, kind: &str, on: bool) -> String {
        let prefix = &self.prefix.prefix;
        if on {
            format!("<{prefix}{kind}/>")
        } else {
            format!("<{prefix}{kind} {prefix}val=\"0\"/>")
        }
    }

    /// The properties of the paragraph, turned to the direction of the translation where the original has
    /// another.
    pub(super) fn paragraph_properties(&self) -> Option<Chunk> {
        let properties = child(self.paragraph, word("pPr"));
        let was = properties
            .and_then(|properties| child(properties, word("bidi")))
            .is_some_and(is_on);
        let wanted = self.language.is_right_to_left;
        if was == wanted && !self.turns_to_left {
            return properties.map(|properties| Chunk::Copy(properties.range()));
        }
        let mut parts: Vec<(String, String)> = properties
            .iter()
            .flat_map(|node| node.children().filter(Node::is_element))
            .filter(|property| name(*property) != word("bidi"))
            .map(|property| {
                (
                    name(property).1.to_owned(),
                    self.source[property.range()].to_owned(),
                )
            })
            .collect();
        let direction = self.switch("bidi", wanted);
        insert(&mut parts, &ORDER_IN_PARAGRAPH, "bidi", direction);
        let inner: String = parts.into_iter().map(|(_, xml)| xml).collect();
        let Prefix {
            prefix,
            declaration,
        } = &self.prefix;
        Some(Chunk::New(format!(
            "<{prefix}pPr{declaration}>{inner}</{prefix}pPr>"
        )))
    }

    /// The start tag, the properties and the end tag of the paragraph, around what stands in it.
    pub(super) fn whole(&self, items: Vec<Chunk>) -> Vec<Chunk> {
        let (start, end) = super::items::tags_of(self.source, self.paragraph);
        let mut xml = vec![start];
        xml.extend(self.paragraph_properties());
        xml.extend(items);
        xml.push(end);
        xml
    }
}

/// Puts a property where Word wants it: before the first that comes later in the order, or is not in it.
fn insert(properties: &mut Vec<(String, String)>, order: &[&str], kind: &str, xml: String) {
    let rank = |kind: &str| {
        order
            .iter()
            .position(|known| *known == kind)
            .unwrap_or(usize::MAX)
    };
    let at = properties
        .iter()
        .position(|(other, _)| rank(other) > rank(kind))
        .unwrap_or(properties.len());
    properties.insert(at, (kind.into(), xml));
}
