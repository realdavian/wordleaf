//! What a shape on a slide does not say itself: it takes its size, its letters and its spacing from the
//! placeholder that it fills in the layout, then from what the layout is based on, then from the presentation.

use roxmltree::{Document, Node};

use super::parts::{PartKind, Parts};
use super::{drawing, slides};
use crate::office::xml::{Vocabulary, attribute, child, name};

/// Points in one of the units that PowerPoint measures lengths in.
pub(super) const POINTS: f64 = 1.0 / 12_700.0;

/// The place in a layout that a shape fills.
pub(super) struct Placeholder<'d> {
    pub(super) kind: &'d str,
    index: Option<&'d str>,
}

pub(super) fn placeholder<'d>(shape: Node<'d, '_>) -> Option<Placeholder<'d>> {
    let about = shape
        .children()
        .find(|node| node.tag_name().name().starts_with("nv"))?;
    let node = child(child(about, slides("nvPr"))?, slides("ph"))?;
    Some(Placeholder {
        kind: attribute(node, "type").unwrap_or("obj"),
        index: attribute(node, "idx"),
    })
}

impl Placeholder<'_> {
    /// What the base of a layout has for it: only a few kinds.
    fn kind_in_base(&self) -> &str {
        match self.kind {
            "title" | "ctrTitle" => "title",
            "dt" | "ftr" | "sldNum" => self.kind,
            _ => "body",
        }
    }
}

/// Something that says how letters and paragraphs look, from the nearest to the farthest.
pub(super) struct Looks<'d> {
    /// The shape itself, then the placeholders it takes its looks from.
    shapes: Vec<Node<'d, 'd>>,
    /// Lists of looks for each level of a list.
    lists: Vec<Node<'d, 'd>>,
    theme: Option<Node<'d, 'd>>,
}

impl<'d> Looks<'d> {
    pub(super) fn of(
        parts: &'d Parts,
        documents: &'d [Option<Document<'d>>],
        part: usize,
        shape: Node<'d, 'd>,
    ) -> Self {
        let root = |number: usize| {
            documents
                .get(number)
                .and_then(Option::as_ref)
                .map(Document::root_element)
        };
        let based_on = |number: usize| parts.parts.get(number).and_then(|part| part.based_on);
        let filled = placeholder(shape);
        let mut shapes = vec![shape];
        let mut lists = Vec::new();
        let mut base = None;
        let mut theme = None;
        let mut next = Some(part);
        while let Some(number) = next {
            let kind = parts.parts[number].kind;
            match kind {
                PartKind::Master => base = root(number),
                PartKind::Theme => theme = root(number),
                _ => {}
            }
            if number != part
                && let (Some(filled), Some(root)) = (&filled, root(number))
            {
                let is_wanted = |shape: &Node<'d, 'd>| {
                    placeholder(*shape).is_some_and(|there| match kind {
                        PartKind::Master => there.kind_in_base() == filled.kind_in_base(),
                        _ if filled.index.is_some() => there.index == filled.index,
                        _ => there.kind == filled.kind,
                    })
                };
                shapes.extend(root.descendants().filter(is_shape).find(is_wanted));
            }
            next = based_on(number);
        }
        for shape in &shapes {
            lists.extend(text_body(*shape).and_then(|body| child(body, drawing("lstStyle"))));
        }
        let of_kind = match filled.as_ref().map(Placeholder::kind_in_base) {
            Some("title") => "titleStyle",
            Some("body") => "bodyStyle",
            _ => "otherStyle",
        };
        let of_base = base
            .and_then(|base| child(base, slides("txStyles")))
            .and_then(|styles| child(styles, slides(of_kind)));
        let of_presentation = root(0).and_then(|root| child(root, slides("defaultTextStyle")));
        // For a text box that fills no placeholder, PowerPoint asks the presentation first.
        let in_order = if filled.is_some() {
            [of_base, of_presentation]
        } else {
            [of_presentation, of_base]
        };
        lists.extend(in_order.into_iter().flatten());
        Self {
            shapes,
            lists,
            theme,
        }
    }

    /// The first answer of the shape and its placeholders.
    pub(super) fn in_shapes<T>(&self, answer: impl Fn(Node<'d, 'd>) -> Option<T>) -> Option<T> {
        self.shapes.iter().find_map(|shape| answer(*shape))
    }

    /// The value of an attribute of the frame of the text, such as its margins.
    pub(super) fn of_frame(&self, wanted: &str) -> Option<&'d str> {
        self.in_shapes(|shape| attribute(child(text_body(shape)?, drawing("bodyPr"))?, wanted))
    }

    /// The first answer of a paragraph, then of the looks for its level.
    pub(super) fn of_paragraph<T>(
        &self,
        paragraph: Node<'d, 'd>,
        answer: impl Fn(Node<'d, 'd>) -> Option<T>,
    ) -> Option<T> {
        let own = child(paragraph, drawing("pPr"));
        let level = own
            .and_then(|own| attribute(own, "lvl")?.parse::<u32>().ok())
            .unwrap_or(0);
        let for_level = format!("lvl{}pPr", level + 1);
        let lists = self
            .lists
            .iter()
            .filter_map(|list| child(*list, drawing(&for_level)));
        own.into_iter().chain(lists).find_map(answer)
    }

    /// The name of the font for Western letters. A name such as "+mj-lt" stands for one of the two of the theme.
    pub(super) fn font(&self, named: Option<&'d str>) -> &'d str {
        let kind = match named {
            Some("+mj-lt") => "majorFont",
            None | Some("+mn-lt") => "minorFont",
            Some(named) => return named,
        };
        let of_theme = || {
            let mut fonts = self.theme?.descendants();
            let fonts = fonts.find(|node| name(*node) == drawing(kind))?;
            attribute(child(fonts, drawing("latin"))?, "typeface")
        };
        of_theme().unwrap_or_default()
    }

    /// The width and height of the shape on the slide, in points.
    pub(super) fn size(&self) -> Option<(f64, f64)> {
        let (width, height) =
            self.in_shapes(|shape| lengths(child(place(shape)?, drawing("ext"))?))?;
        // Shapes in a group are measured in units of the group.
        let groups = self.shapes.first()?.ancestors().filter_map(|node| {
            let place = child(child(node, slides("grpSpPr"))?, drawing("xfrm"))?;
            let outside = lengths(child(place, drawing("ext"))?)?;
            let inside = lengths(child(place, drawing("chExt"))?)?;
            Some((outside.0 / inside.0, outside.1 / inside.1))
        });
        let scale = groups
            .filter(|(across, down)| across.is_normal() && down.is_normal())
            .fold((1.0, 1.0), |all, one| (all.0 * one.0, all.1 * one.1));
        Some((width * scale.0 * POINTS, height * scale.1 * POINTS))
    }

    /// How far its left and its right side are from the left edge of the slide, in points. `None` in a group, which
    /// measures from its own edge.
    pub(super) fn sides(&self) -> Option<(f64, f64)> {
        let shape = self.shapes.first()?;
        if name(shape.parent()?) == slides("grpSp") {
            return None;
        }
        let left = self.in_shapes(|shape| {
            let corner = child(place(shape)?, drawing("off"))?;
            attribute(corner, "x")?.parse::<f64>().ok()
        })? * POINTS;
        Some((left, left + self.size()?.0))
    }
}

