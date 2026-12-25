//! Writes a translated PDF: the original with the translated letters taken out and the translation drawn in
//! their place. Pictures, tables, colours, bookmarks and all else stay as they are.

use std::collections::{BTreeMap, HashMap, HashSet};

use document_model::{Alignment, Element, ElementKind, Piece, Policy, broken_pairs};
use hayro_interpret::kurbo::{Affine, Point, Rect};
use lopdf::content::Operation;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat};

use super::blocks::{Block, BlockKind, has_unseen_sign};
use super::covering::{covers, laid_over};
use super::drawing::{Drawn, MovedFormula, draw};
use super::erasing::{Taken, without};
use super::fitting::{Item, Placed, fit};
use super::instructions::{instructions, written};
use super::left_out::left_out;
use super::lines::{area_of, is_word_gap};
use super::links::annotations;
use super::page_content::{DrawingKind, PageContent};
use super::texts::{PdfText, alignment_of, colour_of, element, texts};
use super::typesetting::{Lacking, Setting, StyledText, Typesetter, is_in_east_asian_script};
use super::words::{Marked, formula as formula_of, is_underline, underscore};
use super::{
    OpenPdf, PagePicture, Part, ReadPage, each_page, open, open_as_it_is, page_attribute,
    read_pages,
};
use crate::{
    FileProblem, IDocumentWriter, TextNote, Translations, WritingSettings, WrittenDocument,
};

/// What the drawn words are called on a page.
const OVERLAY: &str = "TranslatedText";

/// The letters of Noto Serif are higher than those of Times and its like at the same size, by which they would
/// look too large beside what is left of the original.
const SERIF_SIZE: f64 = 0.92;

pub struct PdfWriter;

impl IDocumentWriter for PdfWriter {
    fn check(&self, settings: &WritingSettings) -> Result<(), FileProblem> {
        typesetter_for(settings).map(|_| ())
    }

    fn write(
        &self,
        original: &[u8],
        elements: Vec<Element>,
        translations: &Translations,
        settings: &WritingSettings,
    ) -> Result<WrittenDocument, FileProblem> {
        let pdf = open(original)?;
        let pages = read_pages(&pdf, &settings.findings)?;
        let texts = texts(&pages);
        let left_out = left_out(&pages);
        let known: HashSet<_> = texts.iter().map(|text| &text.id).collect();
        let is_same = elements.len() == texts.len() + left_out.len()
            && elements
                .iter()
                .zip(&texts)
                .all(|(element, text)| element.id == text.id);
        if !is_same || !translations.keys().all(|id| known.contains(id)) {
            return Err(FileProblem::TranslationsDoNotFit);
        }
        drop(elements);
        let mut typesetter = typesetter_for(settings)?;

        let mut notes: BTreeMap<usize, (bool, String)> = BTreeMap::new();
        let is_justified = is_mostly_justified(&pages);
        let mut items = Vec::new();
        for (number, text) in texts.iter().enumerate() {
            let translation = translations
                .get(&text.id)
                .filter(|_| text.policy == Policy::Translate);
            let Some(translation) =
                translation.filter(|translation| **translation != text.words.text)
            else {
                continue;
            };
            let result = styled(text, translation).and_then(|(styled, lost)| {
                match typesetter.lacking(&styled.text) {
                    Lacking::Letters => {
                        Err("There is no font for its letters, so the original is kept.".into())
                    }
                    Lacking::Signs if lost.is_none() => Ok((
                        styled,
                        Some("There is no font for some of its signs.".to_owned()),
                    )),
                    _ => Ok((styled, lost)),
                }
            });
            match result {
                Ok((styled, lost)) => {
                    if let Some(lost) = lost {
                        notes.insert(number, (false, lost));
                    }
                    items.extend(items_of(
                        number,
                        text,
                        styled,
                        &pages,
                        is_justified,
                        &settings.target_language,
                    ));
                }
                Err(reason) => {
                    notes.insert(number, (true, reason));
                }
            }
        }
        let chosen: HashSet<usize> = items.iter().map(|item| item.text).collect();
        let taken = taken(&texts, &chosen, &pages);
        let is_taken = |page: usize, drawing: usize| taken[page].drawings.contains(&drawing);
        let (mut placed, without_room) = fit(items, &pages, is_taken, &mut typesetter);
        let without_room: HashSet<usize> = without_room.into_iter().collect();
        for &number in &without_room {
            let reason = "There is no room for the translation, so the original is kept.";
            notes.insert(number, (true, reason.into()));
        }
        placed.retain(|placed| !without_room.contains(&placed.item.text));
        let chosen: HashSet<usize> = placed.iter().map(|placed| placed.item.text).collect();
        let taken = self::taken(&texts, &chosen, &pages);

        let mut by_page: Vec<((f64, f64), Vec<Placed>)> = pages
            .iter()
            .map(|page| ((page.content.width, page.content.height), Vec::new()))
            .collect();
        for placed in placed {
            by_page[placed.item.page].1.push(placed);
        }
        let (overlay, drawn) = draw(&by_page)?;
        let content = put_together(pdf, &pages, &taken, &overlay, &drawn)?;
        drop(overlay);
        let expected = letters_expected(&pages, &taken, &drawn);
        let notes = notes
            .into_iter()
            .map(|(number, (kept_original, reason))| TextNote {
                element: texts[number].id.clone(),
                places: element(&texts[number], &pages).places,
                kept_original,
                reason,
            });
        let left_out = left_out.into_iter().map(|left| TextNote {
            element: left.element.id,
            places: left.element.places,
            kept_original: true,
            reason: left.reason.into(),
        });
        let notes = notes.chain(left_out).collect();
        // Both the original and the result of a long document would be in memory at once.
        drop(pages);
        read_back(&content, &expected)?;
        Ok(WrittenDocument { content, notes })
    }
}

