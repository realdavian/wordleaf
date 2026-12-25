//! Word files: every text is found where it stands, and the translation is written there while everything
//! else stays.
#![allow(clippy::unwrap_used, clippy::panic)]

mod support;

use std::io::{Cursor, Read};
use std::path::Path;

use document_model::{Content, Element, Policy};
use file_formats::{
    FileProblem, IDocumentReader, IDocumentWriter, Translations, WordReader, WordWriter,
    WritingSettings, WrittenDocument, recognise,
};
use stand_in_translators::StandInTranslator;
use support::small_word_files::{body, field, packed, paragraph, part, run, styled, word_file};
use support::{marked, text_of, written};
use zip::ZipArchive;

/// The kind and the text of each element.
fn texts(file: &[u8]) -> Vec<(String, String)> {
    WordReader
        .read(file)
        .unwrap()
        .iter()
        .filter(|element| element.policy == Policy::Translate)
        .map(|element| (element.kind.name().to_owned(), written(text_of(element))))
        .collect()
}

fn words(file: &[u8]) -> Vec<String> {
    texts(file).into_iter().map(|(_, text)| text).collect()
}

/// Writes these translations, in order.
fn translated(file: &[u8], language: &str, translations: &[&str]) -> WrittenDocument {
    let elements = WordReader.read(file).unwrap();
    let asked: Vec<&Element> = elements
        .iter()
        .filter(|element| element.policy == Policy::Translate)
        .collect();
    assert_eq!(asked.len(), translations.len(), "{:?}", words(file));
    let translations: Translations = asked
        .iter()
        .zip(translations)
        .map(|(element, translation)| (element.id.clone(), marked(translation)))
        .collect();
    write(file, elements, &translations, language).unwrap()
}

fn write(
    file: &[u8],
    elements: Vec<Element>,
    translations: &Translations,
    language: &str,
) -> Result<WrittenDocument, FileProblem> {
    let settings = WritingSettings {
        target_language: language.into(),
        ..WritingSettings::default()
    };
    WordWriter.write(file, elements, translations, &settings)
}

