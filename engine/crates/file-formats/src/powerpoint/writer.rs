//! A copy of a PowerPoint file with the translations in their places. Everything else is as it was to the byte, but
//! for the size of the letters where a translation needs more room than its box has, and the fonts for East Asian
//! letters.

use std::collections::{BTreeMap, HashMap};

use document_model::Element;
use roxmltree::{Document, Node, NodeId};

use super::fitting::{Paragraph as MeasuredParagraph, Room, Shrink, Spacing, shrink};
use super::inheritance::{Looks, POINTS, text_body};
use super::letter_widths::LetterWidths;
use super::outline::outline;
use super::parts::{PartKind, Parts};
use super::{drawing, slides};
use crate::office::drawing_text;
use crate::office::exchange::{Exchanged, IProgramRules, exchange};
use crate::office::language::{OfficeLanguage, ScriptGroup};
use crate::office::package::can_be_opened;
use crate::office::paragraph::{Checked, Paragraph, TextOfParagraph};
use crate::office::xml::{
    Changes, Chunk, Prefix, Vocabulary, Xml, attribute, child, inside, name, parse, start_tag,
    with_attributes,
};
use crate::{FileProblem, Translations, WrittenDocument};

pub(super) fn write(
    original: &[u8],
    read: Vec<Element>,
    translations: &Translations,
    language: &str,
) -> Result<WrittenDocument, FileProblem> {
    let mut package = super::open(original)?;
    let parts = Parts::read(&mut package)?;
    let documents = parts.documents()?;
    let outline = outline(&parts, &documents)?;
    let language = OfficeLanguage::of(language);
    let both: Vec<_> = parts
        .parts
        .iter()
        .zip(&documents)
        .map(|(part, document)| (&part.part, document.as_ref()))
        .collect();
    let rules = PowerPointRules {
        parts: &parts,
        documents: &documents,
        is_right_to_left: language.is_right_to_left,
    };
    let (mut changed, notes) = exchange(&both, &outline, &read, translations, &language, &rules)?;
    drop(read);
    if !changed.is_empty() && language.group == ScriptGroup::EastAsian {
        for (number, part) in parts.parts.iter().enumerate() {
            let text = changed.get(&number).unwrap_or(&part.part.text);
            if let Some(text) = with_fitting_fonts(text, &language)? {
                changed.insert(number, text);
            }
        }
    }
    let content = if changed.is_empty() {
        original.to_vec()
    } else {
        let changed: BTreeMap<String, Vec<u8>> = changed
            .into_iter()
            .map(|(number, text)| {
                let part = &parts.parts[number].part;
                (part.name.clone(), part.encoded(&text))
            })
            .collect();
        package.with(&changed)?
    };
    can_be_opened(&content)?;
    Ok(WrittenDocument { content, notes })
}

struct PowerPointRules<'d> {
    parts: &'d Parts,
    documents: &'d [Option<Document<'d>>],
    is_right_to_left: bool,
}

impl<'d> PowerPointRules<'d> {
    fn node(&self, part: usize, id: NodeId) -> Option<Node<'d, 'd>> {
        self.documents.get(part)?.as_ref()?.get_node(id)
    }