fn typesetter_for(settings: &WritingSettings) -> Result<Typesetter, FileProblem> {
    let folder = settings.fonts.as_deref().ok_or(FileProblem::FontsMissing)?;
    let mut typesetter = Typesetter::new(folder, &settings.target_language)?;
    if typesetter.can_write(&settings.target_language) {
        Ok(typesetter)
    } else {
        Err(FileProblem::NoFontForLanguage)
    }
}

/// The translation with its marks, and a sentence about those it has lost, or why it cannot be used.
fn styled(
    text: &PdfText,
    translation: &document_model::MarkedText,
) -> Result<(StyledText, Option<String>), String> {
    if !translation.has_letters() {
        return Err("The translation is empty, so the original is kept.".into());
    }
    let broken =
        broken_pairs(&text.words.text, translation).map_err(|problem| problem.to_string())?;
    let is_whole = |piece: &&Piece| match piece {
        Piece::Start(mark) => !broken.contains(&mark.number),
        Piece::End(number) => !broken.contains(number),
        _ => true,
    };
    let whole: Vec<Piece> = translation
        .pieces()
        .iter()
        .filter(is_whole)
        .cloned()
        .collect();
    let lost = (!broken.is_empty()).then(|| {
        let has_link = broken
            .iter()
            .any(|number| matches!(text.words.marks.get(number), Some(Marked::Link { .. })));
        let what = if has_link {
            "a link"
        } else {
            "some of the bold, slanted or underlined words"
        };
        format!("The translation lost {what}.")
    });
    Ok((
        StyledText::new(&whole.into(), &text.words.marks, &text.words.named_links),
        lost,
    ))
}

/// The parts of a text that stand right under one another, as one block.
struct Column {
    page: usize,
    blocks: Vec<usize>,
    block: Block,
    skipped_letters: usize,
}

