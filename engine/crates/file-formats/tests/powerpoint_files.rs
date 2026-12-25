//! PowerPoint files: every text is found where it stands, the translation is written there while everything else
//! stays, and it fits into the place that the text has.
#![allow(clippy::unwrap_used, clippy::panic)]

mod support;

use std::io::{Cursor, Read};
use std::path::Path;

use document_model::{Content, Element, Location, Policy};
use file_formats::{
    FileProblem, IDocumentReader, IDocumentWriter, PowerPointReader, PowerPointWriter,
    Translations, WritingSettings, WrittenDocument, recognise,
};
use stand_in_translators::StandInTranslator;
use support::small_powerpoint_files::{
    Beside, paragraph, part, place, powerpoint_file, run, shape, styled, text_box, tree,
};
use support::small_word_files::packed;
use support::{marked, text_of, written};
use zip::ZipArchive;

fn read(file: &[u8]) -> Vec<Element> {
    PowerPointReader.read(file).unwrap()
}

/// The slide, the kind and the text of each element.
fn texts(file: &[u8]) -> Vec<(u32, String, String)> {
    read(file)
        .iter()
        .map(|element| {
            let Location::Slide { slide, .. } = element.places[0].location else {
                panic!("not on a slide: {:?}", element.places);
            };
            (
                slide,
                element.kind.name().to_owned(),
                written(text_of(element)),
            )
        })
        .collect()
}

fn told(slide: u32, kind: &str, text: &str) -> (u32, String, String) {
    (slide, kind.to_owned(), text.to_owned())
}

/// Writes these translations, in order.
fn translated(file: &[u8], language: &str, translations: &[&str]) -> WrittenDocument {
    let elements = read(file);
    let asked: Vec<&Element> = elements
        .iter()
        .filter(|element| element.policy == Policy::Translate)
        .collect();
    assert_eq!(asked.len(), translations.len(), "{:?}", texts(file));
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
    PowerPointWriter.write(file, elements, translations, &settings)
}

const SLIDE: &str = "slides/slide1";

