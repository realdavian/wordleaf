//! Word files made on the spot, with only what a test is about.

use std::io::{Cursor, Read, Write};

use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

const NAMES: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:v="urn:schemas-microsoft-com:vml""#;

/// A part beside the document: its name without folder and ending, which is also the kind of its relation when
/// the digits at its end are left out, the name of its root element, and what is in it.
pub type OtherPart<'t> = (&'t str, &'t str, &'t str);

pub fn word_file(body: &str, others: &[OtherPart<'_>]) -> Vec<u8> {
    let document = format!("<w:document {NAMES}><w:body>{body}<w:sectPr/></w:body></w:document>");
    let mut relations = String::new();
    let mut parts = vec![("word/document.xml".to_owned(), document)];
    for (number, (name, root, content)) in others.iter().enumerate() {
        let kind = name.trim_end_matches(|c: char| c.is_ascii_digit());
        relations.push_str(&format!(
            r#"<Relationship Id="r{number}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{name}.xml"/>"#
        ));
        parts.push((
            format!("word/{name}.xml"),
            format!("<{root} {NAMES}>{content}</{root}>"),
        ));
    }
    let list = |relations: &str| {
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{relations}</Relationships>"#
        )
    };
    parts.push((
        "_rels/.rels".into(),
        list(
            r#"<Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>"#,
        ),
    ));
    parts.push(("word/_rels/document.xml.rels".into(), list(&relations)));
    parts.push(("word/media/picture.png".into(), "not looked at".into()));
    packed(&parts)
}

pub fn packed(parts: &[(String, String)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in parts {
        writer
            .start_file(name.as_str(), SimpleFileOptions::default())
            .unwrap();
        writer.write_all(content.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// One part of a file, by its name in the folder `word`, without its ending.
pub fn part(file: &[u8], name: &str) -> String {
    let mut archive = ZipArchive::new(Cursor::new(file)).unwrap();
    let mut text = String::new();
    archive
        .by_name(&format!("word/{name}.xml"))
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

/// What stands in the body of the document.
pub fn body(file: &[u8]) -> String {
    let document = part(file, "document");
    let start = document.find("<w:body>").unwrap() + "<w:body>".len();
    let end = document.rfind("<w:sectPr/>").unwrap();
    document[start..end].into()
}

/// A paragraph with these runs.
pub fn paragraph(runs: &str) -> String {
    format!("<w:p>{runs}</w:p>")
}

pub fn run(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

/// A run with properties.
pub fn styled(properties: &str, text: &str) -> String {
    format!(r#"<w:r><w:rPr>{properties}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

/// A field as Word writes it: what it does, and the runs that it shows.
pub fn field(says: &str, shows: &str) -> String {
    let sign = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    format!(
        "{}<w:r><w:instrText>{says}</w:instrText></w:r>{}{shows}{}",
        sign("begin"),
        sign("separate"),
        sign("end")
    )
}
