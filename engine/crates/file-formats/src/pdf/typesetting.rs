//! Sets a translation in lines: which font, where each line ends, and where the formulas stand in it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use document_model::{Alignment, MarkedText, Piece};
use hypher::Lang;
use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use parley::style::{
    FontFamily, FontFeatures, FontStyle, FontWeight, LineHeight, OverflowWrap, StyleProperty,
};
use parley::{
    AlignmentOptions, FontContext, IndentOptions, InlineBox, InlineBoxKind, Layout, LayoutContext,
    VerticalAlign,
};

use super::words::{Formula, Marked, NamedLink};
use crate::FileProblem;

/// Stands in a text for a formula.
const FORMULA: char = '\u{fffc}';

/// Keeps a line from ending where it stands.
pub(super) const JOINER: char = '\u{2060}';

/// Where a word may be cut at the end of a line. It is seen only there.
pub(super) const SOFT_HYPHEN: char = '\u{ad}';

/// What a piece of text is drawn with, beside its font.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Ink {
    pub colour: [u8; 3],
    pub is_underlined: bool,
    /// The page and the number of the link that it is.
    pub link: Option<(usize, usize)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Look {
    is_bold: bool,
    is_italic: bool,
    is_underlined: bool,
    link: Option<(usize, usize)>,
    /// Where it is not that of the whole text.
    colour: Option<[u8; 3]>,
}

/// A translation, or a part of one, ready to be set.
#[derive(Debug, Clone, Default)]
pub(super) struct StyledText {
    pub text: String,
    /// For each byte.
    looks: Vec<Look>,
    /// Where each stands in the text.
    pub formulas: Vec<(usize, Formula)>,
}

impl StyledText {
    pub fn new(text: &MarkedText, marks: &BTreeMap<u32, Marked>, links: &[NamedLink]) -> Self {
        let mut styled = Self::default();
        let mut open: Vec<u32> = Vec::new();
        for piece in text.pieces() {
            match piece {
                Piece::Text(words) => styled.push(words, look_of(&open, marks)),
                Piece::Start(mark) => open.push(mark.number),
                Piece::End(number) => open.retain(|other| other != number),
                Piece::Single(mark) => {
                    if let Some(Marked::Formula(formula)) = marks.get(&mark.number) {
                        if styled
                            .text
                            .chars()
                            .next_back()
                            .is_some_and(holds_on_to_what_follows)
                        {
                            styled.push(JOINER.encode_utf8(&mut [0; 4]), look_of(&open, marks));
                        }
                        styled.formulas.push((styled.text.len(), formula.clone()));
                        styled.push(FORMULA.encode_utf8(&mut [0; 4]), look_of(&open, marks));
                    }
                }
            }
        }
        styled.find_links(links);
        styled
    }

    fn plain(text: &str) -> Self {
        let mut styled = Self::default();
        styled.push(text, Look::default());
        styled
    }

    fn push(&mut self, words: &str, look: Look) {
        // A line of a translation ends where there is no more room, not where the translator ended one.
        let mut words = words.replace(['\n', '\r', '\t'], " ");
        words.retain(|one| !one.is_control());
        // The library would end a line between a formula and the comma after it.
        if self.text.ends_with(FORMULA) && words.starts_with(holds_on_to_what_is_before) {
            words.insert(0, JOINER);
        }
        self.text.push_str(&words);
        self.looks.resize(self.text.len(), look);
    }

    /// They mostly come in the order of the original.
    fn find_links(&mut self, links: &[NamedLink]) {
        let mut from = 0;
        let mut found: Vec<std::ops::Range<usize>> = Vec::new();
        for link in links {
            let is_free = |at: usize| {
                let range = at..at + link.says.len();
                let is_part =
                    |letter: Option<char>| letter.is_some_and(|one| one.is_ascii_alphanumeric());
                !found
                    .iter()
                    .any(|other| other.start < range.end && range.start < other.end)
                    && !is_part(self.text[..range.start].chars().next_back())
                    && !is_part(self.text[range.end..].chars().next())
            };
            let places = || {
                self.text
                    .match_indices(&link.says)
                    .map(|(at, _)| at)
                    .filter(|&at| is_free(at))
            };
            let Some(at) = places().find(|&at| at >= from).or_else(|| places().next()) else {
                continue;
            };
            let range = at..at + link.says.len();
            for look in &mut self.looks[range.clone()] {
                look.link = Some((link.page, link.link));
                look.colour = Some(link.colour);
            }
            from = range.end;
            found.push(range);
        }
    }