fn columns(text: &PdfText, pages: &[ReadPage]) -> Vec<Column> {
    let mut columns: Vec<Column> = Vec::new();
    for part in &text.parts {
        let block = &pages[part.page].blocks[part.block];
        let is_right_under = |above: &&mut Column| {
            let last = &above.block.lines[above.block.lines.len() - 1];
            let distance = block.lines[0].baseline - last.baseline;
            above.page == part.page
                && distance > 0.0
                && distance < 2.6 * last.size
                && (block.area.x0 - above.block.area.x0).abs() < 3.0 * last.size
        };
        match columns.last_mut().filter(is_right_under) {
            Some(above) => {
                above.blocks.push(part.block);
                above.block.area = above.block.area.union(block.area);
                above.block.lines.extend(block.lines.iter().cloned());
            }
            None => columns.push(Column {
                page: part.page,
                blocks: vec![part.block],
                block: block.clone(),
                skipped_letters: part.skipped_letters,
            }),
        }
    }
    columns
}

/// One item for each column a text stands in, with as much of the translation as the original has there.
fn items_of(
    number: usize,
    text: &PdfText,
    styled: StyledText,
    pages: &[ReadPage],
    is_justified: bool,
    language: &str,
) -> Vec<Item> {
    let columns = columns(text, pages);
    #[expect(clippy::cast_precision_loss, reason = "letters on a page")]
    let lengths: Vec<f64> = columns
        .iter()
        .map(|column| {
            column
                .block
                .lines
                .iter()
                .map(|line| line.letters.len())
                .sum::<usize>() as f64
        })
        .collect();
    let mut rest = styled;
    let mut items = Vec::new();
    for (at, column) in columns.into_iter().enumerate() {
        let is_last = at + 1 == lengths.len();
        let styled = if is_last {
            std::mem::take(&mut rest)
        } else {
            let share = lengths[at] / lengths[at..].iter().sum::<f64>();
            let (first, second) = std::mem::take(&mut rest).split(share);
            rest = second;
            first
        };
        let page = &pages[column.page];
        let block = column.block;
        let line = &block.lines[0];
        let is_running = [ElementKind::TEXT, ElementKind::LIST_ITEM].contains(&text.kind);
        let is_short = [ElementKind::TITLE, ElementKind::TABLE_CELL].contains(&text.kind);
        let styled = if is_short {
            styled
        } else {
            styled.with_hyphens(language)
        };
        let alignment = match alignment(&block, page) {
            // A paragraph of one or two lines does not say it itself.
            Alignment::Left if is_running && is_justified && block.lines.len() < 3 => {
                Alignment::Justified
            }
            alignment => alignment,
        };
        let is_serif = is_serif(&block, &page.content);
        let share = if is_serif && !is_in_east_asian_script(language) {
            SERIF_SIZE
        } else {
            1.0
        };
        items.push(Item {
            text: number,
            page: column.page,
            blocks: column.blocks,
            // In a picture it stays where it is.
            sign: (column.skipped_letters > 0 && !page.content.is_recognised).then(|| {
                let letters = line.as_read(&page.content).into_iter();
                let letters = letters.take(column.skipped_letters);
                let letters = letters.map(|read| read.number).collect();
                formula_of(&page.content, column.page, line.baseline, letters)
            }),
            is_fixed: (column.skipped_letters > 0 || has_unseen_sign(&block.lines, &page.content))
                && page.content.letters[line.letters[0]].is_hidden,
            skipped_letters: column.skipped_letters,
            kind: text.kind.clone(),
            setting: Setting {
                size: share * line.size,
                line_height: line_height(&block) / share,
                scale: 1.0,
                is_bold: text.words.is_bold,
                is_italic: text.words.is_italic,
                is_serif,
                colour: colour_of(&block, page),
                alignment,
                indent: indent(&block),
                goes_on: !is_last,
            },
            block,
            styled,
        });
    }
    items
}

fn is_mostly_justified(pages: &[ReadPage]) -> bool {
    let blocks = pages.iter().flat_map(|page| &page.blocks);
    let (mut justified, mut others) = (0, 0);
    for block in blocks.filter(|block| block.kind == BlockKind::Text && block.lines.len() > 3) {
        if alignment_of(block) == Alignment::Justified {
            justified += 1;
        } else {
            others += 1;
        }
    }
    justified > others
}

