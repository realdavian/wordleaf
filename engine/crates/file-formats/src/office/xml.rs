//! Reading the XML of a part, and changing places in it while every other byte stays.

use std::collections::BTreeMap;
use std::ops::Range;

use roxmltree::{Document, Node, ParsingOptions};

use crate::FileProblem;

/// The deepest that elements may be nested. Word itself stops at tables within tables of 63 levels.
const DEEPEST: usize = 1000;

/// The set of names that an element is one of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Vocabulary {
    Word,
    /// Text, shapes and pictures in all Office files.
    Drawing,
    /// Where a drawing stands in a Word file.
    WordDrawing,
    Slides,
    Math,
    /// The same thing written in ways for newer and older programs.
    Choices,
    Chart,
    /// Drawings in the way of Office 2007 and before.
    OldDrawing,
    Other,
}

/// What an element is: the set of names and its name there. Each set has two addresses: the usual one and
/// that of files saved as "strict".
pub(crate) fn name<'a>(node: Node<'a, '_>) -> (Vocabulary, &'a str) {
    let vocabulary = match node.tag_name().namespace().unwrap_or_default() {
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        | "http://purl.oclc.org/ooxml/wordprocessingml/main" => Vocabulary::Word,
        "http://schemas.openxmlformats.org/drawingml/2006/main"
        | "http://purl.oclc.org/ooxml/drawingml/main" => Vocabulary::Drawing,
        "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
        | "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing" => Vocabulary::WordDrawing,
        "http://schemas.openxmlformats.org/presentationml/2006/main"
        | "http://purl.oclc.org/ooxml/presentationml/main" => Vocabulary::Slides,
        "http://schemas.openxmlformats.org/officeDocument/2006/math"
        | "http://purl.oclc.org/ooxml/officeDocument/math" => Vocabulary::Math,
        "http://schemas.openxmlformats.org/markup-compatibility/2006" => Vocabulary::Choices,
        "http://schemas.openxmlformats.org/drawingml/2006/chart"
        | "http://purl.oclc.org/ooxml/drawingml/chart" => Vocabulary::Chart,
        "urn:schemas-microsoft-com:vml" => Vocabulary::OldDrawing,
        _ => Vocabulary::Other,
    };
    (vocabulary, node.tag_name().name())
}

/// The first element of that name right inside another.
pub(crate) fn child<'a, 'i>(
    node: Node<'a, 'i>,
    wanted: (Vocabulary, &str),
) -> Option<Node<'a, 'i>> {
    node.children().find(|child| name(*child) == wanted)
}

/// The value of an attribute, whatever set its name is of.
pub(crate) fn attribute<'a>(node: Node<'a, '_>, wanted: &str) -> Option<&'a str> {
    node.attributes()
        .find(|attribute| attribute.name() == wanted)
        .map(|attribute| attribute.value())
}

/// Whether an element that switches something on does so: it does when it says nothing else.
pub(crate) fn is_on(node: Node<'_, '_>) -> bool {
    !matches!(attribute(node, "val"), Some("0" | "false" | "off" | "none"))
}

/// All text inside an element.
pub(crate) fn text_in(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(Node::is_text)
        .filter_map(|text| text.text())
        .collect()
}

/// `damaged` is what to say when it cannot be read.
pub(crate) fn parse(text: &str, damaged: FileProblem) -> Result<Document<'_>, FileProblem> {
    let options = ParsingOptions {
        allow_dtd: false,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(text, options).map_err(|_| damaged)?;
    let mut depth = 0_usize;
    let mut node = document.root();
    // Walked without calling itself, as this is what protects everything that does.
    loop {
        if let Some(first) = node.first_child() {
            depth += 1;
            if depth > DEEPEST {
                return Err(damaged);
            }
            node = first;
            continue;
        }
        while node.next_sibling().is_none() {
            let Some(parent) = node.parent() else {
                return Ok(document);
            };
            depth -= 1;
            node = parent;
        }
        if let Some(next) = node.next_sibling() {
            node = next;
        }
    }
}

