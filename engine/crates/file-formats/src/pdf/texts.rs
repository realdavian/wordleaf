//! The texts of a whole document, each with where it stands: which blocks are translated, and which of them
//! belong together because a paragraph runs over a column or a page.

use document_model::{
    Alignment, Colour, Content, Element, ElementId, ElementKind, ElementState, Location, PageBox,
    Place, Policy, TextStyle,
};

use super::blocks::{Block, BlockKind};
use super::lines::area_of;
use super::page_content::DrawingKind;
use super::words::{Words, known_words, letters_of_item_sign, words};
use super::{Part, ReadPage};

pub(super) struct PdfText {
    pub id: ElementId,
    pub kind: ElementKind,
    pub policy: Policy,
    /// At least one.
    pub parts: Vec<Part>,
    pub words: Words,
}

pub(super) fn texts(pages: &[ReadPage]) -> Vec<PdfText> {
    let usual_size = usual_size(pages);
    let repeated = repeated(pages);
    let known = known_words(pages);
    let mut texts: Vec<PdfText> = Vec::new();
    let mut are_references = false;
    // The latest text that a later block may be the rest of.
    let mut open: Option<usize> = None;
    let mut joined: Vec<(ElementKind, Policy, Vec<Part>)> = Vec::new();
    for (page_number, page) in pages.iter().enumerate() {
        for (number, block) in page.blocks.iter().enumerate() {
            let text = text_of(block, page);
            // The signs on a chart, such as "Cm", are often read wrongly, and are the same in every language.
            let are_signs = page.content.is_recognised && !has_word_of(3, &text);
            let stays = matches!(block.kind, BlockKind::Formula | BlockKind::Figure) || are_signs;
            if stays || !has_words(&text) || is_unseen(block, page) {
                continue;
            }
            let kind = kind_of(
                block,
                &text,
                usual_size,
                repeated.contains(&(page_number, number)),
            );
            if kind == ElementKind::TITLE {
                are_references = is_heading_of_references(&text);
            }
            let is_reference = are_references && kind != ElementKind::TITLE;
            let policy = if is_reference {
                Policy::KeepAsIs
            } else {
                Policy::Translate
            };
            let part = Part {
                page: page_number,
                block: number,
                skipped_letters: if kind == ElementKind::LIST_ITEM {
                    letters_of_item_sign(block, &page.content)
                } else {
                    0
                },
            };
            // A few words over a figure are no paragraph.
            let is_label = open.is_some_and(|at| is_label(pages, &joined[at].2, block, &text));
            let is_running =
                [ElementKind::TEXT, ElementKind::LIST_ITEM].contains(&kind) && !is_label;
            if kind == ElementKind::TITLE {
                open = None;
            }
            if let Some(at) = open.filter(|_| kind == ElementKind::TEXT && !is_label) {
                let last = &joined[at].2[joined[at].2.len() - 1];
                if runs_on(pages, last, page_number, block, &text) && joined[at].1 == policy {
                    joined[at].2.push(part);
                    continue;
                }
            }
            if is_running {
                open = Some(joined.len());
            }
            joined.push((kind, policy, vec![part]));
        }
    }
    for (kind, policy, parts) in joined {
        let words = words(pages, &parts, &known);
        if !words.text.has_letters() {
            continue;
        }
        let first = &parts[0];
        texts.push(PdfText {
            id: ElementId(format!("{}.{}", first.page + 1, first.block + 1)),
            kind,
            policy,
            parts,
            words,
        });
    }
    texts
}

pub(super) fn text_of(block: &Block, page: &ReadPage) -> String {
    let lines: Vec<String> = block
        .lines
        .iter()
        .map(|line| line.text(&page.content))
        .collect();
    lines.join(" ")
}

/// Whether it is hidden text without the shapes of its letters, such as over the picture of a scanned page.
pub(super) fn is_unseen(block: &Block, page: &ReadPage) -> bool {
    let content = &page.content;
    let letters: Vec<_> = block
        .lines
        .iter()
        .flat_map(|line| &line.letters)
        .map(|&at| &content.letters[at])
        .filter(|letter| letter.is_hidden && !letter.is_recognised)
        .collect();
    if letters.is_empty() {
        return false;
    }
    let area = block.area.inflate(20.0, 5.0);
    let shapes: Vec<_> = content
        .drawings
        .iter()
        .filter(|drawing| {
            drawing.kind == DrawingKind::Filled && drawing.area.height() < block.area.height() + 5.0
        })
        .map(|drawing| drawing.area.center())
        .filter(|&middle| area.contains(middle))
        .collect();
    let with_shape = letters.iter().filter(|letter| {
        let area = area_of(letter).inflate(0.3 * letter.size, 0.1 * letter.size);
        shapes.iter().any(|&middle| area.contains(middle))
    });
    with_shape.count() * 2 < letters.len()
}

/// Whether there is something in it that has another word in another language: not numbers, single letters
/// and addresses alone.
pub(super) fn has_words(text: &str) -> bool {
    has_word_of(2, text)
}