fn line_height(block: &Block) -> f64 {
    let lines = &block.lines;
    // A formula makes the line it stands in higher, which says nothing of the others.
    let mut heights: Vec<f64> = lines
        .windows(2)
        .map(|pair| (pair[1].baseline - pair[0].baseline) / pair[0].size)
        .collect();
    heights.sort_by(f64::total_cmp);
    heights
        .get(heights.len() / 2)
        .map_or(1.25, |height| height.clamp(1.0, 2.2))
}

/// By the font of most of its letters, without those of formulas.
fn is_serif(block: &Block, page: &PageContent) -> bool {
    let letters = block.lines.iter().flat_map(|line| &line.letters);
    let fonts = letters.map(|&at| &page.fonts[page.letters[at].font]);
    let (mut serif, mut others) = (0, 0);
    for font in fonts.filter(|font| !font.is_for_formulas) {
        if font.is_serif {
            serif += 1;
        } else {
            others += 1;
        }
    }
    serif >= others
}

/// How far the first line begins after the others.
fn indent(block: &Block) -> f64 {
    if block.kind == BlockKind::ListItem || block.lines.len() < 2 {
        return 0.0;
    }
    let begin = |line: &super::lines::Line| block.seen_from_its_side(line.area).x0;
    let others = block.lines[1..].iter().map(begin).fold(f64::MAX, f64::min);
    let indent = begin(&block.lines[0]) - others;
    if indent > 0.5 * block.lines[0].size {
        indent
    } else {
        0.0
    }
}

/// A single line does not say how it is set; one in the middle of its page or column is centred.
fn alignment(block: &Block, page: &ReadPage) -> Alignment {
    let alignment = alignment_of(block);
    let area = block.area;
    let size = block.lines[0].size;
    if block.kind == BlockKind::TableCell {
        // Cells under one another with the same middle.
        let others = page.blocks.iter().filter(|other| {
            other.kind == BlockKind::TableCell
                && other.area != area
                && other.area.x0 < area.x1
                && other.area.x1 > area.x0
        });
        let (mut even, mut centred, mut even_on_the_right) = (0, 0, 0);
        let area = block.seen_from_its_side(area);
        for other in others {
            let other = block.seen_from_its_side(other.area);
            even += usize::from((other.x0 - area.x0).abs() < 0.2 * size);
            centred += usize::from((other.center().x - area.center().x).abs() < 0.2 * size);
            even_on_the_right += usize::from((other.x1 - area.x1).abs() < 0.2 * size);
        }
        return if even > 0 && even >= centred.max(even_on_the_right) {
            Alignment::Left
        } else if even_on_the_right > centred {
            Alignment::Right
        } else {
            Alignment::Centre
        };
    }
    if block.lines.len() > 1 || block.kind == BlockKind::ListItem {
        return alignment;
    }
    let is_middle = |left: f64, right: f64| {
        let off = (area.center().x - (left + right) / 2.0).abs();
        // One that nearly fills the width has to stand in the middle more exactly.
        let is_wide = area.x0 < left + 2.0 * size;
        off < if is_wide { 0.1 } else { 0.4 } * size && area.x0 > left + 0.15 * size
    };
    let paragraphs = || page.blocks.iter().filter(|other| other.lines.len() > 1);
    let left = paragraphs()
        .map(|other| other.area.x0)
        .fold(f64::MAX, f64::min);
    let right = paragraphs().map(|other| other.area.x1).fold(0.0, f64::max);
    let is_centred_in_a_column = page
        .blocks
        .iter()
        .any(|other| other.lines.len() > 1 && is_middle(other.area.x0, other.area.x1));
    if is_middle(left, right) || is_centred_in_a_column {
        Alignment::Centre
    } else {
        alignment
    }
}