    fn looks(&self, part: usize, shape: Node<'d, 'd>) -> Looks<'d> {
        Looks::of(self.parts, self.documents, part, shape)
    }

    /// How a paragraph is aligned, whoever says so.
    fn alignment(&self, part: usize, paragraph: NodeId) -> Option<&'d str> {
        let paragraph = self.node(part, paragraph)?;
        let shape = paragraph.parent()?.parent()?;
        self.looks(part, shape)
            .of_paragraph(paragraph, |look| attribute(look, "algn"))
    }

    /// The size for the letters of a text whose translations do not fit, and the frame to say it in.
    fn shrunk(
        &self,
        part: usize,
        body: Node<'d, 'd>,
        exchanged: &HashMap<NodeId, &Exchanged<'_>>,
        source: &str,
    ) -> Option<(Node<'d, 'd>, Shrink)> {
        let shape = body.parent()?;
        let frame = child(body, drawing("bodyPr"))?;
        let looks = self.looks(part, shape);
        let says = |wanted: &str, usual: &str| looks.of_frame(wanted).unwrap_or(usual) != usual;
        // Turned text is rare.
        if says("vert", "horz") {
            return None;
        }
        let breaks_lines = !says("wrap", "square");
        let length = |wanted: &str, usual: f64| {
            let own = looks.of_frame(wanted).and_then(|value| value.parse().ok());
            own.unwrap_or(usual) * POINTS
        };
        let (width, height) = looks.size()?;
        let part_for_text = part_for_text(&looks);
        let columns = looks
            .of_frame("numCol")
            .and_then(|columns| columns.parse::<f64>().ok())
            .unwrap_or(1.0)
            .max(1.0);
        let width = width * part_for_text - length("lIns", 91_440.0) - length("rIns", 91_440.0);
        let height = height * part_for_text - length("tIns", 45_720.0) - length("bIns", 45_720.0);
        if width <= 0.0 {
            return None;
        }
        let mut room = Room {
            width: width / columns,
            height: height.max(0.0) * columns,
            breaks_lines,
        };
        if !breaks_lines {
            // Such a text grows to the sides.
            room.width = room.width.max(self.width_to_edge(&looks, body)?);
        }
        let mut original = Vec::new();
        let mut translation = Vec::new();
        for paragraph in body.children().filter(|node| name(*node) == drawing("p")) {
            let measured = |text: &str| measured(&looks, paragraph, text);
            if let Some(exchanged) = exchanged.get(&paragraph.id()) {
                original.push(measured(&exchanged.showed));
                translation.push(measured(&exchanged.shows));
            } else {
                let same = measured(&drawing_text::paragraph(source, paragraph).shown(&[]));
                original.push(same.clone());
                translation.push(same);
            }
        }
        let now = child(frame, drawing("normAutofit"));
        let share = |wanted: &str, usual: f64| {
            now.and_then(|now| attribute(now, wanted))
                .and_then(share_of)
                .unwrap_or(usual)
        };
        let now = Shrink {
            letters: share("fontScale", 1.0),
            closer: share("lnSpcReduction", 0.0),
        };
        Some((frame, shrink(&original, &translation, room, now)?))
    }

    /// How wide a text that is not broken into lines can become before it runs over the edge of the slide.
    fn width_to_edge(&self, looks: &Looks<'d>, body: Node<'d, 'd>) -> Option<f64> {
        let presentation = self.documents.first()?.as_ref()?.root_element();
        let slide = attribute(child(presentation, slides("sldSz"))?, "cx")?;
        let slide = slide.parse::<f64>().ok()? * POINTS;
        let (left, right) = looks.sides()?;
        let aligned =
            looks.of_paragraph(child(body, drawing("p"))?, |look| attribute(look, "algn"));
        Some(match (aligned, self.is_right_to_left) {
            (Some("ctr"), _) => (left + right).min(2.0 * slide - left - right),
            (Some("r"), false) | (None | Some("l"), true) => right,
            _ => slide - left,
        })
    }
}

/// How much of the width and height of a shape is there for text: the corners of a circle are not.
fn part_for_text(looks: &Looks<'_>) -> f64 {
    let form = looks.in_shapes(|shape| {
        let properties = shape
            .children()
            .find(|node| node.tag_name().name() == "spPr")?;
        attribute(child(properties, drawing("prstGeom"))?, "prst")
    });
    match form {
        Some("ellipse") => 0.71,
        Some("diamond" | "triangle") => 0.5,
        _ => 1.0,
    }
}

/// A share, which is written in thousandths of a percent or, in files saved as "strict", as "90%".
fn share_of(value: &str) -> Option<f64> {
    match value.strip_suffix('%') {
        Some(percent) => percent.parse::<f64>().ok().map(|percent| percent / 100.0),
        None => value.parse::<f64>().ok().map(|share| share / 100_000.0),
    }
}