/// Whether there is a word of so many letters in it. In the scripts of East Asia one is enough.
fn has_word_of(least: usize, text: &str) -> bool {
    if text.contains('@') && text.chars().count() < 150 && !text.contains(". ") {
        return false;
    }
    text.split_whitespace().any(|word| {
        let is_address = word.contains("://") || word.contains('@') || word.starts_with("www.");
        let mut letters = 0;
        let mut most = 0;
        for one in word.chars() {
            letters = if one.is_alphabetic() { letters + 1 } else { 0 };
            most = most.max(letters);
        }
        let is_one_of_many = word.chars().any(super::lines::is_east_asian) && most >= 1;
        !is_address && (most >= least || is_one_of_many)
    })
}

fn kind_of(block: &Block, text: &str, usual_size: f64, is_repeated: bool) -> ElementKind {
    let size = block.lines[0].size;
    match block.kind {
        BlockKind::TableCell => ElementKind::TABLE_CELL,
        _ if is_repeated => ElementKind::HEADER,
        _ if begins_a_caption(text) => ElementKind::CAPTION,
        BlockKind::Title => ElementKind::TITLE,
        BlockKind::ListItem => ElementKind::LIST_ITEM,
        // Notes and the like are set smaller than the running text.
        _ if size < 0.93 * usual_size => ElementKind::FOOTNOTE,
        _ => ElementKind::TEXT,
    }
}

fn begins_a_caption(text: &str) -> bool {
    let mut words = text.split_whitespace();
    let (Some(first), Some(second)) = (words.next(), words.next()) else {
        return false;
    };
    let names = [
        "figure",
        "fig.",
        "fig",
        "table",
        "tab.",
        "abbildung",
        "abb.",
        "tabelle",
        "tableau",
        "figura",
        "tabla",
        "图",
        "表",
        "図",
        "그림",
        "표",
        "algorithm",
        "listing",
    ];
    let number = second.trim_end_matches([':', '.', ')']);
    let is_ended = second.len() > number.len() || words.next().is_none();
    names.contains(&first.to_lowercase().as_str())
        && is_ended
        && number.len() <= 5
        && number.chars().any(|one| one.is_ascii_digit())
}

fn is_heading_of_references(text: &str) -> bool {
    let heading = text
        .trim_start_matches(|first: char| {
            first.is_ascii_digit() || first == '.' || first.is_whitespace()
        })
        .trim()
        .to_lowercase();
    [
        "references",
        "bibliography",
        "works cited",
        "literature cited",
        "références",
        "bibliographie",
        "literatur",
        "literaturverzeichnis",
        "referencias",
        "bibliografía",
        "bibliografia",
        "riferimenti",
        "参考文献",
        "參考文獻",
        "참고문헌",
    ]
    .contains(&heading.as_str())
}

fn usual_size(pages: &[ReadPage]) -> f64 {
    let mut sizes: Vec<(f64, usize)> = Vec::new();
    let running = |block: &&Block| matches!(block.kind, BlockKind::Text | BlockKind::ListItem);
    for line in pages
        .iter()
        .flat_map(|page| page.blocks.iter().filter(running))
        .flat_map(|block| &block.lines)
    {
        match sizes
            .iter_mut()
            .find(|(size, _)| (size - line.size).abs() < 0.2)
        {
            Some((_, count)) => *count += line.letters.len(),
            None => sizes.push((line.size, line.letters.len())),
        }
    }
    let most = sizes.into_iter().max_by_key(|&(_, count)| count);
    most.map_or(10.0, |(size, _)| size)
}

/// The blocks at the upper and lower ends of pages that stand at the same height on others, with the same
/// words: page headers and footers.
fn repeated(pages: &[ReadPage]) -> std::collections::HashSet<(usize, usize)> {
    let mut seen: std::collections::HashMap<(i64, String), Vec<(usize, usize)>> =
        std::collections::HashMap::new();
    for (page_number, page) in pages.iter().enumerate() {
        for (number, block) in page.blocks.iter().enumerate() {
            let (height, area) = (page.content.height, block.area);
            let is_at_an_end = area.y1 < 0.12 * height || area.y0 > 0.88 * height;
            if !is_at_an_end || block.lines.len() > 2 {
                continue;
            }
            let words: String = text_of(block, page)
                .chars()
                .filter(|one| !one.is_ascii_digit())
                .collect();
            let height = (area.y0 / 3.0).round() as i64;
            seen.entry((height, words))
                .or_default()
                .push((page_number, number));
        }
    }
    seen.into_values()
        .filter(|places| places.len() > 1)
        .flatten()
        .collect()
}

fn is_label(pages: &[ReadPage], paragraph: &[Part], block: &Block, text: &str) -> bool {
    let last = &paragraph[paragraph.len() - 1];
    let width = pages[last.page].blocks[last.block].area.width();
    block.lines.len() == 1 && block.area.width() < 0.7 * width && !text.trim_end().ends_with(ENDS)
}