/// The letters and lines of the chosen texts, for each page.
fn taken(texts: &[PdfText], chosen: &HashSet<usize>, pages: &[ReadPage]) -> Vec<Taken> {
    let mut taken: Vec<Taken> = pages.iter().map(|_| Taken::default()).collect();
    for &number in chosen {
        let text = &texts[number];
        for part in &text.parts {
            let page = &pages[part.page];
            let block = &page.blocks[part.block];
            let on_page = &mut taken[part.page];
            if page.content.is_recognised {
                take_out_of_picture(on_page, part, page);
                continue;
            }
            on_page
                .letters
                .extend(block.lines.iter().flat_map(|line| &line.letters));
            let letters = &page.content.letters;
            let pairs = block.lines.iter().flat_map(|line| line.letters.windows(2));
            on_page.drawings.extend(pairs.filter_map(|pair| {
                let (before, after) = (&letters[pair[0]], &letters[pair[1]]);
                let is_apart = is_word_gap(before, after);
                is_apart
                    .then(|| underscore(&page.content, before, after))
                    .flatten()
            }));
            for (number, drawing) in page.content.drawings.iter().enumerate() {
                let is_line = block
                    .lines
                    .iter()
                    .any(|line| is_underline(drawing.kind, drawing.area, line, &page.content));
                if is_line || is_shape_of_a_letter(drawing.kind, drawing.area, block, page) {
                    on_page.drawings.insert(number);
                }
            }
        }
        for marked in text.words.marks.values() {
            if let Marked::Formula(formula) = marked {
                taken[formula.page].drawings.extend(&formula.drawings);
            }
        }
    }
    taken
}

/// The lines of a block on a page that is a picture, and what lay under them to be copied. The sign of a list
/// item stays.
fn take_out_of_picture(taken: &mut Taken, part: &Part, page: &ReadPage) {
    let letters = &page.content.letters;
    // What was not read there is told; left where it is, it would lie under the translation.
    let block = page.blocks[part.block].area;
    let unread = page.recognised.iter().flat_map(|it| it.unread_areas());
    taken
        .covered
        .extend(unread.filter(|area| block.contains(area.center())));
    let mut skipped = part.skipped_letters;
    for line in &page.blocks[part.block].lines {
        let own = &line.letters[skipped.min(line.letters.len())..];
        skipped = 0;
        let area = own
            .iter()
            .filter(|&&at| letters[at].is_recognised)
            .map(|&at| area_of(&letters[at]))
            .reduce(|all, letter| all.union(letter));
        taken.covered.extend(area);
        // A page may have a few letters of its own.
        let of_the_file = own.iter().filter(|&&at| !letters[at].is_recognised);
        taken.letters.extend(of_the_file);
        let Some(area) = area else {
            continue;
        };
        let hidden = letters.iter().enumerate().filter(|(_, letter)| {
            let middle = Point::new(letter.middle(), letter.baseline - 0.25 * letter.size);
            letter.is_hidden && !letter.is_recognised && area.contains(middle)
        });
        taken.letters.extend(hidden.map(|(number, _)| number));
    }
}

/// Some programs draw letters as shapes and lay text that nobody sees over them.
fn is_shape_of_a_letter(kind: DrawingKind, area: Rect, block: &Block, page: &ReadPage) -> bool {
    let is_hidden = |line: &super::lines::Line| page.content.letters[line.letters[0]].is_hidden;
    if kind != DrawingKind::Filled || !is_hidden(&block.lines[0]) {
        return false;
    }
    let size = block.lines[0].size;
    // The hidden text of a first line may not begin where its shapes do.
    let left = match block.lines.get(1) {
        Some(second) => second.area.x0,
        None => block.lines[0].area.x0,
    };
    let middle = area.center();
    area.width() < 2.0 * size
        && area.height() < 1.6 * size
        && middle.x > left - 0.2 * size
        && middle.x < block.area.x1 + 1.2 * size
        && block.lines.iter().any(|line| {
            middle.y > line.baseline - 0.95 * line.size
                && middle.y < line.baseline + 0.35 * line.size
        })
}