fn measured<'d>(looks: &Looks<'d>, paragraph: Node<'d, 'd>, text: &str) -> MeasuredParagraph {
    let size_in = |properties: Node<'_, '_>| attribute(properties, "sz")?.parse::<f64>().ok();
    let run = paragraph
        .children()
        .filter(|run| name(*run) == drawing("r"))
        .find_map(|run| child(run, drawing("rPr")));
    let font_in =
        |properties: Node<'d, 'd>| attribute(child(properties, drawing("latin"))?, "typeface");
    let font = run.and_then(font_in).or_else(|| {
        looks.of_paragraph(paragraph, |look| {
            child(look, drawing("defRPr")).and_then(font_in)
        })
    });
    let is_bold = run
        .and_then(|run| attribute(run, "b"))
        .is_some_and(|bold| bold != "0" && bold != "false");
    let own_size = run.and_then(size_in);
    let size = own_size
        .or_else(|| {
            looks.of_paragraph(paragraph, |look| {
                child(look, drawing("defRPr")).and_then(size_in)
            })
        })
        .unwrap_or(1800.0)
        / 100.0;
    let spacing = |wanted: &str, usual: f64| {
        let found = looks.of_paragraph(paragraph, |look| {
            let spacing = child(look, drawing(wanted))?;
            let value = |kind: &str| attribute(child(spacing, drawing(kind))?, "val");
            match value("spcPct") {
                Some(share) => share_of(share).map(Spacing::Lines),
                None => {
                    let points = value("spcPts")?.parse::<f64>().ok()?;
                    Some(Spacing::Points(points / 100.0))
                }
            }
        });
        found.unwrap_or(Spacing::Lines(usual))
    };
    let line = match spacing("lnSpc", 1.0) {
        Spacing::Points(points) if own_line_height(paragraph).is_some() => {
            Spacing::PointsAsLetters(points)
        }
        other => other,
    };
    let indent = looks
        .of_paragraph(paragraph, |look| {
            attribute(look, "marL")?.parse::<f64>().ok()
        })
        .unwrap_or(0.0);
    MeasuredParagraph {
        text: text.into(),
        size: size.max(1.0),
        widths: LetterWidths::of(looks.font(font), is_bold),
        spacing: line,
        before: spacing("spcBef", 0.0),
        after: spacing("spcAft", 0.0),
        indent: indent * POINTS,
    }
}

impl IProgramRules for PowerPointRules<'_> {
    fn write(
        &self,
        part: usize,
        source: &str,
        node: Node<'_, '_>,
        paragraph: &Paragraph,
        translated: &[(&TextOfParagraph, Checked)],
        language: &OfficeLanguage,
    ) -> Xml {
        // The side that lines begin on is said by itself, not by the direction.
        let kind = self.parts.parts.get(part).map(|part| part.kind);
        // Where charts and diagrams say nothing, their layout decides, and mostly for the middle.
        let has_own_layout = matches!(kind, Some(PartKind::Chart | PartKind::Diagram));
        let aligned = match (self.alignment(part, node.id()), language.is_right_to_left) {
            (None, true) if !has_own_layout => Some("r"),
            (Some("l"), true) => Some("r"),
            (Some("r"), false) => Some("l"),
            _ => None,
        };
        let writer =
            drawing_text::RunWriter::new(source, node, language).aligned_when_turned(aligned);
        writer.whole(paragraph.written(translated, &|text, look| {
            writer.run(text, &paragraph.looks[look])
        }))
    }

    fn make_room(
        &self,
        part: usize,
        source: &str,
        paragraphs: &[Exchanged<'_>],
        changes: &mut Changes<'_>,
    ) {
        let kind = self.parts.parts[part].kind;
        let has_boxes = matches!(
            kind,
            PartKind::Slide | PartKind::Layout | PartKind::Master | PartKind::DiagramPicture
        );
        if !has_boxes {
            return;
        }
        let exchanged: HashMap<NodeId, &Exchanged<'_>> = paragraphs
            .iter()
            .map(|paragraph| (paragraph.node.id(), paragraph))
            .collect();
        let bodies: BTreeMap<usize, Node<'_, '_>> = exchanged
            .keys()
            .filter_map(|id| self.node(part, *id)?.parent())
            .filter(|body| {
                let shape = body
                    .parent()
                    .filter(|shape| shape.tag_name().name() == "sp");
                shape.and_then(text_body) == Some(*body)
            })
            .map(|body| (body.range().start, body))
            .collect();
        for body in bodies.into_values() {
            let Some((frame, shrink)) = self.shrunk(part, body, &exchanged, source) else {
                continue;
            };
            say_size(source, frame, shrink, changes);
            for paragraph in body.children() {
                if let Some((node, points)) = own_line_height(paragraph) {
                    let less = (points * shrink.letters).round().to_string();
                    let less = with_attributes(source, node, "", &[("val", Some(&less))]);
                    changes.change(node.range(), vec![Chunk::New(less)]);
                }
            }
        }
    }
}

