//! Finds a place for each translation. It stands where the original stood, in the same column. When it is
//! longer, it takes the free space below; the texts under it move down as far as there is room, then lines
//! move closer together, and only then are the letters made smaller, for a whole column at once.

use document_model::{Alignment, ElementKind};
use hayro_interpret::kurbo::Rect;
use parley::Layout;

use super::page_content::DrawingKind;
use super::typesetting::{Ink, Setting, StyledText, Typesetter};
use super::words::Formula;
use super::{ReadPage, blocks::Block};

/// A translation, or the part of one that stands in one block of the original.
pub(super) struct Item {
    /// The number of the text it is of.
    pub text: usize,
    pub page: usize,
    /// The numbers of the blocks it takes the place of, one right under the other.
    pub blocks: Vec<usize>,
    /// These as one.
    pub block: Block,
    pub skipped_letters: usize,
    /// The sign of a list item, which is not translated.
    pub sign: Option<Formula>,
    /// Whether it has to begin where the original does, because its sign cannot be moved.
    pub is_fixed: bool,
    pub kind: ElementKind,
    pub styled: StyledText,
    pub setting: Setting,
}

/// An item in its place.
pub(super) struct Placed {
    pub item: Item,
    pub layout: Layout<Ink>,
    pub scale: f64,
    pub left: f64,
    /// Of the layout, which begins above its first baseline.
    pub top: f64,
    /// Whether it is in Chinese, Japanese or Korean.
    pub is_east_asian: bool,
}

/// Letters are not made smaller than this share of their size: they could not be read.
const SMALLEST: f64 = 0.6;

/// How much further apart the lines may move where the translation is shorter, in steps of 0.05 of the size.
const LOOSER_STEPS: usize = 9;

/// Lines of Chinese, Japanese and Korean further apart than this look like a list.
const LOOSEST_EAST_ASIAN: f64 = 1.62;

/// As a share of the width of the page.
const NARROWEST_MARGIN: f64 = 0.08;

/// The steps by which a text is made to need less room: 0 is as in the original, 1 the smallest.
const STEPS: usize = 20;

/// The room of an item on its page.
#[derive(Debug, Clone, Copy)]
struct Room {
    left: f64,
    right: f64,
    /// Where the first baseline of the original is.
    baseline: f64,
    /// Where the letters of the original end.
    end: f64,
    /// As far down as nothing else stands.
    limit: f64,
}

/// What is on a page beside the texts that are translated.
struct Obstacles {
    areas: Vec<Rect>,
    /// Those that lie around something, such as the frame of a box.
    frames: Vec<Rect>,
    lowest: f64,
    rightmost: f64,
}

/// Every item in its place, and the numbers of the texts for which there is no room.
pub(super) fn fit(
    items: Vec<Item>,
    pages: &[ReadPage],
    is_taken: impl Fn(usize, usize) -> bool,
    typesetter: &mut Typesetter,
) -> (Vec<Placed>, Vec<usize>) {
    let mut by_page: Vec<Vec<Item>> = pages.iter().map(|_| Vec::new()).collect();
    for item in items {
        by_page[item.page].push(item);
    }
    let lowest = lowest_text(pages);
    let mut stacks: Vec<Vec<(Item, Room)>> = Vec::new();
    for (number, items) in by_page.into_iter().enumerate() {
        if items.is_empty() {
            continue;
        }
        let page = &pages[number];
        let obstacles = obstacles(page, &items, lowest, |drawing| is_taken(number, drawing));
        stacks.extend(stacks_of(items, page, &obstacles));
    }
    // How far each stack has to go by itself.
    let steps: Vec<usize> = stacks
        .iter()
        .map(|stack| steps_needed(stack, typesetter))
        .collect();
    // Running text has one size through the document, except where that is far from enough.
    let is_running = |stack: &[(Item, Room)]| {
        stack
            .iter()
            .any(|(item, _)| ![ElementKind::TITLE, ElementKind::TABLE_CELL].contains(&item.kind))
    };
    let mut running: Vec<usize> = stacks
        .iter()
        .zip(&steps)
        .filter(|(stack, _)| is_running(stack))
        .map(|(_, &steps)| steps)
        .collect();
    running.sort_unstable();
    let common = running
        .get(running.len() * 4 / 5)
        .copied()
        .unwrap_or(0)
        .min(STEPS / 2);
    // The lines are as far apart everywhere as most of the text has room for.
    let looser: Vec<usize> = stacks
        .iter()
        .zip(&steps)
        .map(|(stack, &steps)| {
            let steps = if is_running(stack) {
                steps.max(common)
            } else {
                steps
            };
            if steps == 0 {
                most_looser(stack, typesetter)
            } else {
                0
            }
        })
        .collect();
    let mut by_lines: Vec<usize> = stacks
        .iter()
        .zip(&looser)
        .filter(|(stack, _)| is_running(stack))
        .flat_map(|(stack, &looser)| {
            let lines: usize = stack.iter().map(|(item, _)| item.block.lines.len()).sum();
            std::iter::repeat_n(looser, lines)
        })
        .collect();
    by_lines.sort_unstable();
    let common_looser = by_lines.get(by_lines.len() * 3 / 10).copied().unwrap_or(0);
    let mut placed = Vec::new();
    let mut without_room = Vec::new();
    for ((stack, steps), looser) in stacks.into_iter().zip(steps).zip(looser) {
        let steps = if is_running(&stack) {
            steps.max(common)
        } else {
            steps
        };
        if steps > STEPS {
            without_room.extend(stack.iter().map(|(item, _)| item.text));
            continue;
        }
        placed.extend(place(stack, steps, looser.min(common_looser), typesetter));
    }
    (placed, without_room)
}

