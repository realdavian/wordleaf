//! PowerPoint files made on the spot, with only what a test is about.

use std::io::{Cursor, Read};

use zip::ZipArchive;

use super::small_word_files::packed;

const NAMES: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:p188="http://schemas.microsoft.com/office/powerpoint/2018/8/main""#;

/// A part beside the slides. Names are those in the folder `ppt`, without their ending.
#[derive(Clone, Copy)]
pub struct Beside<'t> {
    /// The part that names it, and the kind of that relation.
    pub of: &'t str,
    pub kind: &'t str,
    pub name: &'t str,
    pub root: &'t str,
    pub content: &'t str,
}

/// A presentation with the shapes of each slide, in the order in which they are shown. The slides are stored the
/// other way round: the last one is `slides/slide1`. A further one, `slides/slide99`, was taken out of the
/// presentation but is still in the file. The second level of a list stands in the middle unless something else
/// is said.
pub fn powerpoint_file(slides: &[&str], beside: &[Beside<'_>]) -> Vec<u8> {
    let mut relations: Vec<(String, String, String)> = Vec::new();
    let mut parts = Vec::new();
    let mut list = String::new();
    let mut add = |name: &str, root: &str, content: &str| {
        parts.push((
            format!("ppt/{name}.xml"),
            format!("<{root} {NAMES}>{content}</{root}>"),
        ));
    };
    for (at, shapes) in slides.iter().enumerate() {
        let name = format!("slides/slide{}", slides.len() - at);
        add(&name, "p:sld", &tree(shapes));
        list.push_str(&format!(r#"<p:sldId id="{}" r:id="r{at}"/>"#, 256 + at));
        relations.push(("presentation".into(), "slide".into(), name));
    }
    let taken_out = tree(&text_box("", &paragraph(&run("Taken out"))));
    add("slides/slide99", "p:sld", &taken_out);
    let size = r#"<p:sldSz cx="9144000" cy="6858000"/>"#;
    let looks = r#"<p:defaultTextStyle><a:lvl2pPr algn="ctr"/></p:defaultTextStyle>"#;
    let slides = format!("<p:sldIdLst>{list}</p:sldIdLst>{size}{looks}");
    add("presentation", "p:presentation", &slides);
    for part in beside {
        add(part.name, part.root, part.content);
        relations.push((part.of.into(), part.kind.into(), part.name.into()));
    }
    let mut lists: Vec<(String, String)> = Vec::new();
    for (number, (of, kind, name)) in relations.iter().enumerate() {
        let (folder, file) = of.rsplit_once('/').unwrap_or(("", of));
        let list = format!("ppt/{folder}/_rels/{file}.xml.rels").replace("//", "/");
        let relation = format!(
            r#"<Relationship Id="r{number}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="/ppt/{name}.xml"/>"#
        );
        match lists.iter_mut().find(|(known, _)| *known == list) {
            Some((_, relations)) => relations.push_str(&relation),
            None => lists.push((list, relation)),
        }
    }
    lists.push((
        "_rels/.rels".into(),
        r#"<Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/>"#.into(),
    ));
    parts.extend(lists.into_iter().map(|(name, relations)| {
        let whole = format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{relations}</Relationships>"#
        );
        (name, whole)
    }));
    parts.push(("ppt/media/picture.png".into(), "not looked at".into()));
    packed(&parts)
}

/// The shapes of a slide, a layout or a master, as these hold them.
pub fn tree(shapes: &str) -> String {
    format!("<p:cSld><p:spTree>{shapes}</p:spTree></p:cSld>")
}

/// One part of a file, by its name in the folder `ppt`, without its ending.
pub fn part(file: &[u8], name: &str) -> String {
    let mut archive = ZipArchive::new(Cursor::new(file)).unwrap();
    let mut text = String::new();
    archive
        .by_name(&format!("ppt/{name}.xml"))
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

/// A shape that fills a placeholder, such as `type="title"`, or none.
pub fn shape(placeholder: &str, properties: &str, frame: &str, paragraphs: &str) -> String {
    let placeholder = match placeholder {
        "" => String::new(),
        placeholder => format!("<p:ph {placeholder}/>"),
    };
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="Shape"/><p:cNvSpPr/><p:nvPr>{placeholder}</p:nvPr></p:nvSpPr><p:spPr>{properties}</p:spPr><p:txBody>{frame}<a:lstStyle/>{paragraphs}</p:txBody></p:sp>"#
    )
}

pub fn text_box(placeholder: &str, paragraphs: &str) -> String {
    shape(placeholder, "", "<a:bodyPr/>", paragraphs)
}

/// Where a shape stands and how large it is, in points.
pub fn place(left: u32, width: u32, height: u32) -> String {
    let [left, width, height] = [left, width, height].map(|points| points * 12_700);
    format!(r#"<a:xfrm><a:off x="{left}" y="0"/><a:ext cx="{width}" cy="{height}"/></a:xfrm>"#)
}

/// A paragraph with these runs.
pub fn paragraph(runs: &str) -> String {
    format!("<a:p>{runs}</a:p>")
}

pub fn run(text: &str) -> String {
    format!("<a:r><a:t>{text}</a:t></a:r>")
}

/// A run with attributes, such as its size.
pub fn styled(attributes: &str, text: &str) -> String {
    format!("<a:r><a:rPr {attributes}/><a:t>{text}</a:t></a:r>")
}