    /// Marks where its long words may be cut at the end of a line.
    pub fn with_hyphens(mut self, language: &str) -> Self {
        let code = language.as_bytes();
        let Some(language) = code
            .first_chunk::<2>()
            .and_then(|code| Lang::from_iso(*code))
        else {
            return self;
        };
        let mut places = Vec::new();
        let mut start = 0;
        for word in self
            .text
            .split_inclusive(|letter: char| !letter.is_alphabetic())
        {
            let letters = word.trim_end_matches(|letter: char| !letter.is_alphabetic());
            // Names in capitals and parts of addresses stay whole.
            let is_plain = letters.chars().skip(1).all(|letter| !letter.is_uppercase());
            let next = self.text[start + letters.len()..].chars().next();
            if letters.chars().count() >= 6
                && is_plain
                && !next.is_some_and(|next| "/@_".contains(next))
            {
                let mut at = start;
                let mut parts = hypher::hyphenate(letters, language).peekable();
                while let Some(part) = parts.next() {
                    at += part.len();
                    if parts.peek().is_some() {
                        places.push(at);
                    }
                }
            }
            start += word.len();
        }
        for &at in places.iter().rev() {
            self.text.insert(at, SOFT_HYPHEN);
            let look = self.looks[at];
            self.looks.splice(at..at, [look; SOFT_HYPHEN.len_utf8()]);
        }
        for (place, _) in &mut self.formulas {
            *place += places.partition_point(|at| at < place) * SOFT_HYPHEN.len_utf8();
        }
        self
    }

    /// Cuts it in two where about `share` of it is before the cut, between two words.
    pub fn split(self, share: f64) -> (Self, Self) {
        let length = self.text.chars().count();
        let mut best: Option<(f64, usize)> = None;
        let mut before = None;
        for (number, (at, letter)) in self.text.char_indices().enumerate() {
            let may_break = before.is_some_and(|before: char| {
                before == ' ' || (is_wide(before) && !is_closing(letter) && !is_opening(before))
            });
            #[expect(clippy::cast_precision_loss, reason = "no text is that long")]
            let distance = (number as f64 / length as f64 - share).abs();
            if may_break && best.is_none_or(|(nearest, _)| distance < nearest) {
                best = Some((distance, at));
            }
            before = Some(letter);
        }
        let at = best.map_or(self.text.len(), |(_, at)| at);
        let (first, second) = self.text.split_at(at);
        let (looks, more_looks) = self.looks.split_at(at);
        let (formulas, mut more_formulas): (Vec<_>, Vec<_>) = self
            .formulas
            .into_iter()
            .partition(|(place, _)| *place < at);
        for (place, _) in &mut more_formulas {
            *place -= at;
        }
        let ended = first.trim_end().len();
        (
            Self {
                text: first[..ended].into(),
                looks: looks[..ended].to_vec(),
                formulas,
            },
            Self {
                text: second.into(),
                looks: more_looks.to_vec(),
                formulas: more_formulas,
            },
        )
    }
}

fn look_of(open: &[u32], marks: &BTreeMap<u32, Marked>) -> Look {
    let mut look = Look::default();
    for marked in open.iter().filter_map(|number| marks.get(number)) {
        match marked {
            Marked::Bold => look.is_bold = true,
            Marked::Italic => look.is_italic = true,
            Marked::Underlined => look.is_underlined = true,
            Marked::Link {
                page,
                link,
                is_underlined,
                colour,
            } => {
                look.link = Some((*page, *link));
                look.is_underlined |= is_underlined;
                look.colour = Some(*colour);
            }
            Marked::Formula(_) => {}
        }
    }
    look
}