/// Where the paragraphs of the fullest page end. Below it are only page numbers and the like.
fn lowest_text(pages: &[ReadPage]) -> f64 {
    let blocks = pages.iter().flat_map(|page| &page.blocks);
    let paragraphs = blocks.filter(|block| block.lines.len() > 1);
    paragraphs.map(|block| block.area.y1).fold(0.0, f64::max)
}

fn obstacles(
    page: &ReadPage,
    items: &[Item],
    lowest: f64,
    is_taken: impl Fn(usize) -> bool,
) -> Obstacles {
    let content = &page.content;
    let is_translated = |number: usize| items.iter().any(|item| item.blocks.contains(&number));
    let mut areas: Vec<Rect> = Vec::new();
    let mut leftmost = content.width;
    let mut rightmost = 0.0_f64;
    for (number, block) in page.blocks.iter().enumerate() {
        leftmost = leftmost.min(block.area.x0);
        rightmost = rightmost.max(block.area.x1);
        if !is_translated(number) {
            areas.push(block.area);
        }
    }
    areas.extend(content.letters_in_figures.iter().map(|figure| figure.area));
    let mut frames = Vec::new();
    // Words that were not read stay where they are, but for those within a paragraph.
    let is_covered = |area: Rect| {
        page.blocks
            .iter()
            .any(|block| block.area.contains(area.center()))
    };
    let unread = page.recognised.iter().flat_map(|page| page.unread_areas());
    areas.extend(unread.filter(|&area| !is_covered(area)));
    for (number, drawing) in content.drawings.iter().enumerate() {
        if is_taken(number) {
            continue;
        }
        let area = drawing.area;
        let holds_text = items.iter().any(|item| {
            let block = item.block.area;
            area.x0 <= block.x0 + 1.0
                && area.x1 >= block.x1 - 1.0
                && area.y0 <= block.y0 + 2.0
                && area.y1 >= block.y1 - 2.0
        });
        if holds_text {
            frames.push(area);
        } else if drawing.kind == DrawingKind::Picture || area.width() > 3.0 || area.height() > 3.0
        {
            areas.push(area);
        }
    }
    Obstacles {
        areas,
        frames,
        lowest,
        // The margin on the right may be as narrow as the one on the left.
        rightmost: rightmost.max(content.width - leftmost.max(NARROWEST_MARGIN * content.width)),
    }
}