#[test]
fn slides_are_read_in_the_order_in_which_they_are_shown() {
    let bold = format!(
        "{}{}{}",
        run("The very small "),
        styled(r#"b="1""#, "cat"),
        run(" sleeps")
    );
    let file = powerpoint_file(
        &[
            &(text_box(r#"type="ctrTitle""#, &paragraph(&run("Cats")))
                + &text_box(r#"idx="1""#, &(paragraph(&bold) + &paragraph(&run("12"))))),
            &text_box(r#"type="title""#, &paragraph(&run("Dogs"))),
        ],
        &[],
    );

    assert_eq!(
        texts(&file),
        [
            told(1, "title", "Cats"),
            told(1, "text", "The very small {+1 bold}cat{-1} sleeps"),
            told(2, "title", "Dogs"),
        ]
    );
    assert_eq!(PowerPointReader.pages(&file), Ok(Some(2)));
    let result = translated(
        &file,
        "fr",
        &["Chats", "Le tout petit {+1 bold}chat{-1} dort", "Chiens"],
    );

    assert_eq!(result.notes, []);
    let french =
        |attributes: &str, text: &str| styled(&format!(r#"{attributes}lang="fr-FR""#), text);
    let first = part(&result.content, "slides/slide2");
    assert!(first.contains(&paragraph(&french("", "Chats"))), "{first}");
    let second = french("", "Le tout petit ") + &french(r#"b="1" "#, "chat") + &french("", " dort");
    assert!(first.contains(&paragraph(&second)), "{first}");
    assert!(first.contains(&paragraph(&run("12"))));
    assert!(part(&result.content, SLIDE).contains("Chiens"));
}

#[test]
fn tables_pictures_notes_and_comments_are_found_and_footers_are_asked_for_once() {
    let table = format!(
        "<p:graphicFrame><a:graphic><a:graphicData><a:tbl><a:tr><a:tc><a:txBody><a:bodyPr/>{}</a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
        paragraph(&run("A cell"))
    );
    let picture = r#"<p:pic><p:nvPicPr><p:cNvPr id="4" name="Picture" descr="A cat on a mat"/></p:nvPicPr></p:pic>"#;
    let footer = text_box(r#"type="ftr""#, &paragraph(&run("All about cats")));
    let number = text_box(
        r#"type="sldNum""#,
        &paragraph(r#"<a:fld type="slidenum"><a:t>1</a:t></a:fld>"#),
    );
    let first = format!("{table}{picture}{footer}{number}");
    let notes = tree(&text_box(r#"type="body""#, &paragraph(&run("Say hello"))));
    let new = format!(
        "<p188:cm><p188:txBody><a:bodyPr/>{}</p188:txBody></p188:cm>",
        paragraph(&run("Nicely said"))
    );
    let beside = |kind, name, root, content| Beside {
        of: "slides/slide2",
        kind,
        name,
        root,
        content,
    };
    let file = powerpoint_file(
        &[&first, &footer],
        &[
            beside("notesSlide", "notesSlides/notesSlide1", "p:notes", &notes),
            beside(
                "comments",
                "comments/comment1",
                "p:cmLst",
                "<p:cm><p:text>Is it so?</p:text></p:cm>",
            ),
            beside("comments", "comments/comment2", "p188:cmLst", &new),
        ],
    );

    assert_eq!(
        texts(&file),
        [
            told(1, "table cell", "A cell"),
            told(1, "picture description", "A cat on a mat"),
            told(1, "footer", "All about cats"),
            told(1, "comment", "Is it so?"),
            told(1, "comment", "Nicely said"),
            told(1, "speaker note", "Say hello"),
        ]
    );
    let french = [
        "Une case",
        "Un chat sur un tapis",
        "Tout sur les chats",
        "Vraiment ?",
        "Bien dit",
        "Dire bonjour",
    ];
    let result = translated(&file, "fr", &french).content;

    let first = part(&result, "slides/slide2");
    assert!(first.contains(">Une case<") && first.contains(r#"descr="Un chat sur un tapis""#));
    assert!(first.contains(r#"<a:fld type="slidenum"><a:t>1</a:t></a:fld>"#));
    for slide in [&first, &part(&result, SLIDE)] {
        assert!(slide.contains(">Tout sur les chats<"), "{slide}");
    }
    assert!(part(&result, "comments/comment1").contains("<p:text>Vraiment ?</p:text>"));
    assert!(part(&result, "comments/comment2").contains(">Bien dit<"));
    assert!(part(&result, "notesSlides/notesSlide1").contains(">Dire bonjour<"));
}

#[test]
fn charts_are_translated_and_a_diagram_together_with_its_picture() {
    let title = format!(
        "<c:title><c:tx><c:rich>{}</c:rich></c:tx></c:title>",
        paragraph(&run("Cats by year"))
    );
    let series = "<c:ser><c:tx><c:strRef><c:f>A1</c:f><c:strCache><c:pt idx=\"0\"><c:v>Black cats</c:v></c:pt></c:strCache></c:strRef></c:tx></c:ser>";
    let point = |text: &str| {
        format!(
            "<dgm:pt><dgm:t><a:bodyPr/>{}</dgm:t></dgm:pt>",
            paragraph(&run(text))
        )
    };
    let drawn = |text: &str| {
        format!(
            r#"<dsp:sp><dsp:spPr>{}</dsp:spPr><dsp:txBody><a:bodyPr/>{}</dsp:txBody></dsp:sp>"#,
            place(0, 200, 100),
            paragraph(&run(text))
        )
    };
    let beside = |kind, name, root, content| Beside {
        of: SLIDE,
        kind,
        name,
        root,
        content,
    };
    let file = powerpoint_file(
        &[&text_box("", &paragraph(&run("On the slide")))],
        &[
            beside(
                "diagramData",
                "diagrams/data1",
                "dgm:dataModel",
                &(point("Eat") + &point("Sleep")),
            ),
            beside(
                "diagramDrawing",
                "diagrams/drawing1",
                "dsp:drawing",
                &(drawn("Eat") + &drawn("Sleep")),
            ),
            beside("chart", "charts/chart1", "c:chartSpace", &(title + series)),
        ],
    );

    assert_eq!(
        texts(&file),
        [
            told(1, "text", "On the slide"),
            told(1, "chart", "Cats by year"),
            told(1, "chart", "Black cats"),
            told(1, "text", "Eat"),
            told(1, "text", "Sleep"),
        ]
    );
    let german = [
        "Auf der Folie",
        "Katzen je Jahr",
        "Schwarze Katzen",
        "Essen",
        "Schlafen",
    ];
    let result = translated(&file, "de", &german).content;

    let chart = part(&result, "charts/chart1");
    assert!(chart.contains(">Katzen je Jahr<") && chart.contains("<c:v>Schwarze Katzen</c:v>"));
    for name in ["diagrams/data1", "diagrams/drawing1"] {
        let diagram = part(&result, name);
        assert!(
            diagram.contains(">Essen<") && diagram.contains(">Schlafen<"),
            "{diagram}"
        );
    }

    // The layout of a diagram decides where its lines begin, but its picture says so itself.
    let arabic = ["على", "قطط", "سود", "كل", "نم"];
    let result = translated(&file, "ar", &arabic).content;
    assert!(part(&result, "diagrams/data1").contains(r#"<a:pPr rtl="1"/>"#));
    assert!(part(&result, "charts/chart1").contains(r#"<a:pPr rtl="1"/>"#));
    assert!(part(&result, "diagrams/drawing1").contains(r#"<a:pPr rtl="1" algn="r"/>"#));
}

/// A layout for the slide, what it is based on, and the theme of that.
fn bases<'t>(layout: &'t str, master: &'t str, theme: &'t str) -> [Beside<'t>; 3] {
    let beside = |of, kind, name, root, content| Beside {
        of,
        kind,
        name,
        root,
        content,
    };
    let (layout_name, master_name) = ("slideLayouts/slideLayout1", "slideMasters/slideMaster1");
    [
        beside(SLIDE, "slideLayout", layout_name, "p:sldLayout", layout),
        beside(
            layout_name,
            "slideMaster",
            master_name,
            "p:sldMaster",
            master,
        ),
        beside(master_name, "theme", "theme/theme1", "a:theme", theme),
    ]
}

#[test]
fn what_a_layout_shows_on_the_slides_is_translated_and_its_hints_are_not() {
    let layout = tree(
        &(text_box(r#"type="title""#, &paragraph(&run("Click to add a title")))
            + &text_box("", &paragraph(&run("For cats only")))),
    );
    let master = tree(&text_box("", &paragraph(&run("House of cats"))));
    let file = powerpoint_file(
        &[&text_box("", &paragraph(&run("House of cats")))],
        &bases(&layout, &master, ""),
    );

    assert_eq!(
        texts(&file),
        [
            told(1, "text", "House of cats"),
            told(1, "text", "For cats only")
        ]
    );
    let result = translated(&file, "fr", &["Maison des chats", "Pour les chats"]).content;

    let layout = part(&result, "slideLayouts/slideLayout1");
    assert!(layout.contains(">Click to add a title<") && layout.contains(">Pour les chats<"));
    assert!(part(&result, "slideMasters/slideMaster1").contains(">Maison des chats<"));
}

#[test]
fn chinese_is_written_in_one_chinese_font() {
    let named = r#"<a:r><a:rPr><a:latin typeface="Arial"/><a:ea typeface="MS PGothic" charset="-128"/></a:rPr><a:t>Cats</a:t></a:r>"#;
    let theme = r#"<a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:font script="Hans" typeface="宋体"/><a:font script="Hant" typeface="新細明體"/></a:minorFont>"#;
    let styles = r#"<p:txStyles><a:ea typeface="+mn-ea"/></p:txStyles>"#;
    let file = powerpoint_file(
        &[&text_box("", &paragraph(named))],
        &bases("", styles, theme),
    );

    let result = translated(&file, "zh", &["猫"]).content;

    let slide = part(&result, SLIDE);
    assert!(
        slide.contains(r#"<a:latin typeface="Arial"/><a:ea typeface="DengXian"/>"#),
        "{slide}"
    );
    assert!(slide.contains(r#"lang="zh-CN""#));
    let theme_then = part(&result, "theme/theme1");
    assert!(theme_then.contains(r#"<a:ea typeface="DengXian"/><a:font script="Hans" typeface="DengXian"/><a:font script="Hant" typeface="新細明體"/>"#), "{theme_then}");
    assert_eq!(
        part(&result, "slideMasters/slideMaster1"),
        part(&file, "slideMasters/slideMaster1")
    );

    // Other languages need no such font.
    let result = translated(&file, "fr", &["Chats"]).content;
    assert!(part(&result, SLIDE).contains(r#"typeface="MS PGothic""#));
    assert!(part(&result, "theme/theme1").contains(theme));
}

#[test]
fn right_to_left_text_begins_on_the_right() {
    let aligned = |how: &str| format!(r#"<a:p><a:pPr algn="{how}"/>{}</a:p>"#, run(how));
    let paragraphs = paragraph(&run("none")) + &aligned("l") + &aligned("ctr") + &aligned("r");
    let centred =
        r#"<p:txStyles><p:titleStyle><a:lvl1pPr algn="ctr"/></p:titleStyle></p:txStyles>"#;
    let file = powerpoint_file(
        &[&(text_box(r#"type="title""#, &paragraph(&run("Title"))) + &text_box("", &paragraphs))],
        &bases("", centred, ""),
    );

    let result = translated(&file, "ar", &["ا", "ب", "ت", "ث", "ج"]).content;

    let slide = part(&result, SLIDE);
    let properties: Vec<&str> = slide
        .split("<a:pPr ")
        .skip(1)
        .map(|rest| rest.split("/>").next().unwrap())
        .collect();
    assert_eq!(
        properties,
        [
            r#"rtl="1""#,
            r#"rtl="1" algn="r""#,
            r#"rtl="1" algn="r""#,
            r#"algn="ctr" rtl="1""#,
            r#"algn="r" rtl="1""#,
        ]
    );
}

#[test]
fn a_text_box_outside_the_layout_follows_the_presentation_before_the_master() {
    let second_level = format!(r#"<a:p><a:pPr lvl="1"/>{}</a:p>"#, run("Second"));
    let styles = r#"<p:txStyles><p:bodyStyle><a:lvl2pPr algn="l"/></p:bodyStyle><p:otherStyle><a:lvl2pPr algn="l"/></p:otherStyle></p:txStyles>"#;
    let slide = text_box("", &second_level) + &text_box(r#"type="body""#, &second_level);
    let file = powerpoint_file(&[&slide], &bases("", styles, ""));
    let elements = read(&file);
    let translations: Translations = elements
        .iter()
        .map(|element| (element.id.clone(), marked("ب")))
        .collect();

    let result = write(&file, elements, &translations, "ar").unwrap().content;

    // The presentation has its second level in the middle.
    let slide = part(&result, SLIDE);
    assert_eq!(slide.matches(r#"<a:pPr lvl="1" rtl="1"/>"#).count(), 1);
    let on_the_right = r#"<a:pPr lvl="1" rtl="1" algn="r"/>"#;
    assert!(slide.find(on_the_right) > slide.find("type=\"body\""));
}

/// What the frame of the only text says after it was translated.
fn frame_after(file: &[u8], language: &str, translation: &str) -> String {
    let slide = part(&translated(file, language, &[translation]).content, SLIDE);
    let start = slide.find("<a:bodyPr").unwrap();
    slide[start..slide.find("<a:lstStyle/>").unwrap()].into()
}

const SHORT: &str = "Cats sleep all day and hunt at night.";
const LONG: &str = "Les chats dorment toute la journée, et pendant la nuit ils chassent tout ce qui bouge dans la maison.";

#[test]
fn letters_become_smaller_when_the_translation_needs_more_room_than_there_is() {
    let words = paragraph(&styled(r#"sz="2400""#, SHORT));
    let on_slide =
        |place: &str, frame: &str| powerpoint_file(&[&shape("", place, frame, &words)], &[]);
    let (small, large) = (place(0, 300, 70), place(0, 300, 300));
    let shrunk = |frame: String| {
        let scale = frame
            .split("fontScale=\"")
            .nth(1)
            .map(|rest| rest.split('"').next().unwrap().to_owned());
        scale.map(|scale| scale.parse::<u32>().unwrap())
    };

    // There is room, or the translation is as long as the original.
    assert_eq!(
        frame_after(&on_slide(&large, "<a:bodyPr/>"), "fr", LONG),
        "<a:bodyPr/>"
    );
    assert_eq!(
        frame_after(&on_slide(&small, "<a:bodyPr/>"), "fr", "Les chats dorment."),
        "<a:bodyPr/>"
    );

    // There is not.
    let frame = frame_after(&on_slide(&small, "<a:bodyPr/>"), "fr", LONG);
    assert!(
        frame.starts_with("<a:bodyPr><a:normAutofit fontScale="),
        "{frame}"
    );
    let size = shrunk(frame).unwrap();
    assert!((40_000..80_000).contains(&size), "{size}");
    for (before, after) in [
        (
            r#"<a:bodyPr anchor="t"><a:spAutoFit/></a:bodyPr>"#,
            r#"<a:bodyPr anchor="t"><a:normAutofit "#,
        ),
        (
            "<a:bodyPr><a:prstTxWarp prst=\"x\"/><a:sp3d/></a:bodyPr>",
            "<a:bodyPr><a:prstTxWarp prst=\"x\"/><a:normAutofit ",
        ),
    ] {
        let frame = frame_after(&on_slide(&small, before), "fr", LONG);
        assert!(frame.starts_with(after), "{frame}");
    }

    // The original was made smaller already: the translation is smaller still.
    let fitted =
        r#"<a:bodyPr><a:normAutofit fontScale="70000" lnSpcReduction="20000"/></a:bodyPr>"#;
    assert!(
        shrunk(frame_after(
            &on_slide(&place(0, 300, 45), fitted),
            "fr",
            LONG
        ))
        .unwrap()
            < 70_000
    );

    // Chinese signs are as wide as they are high, and lines end between any two of them.
    let chinese = "猫整天睡觉，晚上捕猎。";
    assert_eq!(
        frame_after(&on_slide(&small, "<a:bodyPr/>"), "zh", chinese),
        "<a:bodyPr/>"
    );
}

#[test]
fn a_line_that_is_not_broken_stays_on_the_slide() {
    let words = paragraph(&styled(r#"sz="2400""#, SHORT));
    let at = |left: u32| {
        let shape = shape(
            "",
            &place(left, 300, 40),
            r#"<a:bodyPr wrap="none"/>"#,
            &words,
        );
        powerpoint_file(&[&shape], &[])
    };
    let longer = "Les chats dorment le jour et chassent la nuit.";

    // The slide is 720 points wide.
    assert_eq!(
        frame_after(&at(0), "fr", longer),
        r#"<a:bodyPr wrap="none"/>"#
    );
    let frame = frame_after(&at(400), "fr", longer);
    assert!(frame.contains("<a:normAutofit fontScale="), "{frame}");
}

#[test]
fn size_and_letters_come_from_the_layout_when_the_slide_does_not_say_them() {
    let layout = tree(&shape(
        r#"type="body" idx="7""#,
        &place(0, 300, 70),
        "<a:bodyPr/>",
        "",
    ));
    let of_size = |size: u32| {
        let styles = format!(
            r#"<p:txStyles><p:bodyStyle><a:lvl1pPr><a:lnSpc><a:spcPct val="90000"/></a:lnSpc><a:defRPr sz="{size}"/></a:lvl1pPr></p:bodyStyle></p:txStyles>"#
        );
        let slide = text_box(r#"idx="7""#, &paragraph(&run(SHORT)));
        frame_after(
            &powerpoint_file(&[&slide], &bases(&layout, &styles, "")),
            "fr",
            LONG,
        )
    };

    assert!(of_size(2400).contains("<a:normAutofit "));
    assert_eq!(of_size(800), "<a:bodyPr/>");
}

#[test]
fn a_height_of_lines_in_points_becomes_smaller_with_the_letters() {
    let high = format!(
        r#"<a:p><a:pPr><a:lnSpc><a:spcPts val="3000"/></a:lnSpc></a:pPr>{}</a:p>"#,
        styled(r#"sz="2400""#, SHORT)
    );
    let file = powerpoint_file(&[&shape("", &place(0, 300, 70), "<a:bodyPr/>", &high)], &[]);

    for (language, translation, direction) in [
        ("fr", LONG, "<a:pPr>"),
        ("ar", &"قطة ".repeat(40), r#"<a:pPr rtl="1" algn="r">"#),
    ] {
        let slide = part(&translated(&file, language, &[translation]).content, SLIDE);
        assert!(slide.contains(direction), "{slide}");
        assert_eq!(slide.matches("<a:spcPts").count(), 1);
        let height = slide
            .split("<a:spcPts val=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        assert!(height.parse::<u32>().unwrap() < 3000, "{slide}");
    }
}

#[test]
fn everything_else_is_the_same_to_the_byte() {
    let file = powerpoint_file(
        &[
            &text_box("", &paragraph(&run("Read me"))),
            &text_box("", &paragraph(&run("12"))),
        ],
        &[],
    );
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

    let result = translated(&file, "fr", &["Lisez-moi"]).content;

    let (before, after) = (contents(&file), contents(&result));
    assert_eq!(before.len(), after.len());
    let changed: Vec<&str> = before
        .iter()
        .zip(&after)
        .filter(|(before, after)| before != after)
        .map(|((name, _), _)| name.as_str())
        .collect();
    assert_eq!(changed, ["ppt/slides/slide2.xml"]);

    // With nothing translated, it is the file itself.
    let same = write(&file, read(&file), &Translations::new(), "zh").unwrap();
    assert_eq!(same.content, file);
}

#[test]
fn whatever_a_translation_does_the_file_can_be_read() {
    let one = paragraph(&format!(
        r#"{}{}<a:br/>{}{}"#,
        run("One "),
        styled(r#"b="1""#, "two "),
        styled(r#"i="1""#, "three "),
        run("four")
    ));
    let slide = shape("", &place(0, 300, 70), "<a:bodyPr/>", &one);
    let file = powerpoint_file(&[&slide.repeat(3), &slide.repeat(2)], &[]);
    let elements = read(&file);
    assert_eq!(elements.len(), 5);
    for way in StandInTranslator::MISBEHAVING {
        let translations: Translations = elements
            .iter()
            .zip(1..)
            .map(|(element, number)| (element.id.clone(), way.translate(text_of(element), number)))
            .collect();

        let result = write(&file, elements.clone(), &translations, "ar").unwrap();

        let paragraphs = |name| part(&result.content, name).matches("<a:p>").count();
        assert_eq!(
            (paragraphs("slides/slide2"), paragraphs(SLIDE)),
            (3, 2),
            "{way:?}"
        );
        let same = read(&result.content)
            .iter()
            .zip(&elements)
            .filter(|(a, b)| text_of(a) == text_of(b))
            .count();
        let unsaid = result
            .notes
            .iter()
            .filter(|note| note.kept_original)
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
    let good = powerpoint_file(&[&text_box("", &paragraph(&run("Text")))], &[]);
    let other = packed(&[("mimetype".into(), "application/epub+zip".into())]);
    for (content, problem) in [
        (&b""[..], FileProblem::Empty),
        (b"Only text", FileProblem::DamagedPowerPoint),
        (&good[..good.len() / 2], FileProblem::DamagedPowerPoint),
        (&old, FileProblem::OldPowerPoint),
        (&locked, FileProblem::PasswordNeeded),
        (&other, FileProblem::DamagedPowerPoint),
        (&powerpoint_file(&[], &[]), FileProblem::NothingToTranslate),
        (
            &powerpoint_file(&[&text_box("", &paragraph(&run("12")))], &[]),
            FileProblem::NothingToTranslate,
        ),
    ] {
        assert_eq!(PowerPointReader.read(content), Err(problem));
    }
    assert_eq!(
        recognise(Path::new("Talk.PPTX"), &good).unwrap().name,
        "PowerPoint"
    );
}

#[test]
fn a_part_that_is_damaged_does_not_stop_the_rest() {
    let broken = Beside {
        of: SLIDE,
        kind: "notesSlide",
        name: "notesSlides/notesSlide1",
        root: "p:notes",
        content: "<not closed",
    };
    let file = powerpoint_file(&[&text_box("", &paragraph(&run("Text")))], &[broken]);

    let result = translated(&file, "fr", &["Texte"]).content;

    assert!(part(&result, SLIDE).contains(">Texte<"));
    assert_eq!(part(&result, broken.name), part(&file, broken.name));
}

#[test]
fn elements_of_another_file_are_refused() {
    let file = powerpoint_file(&[&text_box("", &paragraph(&run("Text")))], &[]);
    let mut elements = read(&file);
    elements[0].source = Some(Content::Text("Another".into()));

    assert_eq!(
        write(&file, elements, &Translations::new(), "fr"),
        Err(FileProblem::TranslationsDoNotFit)
    );
}
