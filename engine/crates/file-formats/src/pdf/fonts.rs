//! The fonts of a page by what the file says of them. What a font is called tells whether it is bold and
//! whether formulas are set in it; many files say it in no other way.

use std::collections::BTreeMap;

use lopdf::content::Operation;
use lopdf::{Dictionary, Document, Object, ObjectId};

use super::instructions::{instructions, paints_a_path, shows_text};

#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Font {
    pub name: String,
    /// What the page calls it.
    pub key: Vec<u8>,
    pub is_bold: bool,
    pub is_italic: bool,
    pub is_serif: bool,
    pub is_for_formulas: bool,
    /// Whether its letters draw nothing: it only says what the shapes under them read.
    pub is_empty: bool,
}

/// The fonts of a page, and which of them each instruction that shows text uses.
#[derive(Debug, Default)]
pub(super) struct PageFonts {
    pub fonts: Vec<Font>,
    /// For each instruction. The first font, of which nothing is known, where none has been chosen.
    pub used: Vec<usize>,
}

pub(super) fn page_fonts(
    document: &Document,
    page: ObjectId,
    instructions: &[Operation],
) -> PageFonts {
    let mut fonts = vec![Font::default()];
    let mut numbers: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
    for (name, font) in document.get_page_fonts(page).unwrap_or_default() {
        numbers.insert(name.clone(), fonts.len());
        fonts.push(Font {
            key: name,
            ..font_of(document, font)
        });
    }
    let mut used = Vec::with_capacity(instructions.len());
    let mut current = 0;
    let mut saved = Vec::new();
    for instruction in instructions {
        match instruction.operator.as_str() {
            "q" => saved.push(current),
            "Q" => current = saved.pop().unwrap_or(current),
            "Tf" => {
                let name = instruction
                    .operands
                    .first()
                    .and_then(|name| name.as_name().ok());
                current = name
                    .and_then(|name| numbers.get(name))
                    .copied()
                    .unwrap_or(0);
            }
            _ => {}
        }
        used.push(current);
    }
    PageFonts { fonts, used }
}

fn font_of(document: &Document, font: &Dictionary) -> Font {
    // A font for many letters is described by the one it is made of.
    let made_of = font
        .get_deref(b"DescendantFonts", document)
        .and_then(Object::as_array)
        .ok()
        .and_then(|fonts| document.dereference(fonts.first()?).ok())
        .and_then(|(_, font)| font.as_dict().ok());
    let descriptor = [Some(font), made_of]
        .into_iter()
        .flatten()
        .find_map(|font| {
            font.get_deref(b"FontDescriptor", document)
                .ok()?
                .as_dict()
                .ok()
        });
    let name = font
        .get_deref(b"BaseFont", document)
        .and_then(Object::as_name)
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .unwrap_or_default();
    // Six letters and a plus sign say only that the file holds a part of the font.
    let name = match name.split_once('+') {
        Some((part, rest)) if part.len() == 6 => rest.to_owned(),
        _ => name,
    };
    let number = |key: &[u8]| {
        let value = descriptor?.get_deref(key, document).ok()?;
        value.as_float().ok()
    };
    let flags = descriptor
        .and_then(|descriptor| descriptor.get_deref(b"Flags", document).ok()?.as_i64().ok())
        .unwrap_or(0);
    let has = |bit: u32| flags & (1 << (bit - 1)) != 0;
    Font {
        is_bold: says_bold(&name)
            || has(19)
            || number(b"FontWeight").is_some_and(|weight| weight >= 600.0),
        is_italic: says_italic(&name)
            || has(7)
            || number(b"ItalicAngle").is_some_and(|angle| angle != 0.0),
        is_serif: has(2) || says_serif(&name),
        is_for_formulas: is_for_formulas(&name),
        is_empty: draws_nothing(document, font),
        name,
        key: Vec::new(),
    }
}

/// Whether the letters of a font that draws them with instructions of its own have none that show anything.
fn draws_nothing(document: &Document, font: &Dictionary) -> bool {
    let Ok(letters) = font
        .get_deref(b"CharProcs", document)
        .and_then(Object::as_dict)
    else {
        return false;
    };
    let shows = |letter: &Object| {
        let content = document
            .dereference(letter)
            .ok()
            .and_then(|(_, letter)| letter.as_stream().ok());
        let content = content
            .and_then(|content| content.get_plain_content().ok())
            .unwrap_or_default();
        instructions(&content).is_ok_and(|instructions| {
            instructions.iter().any(|one| {
                let name = one.operator.as_str();
                (paints_a_path(name) && name != "n")
                    || shows_text(name)
                    || matches!(name, "Do" | "sh" | "BI")
            })
        })
    };
    // A font has a space, which shows nothing either.
    !letters.iter().take(50).any(|(_, letter)| shows(letter))
}