/// Where a shape says how large it is and where it stands.
fn place<'d>(shape: Node<'d, 'd>) -> Option<Node<'d, 'd>> {
    let own = |wanted: &str| {
        shape
            .children()
            .find(|node| node.tag_name().name() == wanted)
    };
    own("txXfrm").or_else(|| child(own("spPr")?, drawing("xfrm")))
}

fn lengths(node: Node<'_, '_>) -> Option<(f64, f64)> {
    let length = |wanted| attribute(node, wanted)?.parse::<f64>().ok();
    Some((length("cx")?, length("cy")?))
}

pub(super) fn is_shape(node: &Node<'_, '_>) -> bool {
    name(*node) == slides("sp")
}

/// The text of a shape. In the picture of a diagram it has a name of another set.
pub(super) fn text_body<'d>(shape: Node<'d, 'd>) -> Option<Node<'d, 'd>> {
    shape
        .children()
        .find(|node| node.tag_name().name() == "txBody" && name(*node).0 != Vocabulary::Drawing)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;

    /// Width and height, and the two sides, of the only shape of a slide.
    #[allow(clippy::type_complexity)]
    fn measures(slide: &str) -> (Option<(f64, f64)>, Option<(f64, f64)>) {
        let source = format!("<p:sld {NAMES}>{slide}</p:sld>");
        let document = Document::parse(&source).ok();
        let shape = document
            .as_ref()
            .and_then(|document| document.descendants().find(is_shape));
        let looks = Looks {
            shapes: shape.into_iter().collect(),
            lists: Vec::new(),
            theme: None,
        };
        assert_eq!(looks.shapes.len(), 1);
        (looks.size(), looks.sides())
    }

    #[test]
    fn a_shape_in_a_group_is_as_large_as_the_group_makes_it() {
        let shape = r#"<p:sp><p:spPr><a:xfrm><a:off x="127000" y="0"/><a:ext cx="1270000" cy="254000"/></a:xfrm></p:spPr></p:sp>"#;
        assert_eq!(measures(shape), (Some((100.0, 20.0)), Some((10.0, 110.0))));

        let group = format!(
            r#"<p:grpSp><p:grpSpPr><a:xfrm><a:ext cx="200" cy="100"/><a:chExt cx="100" cy="200"/></a:xfrm></p:grpSpPr>{shape}</p:grpSp>"#
        );
        assert_eq!(measures(&group), (Some((200.0, 10.0)), None));
    }

    #[test]
    fn a_shape_without_a_size_has_none() {
        assert_eq!(measures("<p:sp><p:spPr/></p:sp>"), (None, None));
        assert_eq!(measures("<p:sp/>"), (None, None));
    }
}