/// What a sentence ends with.
const ENDS: [char; 11] = ['.', '!', '?', ':', ';', '。', '！', '？', '：', '”', '"'];

/// Whether a block is the rest of the paragraph that the last part begins, in the next column or page.
fn runs_on(pages: &[ReadPage], last: &Part, page: usize, block: &Block, text: &str) -> bool {
    let last_page = &pages[last.page];
    let before = &last_page.blocks[last.block];
    let is_further = page > last.page || block.area.y0 < before.area.y0;
    if !is_further || page > last.page + 1 {
        return false;
    }
    let (Some(end), first) = (before.lines.last(), &block.lines[0]) else {
        return false;
    };
    let text_before = end.text(&last_page.content);
    let text_before = text_before.trim_end();
    let is_ended = text_before.ends_with(ENDS);
    let is_same_size = (end.size - first.size).abs() < 0.04 * end.size;
    let is_full = end.area.x1 > before.area.x1 - 0.12 * before.area.width();
    // Words one under the other, such as "Annex 1", are no column of text.
    let is_a_column = before.area.width() > 8.0 * end.size;
    let is_near = page == last.page || before.area.y1 > 0.5 * last_page.content.height;
    let begins_within = text.starts_with(|one: char| !one.is_uppercase());
    let is_set_in = block.lines.len() > 1 && first.area.x0 > block.area.x0 + 0.7 * first.size;
    // A page break may come right after a sentence.
    let sentence_goes_on = !is_ended || (begins_within && text.starts_with(char::is_lowercase));
    is_same_size
        && is_a_column
        && is_near
        && !is_set_in
        && sentence_goes_on
        && (is_full || text_before.ends_with('-'))
}

pub(super) fn element(text: &PdfText, pages: &[ReadPage]) -> Element {
    let place = |part: &Part| {
        let area = pages[part.page].blocks[part.block].area;
        Place::new(Location::Page {
            page: u32::try_from(part.page + 1).unwrap_or(u32::MAX),
            paragraph: u32::try_from(part.block + 1).unwrap_or(u32::MAX),
            area: PageBox {
                x: area.x0,
                y: area.y0,
                width: area.width(),
                height: area.height(),
            },
        })
    };
    let first = &text.parts[0];
    let (page, block) = (&pages[first.page], &pages[first.page].blocks[first.block]);
    let line = &block.lines[0];
    let [red, green, blue] = colour_of(block, page).map(|part| f64::from(part) / 255.0);
    Element {
        id: text.id.clone(),
        kind: text.kind.clone(),
        places: text.parts.iter().map(place).collect(),
        source: Some(Content::Text(text.words.text.clone())),
        policy: text.policy,
        style: Some(TextStyle {
            size: line.size,
            colour: Colour { red, green, blue },
            weight: if text.words.is_bold { 700 } else { 400 },
            is_italic: text.words.is_italic,
            is_serif: line.font(&page.content).is_serif,
            first_baseline: line.baseline,
            alignment: alignment_of(block),
            line_count: u32::try_from(block.lines.len()).unwrap_or(u32::MAX),
        }),
        translation: None,
        state: ElementState::Pending,
    }
}

/// That of most of its letters.
pub(super) fn colour_of(block: &Block, page: &ReadPage) -> [u8; 3] {
    let mut colours: Vec<([u8; 3], usize)> = Vec::new();
    for &letter in block.lines.iter().flat_map(|line| &line.letters) {
        let colour = page.content.letters[letter].colour;
        match colours.iter_mut().find(|(known, _)| *known == colour) {
            Some((_, count)) => *count += 1,
            None => colours.push((colour, 1)),
        }
    }
    let most = colours.into_iter().max_by_key(|&(_, count)| count);
    most.map_or([0, 0, 0], |(colour, _)| colour)
}

/// `Left` stands for the side on which the lines begin.
pub(super) fn alignment_of(block: &Block) -> Alignment {
    let area = block.seen_from_its_side(block.area);
    let size = block.lines[0].size;
    let lines = block.lines.iter();
    let lines: Vec<_> = lines
        .map(|line| block.seen_from_its_side(line.area))
        .collect();
    if lines.len() < 2 {
        return Alignment::Left;
    }
    let is_near = |a: f64, b: f64| (a - b).abs() < 0.25 * size;
    let is_centred = lines
        .iter()
        .all(|line| is_near(line.center().x, area.center().x));
    let is_even_on_the_left = lines[1..].iter().all(|line| is_near(line.x0, area.x0));
    if is_centred && !is_even_on_the_left {
        return Alignment::Centre;
    }
    let full = lines[..lines.len() - 1]
        .iter()
        .filter(|line| is_near(line.x1, area.x1))
        .count();
    if lines.len() > 2 && full * 10 >= (lines.len() - 1) * 8 {
        return Alignment::Justified;
    }
    let is_even_on_the_right = lines.iter().all(|line| is_near(line.x1, area.x1));
    if is_even_on_the_right && !is_even_on_the_left {
        return Alignment::Right;
    }
    Alignment::Left
}
