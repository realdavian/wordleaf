//! What the names of the styles of a Word file say about its paragraphs.

use std::collections::HashMap;

use document_model::ElementKind;
use roxmltree::{Document, Node};

use super::word;
use crate::office::xml::{attribute, child, name};

#[derive(Debug, Default)]
pub(super) struct Styles {
    styles: HashMap<String, Style>,
}

#[derive(Debug, Default)]
struct Style {
    /// In small letters. Word keeps the English names of its own styles in every language.
    name: String,
    based_on: Option<String>,
    is_heading: bool,
    is_list_item: bool,
}

/// The longest chain of styles that are each based on the next. A file could make a circle of them.
const LONGEST_CHAIN: usize = 20;

impl Styles {
    pub(super) fn read(document: &Document<'_>) -> Self {
        let styles = document
            .root_element()
            .children()
            .filter(|node| name(*node) == word("style"))
            .filter_map(|style| {
                let value = |wanted| {
                    child(style, word(wanted))
                        .and_then(|node| attribute(node, "val"))
                        .map(str::to_owned)
                };
                let properties = child(style, word("pPr"));
                Some((
                    attribute(style, "styleId")?.to_owned(),
                    Style {
                        name: value("name").unwrap_or_default().to_lowercase(),
                        based_on: value("basedOn"),
                        is_heading: properties.is_some_and(is_heading),
                        is_list_item: properties.is_some_and(is_list_item),
                    },
                ))
            })
            .collect();
        Self { styles }
    }

    /// What a paragraph is, as far as its properties and its style say.
    pub(super) fn kind(&self, paragraph: Node<'_, '_>) -> ElementKind {
        let Some(properties) = child(paragraph, word("pPr")) else {
            return ElementKind::TEXT;
        };
        let mut chain = Vec::new();
        let mut next = child(properties, word("pStyle")).and_then(|style| attribute(style, "val"));
        while let Some(style) = next.and_then(|style| self.styles.get(style)) {
            chain.push(style);
            next = style
                .based_on
                .as_deref()
                .filter(|_| chain.len() < LONGEST_CHAIN);
        }
        let is_named = |start: &str| chain.iter().any(|style| style.name.starts_with(start));
        if is_named("toc ") {
            return ElementKind::new("contents entry");
        }
        if is_heading(properties)
            || is_named("heading ")
            || is_named("title")
            || chain.iter().any(|style| style.is_heading)
        {
            return ElementKind::TITLE;
        }
        if is_named("caption") {
            return ElementKind::CAPTION;
        }
        // Number 0 takes a paragraph out of the list that its style puts it in.
        let list = child(properties, word("numPr"));
        let is_in_list = match list {
            Some(_) => is_list_item(properties),
            None => chain.iter().any(|style| style.is_list_item),
        };
        if is_in_list {
            ElementKind::LIST_ITEM
        } else {
            ElementKind::TEXT
        }
    }
}

/// Levels 0 to 8 are those of headings; 9 is ordinary text.
fn is_heading(properties: Node<'_, '_>) -> bool {
    child(properties, word("outlineLvl"))
        .and_then(|level| attribute(level, "val"))
        .is_some_and(|level| level != "9")
}

fn is_list_item(properties: Node<'_, '_>) -> bool {
    child(properties, word("numPr")).is_some_and(|list| {
        child(list, word("numId"))
            .and_then(|number| attribute(number, "val"))
            .is_none_or(|number| number != "0")
    })
}