fn put_together(
    pdf: OpenPdf,
    pages: &[ReadPage],
    taken: &[Taken],
    overlay: &[u8],
    drawn: &[Drawn],
) -> Result<Vec<u8>, FileProblem> {
    let damaged = |_| FileProblem::DamagedPdf;
    let OpenPdf {
        pages: as_seen,
        mut document,
    } = pdf;
    let ids: Vec<ObjectId> = document.get_pages().into_values().collect();
    let overlays = if overlay.is_empty() {
        Vec::new()
    } else {
        take_in(&mut document, overlay)?
    };
    // Links are moved to where their words are now, wherever that is.
    let mut links: HashMap<(usize, usize), Vec<(usize, Rect)>> = HashMap::new();
    for (page, on_page) in drawn.iter().enumerate() {
        for (link, area) in &on_page.links {
            links.entry(*link).or_default().push((page, *area));
        }
        for (link, area) in on_page.formulas.iter().flat_map(|one| links_on(one, pages)) {
            links.entry(link).or_default().push((page, area));
        }
    }
    for (number, id) in ids.iter().enumerate() {
        let on_page = &drawn[number];
        if taken[number].is_empty() && on_page.overlay.is_none() {
            continue;
        }
        let page = &pages[number].content;
        let own = instructions(&document.get_page_content(*id))?;
        let mut open = 0_usize;
        for instruction in &own {
            match instruction.operator.as_str() {
                "q" => open += 1,
                "Q" => open = open.saturating_sub(1),
                _ => {}
            }
        }
        let plain = |name: &str| Operation::new(name, Vec::new());
        let mut content = vec![plain("q")];
        content.extend(without(own, page, &taken[number]));
        content.extend((0..=open).map(|_| plain("Q")));
        let mut resources = resources(&document, *id);
        if !taken[number].covered.is_empty() {
            let page_as_seen = as_seen.pages().get(number).ok_or(FileProblem::DamagedPdf)?;
            let turned = pages[number]
                .recognised
                .as_ref()
                .map_or(0.0, |it| it.turned());
            let picture = PagePicture::of_page(page_as_seen, PagePicture::TO_READ, turned)?;
            let to_file = page.to_page.inverse();
            for (at, cover) in covers(&picture, &taken[number].covered)
                .into_iter()
                .enumerate()
            {
                let (instructions, picture) = laid_over(cover, at + 1, to_file, &mut document);
                content.extend(instructions);
                if let Some((name, picture)) = picture {
                    let picture = Object::Reference(picture);
                    add_resource(
                        &document,
                        &mut resources,
                        "XObject",
                        name.as_bytes(),
                        picture,
                    );
                }
            }
        }
        if let Some(overlay) = on_page.overlay {
            let (content_of_overlay, resources_of_overlay) = overlays[overlay].clone();
            let mut form = Dictionary::new();
            form.set("Type", Object::Name(b"XObject".to_vec()));
            form.set("Subtype", Object::Name(b"Form".to_vec()));
            form.set("BBox", numbers(&[0.0, 0.0, page.width, page.height]));
            form.set("Resources", resources_of_overlay);
            let form = document.add_object(Stream::new(form, content_of_overlay));
            add_resource(
                &document,
                &mut resources,
                "XObject",
                OVERLAY.as_bytes(),
                Object::Reference(form),
            );
            // The overlay counts from its lower left corner.
            let to_file =
                page.to_page.inverse() * Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, page.height]);
            content.push(plain("q"));
            content.push(Operation::new("cm", list(&to_file.as_coeffs())));
            content.push(Operation::new(
                "Do",
                vec![Object::Name(OVERLAY.as_bytes().to_vec())],
            ));
            content.push(plain("Q"));
        }
        for moved in &on_page.formulas {
            let from = &pages[moved.formula.page].content;
            content.extend(formula(
                moved,
                from,
                page,
                &mut resources,
                &document,
                ids[moved.formula.page],
            ));
        }
        let content = document.add_object(Stream::new(Dictionary::new(), written(content)?));
        let page = document.get_dictionary_mut(*id).map_err(damaged)?;
        page.set("Contents", Object::Reference(content));
        page.set("Resources", Object::Dictionary(resources));
    }
    move_links(&mut document, &ids, pages, taken, &links);
    document.prune_objects();
    document.compress();
    let mut content = Vec::new();
    document
        .save_to(&mut content)
        .map_err(|_| FileProblem::DamagedPdf)?;
    Ok(content)
}