/// The places in a line where it can be made wider without its words falling apart: between two letters of
/// which one is Chinese, Japanese or Korean, and after a space. Each by where the text after it begins.
pub(super) fn places_to_widen(line: &str, start: usize) -> Vec<usize> {
    let line = line.trim_end();
    let letters = || line.char_indices();
    letters()
        .zip(letters().skip(1))
        .filter(|((_, a), (_, b))| *a == ' ' || (*b != ' ' && (is_wide(*a) || is_wide(*b))))
        .map(|(_, (at, _))| start + at)
        .collect()
}

fn is_wide(letter: char) -> bool {
    super::lines::is_east_asian(letter) || matches!(letter, '\u{3000}'..='\u{303f}')
}

fn holds_on_to_what_follows(letter: char) -> bool {
    is_opening(letter)
        || !(letter == ' ' || letter == FORMULA || is_wide(letter) || is_closing(letter))
}

fn holds_on_to_what_is_before(letter: char) -> bool {
    is_closing(letter)
        || !(letter == ' ' || letter == FORMULA || is_wide(letter) || is_opening(letter))
}

fn is_closing(letter: char) -> bool {
    "，。、；：？！）」』】》”’,.;:?!)".contains(letter)
}

fn is_opening(letter: char) -> bool {
    "（「『【《“‘(".contains(letter)
}

/// How a whole text is set.
#[derive(Debug, Clone, Copy)]
pub(super) struct Setting {
    pub size: f64,
    /// From one baseline to the next, as a multiple of the size.
    pub line_height: f64,
    /// How much smaller or larger than the original it is, which formulas follow.
    pub scale: f64,
    pub is_bold: bool,
    pub is_italic: bool,
    pub is_serif: bool,
    pub colour: [u8; 3],
    pub alignment: Alignment,
    /// How far the first line is set in.
    pub indent: f64,
    /// Whether the last line is filled like the others, because the text goes on elsewhere.
    pub goes_on: bool,
}

pub(super) struct Typesetter {
    fonts: FontContext,
    layouts: LayoutContext<Ink>,
    serif: String,
    sans: String,
    pub is_east_asian: bool,
    /// The large ones for the other East Asian languages, read only when a text quotes one of these.
    others: Vec<PathBuf>,
}