/// The runs of a French translation.
fn french(properties: &str, text: &str) -> String {
    styled(&format!(r#"{properties}<w:lang w:val="fr-FR"/>"#), text)
}

#[test]
fn runs_that_look_alike_are_one_text_and_a_bold_word_is_a_mark() {
    let file = word_file(
        &paragraph(&format!(
            "<w:pPr><w:jc w:val=\"both\"/></w:pPr>{}{}{}{}",
            run("The very "),
            styled(r#"<w:lang w:val="en-GB"/>"#, "small "),
            styled("<w:b/>", "cat "),
            run("sleeps &amp; eats.")
        )),
        &[],
    );
    assert_eq!(
        words(&file),
        ["The very small {+1 bold}cat{-1} sleeps & eats."]
    );

    let result = translated(
        &file,
        "fr",
        &["Le tout petit {+1 bold}chat{-1} dort & mange."],
    );

    assert_eq!(result.notes, []);
    assert_eq!(
        body(&result.content),
        paragraph(&format!(
            "<w:pPr><w:jc w:val=\"both\"/></w:pPr>{}{}{}",
            french("", "Le tout petit "),
            french("<w:b/>", "chat"),
            french("", " dort &amp; mange.")
        ))
    );
}

#[test]
fn a_tab_divides_and_the_list_of_contents_says_what_the_headings_say() {
    let styles = r#"<w:style w:styleId="T1"><w:name w:val="toc 1"/></w:style><w:style w:styleId="H"><w:name w:val="heading 1"/></w:style>"#;
    let entry = format!(
        r#"<w:pPr><w:pStyle w:val="T1"/></w:pPr><w:hyperlink w:anchor="a">{}<w:r><w:tab/></w:r>{}</w:hyperlink>"#,
        run("Methods"),
        field("PAGEREF a", &run("3"))
    );
    let heading = format!(r#"<w:pPr><w:pStyle w:val="H"/></w:pPr>{}"#, run("Methods"));
    let file = word_file(
        &(paragraph(&entry) + &paragraph(&heading) + &paragraph(&run("Under it."))),
        &[("styles", "w:styles", styles)],
    );
    let told = |kind: &str, text: &str| (kind.to_owned(), text.to_owned());
    assert_eq!(
        texts(&file),
        [told("title", "Methods"), told("text", "Under it.")]
    );

    let result = body(&translated(&file, "fr", &["Méthodes", "En dessous."]).content);

    assert_eq!(result.matches("Méthodes").count(), 2);
    assert!(!result.contains("Methods"));
    let contents = &result[..result.find("</w:hyperlink>").unwrap()];
    assert!(contents.contains(r#"<w:hyperlink w:anchor="a">"#));
    assert!(contents.contains("<w:tab/>") && contents.contains(">3<"));
}

#[test]
fn links_and_references_are_translated_and_what_word_finds_out_itself_is_not() {
    let link = |text: &str| format!(r#"<w:hyperlink r:id="x">{}</w:hyperlink>"#, run(text));
    let file = word_file(
        &paragraph(&format!(
            "{}{}{}{}{}{}{}{}.",
            run("See "),
            link("the guide"),
            run(", "),
            field(" HYPERLINK \"http://a.b\" ", &run("this page")),
            field(" REF _Ref1 ", &run("Figure 3")),
            run(" and "),
            link("https://example.org"),
            field(" DATE ", &run("Friday"))
        )),
        &[],
    );

    assert_eq!(
        words(&file),
        [
            "See {+1 link}the guide{-1}, {+2 link}this page{-2}{+3 field}Figure 3{-3} and {4 link}{5 field}"
        ]
    );
    let result = body(
        &translated(
            &file,
            "fr",
            &["Voir {+3 field}la figure 3{-3}, {+1 link}le guide{-1}, {+2 link}cette page{-2}, {4 link}, {5 field}"],
        )
        .content,
    );
    let order: Vec<usize> = [
        "_Ref1",
        "la figure 3",
        r#"r:id="x""#,
        "le guide",
        "HYPERLINK",
        "cette page",
        "https://example.org",
        " DATE ",
        "Friday",
    ]
    .iter()
    .map(|part| {
        result
            .find(part)
            .unwrap_or_else(|| panic!("{part}: {result}"))
    })
    .collect();
    assert!(order.is_sorted(), "{order:?}");
    assert_eq!(result.matches("fldCharType").count(), 9);
}

#[test]
fn a_bookmark_stays_around_the_number_that_is_referred_to() {
    let file = word_file(
        &paragraph(&format!(
            r#"<w:bookmarkStart w:id="1" w:name="_Ref1"/>{}{}<w:bookmarkEnd w:id="1"/>{}"#,
            run("Figure "),
            field(" SEQ Figure ", &run("3")),
            run(": A cat")
        )),
        &[],
    );
    assert_eq!(words(&file), ["Figure {1 field}: A cat"]);

    let result = body(&translated(&file, "fr", &["Figure {1 field} : Un chat"]).content);

    let start = result.find("<w:bookmarkStart").unwrap();
    let end = result.find("<w:bookmarkEnd").unwrap();
    let inside = &result[start..end];
    assert!(inside.contains("Figure ") && inside.contains("SEQ"));
    assert!(!inside.contains("chat"));
    assert!(result[end..].contains("Un chat"));
}

#[test]
fn notes_headers_comments_and_boxes_are_found() {
    let sign = r#"<w:r><w:footnoteReference w:id="2"/></w:r>"#;
    let shape = |around: &str, text: &str| {
        format!(
            "<{around}><w:txbxContent>{}</w:txbxContent></{around}>",
            paragraph(&run(text))
        )
    };
    let picture = format!(
        "<w:r><mc:AlternateContent><mc:Choice>{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent></w:r>",
        shape("w:drawing", "In a box"),
        shape("w:pict", "In a box")
    );
    let note = format!(
        r#"<w:footnote w:id="2">{}</w:footnote>"#,
        paragraph(&(r#"<w:r><w:footnoteRef/></w:r>"#.to_owned() + &run(" A note")))
    );
    let header = paragraph(&run("On every page"));
    let comment = format!(
        r#"<w:comment w:id="0">{}</w:comment>"#,
        paragraph(&run("Is it so?"))
    );
    let file = word_file(
        &paragraph(&(run("Body text.") + sign + &picture)),
        &[
            ("footnotes", "w:footnotes", &note),
            ("header1", "w:hdr", &header),
            ("header2", "w:hdr", &header),
            ("comments", "w:comments", &comment),
        ],
    );
    let told = |kind: &str, text: &str| (kind.to_owned(), text.to_owned());
    assert_eq!(
        texts(&file),
        [
            told("text", "Body text."),
            told("text", "In a box"),
            told("footnote", "A note"),
            told("header", "On every page"),
            told("comment", "Is it so?"),
        ]
    );

    let result = translated(
        &file,
        "fr",
        &[
            "Le texte.",
            "Dans une boîte",
            "Une note",
            "Partout",
            "Est-ce vrai ?",
        ],
    )
    .content;

    let document = body(&result);
    assert_eq!(document.matches("Dans une boîte").count(), 2);
    assert!(document.find("Le texte.") < document.find("footnoteReference"));
    assert!(
        part(&result, "footnotes").find("footnoteRef/")
            < part(&result, "footnotes").find("Une note")
    );
    assert!(
        part(&result, "header1").contains("Partout")
            && part(&result, "header2").contains("Partout")
    );
    assert!(part(&result, "comments").contains("Est-ce vrai ?"));
}

#[test]
fn tracked_changes_are_accepted_and_told() {
    let file = word_file(
        &(paragraph(&format!(
            r#"{}<w:del w:id="1"><w:r><w:delText>old </w:delText></w:r></w:del><w:ins w:id="2">{}</w:ins>{}"#,
            run("A "),
            run("new "),
            run("word")
        )) + &paragraph(&run("Another"))),
        &[],
    );
    assert_eq!(words(&file), ["A new word", "Another"]);

    let result = translated(&file, "fr", &["Un mot nouveau", "Un autre"]);

    assert!(!body(&result.content).contains("old "));
    let notes: Vec<_> = result
        .notes
        .iter()
        .map(|note| (note.kept_original, note.reason.as_str()))
        .collect();
    assert_eq!(
        notes,
        [(
            false,
            "The changes that were tracked in it are accepted in the translation."
        )]
    );
}

#[test]
fn what_would_hide_a_translation_is_opened() {
    let control = format!(
        r#"<w:sdt><w:sdtPr><w:alias w:val="Title"/><w:dataBinding w:xpath="/x"/><w:text/></w:sdtPr><w:sdtContent>{}</w:sdtContent></w:sdt>"#,
        run("The title")
    );
    let choice = format!(
        "<w:sdt><w:sdtPr><w:dropDownList/></w:sdtPr><w:sdtContent>{}</w:sdtContent></w:sdt>",
        run("Yes")
    );
    let row = format!(
        r#"<w:tbl><w:tr><w:trPr><w:trHeight w:val="300" w:hRule="exact"/></w:trPr><w:tc>{}</w:tc></w:tr></w:tbl>"#,
        paragraph(&run("A cell"))
    );
    let file = word_file(
        &(paragraph(&control) + &paragraph(&(run("Say ") + &choice + &run(" now"))) + &row),
        &[],
    );
    let told = |kind: &str, text: &str| (kind.to_owned(), text.to_owned());
    assert_eq!(
        texts(&file),
        [
            told("text", "The title"),
            told("text", "Say {1 field} now"),
            told("table cell", "A cell")
        ]
    );

    let result =
        body(&translated(&file, "fr", &["Le titre", "Dites {1 field}", "Une cellule"]).content);

    assert!(!result.contains("dataBinding"));
    assert!(result.contains(r#"<w:alias w:val="Title"/>"#));
    assert!(result.contains(r#"<w:trHeight w:val="300" w:hRule="atLeast"/>"#));
    assert!(result.contains(">Yes<"));
}

#[test]
fn a_translation_is_written_in_the_fonts_and_the_direction_of_its_language() {
    let settings = r#"<w:themeFontLang w:val="en-US"/>"#;
    let file = word_file(
        &paragraph(&format!(
            "<w:pPr><w:keepNext/><w:jc w:val=\"left\"/></w:pPr>{}",
            styled(r#"<w:rFonts w:ascii="Arial"/><w:sz w:val="24"/>"#, "A cat")
        )),
        &[("settings", "w:settings", settings)],
    );

    let chinese = translated(&file, "zh", &["一只猫"]).content;
    assert!(body(&chinese).contains(
        r#"<w:rFonts w:ascii="Arial" w:hint="eastAsia"/><w:sz w:val="24"/><w:lang w:eastAsia="zh-CN"/>"#
    ));
    assert!(part(&chinese, "settings").contains(r#"w:val="en-US" w:eastAsia="zh-CN""#));

    let old_styles = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Times New Roman" w:eastAsia="Times New Roman"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:styleId="a"><w:rPr><w:rFonts w:asciiTheme="minorHAnsi" w:eastAsiaTheme="minorHAnsi"/></w:rPr></w:style><w:style w:styleId="b"><w:rPr><w:rFonts w:eastAsiaTheme="minorEastAsia"/></w:rPr></w:style>"#;
    let named = styled(r#"<w:rFonts w:ascii="Arial" w:eastAsia="Arial"/>"#, "A cat");
    let old = word_file(&paragraph(&named), &[("styles", "w:styles", old_styles)]);
    let chinese = translated(&old, "zh", &["一只猫"]).content;
    assert!(body(&chinese).contains(r#"w:ascii="Arial" w:hint="eastAsia" w:eastAsia="DengXian""#));
    let styles = part(&chinese, "styles");
    assert!(styles.contains(r#"<w:rFonts w:ascii="Times New Roman" w:eastAsia="SimSun"/>"#));
    assert!(styles.contains(r#"<w:rFonts w:asciiTheme="minorHAnsi" w:eastAsia="DengXian"/>"#));
    assert!(styles.contains(r#"<w:rFonts w:eastAsiaTheme="minorEastAsia"/>"#));
    let french = translated(&old, "fr", &["Un chat"]).content;
    assert_eq!(part(&french, "styles"), part(&old, "styles"));

    let arabic = translated(&file, "ar", &["قطة"]).content;
    assert!(body(&arabic).contains(r#"<w:keepNext/><w:bidi/><w:jc w:val="left"/>"#));
    assert!(body(&arabic).contains(r#"<w:sz w:val="24"/><w:rtl/><w:lang w:bidi="ar-SA"/>"#));

    let from_arabic = word_file(
        &paragraph(&format!(
            "<w:pPr><w:bidi/></w:pPr>{}",
            styled("<w:rtl/>", "قطة")
        )),
        &[],
    );
    let english = body(&translated(&from_arabic, "en", &["A cat"]).content);
    assert!(
        english.contains(r#"<w:bidi w:val="0"/>"#) && english.contains(r#"<w:rtl w:val="0"/>"#)
    );
}

#[test]
fn labels_of_lists_charts_and_diagrams_are_translated() {
    let level = |format: &str, label: &str| {
        format!(r#"<w:lvl><w:numFmt w:val="{format}"/><w:lvlText w:val="{label}"/></w:lvl>"#)
    };
    let numbering = level("decimal", "Chapter %1")
        + &level("decimal", "%1.%2")
        + &level("bullet", "oo")
        + &level("lowerLetter", "%1)");
    let names = "<c:ser><c:cat><c:strRef><c:f>Sheet1!A1</c:f><c:strCache><c:pt><c:v>North</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numCache><c:formatCode>General</c:formatCode><c:pt><c:v>4</c:v></c:pt></c:numCache></c:val></c:ser>";
    let chart = format!(
        "<c:title><a:p><a:pPr/><a:r><a:rPr lang=\"en-US\" b=\"1\"/><a:t>Sales</a:t></a:r><a:endParaRPr/></a:p></c:title>{names}{names}"
    );
    let shape = "<a:p><a:r><a:t>Step one</a:t></a:r></a:p>";
    let file = word_file(
        &paragraph(&run("Text")),
        &[
            ("numbering", "w:numbering", &numbering),
            ("chart1", "c:chartSpace", &chart),
            ("diagramData1", "w:data", shape),
            ("diagramDrawing1", "w:drawing", shape),
        ],
    );
    assert_eq!(
        words(&file),
        ["Text", "Sales", "North", "Step one", "Chapter {1 number}"]
    );

    let result = translated(
        &file,
        "fr",
        &[
            "Texte",
            "Ventes",
            "Nord",
            "Première étape",
            "{1 number}e chapitre",
        ],
    )
    .content;

    assert!(part(&result, "numbering").contains(r#"<w:lvlText w:val="%1e chapitre"/>"#));
    let chart = part(&result, "chart1");
    assert_eq!(chart.matches("<c:v>Nord</c:v>").count(), 2);
    assert!(chart.contains(r#"<a:p><a:pPr/><a:r><a:rPr b="1" lang="fr-FR"/><a:t>Ventes</a:t></a:r><a:endParaRPr/></a:p>"#));
    assert!(part(&result, "diagramDrawing1").contains("Première étape"));
}

#[test]
fn signs_stay_and_small_differences_are_no_marks() {
    let raised = |text: &str| styled(r#"<w:vertAlign w:val="superscript"/>"#, text);
    let file = word_file(
        &[
            paragraph(
                &(run("The 19")
                    + &raised("th")
                    + &run(" house has 90 m")
                    + &raised("2")
                    + &run(".")),
            ),
            paragraph(
                &(run("Tick ")
                    + &styled(r#"<w:rFonts w:ascii="Wingdings"/>"#, "x")
                    + &run(" here")),
            ),
            paragraph(
                &(run("Name: ")
                    + &styled(r#"<w:u w:val="single"/>"#, "          ")
                    + &run("(print)")),
            ),
            paragraph(
                &(styled(r#"<w:color w:val="auto"/><w:spacing w:val="2"/>"#, "One ")
                    + &styled(r#"<w:b w:val="0"/>"#, "look")),
            ),
            paragraph(&(run("Seen") + &styled("<w:vanish/>", "hidden"))),
            paragraph(
                &(run("Where ") + "<m:oMath><m:r><m:t>x</m:t></m:r></m:oMath>" + &run(" is known")),
            ),
            paragraph(&run("1234")),
            paragraph(&run("https://example.org")),
        ]
        .concat(),
        &[],
    );

    assert_eq!(
        words(&file),
        [
            "The 19th house has 90 m{1 formula}.",
            "Tick {1 symbol} here",
            "Name: {1 blank}(print)",
            "One look",
            "Seen",
            "Where {1 formula} is known",
        ]
    );
}

#[test]
fn everything_else_is_the_same_to_the_byte() {
    let file = word_file(
        &(paragraph(&run("Read me")) + r#"<w:p w:rsidR="00A1"><w:r><w:t>12</w:t></w:r></w:p>"#),
        &[("styles", "w:styles", "<w:style w:styleId=\"a\"/>")],
    );
    let result = translated(&file, "fr", &["Lisez-moi"]).content;
    let contents = |file: &[u8]| -> Vec<(String, Vec<u8>)> {
        let mut archive = ZipArchive::new(Cursor::new(file)).unwrap();
        (0..archive.len())
            .map(|number| {
                let mut part = archive.by_index(number).unwrap();
                let mut content = Vec::new();
                part.read_to_end(&mut content).unwrap();
                (part.name().unwrap().into_owned(), content)
            })
            .collect()
    };

    let (before, after) = (contents(&file), contents(&result));

    let changed: Vec<&str> = before
        .iter()
        .zip(&after)
        .filter(|(before, after)| before != after)
        .map(|((name, _), _)| name.as_str())
        .collect();
    assert_eq!(before.len(), after.len());
    assert_eq!(changed, ["word/document.xml"]);
    assert!(body(&result).ends_with(r#"<w:p w:rsidR="00A1"><w:r><w:t>12</w:t></w:r></w:p>"#));

    // With nothing translated, or everything as it was, it is the file itself.
    let elements = WordReader.read(&file).unwrap();
    let same = Translations::from([(elements[0].id.clone(), text_of(&elements[0]).clone())]);
    assert_eq!(
        write(&file, elements.clone(), &same, "fr").unwrap().content,
        file
    );
    assert_eq!(
        write(&file, elements, &Translations::new(), "fr")
            .unwrap()
            .content,
        file
    );
}

#[test]
fn another_file_inside_is_told() {
    let file = word_file(
        &(paragraph(&run("Text")) + r#"<w:altChunk r:id="r9"/>"#),
        &[],
    );

    let result = translated(&file, "fr", &["Texte"]);

    let notes: Vec<_> = result
        .notes
        .iter()
        .map(|note| (note.kept_original, note.reason.as_str()))
        .collect();
    assert_eq!(
        notes,
        [(
            true,
            "Another file is put in here, and its words are not translated."
        )]
    );
}

#[test]
fn whatever_a_translation_does_the_file_can_be_read() {
    let around = |text: &str| format!(r#"<w:hyperlink r:id="x">{}</w:hyperlink>"#, run(text));
    let line = "<w:r><w:br/></w:r>";
    let one = paragraph(&format!(
        r#"<w:bookmarkStart w:id="1" w:name="a"/>{}{}<w:bookmarkEnd w:id="1"/>{}{line}{}{}{}"#,
        run("One "),
        styled("<w:b/>", "two "),
        around("three"),
        field("REF a", &run("four")),
        run(" five "),
        styled("<w:i/>", "six")
    ));
    let file = word_file(&one.repeat(40), &[]);
    let elements = WordReader.read(&file).unwrap();
    for way in StandInTranslator::MISBEHAVING {
        let translations: Translations = elements
            .iter()
            .zip(1..)
            .map(|(element, number)| (element.id.clone(), way.translate(text_of(element), number)))
            .collect();

        let result = write(&file, elements.clone(), &translations, "fr").unwrap();

        let again = body(&result.content);
        assert_eq!(again.matches("<w:p>").count(), 40, "{way:?}");
        assert_eq!(again.matches("<w:bookmarkEnd").count(), 40, "{way:?}");
        for paragraph in again
            .split("</w:p>")
            .filter(|paragraph| !paragraph.is_empty())
        {
            assert!(paragraph.find("<w:bookmarkStart") < paragraph.find("<w:bookmarkEnd"));
        }
        let read = WordReader.read(&result.content).unwrap();
        let unsaid = result
            .notes
            .iter()
            .filter(|note| note.kept_original)
            .count();
        let same = read
            .iter()
            .zip(&elements)
            .filter(|(a, b)| text_of(a) == text_of(b))
            .count();
        assert!(same <= unsaid, "{way:?}: {same} the same, {unsaid} told");
    }
}

#[test]
fn a_file_that_cannot_be_read_says_why() {
    let old = [&[0xd0, 0xcf, 0x11, 0xe0][..], &[0; 600]].concat();
    let locked: Vec<u8> = old
        .iter()
        .copied()
        .chain("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let good = word_file(&paragraph(&run("Text")), &[]);
    let other = packed(&[("mimetype".into(), "application/epub+zip".into())]);
    let broken = packed(&[
        (
            "_rels/.rels".into(),
            r#"<R><Relationship Type="x/officeDocument" Target="word/document.xml"/></R>"#.into(),
        ),
        ("word/document.xml".into(), "<w:document>".into()),
    ]);
    for (content, problem) in [
        (&b""[..], FileProblem::Empty),
        (b"Only text", FileProblem::DamagedWord),
        (&good[..good.len() / 2], FileProblem::DamagedWord),
        (&old, FileProblem::OldWord),
        (&locked, FileProblem::PasswordNeeded),
        (&other, FileProblem::DamagedWord),
        (&broken, FileProblem::DamagedWord),
        (
            &word_file(&paragraph(&run("12")), &[]),
            FileProblem::NothingToTranslate,
        ),
    ] {
        assert_eq!(WordReader.read(content), Err(problem));
    }
    let deep = "<w:tbl><w:tr><w:tc>".repeat(2000) + &"</w:tc></w:tr></w:tbl>".repeat(2000);
    assert_eq!(
        WordReader.read(&word_file(&deep, &[])),
        Err(FileProblem::DamagedWord)
    );
    assert_eq!(
        recognise(Path::new("Letter.DOCX"), &good).unwrap().name,
        "Word"
    );
}

#[test]
fn elements_of_another_file_are_refused() {
    let file = word_file(&paragraph(&run("Text")), &[]);
    let mut elements = WordReader.read(&file).unwrap();
    elements[0].source = Some(Content::Text("Another".into()));

    assert_eq!(
        write(&file, elements, &Translations::new(), "fr"),
        Err(FileProblem::TranslationsDoNotFit)
    );
}