/// The links on a formula, mostly on the raised number of a footnote, each with where it goes.
fn links_on(moved: &MovedFormula, pages: &[ReadPage]) -> Vec<((usize, usize), Rect)> {
    let formula = &moved.formula;
    let to_new_place = Affine::translate((moved.left, moved.baseline))
        * Affine::scale(moved.scale)
        * Affine::translate((-formula.area.x0, -formula.baseline));
    let links = pages[formula.page].links.iter().enumerate();
    links
        .flat_map(|(number, link)| link.areas.iter().map(move |area| (number, *area)))
        .filter(|(_, area)| formula.area.inflate(1.0, 1.0).contains(area.center()))
        .map(|(number, area)| {
            (
                (formula.page, number),
                to_new_place.transform_rect_bbox(area),
            )
        })
        .collect()
}

/// Takes the objects of the drawn pages into the document, and gives the content and the resources of each.
fn take_in(document: &mut Document, overlay: &[u8]) -> Result<Vec<(Vec<u8>, Object)>, FileProblem> {
    let mut added = Document::load_mem(overlay).map_err(|_| FileProblem::DamagedPdf)?;
    added.renumber_objects_with(document.max_id + 1);
    let pages = added.get_pages();
    let mut overlays = Vec::with_capacity(pages.len());
    for id in pages.values() {
        overlays.push((
            added.get_page_content(*id),
            Object::Dictionary(resources(&added, *id)),
        ));
    }
    document.max_id = added.max_id;
    document.objects.extend(added.objects);
    Ok(overlays)
}

/// The resources of a page, which it may have from the pages it is grouped with.
fn resources(document: &Document, page: ObjectId) -> Dictionary {
    let own = page_attribute(document, page, b"Resources");
    let own = own.and_then(|own| own.as_dict().ok());
    own.cloned().unwrap_or_default()
}

fn add_resource(
    document: &Document,
    resources: &mut Dictionary,
    group: &str,
    name: &[u8],
    object: Object,
) {
    // The group may be shared with other pages.
    let mut own = resources
        .get_deref(group.as_bytes(), document)
        .and_then(Object::as_dict)
        .cloned()
        .unwrap_or_default();
    own.set(name, object);
    resources.set(group, Object::Dictionary(own));
}

fn numbers(values: &[f64]) -> Object {
    Object::Array(list(values))
}

fn list(values: &[f64]) -> Vec<Object> {
    values.iter().map(|&value| Object::Real(value)).collect()
}

/// The instructions that draw a formula again, letter for letter in its own fonts.
fn formula(
    moved: &MovedFormula,
    from: &PageContent,
    to: &PageContent,
    resources: &mut Dictionary,
    document: &Document,
    from_id: ObjectId,
) -> Vec<Operation> {
    let formula = &moved.formula;
    let to_place = Affine::translate((moved.left, moved.baseline))
        * Affine::scale(moved.scale)
        * Affine::translate((-formula.area.x0, -formula.baseline));
    let to_file = to.to_page.inverse();
    let colour = |[red, green, blue]: [u8; 3]| {
        let parts = [red, green, blue].map(|part| f64::from(part) / 255.0);
        Operation::new("rg", list(&parts))
    };
    let mut content = vec![Operation::new("q", Vec::new())];
    let of_page = self::resources(document, from_id);
    let fonts = of_page
        .get_deref(b"Font", document)
        .and_then(Object::as_dict)
        .cloned()
        .unwrap_or_default();
    for &number in &formula.letters {
        let letter = &from.letters[number];
        let font = &from.fonts[letter.font];
        let Ok(object) = fonts.get(&font.key) else {
            continue;
        };
        let name = [
            b"Original".as_slice(),
            format!("{}", formula.page).as_bytes(),
            b"-",
            &font.key,
        ]
        .concat();
        add_resource(document, resources, "Font", &name, object.clone());
        let place = to_file * to_place * letter.transform * Affine::scale(1000.0);
        content.push(colour(letter.colour));
        content.push(Operation::new("BT", Vec::new()));
        content.push(Operation::new("Tf", vec![Object::Name(name), 1.into()]));
        content.push(Operation::new("Tm", list(&place.as_coeffs())));
        let bytes = letter.code.to_be_bytes();
        let bytes = &bytes[bytes.len().saturating_sub(letter.code_length)..];
        let code = Object::String(bytes.to_vec(), StringFormat::Hexadecimal);
        content.push(Operation::new("Tj", vec![code]));
        content.push(Operation::new("ET", Vec::new()));
    }
    for &number in &formula.drawings {
        let area = (to_file * to_place).transform_rect_bbox(thick(from.drawings[number].area));
        content.push(colour(moved.colour));
        content.push(Operation::new(
            "re",
            list(&[area.x0, area.y0, area.width(), area.height()]),
        ));
        content.push(Operation::new("f", Vec::new()));
    }
    content.push(Operation::new("Q", Vec::new()));
    content
}