/// Where a paragraph itself says how high its lines are, in hundredths of a point.
fn own_line_height<'d>(paragraph: Node<'d, 'd>) -> Option<(Node<'d, 'd>, f64)> {
    let look = child(paragraph, drawing("pPr"))?;
    let points = child(child(look, drawing("lnSpc"))?, drawing("spcPts"))?;
    Some((points, attribute(points, "val")?.parse().ok()?))
}

/// Writes how much smaller the letters are, as PowerPoint does when it fits a text into its shape.
fn say_size(source: &str, frame: Node<'_, '_>, shrink: Shrink, changes: &mut Changes<'_>) {
    let Prefix {
        prefix,
        declaration,
    } = Prefix::of(frame);
    let thousandths = |share: f64| (share * 100_000.0).round();
    let says = format!(
        "<{prefix}normAutofit{declaration} fontScale=\"{}\" lnSpcReduction=\"{}\"/>",
        thousandths(shrink.letters),
        thousandths(shrink.closer)
    );
    let fit = ["noAutofit", "normAutofit", "spAutoFit"]
        .iter()
        .find_map(|kind| child(frame, drawing(kind)));
    if let Some(fit) = fit {
        changes.change(fit.range(), vec![Chunk::New(says)]);
        return;
    }
    let inner = inside(source, frame);
    if inner.start == frame.range().end {
        // A single tag: it needs an end now.
        let tag = source[start_tag(source, frame)].trim_end_matches("/>");
        let name = &source[frame.range().start + 1..]
            .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .next()
            .unwrap_or_default();
        let whole = format!("{tag}>{says}</{name}>");
        changes.change(frame.range(), vec![Chunk::New(whole)]);
        return;
    }
    let at = child(frame, drawing("prstTxWarp")).map_or(inner.start, |form| form.range().end);
    changes.change(at..at, vec![Chunk::New(says)]);
}

/// A part with fonts that have the letters of the translation, wherever it names one for East Asian letters.
/// `None` when nothing has to change.
fn with_fitting_fonts(
    source: &str,
    language: &OfficeLanguage,
) -> Result<Option<String>, FileProblem> {
    let Ok(document) = parse(source, FileProblem::NotWritten) else {
        return Ok(None);
    };
    let mut changes = Changes::new(source);
    let mut has_changes = false;
    for font in document.descendants() {
        let script = match name(font) {
            (Vocabulary::Drawing, "ea") => None,
            (Vocabulary::Drawing, "font") => attribute(font, "script"),
            _ => continue,
        };
        let named = attribute(font, "typeface").unwrap_or_default();
        // The font of the theme.
        if named.starts_with('+') {
            continue;
        }
        let western = font
            .parent()
            .and_then(|fonts| child(fonts, drawing("latin")))
            .and_then(|latin| attribute(latin, "typeface"))
            .unwrap_or(named);
        let fitting = match script {
            Some(script) => language.font_of_theme(script, named, western),
            None if name(font).1 == "font" => None,
            None => language.font_in_place_of(named, western),
        };
        if let Some(fitting) = fitting {
            // What else is said there describes the font that was named.
            let changed = [
                ("typeface", Some(fitting)),
                ("panose", None),
                ("pitchFamily", None),
                ("charset", None),
            ];
            let font_then = with_attributes(source, font, "", &changed);
            changes.change(font.range(), vec![Chunk::New(font_then)]);
            has_changes = true;
        }
    }
    Ok(has_changes.then(|| changes.made()))
}