/// The first tag of an element, or all of an element that is a single tag.
pub(crate) fn start_tag(source: &str, node: Node<'_, '_>) -> Range<usize> {
    let range = node.range();
    let mut quote = None;
    for (at, byte) in source.as_bytes()[range.clone()].iter().enumerate() {
        match (quote, byte) {
            (None, b'"' | b'\'') => quote = Some(*byte),
            (Some(open), byte) if open == *byte => quote = None,
            (None, b'>') => return range.start..range.start + at + 1,
            _ => {}
        }
    }
    range
}

/// Everything between the tags of an element.
pub(crate) fn inside(source: &str, node: Node<'_, '_>) -> Range<usize> {
    let start = start_tag(source, node).end;
    let end = node.range().end;
    if start == end {
        return start..start;
    }
    let closing = source[start..end].rfind("</").map_or(end, |at| start + at);
    start..closing
}

/// Text as it is written in XML, also within an attribute. Signs that XML does not allow are left out.
pub(crate) fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for sign in text.chars() {
        match sign {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\t' | '\n' | '\r' => escaped.push(' '),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            sign => escaped.push(sign),
        }
    }
    escaped
}

/// The start of the names of a set, as an element writes them, and what has to stand in a new element so that
/// they are known there.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Prefix {
    /// With its colon.
    pub(crate) prefix: String,
    pub(crate) declaration: String,
}

impl Prefix {
    /// For new elements beside or inside this one, of the same set. Attributes need a prefix, also where the
    /// elements have none.
    pub(crate) fn of(node: Node<'_, '_>) -> Self {
        let address = node.tag_name().namespace().unwrap_or_default();
        let known = node
            .namespaces()
            .find(|known| known.uri() == address && known.name().is_some());
        match known.and_then(|known| known.name()) {
            Some(prefix) => Self {
                prefix: format!("{prefix}:"),
                declaration: String::new(),
            },
            None => Self {
                prefix: "own:".into(),
                declaration: format!(" xmlns:own=\"{}\"", escaped(address)),
            },
        }
    }
}

/// The attributes to write in an element: the name, and the value or `None` to leave it out.
pub(crate) type NewAttributes<'v> = [(&'v str, Option<&'v str>)];

/// An element with some of its attributes changed and the same inside. `prefix` stands before the names of
/// new ones.
pub(crate) fn with_attributes(
    source: &str,
    node: Node<'_, '_>,
    prefix: &str,
    changed: &NewAttributes<'_>,
) -> String {
    let mut written = tag_with_attributes(source, node, prefix, changed);
    let inner = inside(source, node);
    if !inner.is_empty() {
        written.push_str(&source[inner.start..node.range().end]);
    }
    written
}

/// The start tag alone, or the whole element when nothing is in it.
fn tag_with_attributes(
    source: &str,
    node: Node<'_, '_>,
    prefix: &str,
    changed: &NewAttributes<'_>,
) -> String {
    let tag = &source[start_tag(source, node)];
    let name_ends = tag
        .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .unwrap_or(tag.len());
    let mut written = tag[..name_ends].to_owned();
    // An address that is made known here is no attribute to the parser.
    for declaration in tag[name_ends..].split_ascii_whitespace() {
        if declaration.starts_with("xmlns") {
            written.push(' ');
            written.push_str(declaration.trim_end_matches(['>', '/']));
        }
    }
    for attribute in node.attributes() {
        if !changed.iter().any(|(name, _)| *name == attribute.name()) {
            written.push(' ');
            written.push_str(&source[attribute.range()]);
        }
    }
    for (name, value) in changed {
        if let Some(value) = value {
            written.push_str(&format!(" {prefix}{name}=\"{}\"", escaped(value)));
        }
    }
    let is_empty = inside(source, node).is_empty();
    written.push_str(if is_empty { "/>" } else { ">" });
    written
}

/// An element with some attributes changed. What is in it can still be changed when it is copied, unlike with
/// [`with_attributes`].
pub(crate) fn copy_with_attributes(
    source: &str,
    node: Node<'_, '_>,
    changed: &NewAttributes<'_>,
) -> Xml {
    let mut xml = vec![Chunk::New(tag_with_attributes(source, node, "", changed))];
    let inner = inside(source, node);
    if !inner.is_empty() {
        xml.push(Chunk::Copy(inner.start..node.range().end));
    }
    xml
}