impl Typesetter {
    /// With the fonts in a folder. Those of the system are left alone, so that a file looks the same
    /// wherever it is made.
    pub fn new(folder: &Path, language: &str) -> Result<Self, FileProblem> {
        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        let language = language.to_ascii_lowercase();
        let script = script_of(&language);
        let entries = std::fs::read_dir(folder).map_err(|_| FileProblem::FontsMissing)?;
        let mut files: Vec<_> = entries
            .filter_map(|entry| Some(entry.ok()?.path()))
            .collect();
        files.sort();
        // The large ones for other languages are mostly not needed.
        let is_other = |file: &PathBuf| {
            EAST_ASIAN
                .iter()
                .any(|other| Some(*other) != script && is_for(name_of(file), other))
        };
        let (others, files): (Vec<_>, Vec<_>) = files
            .into_iter()
            .filter(|file| {
                [".ttf", ".otf"]
                    .iter()
                    .any(|end| name_of(file).ends_with(end))
            })
            .partition(is_other);
        let known = register(&mut collection, &files)?;
        // The first that is there of those for the language, then the ones for the other letters.
        let families = |wanted: &[String]| -> String {
            let there = wanted.iter().filter(|name| known.contains(name)).cloned();
            let others = known.iter().filter(|name| !wanted.contains(name)).cloned();
            let mut families: Vec<String> = there.chain(others).collect();
            families.dedup();
            families
                .iter()
                .map(|name| format!("'{name}'"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (serif, sans) = ("Noto Serif".to_owned(), "Noto Sans".to_owned());
        let (own_serif, own_sans) = match script {
            Some(script) => (format!("{serif} {script}"), format!("{sans} {script}")),
            None => (serif.clone(), sans.clone()),
        };
        if known.is_empty() {
            return Err(FileProblem::FontsMissing);
        }
        Ok(Self {
            serif: families(&[own_serif, own_sans.clone(), serif.clone(), sans.clone()]),
            sans: families(&[own_sans, sans, serif]),
            fonts: FontContext {
                collection,
                source_cache: SourceCache::default(),
            },
            layouts: LayoutContext::new(),
            is_east_asian: script.is_some(),
            others,
        })
    }

    /// Whether the fonts have the letters of the language.
    pub fn can_write(&mut self, language: &str) -> bool {
        let language = language.to_ascii_lowercase();
        let language = language.split(['-', '_']).next().unwrap_or_default();
        let Some((_, letters)) = LETTERS.iter().find(|(known, _)| *known == language) else {
            return true;
        };
        self.lacking(letters) == Lacking::Nothing
    }

    /// What of a text none of the fonts has. It would be drawn as empty boxes.
    pub fn lacking(&mut self, text: &str) -> Lacking {
        let lacking = self.lacking_now(text);
        if lacking == Lacking::Nothing || self.others.is_empty() {
            return lacking;
        }
        // The Chinese ones have most of the letters of the others too, so a word is not set in two fonts.
        let mut others = std::mem::take(&mut self.others);
        others.sort_by_key(|file| {
            let place = EAST_ASIAN.iter().position(|one| is_for(name_of(file), one));
            (place, name_of(file).to_owned())
        });
        let Ok(names) = register(&mut self.fonts.collection, &others) else {
            return lacking;
        };
        let (serifs, sans): (Vec<_>, Vec<_>) = names
            .into_iter()
            .map(|name| format!(", '{name}'"))
            .partition(|name| name.contains("Serif"));
        self.serif
            .extend(serifs.iter().chain(&sans).map(String::as_str));
        self.sans
            .extend(sans.iter().chain(&serifs).map(String::as_str));
        self.lacking_now(text)
    }

    fn lacking_now(&mut self, text: &str) -> Lacking {
        let setting = Setting {
            size: 10.0,
            line_height: 1.2,
            scale: 1.0,
            is_bold: false,
            is_italic: false,
            is_serif: false,
            colour: [0; 3],
            alignment: Alignment::Left,
            indent: 0.0,
            goes_on: false,
        };
        let styled = StyledText::plain(text);
        let text = styled.text.as_str();
        let layout = self.set(&styled, &setting, 1000.0);
        let mut lacking = Lacking::Nothing;
        for cluster in layout
            .lines()
            .flat_map(|line| line.runs())
            .flat_map(|run| run.clusters())
        {
            let shown = &text[cluster.text_range()];
            let is_seen = |one: char| {
                !one.is_control()
                    && !one.is_whitespace()
                    && ![SOFT_HYPHEN, JOINER, FORMULA].contains(&one)
            };
            if cluster.glyphs().any(|glyph| glyph.id == 0) && shown.chars().any(is_seen) {
                if shown.chars().any(char::is_alphabetic) {
                    return Lacking::Letters;
                }
                lacking = Lacking::Signs;
            }
        }
        lacking
    }

    pub fn set(&mut self, styled: &StyledText, setting: &Setting, width: f64) -> Layout<Ink> {
        let text = styled.text.as_str();
        let size = single(setting.size);
        let mut builder = self
            .layouts
            .ranged_builder(&mut self.fonts, text, 1.0, false);
        let families = if setting.is_serif {
            &self.serif
        } else {
            &self.sans
        };
        builder.push_default(StyleProperty::FontFamily(FontFamily::Source(
            families.as_str().into(),
        )));
        builder.push_default(StyleProperty::FontSize(size));
        builder.push_default(StyleProperty::LineHeight(LineHeight::Absolute(single(
            setting.line_height * setting.size,
        ))));
        // An address longer than a line has to end somewhere.
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
        // Two signs such as "）。" side by side take less room.
        builder.push_default(StyleProperty::FontFeatures(FontFeatures::Source(
            "\"chws\" 1".into(),
        )));
        let mut from = 0;
        while from < styled.looks.len() {
            let look = styled.looks[from];
            let to = from
                + styled.looks[from..]
                    .iter()
                    .take_while(|other| **other == look)
                    .count();
            let ink = Ink {
                colour: look.colour.unwrap_or(setting.colour),
                is_underlined: look.is_underlined,
                link: look.link,
            };
            builder.push(StyleProperty::Brush(ink), from..to);
            if look.is_bold || setting.is_bold {
                builder.push(StyleProperty::FontWeight(FontWeight::BOLD), from..to);
            }
            if look.is_italic != setting.is_italic {
                builder.push(StyleProperty::FontStyle(FontStyle::Italic), from..to);
            }
            from = to;
        }
        for (number, (index, formula)) in styled.formulas.iter().enumerate() {
            let above = (formula.baseline - formula.area.y0) * setting.scale;
            let below = (formula.area.y1 - formula.baseline) * setting.scale;
            // Raised signs reach a little out of their line in the original too.
            let within = |length: f64, usual: f64| {
                if length < usual * setting.size * 1.6 {
                    length.min(usual * setting.size)
                } else {
                    length
                }
            };
            let (above, below) = (within(above, 0.8).max(0.0), within(below, 0.3).max(0.0));
            builder.push_inline_box(InlineBox {
                id: number as u64,
                kind: InlineBoxKind::InFlow,
                index: *index,
                width: single(formula.area.width() * setting.scale),
                height: single(above + below),
                baseline: Some(single(above)),
                vertical_align: VerticalAlign::default(),
            });
        }
        let mut layout = builder.build(text);
        if setting.indent > 0.0 {
            layout.set_text_indent(single(setting.indent), IndentOptions::default());
        }
        let alignment = match setting.alignment {
            Alignment::Left => parley::Alignment::Start,
            Alignment::Centre => parley::Alignment::Center,
            Alignment::Right => parley::Alignment::Right,
            // The library widens nothing but spaces, and them as far as it takes, so that is done in drawing.
            Alignment::Justified => parley::Alignment::Start,
        };
        layout.set_alignment(alignment, AlignmentOptions::default());
        layout.break_all_lines(Some(single(width)));
        layout
    }
}

fn single(value: f64) -> f32 {
    #[expect(clippy::cast_possible_truncation, reason = "lengths on a page")]
    let value = value as f32;
    value
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lacking {
    Nothing,
    /// Only signs, such as an arrow.
    Signs,
    Letters,
}

/// Some letters of the languages that are not written in Latin, Greek or Cyrillic ones.
const LETTERS: [(&str, &str); 27] = [
    ("zh", "的"),
    ("ja", "の"),
    ("ko", "한"),
    ("ar", "ع"),
    ("fa", "گ"),
    ("ur", "ے"),
    ("he", "ש"),
    ("yi", "ש"),
    ("th", "ก"),
    ("lo", "ກ"),
    ("km", "ក"),
    ("my", "က"),
    ("hi", "क"),
    ("mr", "क"),
    ("ne", "क"),
    ("sa", "क"),
    ("bn", "ক"),
    ("ta", "க"),
    ("te", "క"),
    ("kn", "ಕ"),
    ("ml", "ക"),
    ("gu", "ક"),
    ("pa", "ਕ"),
    ("si", "ක"),
    ("ka", "ქ"),
    ("hy", "ք"),
    ("am", "ከ"),
];

/// How the fonts for Chinese, Japanese and Korean are named.
const EAST_ASIAN: [&str; 4] = ["SC", "JP", "KR", "TC"];

fn name_of(file: &Path) -> &str {
    file.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

/// Makes the fonts of these files known, and gives the names of their families in the same order.
fn register(collection: &mut Collection, files: &[PathBuf]) -> Result<Vec<String>, FileProblem> {
    let mut names: Vec<String> = Vec::new();
    for file in files {
        let content = std::fs::read(file).map_err(|_| FileProblem::FontsMissing)?;
        for (family, _) in collection.register_fonts(Blob::from(content), None) {
            let name = collection.family_name(family).map(str::to_owned);
            names.extend(name.filter(|name| !names.contains(name)));
        }
    }
    Ok(names)
}

fn is_for(font: &str, script: &str) -> bool {
    let name = font.split(['-', '.', '[']).next().unwrap_or(font);
    name.ends_with(script)
}

/// Whether a language is written in Chinese, Japanese or Korean letters.
pub(super) fn is_in_east_asian_script(language: &str) -> bool {
    script_of(&language.to_lowercase()).is_some()
}

fn script_of(language: &str) -> Option<&'static str> {
    let is_traditional = ["zh-hant", "zh-tw", "zh-hk", "zh_tw", "zh_hant"];
    if is_traditional
        .iter()
        .any(|begin| language.starts_with(begin))
    {
        return Some("TC");
    }
    match language.split(['-', '_']).next().unwrap_or(language) {
        "zh" => Some("SC"),
        "ja" => Some("JP"),
        "ko" => Some("KR"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(number: usize, says: &str) -> NamedLink {
        NamedLink {
            page: 0,
            link: number,
            says: says.into(),
            colour: [0; 3],
        }
    }

    /// The parts of the text that lead somewhere, each with the number of its link.
    fn linked(text: &str, links: &[NamedLink]) -> Vec<(usize, String)> {
        let mut styled = StyledText::plain(text);
        styled.find_links(links);
        let mut parts: Vec<(usize, String)> = Vec::new();
        let mut before = None;
        for (at, letter) in text.char_indices() {
            let link = styled.looks[at].link;
            if let Some((_, number)) = link {
                if before != link {
                    parts.push((number, String::new()));
                }
                if let Some((_, words)) = parts.last_mut() {
                    words.push(letter);
                }
            }
            before = link;
        }
        parts
    }

    #[test]
    fn links_are_found_by_what_they_say() {
        let part = |number: usize, says: &str| (number, says.to_owned());
        // In another order than in the original, and never within a longer number.
        assert_eq!(
            linked(
                "siehe 12 und 1 sowie 2",
                &[link(0, "1"), link(1, "2"), link(2, "12")]
            ),
            [part(2, "12"), part(0, "1"), part(1, "2")]
        );
        // The same words twice are two links.
        assert_eq!(
            linked("[3] und [3]", &[link(0, "3"), link(1, "3")]),
            [part(0, "3"), part(1, "3")]
        );
        assert_eq!(linked("nichts davon", &[link(0, "7")]), []);
    }

    #[test]
    fn a_line_is_widened_after_spaces_and_between_chinese_letters() {
        assert_eq!(places_to_widen("we see it ", 10), [13, 17]);
        assert_eq!(places_to_widen("网络和", 0), [3, 6]);
        assert!(places_to_widen("word", 0).is_empty());
        assert!(places_to_widen("", 0).is_empty());
    }

    #[test]
    fn long_words_may_be_cut_but_not_names_in_capitals_or_addresses() {
        let cut = |text: &str| {
            let styled = StyledText::plain(text).with_hyphens("de");
            assert_eq!(styled.text.len(), styled.looks.len());
            styled.text.replace(SOFT_HYPHEN, "-")
        };
        assert_eq!(cut("Bilderkennung"), "Bil-der-ken-nung");
        for whole in ["ImageNet", "kurz", "example/wissenschaft/"] {
            assert_eq!(cut(whole).replace("wis-sen-schaft", "?"), whole);
        }
        let unknown = StyledText::plain("Bilderkennung").with_hyphens("xx");
        assert_eq!(unknown.text, "Bilderkennung");
    }

    #[test]
    fn a_text_is_split_between_two_words() {
        let parts = |text: &str, share: f64| {
            let (first, second) = StyledText::plain(text).split(share);
            assert_eq!(first.text.len(), first.looks.len());
            assert_eq!(second.text.len(), second.looks.len());
            (first.text, second.text)
        };
        assert_eq!(
            parts("one two three four", 0.5),
            ("one two".into(), "three four".into())
        );
        assert_eq!(
            parts("深度学习。很好", 0.7),
            ("深度学习。".into(), "很好".into())
        );
        assert_eq!(parts("whole", 0.5), ("whole".into(), String::new()));
    }

    #[test]
    fn signs_that_would_show_as_boxes_are_left_out() {
        assert_eq!(StyledText::plain("a\u{0}b\nc\u{7}").text, "ab c");
    }
}