fn says_any(name: &str, words: &[&str]) -> bool {
    let name = name.to_ascii_lowercase();
    words.iter().any(|word| name.contains(word))
}

fn says_bold(name: &str) -> bool {
    // The last are the bold text fonts of TeX.
    let words = [
        "bold", "black", "heavy", "demi", "-medi", "cmbx", "sfbx", "ecbx", "lmbx",
    ];
    says_any(name, &words) || name.ends_with("TB")
}

fn says_italic(name: &str) -> bool {
    let words = [
        "ital", "oblique", "slanted", "cmti", "cmsl", "sfti", "ecti", "lmri",
    ];
    says_any(name, &words) || name.ends_with("TI")
}

fn says_serif(name: &str) -> bool {
    let words = [
        "times",
        "roman",
        "serif",
        "nimbusrom",
        "georgia",
        "garamond",
        "palatino",
        "libertine",
        "cambria",
    ];
    let is_plain = says_any(name, &["sansserif", "sans-serif", "sans"]);
    let is_of_tex = ["CMR", "CMB", "CMTI", "SFRM", "SFTI", "SFBX", "LMRoman"]
        .iter()
        .any(|begin| name.starts_with(begin));
    !is_plain && (says_any(name, &words) || is_of_tex)
}

/// The fonts that TeX, Word and others set formulas in.
fn is_for_formulas(name: &str) -> bool {
    let words = [
        "cmmi",
        "cmsy",
        "cmex",
        "cmbsy",
        "msam",
        "msbm",
        "eufm",
        "eusm",
        "rsfs",
        "mtmi",
        "mtsy",
        "mtex",
        "txsy",
        "txex",
        "txmi",
        "pxsy",
        "pxmi",
        "ntxmi",
        "newtxmi",
        "libertinemathmi",
        "stmary",
        "wasy",
        "dsrom",
        "bbm",
        "math",
        "symbolmt",
    ];
    says_any(name, &words) || name == "Symbol"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_tells_how_a_font_looks() {
        assert!(
            says_bold("NimbusRomNo9L-Medi") && says_bold("CMBX10") && says_bold("Arial-BoldMT")
        );
        assert!(!says_bold("NimbusRomNo9L-Regu") && !says_bold("ArialMT"));
        assert!(says_italic("NimbusRomNo9L-ReguItal") && says_italic("CMTI10"));
        assert!(says_serif("TimesNewRomanPSMT") && says_serif("CMR10") && !says_serif("NotoSans"));
        assert!(is_for_formulas("CMSY10") && is_for_formulas("CambriaMath"));
        assert!(!is_for_formulas("CMR10") && !is_for_formulas("Helvetica"));
    }

    #[test]
    fn a_font_is_in_use_until_the_state_is_restored() {
        let mut document = Document::with_version("1.5");
        let mut fonts = Dictionary::new();
        for (key, name) in [("F1", "ABCDEF+CMR10"), ("F2", "Times-Bold")] {
            let mut font = Dictionary::new();
            font.set("BaseFont", Object::Name(name.into()));
            fonts.set(key, font);
        }
        let mut resources = Dictionary::new();
        resources.set("Font", fonts);
        let mut page = Dictionary::new();
        page.set("Resources", resources);
        let page = document.add_object(page);
        let choose = |name: &str| Operation::new("Tf", vec![Object::Name(name.into()), 10.into()]);
        let show = || Operation::new("Tj", vec![Object::string_literal("a")]);
        let plain = |name: &str| Operation::new(name, Vec::new());
        let instructions = [
            show(),
            choose("F1"),
            plain("q"),
            choose("F2"),
            show(),
            plain("Q"),
            show(),
            choose("F9"),
            show(),
        ];
        let fonts = page_fonts(&document, page, &instructions);
        let name = |at: usize| fonts.fonts[fonts.used[at]].name.as_str();
        assert_eq!(
            [name(0), name(4), name(6), name(8)],
            ["", "Times-Bold", "CMR10", ""]
        );
    }
}