/// A piece of what is written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Chunk {
    /// This place of the original, with the changes inside it.
    Copy(Range<usize>),
    New(String),
}

pub(crate) type Xml = Vec<Chunk>;

/// A part with changes. One may lie inside another, as a paragraph in a text box lies inside the paragraph
/// that the box belongs to; it is made where the outer one copies that place.
pub(crate) struct Changes<'s> {
    source: &'s str,
    /// By where the changed place starts: where it ends, and what stands there instead.
    by_start: BTreeMap<usize, (usize, Xml)>,
}

impl<'s> Changes<'s> {
    pub(crate) fn new(source: &'s str) -> Self {
        Self {
            source,
            by_start: BTreeMap::new(),
        }
    }

    pub(crate) fn change(&mut self, place: Range<usize>, to: Xml) {
        self.by_start.insert(place.start, (place.end, to));
    }

    /// The whole part as it is now.
    pub(crate) fn made(&self) -> String {
        let mut written = String::with_capacity(self.source.len() + self.source.len() / 8);
        self.copy(0..self.source.len(), &mut written);
        written
    }

    fn copy(&self, place: Range<usize>, written: &mut String) {
        let mut at = place.start;
        for (&start, (end, chunks)) in self.by_start.range(place.clone()) {
            // One that lies inside a change already made was made with it, and the one that asks for this
            // copy is not inside it.
            if start < at || *end > place.end {
                continue;
            }
            written.push_str(&self.source[at..start]);
            for chunk in chunks {
                match chunk {
                    Chunk::Copy(place) => self.copy(place.clone(), written),
                    Chunk::New(text) => written.push_str(text),
                }
            }
            at = *end;
        }
        written.push_str(&self.source[at..place.end]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_inside_another_is_made_where_it_is_copied() {
        let source = "<a><b>one</b><c>two</c></a>";
        let mut changes = Changes::new(source);
        changes.change(6..9, vec![Chunk::New("1".into())]);
        changes.change(
            3..23,
            vec![
                Chunk::Copy(13..23),
                Chunk::New("-".into()),
                Chunk::Copy(3..13),
            ],
        );
        changes.change(16..19, vec![Chunk::New("2".into())]);

        assert_eq!(changes.made(), "<a><c>2</c>-<b>1</b></a>");
    }

    #[test]
    fn tags_are_found_whatever_their_attributes_hold() {
        let source = r#"<a x="1>2"><b/><c y='>'>text</c ></a>"#;
        let document = parse(source, FileProblem::Empty).unwrap();
        let root = document.root_element();
        let places: Vec<&str> = root
            .descendants()
            .filter(Node::is_element)
            .map(|node| &source[start_tag(source, node)])
            .collect();

        assert_eq!(places, [r#"<a x="1>2">"#, "<b/>", "<c y='>'>"]);
        assert_eq!(&source[inside(source, root)], r#"<b/><c y='>'>text</c >"#);
        assert_eq!(&source[inside(source, root.last_child().unwrap())], "text");
    }

    #[test]
    fn xml_nested_too_deeply_is_refused_and_no_crash() {
        let nested = |depth| "<a>".repeat(depth) + &"</a>".repeat(depth);

        assert!(parse(&nested(900), FileProblem::Empty).is_ok());
        assert!(parse(&nested(100_000), FileProblem::Empty).is_err());
    }

    #[test]
    fn attributes_are_changed_added_and_left_out() {
        let source = r#"<w:p xmlns:w="u"><w:f w:a="1" w:b="2"/></w:p>"#;
        let document = parse(source, FileProblem::Empty).unwrap();
        let element = document.root_element().first_child().unwrap();

        assert_eq!(
            with_attributes(
                source,
                element,
                "w:",
                &[("b", None), ("c", Some("<3>")), ("a", Some("0"))]
            ),
            r#"<w:f w:c="&lt;3&gt;" w:a="0"/>"#
        );
    }
}