/// Items one under another in a column, which can make room for each other.
fn stacks_of(items: Vec<Item>, page: &ReadPage, obstacles: &Obstacles) -> Vec<Vec<(Item, Room)>> {
    let blocks: Vec<Rect> = items.iter().map(|item| item.block.area).collect();
    let rooms: Vec<Room> = (0..items.len())
        .map(|at| room_of(&items[at], blocks[at], page, &blocks, obstacles))
        .collect();
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| blocks[a].y0.total_cmp(&blocks[b].y0));
    let mut stacks: Vec<Vec<usize>> = Vec::new();
    for at in order {
        let is_cell = items[at].kind == ElementKind::TABLE_CELL;
        let block = blocks[at];
        let above = stacks.iter_mut().find(|stack| {
            let last = stack[stack.len() - 1];
            let last_block = blocks[last];
            let is_same_column = (last_block.x0 - block.x0).abs() < 40.0
                && last_block.x1.min(block.x1) - last_block.x0.max(block.x0) > 0.0;
            let is_free_between = !obstacles.areas.iter().any(|area| {
                area.y0 >= last_block.y1 - 2.0
                    && area.y1 <= block.y0 + 2.0
                    && area.x0 < last_block.x1.max(block.x1)
                    && area.x1 > last_block.x0.min(block.x0)
            });
            let is_same_frame = obstacles
                .frames
                .iter()
                .all(|frame| frame.contains(last_block.center()) == frame.contains(block.center()));
            // Another one beside them would be written over.
            let is_alone = blocks.iter().enumerate().all(|(other, area)| {
                other == at
                    || other == last
                    || area.y1 <= last_block.y0
                    || area.y0 >= block.y1
                    || area.x0 >= last_block.x1.max(block.x1) - 1.0
                    || area.x1 <= last_block.x0.min(block.x0) + 1.0
            });
            !is_cell
                && !items[at].is_fixed
                && items[last].kind != ElementKind::TABLE_CELL
                && block.y0 >= last_block.y1 - 3.0
                && is_same_column
                && is_free_between
                && is_same_frame
                && is_alone
        });
        match above {
            Some(stack) => stack.push(at),
            None => stacks.push(vec![at]),
        }
    }
    let mut items: Vec<Option<(Item, Room)>> = items.into_iter().zip(rooms).map(Some).collect();
    stacks
        .into_iter()
        .map(|stack| {
            stack
                .into_iter()
                .filter_map(|at| items[at].take())
                .collect()
        })
        .collect()
}

fn room_of(
    item: &Item,
    block: Rect,
    page: &ReadPage,
    blocks: &[Rect],
    obstacles: &Obstacles,
) -> Room {
    let lines = &item.block.lines;
    let size = item.setting.size;
    let is_cell = item.kind == ElementKind::TABLE_CELL;
    let left = left_of(item, page);
    let translated = || blocks.iter().filter(|other| **other != block);
    let others = || translated().chain(&obstacles.areas);
    let is_beside = |area: &Rect| area.y0 < block.y1 - 1.0 && area.y1 > block.y0 + 1.0;
    // The next thing to the right, and the end of the frame around it.
    let next = others()
        .filter(|area| is_beside(area) && area.x0 >= block.x1 - 1.0)
        .map(|area| area.x0 - if is_cell { 0.25 } else { 1.0 } * size)
        // Two translations side by side share what is free between them.
        .chain(
            translated()
                .filter(|area| is_beside(area) && area.x0 >= block.x1 - 1.0)
                .map(|area| (area.x0 + block.x1) / 2.0 - 0.15 * size),
        )
        .fold(f64::MAX, f64::min);
    let frame = obstacles
        .frames
        .iter()
        .filter(|frame| frame.width() < 0.95 * page.content.width)
        .map(|frame| frame.x1 - 0.4 * size)
        .fold(f64::MAX, f64::min);
    let furthest = next
        .min(frame)
        .min(obstacles.rightmost.max(block.x1))
        .max(block.x1);
    // The same column, as wide as its widest text.
    let column = blocks
        .iter()
        .filter(|other| (other.x0 - block.x0).abs() < 2.0 * size && !is_cell)
        .map(|other| other.x1)
        .fold(block.x1, f64::max);
    let right = if lines.len() == 1 {
        furthest
    } else {
        column.min(furthest)
    };
    let before = others()
        .filter(|area| is_beside(area) && area.x1 <= block.x0 + 1.0)
        .map(|area| area.x1 + 0.25 * size)
        .chain(
            translated()
                .filter(|area| is_beside(area) && area.x1 <= block.x0 + 1.0)
                .map(|area| (area.x1 + block.x0) / 2.0 + 0.15 * size),
        )
        .fold(0.05 * page.content.width, f64::max);
    let (left, right) = match item.setting.alignment {
        Alignment::Centre => {
            // As far to both sides.
            let middle = block.center().x;
            let half = (middle - before)
                .min(furthest - middle)
                .max(block.width() / 2.0);
            (middle - half, middle + half)
        }
        Alignment::Right => (before.min(block.x0), block.x1),
        // The translation may be read from either side, so it gets the width of the column.
        _ if item.block.is_from_right => {
            let furthest = translated().map(|area| area.x0).fold(block.x0, f64::min);
            let column = translated()
                .filter(|other| (other.x1 - block.x1).abs() < 2.0 * size && !is_cell)
                .map(|other| other.x0)
                .fold(block.x0, f64::min);
            let has_room = lines.len() > 1 || column < block.x0;
            let left = if has_room { column } else { furthest };
            (left.max(before).min(block.x0), block.x1)
        }
        Alignment::Left | Alignment::Justified => (left, right),
    };
    let is_below = |area: &Rect| area.y0 >= block.y1 - 2.5 && area.x0 < right && area.x1 > left;
    let next = others()
        .filter(|area| is_below(area))
        .map(|area| area.y0)
        .fold(f64::MAX, f64::min);
    let frame = obstacles
        .frames
        .iter()
        .filter(|frame| frame.contains(block.center()))
        .map(|frame| frame.y1)
        .fold(f64::MAX, f64::min);
    let last = lines
        .last()
        .map_or(block.y1, |line| line.baseline + 0.22 * line.size);
    Room {
        left,
        right,
        baseline: lines[0].baseline,
        end: last,
        limit: (next - 0.25 * size)
            .min(frame - 0.25 * size)
            .min(obstacles.lowest + 1.3 * size)
            .max(last),
    }
}