/// A line that is drawn as such has no height of its own.
fn thick(area: Rect) -> Rect {
    if area.height() < 0.2 {
        area.inflate(0.0, 0.2)
    } else {
        area
    }
}

/// Moves each link to its words. One whose words are gone goes too: it would lie over others.
fn move_links(
    document: &mut Document,
    ids: &[ObjectId],
    pages: &[ReadPage],
    taken: &[Taken],
    links: &HashMap<(usize, usize), Vec<(usize, Rect)>>,
) {
    let mut lists: Vec<Vec<Option<Object>>> = ids
        .iter()
        .map(|id| annotations(document, *id).into_iter().map(Some).collect())
        .collect();
    let mut is_changed = vec![false; pages.len()];
    for (number, page) in pages.iter().enumerate() {
        for (at, link) in page.links.iter().enumerate() {
            let is_moved = taken[number].letters.iter().any(|&letter| {
                let letter = &page.content.letters[letter];
                let middle = Point::new(letter.middle(), letter.baseline - 0.25 * letter.size);
                link.areas.iter().any(|area| area.contains(middle))
            });
            if !is_moved {
                continue;
            }
            is_changed[number] = true;
            let originals: Vec<Dictionary> = link
                .annotations
                .iter()
                .filter_map(|&annotation| lists[number][annotation].take())
                .filter_map(|object| super::links::dictionary(document, &object).cloned())
                .collect();
            let Some(original) = originals.first() else {
                continue;
            };
            for (page, area) in links.get(&(number, at)).into_iter().flatten() {
                let to_file = pages[*page].content.to_page.inverse();
                let area = to_file.transform_rect_bbox(*area);
                let mut annotation = original.clone();
                annotation.set("Rect", numbers(&[area.x0, area.y0, area.x1, area.y1]));
                annotation.remove(b"QuadPoints");
                annotation.remove(b"P");
                let annotation = document.add_object(annotation);
                lists[*page].push(Some(Object::Reference(annotation)));
                is_changed[*page] = true;
            }
        }
    }
    for ((id, list), is_changed) in ids.iter().zip(lists).zip(is_changed) {
        if is_changed && let Ok(page) = document.get_dictionary_mut(*id) {
            page.set(
                "Annots",
                Object::Array(list.into_iter().flatten().collect()),
            );
        }
    }
}

/// How many letters each page has when it is written.
fn letters_expected(pages: &[ReadPage], taken: &[Taken], drawn: &[Drawn]) -> Vec<usize> {
    let moved = |drawn: &Drawn| {
        let formulas = drawn.formulas.iter();
        formulas
            .map(|moved| moved.formula.letters.len())
            .sum::<usize>()
    };
    let pages = pages.iter().zip(taken).zip(drawn);
    pages
        .map(|((page, taken), drawn)| {
            let letters = page.content.letters.iter();
            letters.filter(|letter| !letter.is_recognised).count() + moved(drawn)
                - taken.letters.len()
        })
        .collect()
}

/// Reads what has been written: each page has to have the letters it should have.
fn read_back(content: &[u8], expected: &[usize]) -> Result<(), FileProblem> {
    let letters = each_page(&open_as_it_is(content)?, |page, _| page.letters.len())?;
    if letters == expected {
        Ok(())
    } else {
        Err(FileProblem::NotWritten)
    }
}