/// Where its lines begin. The sign of a list item stays to the left of it.
fn left_of(item: &Item, page: &ReadPage) -> f64 {
    let block = &item.block;
    let letters = &page.content.letters;
    let first = block.lines[0]
        .letters
        .get(item.skipped_letters)
        .map(|&at| letters[at].left);
    let others = block.lines[1..]
        .iter()
        .map(|line| line.area.x0)
        .fold(f64::MAX, f64::min);
    match (item.skipped_letters > 0 || others == f64::MAX, first) {
        (true, Some(first)) => first,
        _ => others.min(block.area.x1),
    }
}

/// How large and how close together after so many steps: first the lines move closer, then the letters
/// become smaller.
fn setting_at(item: &Item, steps: usize, looser: usize, is_east_asian: bool) -> Setting {
    let setting = item.setting;
    #[expect(clippy::cast_precision_loss, reason = "a few steps")]
    let part = steps as f64 / STEPS as f64;
    let closest = if is_east_asian { 1.22 } else { 1.12 };
    let usual = setting.line_height.max(closest);
    let line_height = (usual - (usual - closest) * (part * 4.0)).max(closest);
    let is_words = item.kind != ElementKind::TITLE && item.kind != ElementKind::TABLE_CELL;
    let loosest = if is_east_asian {
        usual.max(LOOSEST_EAST_ASIAN)
    } else {
        1.08 * usual
    };
    #[expect(clippy::cast_precision_loss, reason = "a few steps")]
    let more = if is_words { 0.05 * looser as f64 } else { 0.0 };
    let line_height = (line_height + more).min(loosest.max(line_height));
    let scale = 1.0 - (1.0 - SMALLEST) * part;
    Setting {
        size: setting.size * scale,
        line_height,
        scale,
        indent: setting.indent * scale,
        ..setting
    }
}

struct Set {
    layout: Layout<Ink>,
    scale: f64,
    /// Above and below its first baseline.
    above: f64,
    below: f64,
}

fn set(item: &Item, room: &Room, steps: usize, looser: usize, typesetter: &mut Typesetter) -> Set {
    let setting = setting_at(item, steps, looser, typesetter.is_east_asian);
    let layout = typesetter.set(&item.styled, &setting, room.right - room.left);
    let first = f64::from(layout.first_baseline().unwrap_or(0.0));
    let last = f64::from(layout.last_baseline().unwrap_or(0.0));
    Set {
        layout,
        scale: setting.scale,
        above: 0.74 * setting.size,
        below: last - first + 0.22 * setting.size,
    }
}

/// The most steps by which the lines can be further apart, so that all still end where the original ended.
fn most_looser(stack: &[(Item, Room)], typesetter: &mut Typesetter) -> usize {
    let mut fits = |looser: usize| {
        let set: Vec<Set> = stack
            .iter()
            .map(|(item, room)| set(item, room, 0, looser, typesetter))
            .collect();
        one_after_another(stack, &set).is_some()
    };
    (1..=LOOSER_STEPS)
        .rev()
        .find(|&looser| fits(looser))
        .unwrap_or(0)
}

/// Where the first baseline of each goes when each follows the one before it as in the original. What is
/// left at the end is shared out between them, as far as that does not tear them apart. `None` when they
/// would end lower than the original.
fn one_after_another(stack: &[(Item, Room)], set: &[Set]) -> Option<Vec<f64>> {
    let mut baselines = vec![stack[0].1.baseline];
    for at in 1..stack.len() {
        let (above, below) = (&stack[at - 1].1, &stack[at].1);
        let gap =
            (below.baseline - set[at].above - above.end).max(gap_between(above, below, &set[at]));
        baselines.push(baselines[at - 1] + set[at - 1].below + gap + set[at].above);
    }
    let last = stack.len() - 1;
    let free = stack[last].1.end - (baselines[last] + set[last].below);
    if free < -0.5 {
        return None;
    }
    let weight = |at: usize| {
        if stack[at].0.kind == ElementKind::TITLE {
            2.0
        } else {
            1.0
        }
    };
    let weights: f64 = (1..stack.len()).map(weight).sum();
    let each = (free.max(0.0) / weights.max(1.0)).min(0.6 * stack[last].0.setting.size);
    let mut moved = 0.0;
    for (at, baseline) in baselines.iter_mut().enumerate().skip(1) {
        moved += each * weight(at);
        // Not lower than in the original without need.
        *baseline = (*baseline + moved).min(stack[at].1.baseline.max(*baseline));
    }
    Some(baselines)
}

/// Where the first baseline of each goes, or `None` when there is not enough room for all.
fn baselines(stack: &[(Item, Room)], set: &[Set]) -> Option<Vec<f64>> {
    let mut baselines: Vec<f64> = Vec::with_capacity(stack.len());
    for (at, (_, room)) in stack.iter().enumerate() {
        let earliest = match at.checked_sub(1) {
            Some(before) => {
                let end = baselines[before] + set[before].below;
                let gap = gap_between(&stack[before].1, room, &set[at]);
                end + gap + set[at].above
            }
            None => f64::MIN,
        };
        baselines.push(room.baseline.max(earliest));
    }
    // From the last one up, as far as they have been pushed too low.
    let mut limit = stack[stack.len() - 1].1.limit;
    for at in (0..stack.len()).rev() {
        let end = baselines[at] + set[at].below;
        if end > limit + 0.01 {
            baselines[at] -= end - limit;
        }
        if at > 0 {
            let gap = gap_between(&stack[at - 1].1, &stack[at].1, &set[at]);
            limit = baselines[at] - set[at].above - gap;
        }
    }
    let highest = stack[0].1.baseline.min(baselines[0]);
    let moved_up = stack[0].1.baseline - highest;
    (moved_up < 0.35).then_some(baselines)
}

/// What stays free between two at least: less than in the original where that was much.
fn gap_between(above: &Room, below: &Room, set: &Set) -> f64 {
    let original = below.baseline - above.end - set.above;
    original.min(0.45 * set.above / 0.74).max(0.0)
}

fn steps_needed(stack: &[(Item, Room)], typesetter: &mut Typesetter) -> usize {
    let mut fits = |steps: usize| {
        let set: Vec<Set> = stack
            .iter()
            .map(|(item, room)| set(item, room, steps, 0, typesetter))
            .collect();
        let is_narrow_enough = stack.iter().zip(&set).all(|((_, room), set)| {
            f64::from(set.layout.width()) <= room.right - room.left + 0.5
                && f64::from(set.layout.calculate_content_widths().min)
                    <= room.right - room.left + 0.5
        });
        is_narrow_enough && baselines(stack, &set).is_some()
    };
    if fits(0) {
        return 0;
    }
    if !fits(STEPS) {
        return STEPS + 1;
    }
    let (mut too_few, mut enough) = (0, STEPS);
    while enough - too_few > 1 {
        let middle = (too_few + enough) / 2;
        if fits(middle) {
            enough = middle;
        } else {
            too_few = middle;
        }
    }
    enough
}

fn place(
    stack: Vec<(Item, Room)>,
    steps: usize,
    looser: usize,
    typesetter: &mut Typesetter,
) -> Vec<Placed> {
    let set: Vec<Set> = stack
        .iter()
        .map(|(item, room)| set(item, room, steps, looser, typesetter))
        .collect();
    let baselines = one_after_another(&stack, &set)
        .or_else(|| baselines(&stack, &set))
        .unwrap_or_else(|| stack.iter().map(|(_, room)| room.baseline).collect());
    stack
        .into_iter()
        .zip(set)
        .zip(baselines)
        .map(|(((item, room), set), baseline)| {
            let first = f64::from(set.layout.first_baseline().unwrap_or(0.0));
            let is_east_asian = typesetter.is_east_asian;
            Placed {
                item,
                scale: set.scale,
                left: room.left,
                top: baseline - first,
                layout: set.layout,
                is_east_asian,
            }
        })
        .collect()
}
